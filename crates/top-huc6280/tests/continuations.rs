// SPDX-License-Identifier: MPL-2.0
use top_huc6280::{
    Access, AccessKind, Bus, Cpu, Direction, Event, Lines, Phase, Read, Registers, Retirement,
    Snapshot, Speed, Target, Transfer,
};
use top_state::{Pod, Put, scalar_hash};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TestBus {
    ram: std::collections::BTreeMap<u32, u8>,
    trace: Vec<(u32, Transfer)>,
    ticks: u32,
    irq1: bool,
    override_irq1_at: Option<u32>,
    contention_until: u32,
}

impl Bus for TestBus {
    fn advance(&mut self, ticks: u32) {
        self.ticks += ticks;
        if self.override_irq1_at.is_some_and(|at| self.ticks >= at) {
            self.override_irq1_at = None;
            self.irq1 = true;
        }
    }

    fn lines(&self) -> Lines {
        Lines {
            irq1: self.irq1,
            ..Lines::default()
        }
    }

    fn read(&mut self, access: Access) -> Read {
        let Target::Mapped { physical, .. } = access.target else {
            unreachable!()
        };
        if physical == 0x1f_e000 {
            self.irq1 = false;
            return Read::OpenBus(0x20);
        }
        Read::Driven(self.ram.get(&physical).copied().unwrap_or(0))
    }

    fn write(&mut self, access: Access) {
        if let (Target::Mapped { physical, .. }, Direction::Write(value)) =
            (access.target, access.direction)
        {
            self.ram.insert(physical, value);
        }
    }

    fn fixed_wait(&self, access: Access, speed: Speed) -> u32 {
        access.video_wait(speed)
    }

    fn contend(&self, access: Access) -> bool {
        access.video_wait(Speed::High) != 0 && self.ticks < self.contention_until
    }

    fn observe(&mut self, transfer: Transfer) {
        self.trace.push((self.ticks, transfer));
    }
}

fn run(cpu: &mut Cpu, bus: &mut TestBus) -> Retirement {
    for _ in 0..2_000_000 {
        if let Event::Retired(retirement) = cpu.step(bus, u32::MAX).event {
            return retirement;
        }
    }
    panic!("retirement missing");
}

fn setup(program: &[u8]) -> (Cpu, TestBus) {
    let cpu = Cpu::from_registers(
        Registers {
            a: 0x31,
            x: 0x21,
            y: 0x11,
            s: 0xff,
            pc: 0xe000,
            mpr: [0xff, 0xf8, 0, 0, 0, 0, 0, 0],
            ..Registers::default()
        },
        Speed::High,
    );
    let mut bus = TestBus::default();
    bus.ram.extend((0..).zip(program.iter().copied()));
    (cpu, bus)
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

fn restore(snapshot: Snapshot) -> Cpu {
    let mut bytes = Bytes::default();
    snapshot.put_file(&mut bytes);
    let mut decoded = Snapshot::default();
    let mut input = bytes.0.as_slice();
    decoded.get_file(&mut input).unwrap();
    assert!(input.is_empty());
    let mut restored = Cpu::default();
    restored.restore(&decoded).unwrap();
    restored
}

#[test]
fn block_latch_contention_and_committed_write_resume_once() {
    // TIA $2280,$0002,3. The second destination is $0003 through MPR0.
    let (initial, mut base_bus) = setup(&[0xe3, 0x80, 0x22, 0x02, 0, 3, 0]);
    base_bus
        .ram
        .extend([(0x1f_0280, 0x41), (0x1f_0281, 0x42), (0x1f_0282, 0x43)]);
    base_bus.contention_until = 63;
    let mut baseline_cpu = initial;
    let mut baseline_bus = base_bus.clone();
    run(&mut baseline_cpu, &mut baseline_bus);

    let mut cpu = initial;
    let mut bus = base_bus;
    let mut cuts = (false, false, false);
    loop {
        let event = cpu.step(&mut bus, 1).event;
        let phase = cpu.phase();
        cuts.0 |= matches!(event, Event::Access(transfer) if transfer.access.kind == AccessKind::BlockRead);
        cuts.1 |= phase == Phase::Contention;
        cuts.2 |= phase == Phase::WriteWait;
        cpu = restore(cpu.snapshot());
        if matches!(event, Event::Retired(_)) {
            break;
        }
    }
    assert_eq!(cuts, (true, true, true));
    assert_eq!(bus, baseline_bus);
    let digest = |cpu: Cpu| scalar_hash([0; 4], *b"6280", &cpu.snapshot());
    assert_eq!(digest(cpu), digest(baseline_cpu));
    let writes: Vec<_> = bus
        .trace
        .iter()
        .filter_map(|(_, transfer)| {
            if transfer.access.kind != AccessKind::BlockWrite {
                return None;
            }
            let Target::Mapped { logical, .. } = transfer.access.target else {
                return None;
            };
            Some((logical, transfer.data))
        })
        .collect();
    assert_eq!(writes, [(2, 0x41), (3, 0x42), (2, 0x43)]);
}

#[test]
fn video_read_wait_keeps_sample_and_video_write_wait_resamples() {
    // Pending IRQ1 drops at the status read. The sample preceding the read
    // survives, even when execution is restored during the fixed read wait.
    let (mut cpu, mut bus) = setup(&[0xad, 0, 0, 0xea]);
    let mut regs = cpu.registers();
    regs.p = 0;
    cpu.set_registers(regs).unwrap();
    bus.irq1 = true;
    bus.ram.extend([(0x1ff8, 0x00), (0x1ff9, 0xe1)]);
    while cpu.phase() != Phase::ReadWait {
        cpu.step(&mut bus, 1);
    }
    cpu = restore(cpu.snapshot());
    assert_eq!(
        run(&mut cpu, &mut bus),
        Retirement::Instruction {
            pc: 0xe000,
            opcode: 0xad
        }
    );
    assert_eq!(cpu.registers().a, 0x20);
    assert!(!bus.irq1);
    assert!(bus.trace.last().unwrap().1.open_bus);
    assert_eq!(bus.ticks, 18);
    assert_eq!(
        run(&mut cpu, &mut bus),
        Retirement::Interrupt { vector: 0xfff8 }
    );
    assert_eq!(cpu.registers().pc, 0xe100);

    let (mut cpu, mut bus) = setup(&[0x8d, 0, 0]);
    let mut regs = cpu.registers();
    regs.p = 0;
    cpu.set_registers(regs).unwrap();
    bus.override_irq1_at = Some(18);
    assert!(matches!(
        run(&mut cpu, &mut bus),
        Retirement::Instruction { .. }
    ));
    assert_eq!(
        run(&mut cpu, &mut bus),
        Retirement::Interrupt { vector: 0xfff8 }
    );
}

#[test]
fn zero_block_length_means_full_logical_address_space() {
    let mut cpu = Cpu::from_registers(
        Registers {
            pc: 0xe000,
            s: 0xff,
            ..Registers::default()
        },
        Speed::High,
    );
    // TIN starts at $0000 and wraps through every logical address. Its
    // destination is constant, while every source read remains observable.
    let mut bus = TestBus::default();
    bus.ram.extend((0..).zip([0xd3, 0, 0, 0, 0x30, 0, 0]));
    run(&mut cpu, &mut bus);
    assert_eq!(bus.ticks, 3 * 393_233);
    assert_eq!(cpu.registers().pc, 0xe007);
    let source_count = bus
        .trace
        .iter()
        .filter(|(_, access)| access.access.kind == AccessKind::BlockRead)
        .count();
    assert_eq!(source_count, 65_536);
}

#[test]
fn timer_ack_on_final_cycle_cancels_sample() {
    // Reload zero, start the timer, CSH is unnecessary at the selected
    // initial speed. The final write occurs at exactly the first underflow.
    let mut program = vec![0xa9, 1, 0x8d, 1, 0x0c, 0x58];
    program.extend(std::iter::repeat_n(0xea, 507));
    program.extend([0x9c, 3, 0x14, 0xea]); // 2 + 507*2 + 5 = 1021 cycles.
    // The timer is enabled at cycle 7. Add one three-cycle instruction
    // before acknowledgement to reach 1024 cycles since enable.
    program.splice(6..6, [0x02]); // SXY
    let (mut cpu, mut bus) = setup(&program);
    for _ in 0..512 {
        assert!(matches!(
            run(&mut cpu, &mut bus),
            Retirement::Instruction { .. }
        ));
    }
    assert!(cpu.at_instruction_boundary());
    assert_eq!(cpu.io().raw_requests(bus.lines()), 0);
    assert_eq!(bus.ticks, 3 * (7 + 1024));
}

#[test]
fn reset_vector_uses_bank_zero_and_does_not_spend_time() {
    let mut bus = TestBus::default();
    bus.ram.extend([(0x1ffe, 0x23), (0x1fff, 0xe1)]);
    let mut cpu = Cpu::default();
    cpu.reset(&mut bus);
    assert_eq!(cpu.registers().pc, 0xe123);
    assert_eq!(cpu.speed(), Speed::Low);
    assert_eq!(cpu.io().port_output(), 0xff);
    assert_eq!(bus.ticks, 0);
    assert_eq!(bus.trace.len(), 2);
    assert!(
        bus.trace
            .iter()
            .all(|(_, transfer)| transfer.access.kind == AccessKind::ResetVector)
    );
}

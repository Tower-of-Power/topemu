// SPDX-License-Identifier: MPL-2.0
use super::super::drain_latches::{CONFIG, REGS};
use super::*;
use core::cell::Cell;

#[derive(Default)]
struct TestMemory<const PRO: bool> {
    captures: Cell<u32>,
    words: alloc::vec::Vec<(u32, u64)>,
    backing: u32,
    rv: bool,
    free: bool,
    line: bool,
}
type Memory = TestMemory<false>;

impl<const PRO: bool> PlayPort for TestMemory<PRO> {
    const OBSERVED: bool = false;
    const PRO_CART: bool = PRO;
    fn instruction(&mut self, _: u32, _: u64) {
        unreachable!()
    }
    fn retired(&mut self, _: u64) {
        unreachable!()
    }
    fn interrupt(&mut self, _: u64) -> u8 {
        0
    }
    fn acknowledge_reset(&mut self) {
        unreachable!()
    }
    fn requests(&self) -> [bool; 2] {
        [false; 2]
    }
    fn release_pwm(&mut self) {}
    fn admit(&mut self, _: Operand, _: u64, _: bool, _: bool, _: bool) -> Admission {
        if PRO && self.rv {
            Admission::InvalidCartridge
        } else {
            Admission::Word(if self.free { 0 } else { 6 })
        }
    }
    fn external_fill_tail(&self, _: u32) -> u8 {
        if self.free { 0 } else { 12 }
    }
    fn free_line(&self, _: u32) -> Option<[u32; 4]> {
        self.line
            .then_some([self.backing & 0xffff | self.backing << 16; 4])
    }
    fn effect(&mut self, op: Operand, at: u64, _: bool) -> u32 {
        self.words.push((op.address, at));
        self.backing
    }
    fn sdram(&mut self, op: Operand, _: u64, _: bool) -> u32 {
        if op.kind.is_write() {
            self.backing = op.data;
        }
        self.backing
    }
    fn capture(&self, _: u32) -> [u32; 4] {
        self.captures.set(self.captures.get() + 1);
        [self.backing; 4]
    }
}

fn machine(pc: u32) -> (Sh7604, PlayState) {
    let mut cpu = Sh7604::new(CONFIG, [0; 4], REGS);
    cpu.s.regs.pc = pc;
    cpu.s.cache.play_configure(1);
    (
        cpu,
        PlayState {
            phase: Phase::Issue,
            peer: 4,
            md: 49,
            ..PlayState::default()
        },
    )
}

#[test]
fn sdram_snapshot_survives_every_cut_in_the_twelve_clock_tail() {
    for cut in TICK + 1..=13 * TICK {
        let (mut cpu, mut p) = machine(0x0600_0000);
        let mut bus = Memory {
            backing: 0xe02a_0009,
            ..Memory::default()
        }; // MOV #42,R0
        assert_eq!(cpu.play_turn(&mut p, &mut bus, 0, cut, true), cut);
        assert!(p.matches_cpu(&cpu.s, cut));
        assert_eq!((p.peer, p.owed, cpu.s.retired), (3, 12, 0));
        bus.backing = 0xe011_0009;
        let mut at = cut;
        while at < 14 * TICK {
            at = cpu.play_turn(&mut p, &mut bus, at, 14 * TICK, true);
        }
        assert_eq!(bus.captures.get(), 1);
        assert_eq!(
            (cpu.s.regs.r[0], cpu.s.retired, p.peer, p.md),
            (42, 1, 10, 36)
        );
    }
}

#[test]
fn cart_fill_reads_eight_ascending_words_then_charges_one_tail() {
    let (mut cpu, mut p) = machine(0x0200_000a);
    let mut bus = Memory {
        backing: 0x0009,
        ..Memory::default()
    };
    for cut in 1..=61 * TICK {
        cpu.play_turn(&mut p, &mut bus, cut - 1, cut, true);
        assert!(p.matches_cpu(&cpu.s, cut));
        assert_eq!(cpu.s.retired, 0);
    }
    assert_eq!(bus.words.len(), 8);
    for (i, &word) in (0u32..).zip(&bus.words) {
        assert_eq!(word, (0x0200_0000 + i * 2, (7 + 6 * u64::from(i)) * TICK));
    }
    cpu.play_turn(&mut p, &mut bus, 61 * TICK, 62 * TICK, true);
    assert_eq!(cpu.s.retired, 1);
}

#[test]
fn pro_rv_invalid_word_and_bytes_survive_a_cut_during_the_two_clocks() {
    use top_state::{Pod, Put, Stateful};

    #[derive(Default)]
    struct Bytes(alloc::vec::Vec<u8>);
    impl Put for Bytes {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }

    for (addr, size, expected) in [
        (0x2200_0000, Size::Word, 0xffff),
        (0x2200_0000, Size::Byte, 0xff),
        (0x2200_0001, Size::Byte, 0xff),
    ] {
        let (mut cpu, mut p) = machine(0);
        cpu.s.word = if size == Size::Byte { 0x6010 } else { 0x6011 };
        p.begin(read(addr, size), Phase::Execute);
        let mut bus = TestMemory::<true> {
            rv: true,
            ..TestMemory::default()
        };
        assert_eq!(cpu.play_turn(&mut p, &mut bus, 0, TICK, true), TICK);
        assert_eq!((cpu.s.now, p.owed, cpu.s.operand), (2 * TICK, 2, 0));
        assert!(p.matches_cpu(&cpu.s, TICK));
        assert!(bus.words.is_empty());

        let mut scalars = cpu.s;
        cpu.save_scalars(&mut scalars);
        let mut bytes = Bytes::default();
        p.put(&mut bytes);
        let (mut restored, mut continuation) = machine(0);
        restored.load_scalars(&scalars);
        continuation.get(&mut bytes.0.as_slice()).unwrap();
        bus.rv = false;
        restored.play_turn(&mut continuation, &mut bus, TICK, 2 * TICK + 1, true);
        assert_eq!(restored.s.values[0], expected);
        assert!(
            bus.words.is_empty(),
            "invalid read must skip the normal effect"
        );
    }
}

#[test]
fn tas_bypasses_a_stale_hit_and_finishes_before_the_next_offer() {
    let (mut cpu, mut p) = machine(0x2600_1000);
    cpu.s.regs.r[1] = 0x0600_0000;
    cpu.s.cache.play_fill(cpu.s.regs.r[1], 3);
    cpu.s.word = 0x411b; // TAS.B @R1
    p.phase = Phase::Execute;
    p.peer = 1;
    let mut bus = Memory {
        backing: 4,
        ..Memory::default()
    };
    assert_eq!(cpu.play_turn(&mut p, &mut bus, 0, 12 * TICK, true), TICK);
    assert_eq!((cpu.s.regs.sr & 1, bus.backing), (0, 0x84));
    assert_eq!(
        cache::get(&cpu.data, cache::index(3, cpu.s.regs.r[1]), Size::Byte),
        0x84
    );
}

#[test]
fn blocked_dma_zero_holds_off_one_until_the_next_scan() {
    let (mut cpu, _) = machine(0);
    let dma = &mut cpu.s.peripherals.dma;
    for (reg, value) in [
        (0xffff_ff88, 1),
        (0xffff_ff8c, 5), // external request, interrupt enabled
        (0xffff_ff98, 1),
        (0xffff_ff9c, 0x201), // auto request
        (0xffff_ffa0, 70),
        (0xffff_ffb0, 1),
    ] {
        dma.access(reg, true, value).unwrap();
    }
    assert_eq!(dma.play_select(0, [false, true]), None);
    assert_eq!(dma.play_select(0, [true, true]), Some(0));
    assert!(!dma.play_complete(0, 1));
    assert_eq!(dma.irq(), None);
    assert!(dma.play_complete(0, 2));
    assert_eq!(dma.irq(), Some(70));
    assert_eq!(dma.play_select(1, [false, false]), Some(1));
}

#[test]
fn unwired_sci_accepts_back_to_back_bytes() {
    let (mut cpu, _) = machine(0);
    let devices = &mut cpu.s.peripherals;
    devices.play_access(0xffff_fe02, true, 0x20); // SCR.TE
    for byte in [0x55, 0xaa] {
        devices.play_access(0xffff_fe03, true, byte);
        let status = devices.play_access(0xffff_fe04, false, 0);
        devices.play_access(0xffff_fe04, true, status & !0x80);
        assert_eq!(devices.play_access(0xffff_fe04, false, 0) & 0x80, 0x80);
    }
    assert_eq!(devices.play_access(0xffff_fe04, false, 0) & 4, 4); // TEND
}

#[test]
fn timer_service_uses_the_updated_mask_and_keyed_clear() {
    let (mut cpu, _) = machine(0);
    let devices = &mut cpu.s.peripherals;
    for (reg, value) in [
        (0xffff_fe60, 0x0300), // FRT priority 3
        (0xffff_fe66, 61),
        (0xffff_fe10, 8), // compare A
        (0xffff_fe14, 0),
        (0xffff_fe15, 1),
        (0xffff_fee2, 0x0090), // interval WDT priority 9
        (0xffff_fee4, 72 << 8),
        (0xffff_fe80, 0xa520),
        (0xffff_fe80, 0x5aff),
    ] {
        devices.play_access(reg, true, value);
    }
    devices.play_step(8);
    assert_eq!(devices.play_irq(0, 0), Some((3, 61, 1)));
    assert_eq!(devices.play_irq(3, 1), Some((9, 72, 3)));
    assert_eq!(devices.play_irq(9, 0), None);
    devices.play_access(0xffff_fe80, true, 0xa520);
    devices.play_access(0xffff_fe11, true, 0);
    assert_eq!(devices.play_irq(0, 0), None);
}

#[test]
fn immediate_sdram_keeps_the_completion_latches_at_the_next_cut() {
    // With CCR off both aliases use the same physical bus. The low alias
    // goes through Phase::Memory, the high one uses the immediate path.
    for word in [
        0x6010, 0x6011, 0x6012, 0x6016, 0x2100, 0x2101, 0x2102, 0x2106,
    ] {
        let run = |alias| {
            let (mut cpu, mut p) = machine(0x0600_1000);
            cpu.s.cache.play_configure(0);
            cpu.s.regs.r[0] = 0x1234_5678;
            cpu.s.regs.r[1] = alias + 0x100;
            cpu.s.word = word;
            p.phase = Phase::Execute;
            p.value = 123;
            let mut bus = Memory {
                backing: 0x8877_6655,
                ..Memory::default()
            };
            assert_eq!(cpu.play_turn(&mut p, &mut bus, 0, TICK, true), TICK);
            assert!(p.matches_cpu(&cpu.s, TICK));
            assert!(p.resume == Phase::Execute && p.phase == Phase::Fetch);
            (
                cpu.s.regs.r[0],
                cpu.s.regs.r[1] - alias,
                cpu.s.values,
                cpu.s.operand,
                cpu.s.retired,
                p.value,
                p.owed,
                bus.backing,
            )
        };
        assert_eq!(run(0x2600_0000), run(0x0600_0000));
    }
}

#[test]
fn sleep_repeats_until_sampled_irq_without_skipping_the_issue_clock() {
    for irq in [false, true] {
        let pc = 0x2600_1000;
        let (mut cpu, mut p) = machine(pc);
        cpu.s.word = 0x001b;
        p.phase = Phase::Execute;
        p.irq = irq;
        let mut bus = Memory::default();
        assert_eq!(cpu.play_turn(&mut p, &mut bus, 0, TICK, true), TICK);
        assert_eq!(cpu.s.regs.pc, pc + if irq { 2 } else { 0 });
        assert_eq!((cpu.s.retired, p.owed, p.peer), (1, 1, 4));
        assert!(p.matches_cpu(&cpu.s, TICK));
    }
}

#[test]
fn a_free_line_leaves_the_state_of_its_eight_free_words() {
    for cut in 1..=40 * TICK {
        let run = |line| {
            let (mut cpu, mut p) = machine(0x0200_0000);
            let mut bus = Memory {
                backing: 0x7001, // ADD #1,R0
                free: true,
                line,
                ..Memory::default()
            };
            let mut at = 0;
            while at < cut {
                at = cpu.play_turn(&mut p, &mut bus, at, cut, true);
            }
            (
                bus.words.len(),
                cpu.s.now,
                cpu.s.retired,
                cpu.s.regs.r,
                cpu.s.regs.pc,
                cpu.s.cache.tags,
                cpu.s.cache.lru,
                cpu.data.bytes().to_vec(),
                (
                    p.phase as u8,
                    p.beat as u8,
                    p.index,
                    p.fill,
                    p.value,
                    p.line,
                ),
                (p.owed, p.peer, p.md),
            )
        };
        let (words, lines) = (run(false), run(true));
        assert_eq!(lines.0, 0);
        assert_eq!(
            (words.1, words.2, words.3, words.4, words.5, words.6),
            (lines.1, lines.2, lines.3, lines.4, lines.5, lines.6)
        );
        assert_eq!((words.7, words.8, words.9), (lines.7, lines.8, lines.9));
    }
}

// SPDX-License-Identifier: MPL-2.0
//! First instruction vectors, written from the manual's instruction
//! descriptions (lib.rs notes 2 to 9). Expected values are worked by hand.

use crate::{
    Activity, Bus, Cpu, Event, FLAG_C, FLAG_O, FLAG_S, FLAG_Z, Lines, Micro, Op, PC, Phase,
    Registers, SP, Snapshot, decode,
};

pub(crate) const ORIGIN: u16 = 0x0100;
pub(crate) const HANDLER: u16 = 0x0200;
pub(crate) const STACK: u16 = 0x02f0;
const SIZE: usize = 0x0400;

/// A 1024-word memory that follows the phase protocol.
pub(crate) struct Memory {
    pub(crate) words: [u16; SIZE],
    latch: u16,
    vector: u16,
    /// Levels of the sixteen external branch conditions.
    pub(crate) external: u16,
}

impl Memory {
    fn index(&self) -> usize {
        usize::from(self.latch) % SIZE
    }
}

impl Bus for Memory {
    fn cycle(&mut self, phase: Phase, driven: u16) -> u16 {
        match phase {
            Phase::Bar | Phase::Intak => {
                self.latch = driven;
                0
            }
            Phase::Adar => {
                self.latch = self.words[self.index()];
                self.latch
            }
            Phase::Dtb => self.words[self.index()],
            Phase::Dws => {
                let index = self.index();
                self.words[index] = driven;
                0
            }
            Phase::Iab => self.vector,
            Phase::Nact | Phase::Dw => 0,
        }
    }

    fn external_condition(&mut self, code: u8) -> bool {
        self.external >> code & 1 != 0
    }
}

/// What one activity of the processor did.
pub(crate) struct Step {
    pub(crate) cycles: u8,
    pub(crate) event: Event,
}

impl Cpu {
    /// Runs to the next boundary with constant request levels. Every cycle
    /// goes through a restored copy, so each vector also proves that an
    /// instruction can be cut anywhere.
    pub(crate) fn step<B: Bus>(&mut self, bus: &mut B, lines: Lines) -> Step {
        for cycles in 1..=20 {
            let event = self.cycle(bus, lines);
            let mut copy = Self::cold();
            copy.restore(&self.snapshot()).unwrap();
            *self = copy;
            if let Some(event) = event {
                assert!(self.at_boundary());
                return Step { cycles, event };
            }
        }
        panic!("no boundary");
    }
}

/// Runs the reset sequence and returns its cycles.
pub(crate) fn run_reset<B: Bus>(cpu: &mut Cpu, bus: &mut B) -> u8 {
    cpu.reset();
    let step = cpu.step(bus, QUIET);
    assert_eq!(step.event, Event::Reset);
    step.cycles
}

/// Loads `program` at the origin and runs the reset entry.
pub(crate) fn start(program: &[u16]) -> (Cpu, Memory) {
    let mut memory = Memory {
        words: [0; SIZE],
        latch: 0,
        vector: ORIGIN,
        external: 0,
    };
    let origin = usize::from(ORIGIN);
    memory.words[origin..origin + program.len()].copy_from_slice(program);
    let mut cpu = Cpu::cold();
    run_reset(&mut cpu, &mut memory);
    memory.vector = HANDLER;
    let mut registers = *cpu.registers();
    registers.r[SP] = STACK;
    cpu.set_registers(registers);
    (cpu, memory)
}

pub(crate) fn set(cpu: &mut Cpu, change: impl FnOnce(&mut Registers)) {
    let mut registers = *cpu.registers();
    change(&mut registers);
    cpu.set_registers(registers);
}

pub(crate) const QUIET: Lines = Lines {
    intrm: false,
    intr: false,
    busrq: false,
};

#[test]
fn reset_takes_the_board_address() {
    let (cpu, _) = start(&[]);
    assert_eq!(cpu.registers().r[PC], ORIGIN);
    assert!(!cpu.registers().interrupt_enable);
}

#[test]
fn every_decle_decodes() {
    for decle in 0u16..0x0400 {
        let length = decode(decle).length();
        assert!((1..=3).contains(&length), "decle {decle:#05x}");
    }
    assert_eq!(decode(0x0000), Op::Hlt);
    assert_eq!(decode(0xfc00), Op::Hlt);
    assert_eq!(decode(0x0004), Op::Jump);
    assert_eq!(decode(0x0034), Op::Nop);
}

#[test]
fn immediate_load_takes_eight_cycles_and_no_flags() {
    // MVII #5, R0
    let (mut cpu, mut memory) = start(&[0x02b8, 0x0005]);
    let step = cpu.step(&mut memory, QUIET);
    assert_eq!(step.cycles, 8);
    assert_eq!(cpu.registers().r[0], 5);
    assert_eq!(cpu.registers().r[PC], ORIGIN + 2);
    assert_eq!(cpu.registers().flags, 0);
}

#[test]
fn register_add_sets_carry_and_zero() {
    // ADDR R0, R1
    let (mut cpu, mut memory) = start(&[0x00c1]);
    set(&mut cpu, |registers| {
        registers.r[0] = 0xffff;
        registers.r[1] = 0x0001;
    });
    let step = cpu.step(&mut memory, QUIET);
    assert_eq!(step.cycles, 6);
    assert_eq!(cpu.registers().r[1], 0);
    assert_eq!(cpu.registers().flags, FLAG_Z | FLAG_C);
}

#[test]
fn add_overflow_sets_sign_and_overflow() {
    // ADDR R0, R1 with 0x7FFF + 1
    let (mut cpu, mut memory) = start(&[0x00c1]);
    set(&mut cpu, |registers| {
        registers.r[0] = 0x0001;
        registers.r[1] = 0x7fff;
    });
    cpu.step(&mut memory, QUIET);
    assert_eq!(cpu.registers().r[1], 0x8000);
    assert_eq!(cpu.registers().flags, FLAG_S | FLAG_O);
}

#[test]
fn compare_equal_sets_zero_and_carry_and_keeps_the_register() {
    // CMPR R0, R1
    let (mut cpu, mut memory) = start(&[0x0141]);
    set(&mut cpu, |registers| {
        registers.r[0] = 5;
        registers.r[1] = 5;
    });
    cpu.step(&mut memory, QUIET);
    assert_eq!(cpu.registers().r[1], 5);
    assert_eq!(cpu.registers().flags, FLAG_Z | FLAG_C);
}

#[test]
fn destination_r7_costs_one_more_cycle() {
    // MOVR R0, R7
    let (mut cpu, mut memory) = start(&[0x0087]);
    set(&mut cpu, |registers| registers.r[0] = 0x0180);
    let step = cpu.step(&mut memory, QUIET);
    assert_eq!(step.cycles, 7);
    assert_eq!(cpu.registers().r[PC], 0x0180);
}

#[test]
fn branch_timing_and_direction() {
    // NOPP (never taken), then B backward to its own address.
    let (mut cpu, mut memory) = start(&[0x0208, 0x0000, 0x0220, 0x0001]);
    let step = cpu.step(&mut memory, QUIET);
    assert_eq!(step.cycles, 7);
    assert_eq!(cpu.registers().r[PC], ORIGIN + 2);
    let step = cpu.step(&mut memory, QUIET);
    assert_eq!(step.cycles, 9);
    assert_eq!(cpu.registers().r[PC], ORIGIN + 2);
}

#[test]
fn direct_store_takes_eleven_cycles() {
    // MVO R0, $0050
    let (mut cpu, mut memory) = start(&[0x0240, 0x0050]);
    set(&mut cpu, |registers| registers.r[0] = 0xbeef);
    let step = cpu.step(&mut memory, QUIET);
    assert_eq!(step.cycles, 11);
    assert_eq!(memory.words[0x0050], 0xbeef);
    assert_eq!(cpu.registers().r[PC], ORIGIN + 2);
}

#[test]
fn double_byte_immediate_reads_low_then_high() {
    // SDBD; MVII #$1234, R0
    let (mut cpu, mut memory) = start(&[0x0001, 0x02b8, 0x0034, 0x0012]);
    let prefix = cpu.step(&mut memory, QUIET);
    assert_eq!(prefix.cycles, 4);
    let step = cpu.step(&mut memory, QUIET);
    assert_eq!(step.cycles, 10);
    assert_eq!(cpu.registers().r[0], 0x1234);
    assert_eq!(cpu.registers().r[PC], ORIGIN + 4);
    assert!(!cpu.registers().double_byte);
}

#[test]
fn stack_grows_upward() {
    // PSHR R0; PULR R1
    let (mut cpu, mut memory) = start(&[0x0270, 0x02b1]);
    set(&mut cpu, |registers| registers.r[0] = 0x4321);
    let push = cpu.step(&mut memory, QUIET);
    assert_eq!(push.cycles, 9);
    assert_eq!(cpu.registers().r[SP], STACK + 1);
    assert_eq!(memory.words[usize::from(STACK)], 0x4321);
    let pull = cpu.step(&mut memory, QUIET);
    assert_eq!(pull.cycles, 11);
    assert_eq!(cpu.registers().r[1], 0x4321);
    assert_eq!(cpu.registers().r[SP], STACK);
}

#[test]
fn jump_to_subroutine_saves_the_return_address() {
    // JSR R5, $0180
    let (mut cpu, mut memory) = start(&[0x0004, 0x0100, 0x0180]);
    let step = cpu.step(&mut memory, QUIET);
    assert_eq!(step.cycles, 12);
    assert_eq!(cpu.registers().r[5], ORIGIN + 3);
    assert_eq!(cpu.registers().r[PC], 0x0180);
}

#[test]
fn shifts_report_carry_and_the_documented_sign_bit() {
    // SLLC R0, 1; SWAP R0, 1
    let (mut cpu, mut memory) = start(&[0x0058, 0x0040]);
    set(&mut cpu, |registers| registers.r[0] = 0x8001);
    let step = cpu.step(&mut memory, QUIET);
    assert_eq!(step.cycles, 6);
    assert_eq!(cpu.registers().r[0], 0x0002);
    assert_eq!(cpu.registers().flags, FLAG_C);
    set(&mut cpu, |registers| registers.r[0] = 0x8012);
    cpu.step(&mut memory, QUIET);
    assert_eq!(cpu.registers().r[0], 0x1280);
    // S comes from bit 7 of the result; C is untouched.
    assert_eq!(cpu.registers().flags, FLAG_S | FLAG_C);
}

#[test]
fn interrupt_is_edge_latched_and_waits_for_an_interruptible_instruction() {
    // EIS; NOP; NOP. The handler holds NOPs (decle $0034).
    let (mut cpu, mut memory) = start(&[0x0002, 0x0034, 0x0034]);
    let handler = usize::from(HANDLER);
    memory.words[handler] = 0x0034;
    memory.words[handler + 1] = 0x0034;
    let request = Lines {
        intrm: true,
        intr: false,
        busrq: false,
    };
    // EIS is not interruptible: the NOP after it still runs.
    assert_eq!(
        cpu.step(&mut memory, request).event,
        Event::Executed(Op::Eis)
    );
    assert_eq!(
        cpu.step(&mut memory, request).event,
        Event::Executed(Op::Nop)
    );
    let entry = cpu.step(&mut memory, request);
    assert_eq!(entry.event, Event::Interrupt { maskable: true });
    assert_eq!(cpu.registers().r[PC], HANDLER);
    assert_eq!(cpu.registers().r[SP], STACK + 1);
    assert_eq!(memory.words[usize::from(STACK)], ORIGIN + 2);
    // The request stays high and interrupts stay enabled: no second entry.
    assert_eq!(
        cpu.step(&mut memory, request).event,
        Event::Executed(Op::Nop)
    );
    assert_eq!(
        cpu.step(&mut memory, request).event,
        Event::Executed(Op::Nop)
    );
}

#[test]
fn a_maskable_request_that_ends_untaken_is_forgotten() {
    // NOP; EIS; NOP; NOP
    let (mut cpu, mut memory) = start(&[0x0034, 0x0002, 0x0034, 0x0034]);
    let request = Lines {
        intrm: true,
        ..QUIET
    };
    cpu.step(&mut memory, request);
    for op in [Op::Eis, Op::Nop, Op::Nop] {
        assert_eq!(cpu.step(&mut memory, QUIET).event, Event::Executed(op));
    }
}

#[test]
fn interrupt_entry_takes_nine_cycles() {
    // EIS; NOP
    let (mut cpu, mut memory) = start(&[0x0002, 0x0034]);
    let request = Lines {
        intrm: true,
        ..QUIET
    };
    cpu.step(&mut memory, request);
    cpu.step(&mut memory, request);
    let entry = cpu.step(&mut memory, request);
    assert_eq!(entry.event, Event::Interrupt { maskable: true });
    assert_eq!(entry.cycles, 9);
}

#[test]
fn bus_request_is_granted_only_after_an_interruptible_instruction() {
    // MVO R0, $0050 (not interruptible); NOP
    let (mut cpu, mut memory) = start(&[0x0240, 0x0050, 0x0034]);
    let request = Lines {
        intrm: false,
        intr: false,
        busrq: true,
    };
    assert!(matches!(
        cpu.step(&mut memory, request).event,
        Event::Executed(Op::Mvo { .. })
    ));
    assert_eq!(
        cpu.step(&mut memory, request).event,
        Event::Executed(Op::Nop)
    );
    // The bus is released for as long as the request lasts.
    for _ in 0..50 {
        assert_eq!(cpu.cycle(&mut memory, request), None);
        assert_eq!(cpu.snapshot().micro.activity, Activity::Released);
    }
    // Then two idle cycles come before the next boundary.
    let back = cpu.step(&mut memory, QUIET);
    assert_eq!(back.event, Event::BusReturned);
    assert_eq!(back.cycles, 2);
}

#[test]
fn a_bus_request_comes_before_an_interrupt() {
    // EIS; NOP
    let (mut cpu, mut memory) = start(&[0x0002, 0x0034]);
    let mut request = Lines {
        intrm: true,
        intr: true,
        busrq: true,
    };
    cpu.step(&mut memory, request);
    cpu.step(&mut memory, request);
    assert_eq!(cpu.cycle(&mut memory, request), None);
    request.busrq = false;
    for event in [Event::BusReturned, Event::Interrupt { maskable: false }] {
        assert_eq!(cpu.step(&mut memory, request).event, event);
    }
}

#[test]
fn impossible_positions_are_refused() {
    let (cpu, _) = start(&[0x0034]);
    let good = cpu.snapshot();
    let refused = |micro: Micro| Cpu::cold().restore(&Snapshot { micro, ..good }).is_err();
    let at = |activity, step| Micro {
        activity,
        step,
        ..Micro::IDLE
    };
    assert!(!refused(Micro::IDLE));
    assert!(!refused(at(Activity::Released, 0)));
    for micro in [
        at(Activity::Boundary, 1),
        at(Activity::Released, 1),
        at(Activity::Resuming, 2),
        at(Activity::Interrupt, 9),
        at(Activity::Reset, 5),
        // A NOP has six cycles.
        Micro {
            word: 0x0034,
            ..at(Activity::Instruction, 6)
        },
        // The word is not fetched yet.
        Micro {
            word: 0x0034,
            ..at(Activity::Instruction, 2)
        },
    ] {
        assert!(refused(micro), "{micro:?}");
    }
}

#[test]
fn the_next_cycle_is_named_before_it_runs() {
    // EIS; NOP
    let (mut cpu, mut memory) = start(&[0x0002, 0x0034]);
    let request = Lines {
        intrm: true,
        ..QUIET
    };
    let bus = Lines {
        busrq: true,
        ..request
    };
    // Nothing is taken before EIS, nor right after it.
    assert_eq!(cpu.upcoming(bus), Activity::Instruction);
    cpu.step(&mut memory, request);
    assert_eq!(cpu.upcoming(bus), Activity::Instruction);
    cpu.step(&mut memory, request);
    let before = cpu;
    assert_eq!(cpu.upcoming(QUIET), Activity::Instruction);
    assert_eq!(cpu.upcoming(request), Activity::MaskableInterrupt);
    assert_eq!(cpu.upcoming(bus), Activity::Released);
    assert_eq!(cpu, before);
    cpu.cycle(&mut memory, request);
    assert_eq!(cpu.upcoming(bus), Activity::MaskableInterrupt);
}

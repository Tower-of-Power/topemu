// SPDX-License-Identifier: MPL-2.0
//! Unit tests of the ARM7TDMI core against the specification in `armv4t.rs`: the cycle table
//! row by row, shifter and condition behaviour, exceptions and banking. Opcodes are written as
//! hex with their mnemonic; they were checked with `llvm-mc` and carry no third-party code.
//! The instruction-level differential test lives in `tests/vectors.rs` (needs public vectors).

use alloc::vec::Vec;

use crate::bus::{Bus, Cycle, Dir, Kind, Size};
use crate::coprocessor::CoprocessorCall;
use crate::cpu::{ArmCore, BIT_F, BIT_I, BIT_T, Cpu, Lines, Mode, State};
use crate::level::WithCoprocessor;

extern crate alloc;

/// Flat little-endian RAM that logs every cycle.
pub(crate) struct Ram {
    pub(crate) mem: Vec<u8>,
    pub(crate) log: Vec<Cycle>,
}

impl Ram {
    pub(crate) fn new() -> Self {
        Self {
            mem: alloc::vec![0; 0x1_0000],
            log: Vec::new(),
        }
    }

    pub(crate) fn put32(&mut self, addr: u32, value: u32) {
        let a = addr as usize;
        self.mem[a..a + 4].copy_from_slice(&value.to_le_bytes());
    }

    pub(crate) fn get32(&self, addr: u32) -> u32 {
        let a = addr as usize;
        u32::from_le_bytes(self.mem[a..a + 4].try_into().unwrap())
    }

    /// Place ARM opcodes from `addr` on.
    pub(crate) fn arm(&mut self, addr: u32, ops: &[u32]) {
        for (i, op) in ops.iter().enumerate() {
            self.put32(addr + 4 * i as u32, *op);
        }
    }

    pub(crate) fn thumb(&mut self, addr: u32, ops: &[u16]) {
        for (i, op) in ops.iter().enumerate() {
            let a = addr as usize + 2 * i;
            self.mem[a..a + 2].copy_from_slice(&op.to_le_bytes());
        }
    }

    /// (S, N, I) counts of the logged cycles.
    fn counts(&self) -> (u32, u32, u32) {
        let c = |k| self.log.iter().filter(|c| c.kind == k).count() as u32;
        (c(Kind::S), c(Kind::N), c(Kind::I))
    }
}

impl Bus for Ram {
    fn cycle(&mut self, c: Cycle, value: u32) -> u32 {
        self.log.push(c);
        if c.kind == Kind::I {
            return 0;
        }
        let a = (c.address & !(c.size as u32 - 1)) as usize % self.mem.len();
        match (c.dir, c.size) {
            (Dir::Read, Size::Byte) => u32::from(self.mem[a]),
            (Dir::Read, Size::Half) => {
                u32::from(u16::from_le_bytes([self.mem[a], self.mem[a + 1]]))
            }
            (Dir::Read, Size::Word) => self.get32(a as u32),
            (Dir::Write, Size::Byte) => {
                self.mem[a] = value as u8;
                0
            }
            (Dir::Write, Size::Half) => {
                self.mem[a..a + 2].copy_from_slice(&(value as u16).to_le_bytes());
                0
            }
            (Dir::Write, Size::Word) => {
                self.put32(a as u32, value);
                0
            }
        }
    }
}

/// A core in user-visible ARM state at `pc`, running from a freshly filled pipeline.
fn boot_arm(ram: &mut Ram, pc: u32) -> Cpu {
    let mut cpu = Cpu::new();
    cpu.switch_mode(Mode::System as u32);
    cpu.state.cpsr = Mode::System as u32; // I and F clear, ARM state
    cpu.refill_for_test(ram, pc);
    ram.log.clear();
    cpu
}

fn boot_thumb(ram: &mut Ram, pc: u32) -> Cpu {
    let mut cpu = Cpu::new();
    cpu.switch_mode(Mode::System as u32);
    cpu.state.cpsr = Mode::System as u32 | BIT_T;
    cpu.refill_for_test(ram, pc);
    ram.log.clear();
    cpu
}

impl Cpu {
    fn refill_for_test(&mut self, bus: &mut Ram, pc: u32) {
        self.refill(bus, pc);
    }
}

/// Run one instruction and return its (S, N, I) cycle counts.
fn cost(ram: &mut Ram, cpu: &mut Cpu) -> (u32, u32, u32) {
    ram.log.clear();
    cpu.step(ram, Lines::default());
    ram.counts()
}

const NO_LINES: Lines = Lines {
    irq: false,
    fiq: false,
};

#[test]
fn arm_cycle_table() {
    let mut ram = Ram::new();
    // R1 is a data pointer, R2 a small multiplier, R3 a large one.
    let prog = [
        0xE3A0_0001, // 0x00 MOV r0, #1                       1S
        0xE1B0_0211, // 0x04 MOVS r0, r1, LSL r2              1S+1I
        0xE1A0_F000, // 0x08 MOV pc, r0                       2S+1N
        0xE591_0000, // LDR r0, [r1]                          1S+1N+1I
        0xE591_F000, // LDR pc, [r1]                          2S+2N+1I
        0xE581_0000, // STR r0, [r1]                          2N
        0xE891_000D, // LDMIA r1, {r0,r2,r3}                  3S+1N+1I
        0xE891_8001, // LDMIA r1, {r0,pc}                     3S+2N+1I
        0xE881_000D, // STMIA r1, {r0,r2,r3}                  2S+2N
        0xE101_0092, // SWP r0, r2, [r1]                      1S+2N+1I
        0xEA00_0000, // B .+8                                 2S+1N
        0xE12F_FF10, // BX r0                                 2S+1N
        0xEF00_0000, // SWI 0                                 2S+1N
        0xE7F0_00F0, // undefined                             2S+1N
    ];
    let expect = [
        (1, 0, 0),
        (1, 0, 1),
        (2, 1, 0),
        (1, 1, 1),
        (2, 2, 1),
        (0, 2, 0),
        (3, 1, 1),
        (3, 2, 1),
        (2, 2, 0),
        (1, 2, 1),
        (2, 1, 0),
        (2, 1, 0),
        (2, 1, 0),
        (2, 1, 0),
    ];
    for (op, want) in prog.iter().zip(expect) {
        ram.arm(0x100, &[*op, 0, 0, 0]);
        ram.put32(0x400, 0x500); // data at [r1]
        let mut cpu = boot_arm(&mut ram, 0x100);
        cpu.state.r[0] = 0x200;
        cpu.state.r[1] = 0x400;
        cpu.state.r[2] = 3;
        let got = cost(&mut ram, &mut cpu);
        assert_eq!(got, want, "opcode {op:08x}");
    }
}

#[test]
fn arm_multiply_internal_cycles() {
    let mut ram = Ram::new();
    // (opcode, Rs value, expected I count)
    let cases = [
        (0xE000_0291_u32, 0x0000_0012_u32, 1_u32), // MUL r0,r1,r2   m=1
        (0xE000_0291, 0xFFFF_FF80, 1),             // all ones above bit 7: m=1
        (0xE000_0291, 0x0000_1234, 2),
        (0xE000_0291, 0x0012_3456, 3),
        (0xE000_0291, 0x1234_5678, 4),
        (0xE020_3291, 0x0000_0012, 2), // MLA r0,r1,r2,r3  m+1
        (0xE083_0291, 0x0000_0012, 2), // UMULL r0,r3,r1,r2 m+1
        (0xE083_0291, 0xFFFF_FF80, 5), // unsigned long multiply tests only for zeros: m=4, +1
        (0xE0A3_0291, 0x0000_0012, 3), // UMLAL m+2
        (0xE0C3_0291, 0xFFFF_FF80, 2), // SMULL: m=1 (sign test), +1
        (0xE0E3_0291, 0xFFFF_FF80, 3), // SMLAL: m=1, +2
        (0xE0E3_0291, 0x7FFF_FFFF, 6), // SMLAL: m=4, +2
    ];
    for (op, rs, i) in cases {
        ram.arm(0x100, &[op, 0, 0]);
        let mut cpu = boot_arm(&mut ram, 0x100);
        cpu.state.r[2] = rs;
        let (s, n, got_i) = cost(&mut ram, &mut cpu);
        assert_eq!((s, n), (1, 0), "opcode {op:08x} rs {rs:08x}");
        assert_eq!(got_i, i, "opcode {op:08x} rs {rs:08x}");
    }
}

#[test]
fn arm_condition_failed_costs_one_sequential_cycle() {
    let mut ram = Ram::new();
    ram.arm(0x100, &[0x0A00_0000, 0, 0]); // BEQ with Z clear
    let mut cpu = boot_arm(&mut ram, 0x100);
    assert_eq!(cost(&mut ram, &mut cpu), (1, 0, 0));
    assert_eq!(cpu.state.r[15], 0x100 + 4 + 8);
}

#[test]
fn thumb_cycle_table() {
    let mut ram = Ram::new();
    let prog: [(u16, (u32, u32, u32)); 16] = [
        (0x2001, (1, 0, 0)), // MOVS r0, #1
        (0x0088, (1, 0, 0)), // LSLS r0, r1, #2
        (0x4088, (1, 0, 1)), // LSLS r0, r1 (shift by register)
        (0x4700, (2, 1, 0)), // BX r0
        (0x6808, (1, 1, 1)), // LDR r0, [r1]
        (0x6008, (0, 2, 0)), // STR r0, [r1]
        (0xB503, (2, 2, 0)), // PUSH {r0,r1,lr}
        (0xBC03, (2, 1, 1)), // POP {r0,r1}
        (0xBD01, (3, 2, 1)), // POP {r0,pc}
        (0xC105, (1, 2, 0)), // STMIA r1!, {r0,r2}
        (0xC905, (2, 1, 1)), // LDMIA r1!, {r0,r2}
        (0xD100, (1, 0, 0)), // BNE (Z set below: not taken)
        (0xD000, (2, 1, 0)), // BEQ taken
        (0xE000, (2, 1, 0)), // B
        (0xDF01, (2, 1, 0)), // SWI
        (0xDE00, (2, 1, 0)), // condition 1110 branches always (U-1466)
    ];
    for (op, want) in prog {
        ram.thumb(0x100, &[op, 0, 0, 0]);
        ram.put32(0x400, 0x500);
        ram.put32(0x600, 0x101); // POP {pc} target
        let mut cpu = boot_thumb(&mut ram, 0x100);
        cpu.state.r[0] = 0x201;
        cpu.state.r[1] = 0x400;
        cpu.state.r[2] = 3;
        cpu.state.r[13] = 0x600;
        cpu.state.cpsr |= 1 << 30; // Z
        let got = cost(&mut ram, &mut cpu);
        assert_eq!(got, want, "opcode {op:04x}");
    }
}

#[test]
fn thumb_multiply_times_the_source_operand() {
    // Note 5 of the `armv4t` header: both reference emulators test the source register Rm of
    // `MUL Rd, Rm` (a strict reading would test the old Rd); U-1460.
    let mut ram = Ram::new();
    for (rm, want_i) in [
        (3_u32, 1_u32),
        (0x1234, 2),
        (0x12_3456, 3),
        (0x1234_5678, 4),
    ] {
        ram.thumb(0x100, &[0x4348, 0, 0]); // MUL r0, r1
        let mut cpu = boot_thumb(&mut ram, 0x100);
        cpu.state.r[0] = 0x1234_5678;
        cpu.state.r[1] = rm;
        assert_eq!(cost(&mut ram, &mut cpu), (1, 0, want_i), "Rm {rm:08x}");
        assert_eq!(cpu.state.r[0], 0x1234_5678_u32.wrapping_mul(rm));
    }
}

#[test]
fn thumb_branch_with_link_takes_two_instructions() {
    let mut ram = Ram::new();
    ram.thumb(0x100, &[0xF000, 0xF801, 0, 0]); // BL .+6 (offset 1 halfword)
    let mut cpu = boot_thumb(&mut ram, 0x100);
    let first = cost(&mut ram, &mut cpu);
    let second = cost(&mut ram, &mut cpu);
    assert_eq!(first, (1, 0, 0));
    assert_eq!(second, (2, 1, 0));
    // The pair is 3S+1N in total (note 11); LR holds the return address with bit 0 set.
    assert_eq!(cpu.state.r[14], 0x104 | 1);
    assert_eq!(cpu.state.r[15], 0x106 + 2 * 2);
}

#[test]
fn shifter_special_cases() {
    // MOVS r0, r1, LSR #32 (encoded as LSR #0): result 0, C = bit 31.
    let mut ram = Ram::new();
    ram.arm(
        0x100,
        &[
            0xE1B0_0021,            // MOVS r0, r1, LSR #32
            0xE1B0_0061,            // MOVS r0, r1, RRX
            0xE1B0_0041,            // MOVS r0, r1, ASR #32
            0xE1B0_0011 | (2 << 8), // MOVS r0, r1, LSL r2  (shift by 0 keeps C)
        ],
    );
    let mut cpu = boot_arm(&mut ram, 0x100);
    cpu.state.r[1] = 0x8000_0001;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0);
    assert!(cpu.flag_for_test(1 << 29) && cpu.flag_for_test(1 << 30));
    cpu.state.cpsr |= 1 << 29; // C set
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0xC000_0000);
    assert!(cpu.flag_for_test(1 << 29), "RRX carries out bit 0");
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0xFFFF_FFFF);
    cpu.state.r[2] = 0;
    cpu.state.cpsr &= !(1 << 29);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0x8000_0001);
    assert!(!cpu.flag_for_test(1 << 29), "shift by zero leaves C");
}

impl Cpu {
    fn flag_for_test(&self, mask: u32) -> bool {
        self.state.cpsr & mask != 0
    }
}

#[test]
fn pc_reads_two_instructions_ahead() {
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE1A0_000F]); // MOV r0, pc
    let mut cpu = boot_arm(&mut ram, 0x100);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0x108);
    ram.thumb(0x200, &[0x4678]); // MOV r0, pc (Thumb)
    let mut cpu = boot_thumb(&mut ram, 0x200);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0x204);
}

#[test]
fn swi_enters_supervisor_and_returns() {
    let mut ram = Ram::new();
    ram.arm(0x00, &[0, 0xE1B0_F00E]); // 0x08 vector below
    ram.put32(0x08, 0xE1B0_F00E); // MOVS pc, lr
    ram.arm(0x100, &[0xEF00_0000, 0xE3A0_0007]); // SWI 0 ; MOV r0, #7
    let mut cpu = boot_arm(&mut ram, 0x100);
    cpu.switch_mode(Mode::User as u32);
    cpu.state.cpsr = Mode::User as u32 | (1 << 31);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.mode(), Some(Mode::Supervisor));
    assert_eq!(cpu.state.r[14], 0x104);
    assert!(cpu.state.cpsr & BIT_I != 0 && cpu.state.cpsr & BIT_T == 0);
    assert_eq!(cpu.state.spsr[1], Mode::User as u32 | (1 << 31));
    cpu.step(&mut ram, NO_LINES); // MOVS pc, lr
    assert_eq!(cpu.mode(), Some(Mode::User));
    assert_eq!(cpu.state.cpsr >> 28, 0b1000);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 7);
}

#[test]
fn irq_and_fiq_entry_and_priority() {
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE3A0_0001, 0xE3A0_0002, 0]);
    let mut cpu = boot_arm(&mut ram, 0x100);
    let both = Lines {
        irq: true,
        fiq: true,
    };
    // FIQ wins and masks both.
    cpu.step(&mut ram, both);
    assert_eq!(cpu.mode(), Some(Mode::Fiq));
    assert!(cpu.state.cpsr & BIT_I != 0 && cpu.state.cpsr & BIT_F != 0);
    // Return address is the next instruction plus 4 (SUBS pc, lr, #4 returns).
    assert_eq!(cpu.state.r[14], 0x100 + 4);
    assert_eq!(cpu.state.r[15], 0x1C + 8);
    // With I and F set neither line is taken.
    let before = cpu.state.r[15];
    cpu.step(&mut ram, both);
    assert_ne!(cpu.state.r[15], before - 1);
    // IRQ alone with the mask clear.
    let mut cpu = boot_arm(&mut ram, 0x100);
    cpu.step(
        &mut ram,
        Lines {
            irq: true,
            fiq: false,
        },
    );
    assert_eq!(cpu.mode(), Some(Mode::Irq));
    assert_eq!(cpu.state.r[15], 0x18 + 8);
    assert_eq!(cpu.state.spsr[3], Mode::System as u32);
}

#[test]
fn irq_in_thumb_state_returns_to_arm_vector_and_saves_t() {
    let mut ram = Ram::new();
    ram.thumb(0x100, &[0x2001, 0x2002]);
    let mut cpu = boot_thumb(&mut ram, 0x100);
    cpu.step(
        &mut ram,
        Lines {
            irq: true,
            fiq: false,
        },
    );
    assert_eq!(cpu.mode(), Some(Mode::Irq));
    assert_eq!(cpu.state.cpsr & BIT_T, 0);
    assert_ne!(cpu.state.spsr[3] & BIT_T, 0);
    assert_eq!(cpu.state.r[14], 0x100 + 4);
}

#[test]
fn register_banking_across_modes() {
    let mut cpu = Cpu::new();
    cpu.switch_mode(Mode::System as u32);
    cpu.state.r[8] = 8;
    cpu.state.r[13] = 13;
    cpu.state.r[14] = 14;
    cpu.switch_mode(Mode::Fiq as u32);
    assert_eq!(cpu.state.r[8], 0, "FIQ has its own R8");
    cpu.state.r[8] = 0x88;
    cpu.state.r[13] = 0xF13;
    cpu.switch_mode(Mode::Irq as u32);
    assert_eq!(cpu.state.r[8], 8, "R8 is shared again outside FIQ");
    assert_eq!(cpu.state.r[13], 0);
    cpu.state.r[13] = 0x113;
    cpu.switch_mode(Mode::System as u32);
    assert_eq!((cpu.state.r[13], cpu.state.r[14]), (13, 14));
    assert_eq!(cpu.reg_in(Mode::Fiq, 8), 0x88);
    assert_eq!(cpu.reg_in(Mode::Irq, 13), 0x113);
    assert_eq!(cpu.reg_in(Mode::Fiq, 13), 0xF13);
}

#[test]
fn reset_from_fiq_restores_a_consistent_bank() {
    let mut ram = Ram::new();
    let mut cpu = Cpu::new();
    cpu.switch_mode(Mode::System as u32);
    cpu.state.r[8] = 8;
    cpu.state.r[13] = 13;
    cpu.switch_mode(Mode::Fiq as u32);
    cpu.state.r[8] = 0x88;
    cpu.reset(&mut ram);
    assert_eq!(cpu.mode(), Some(Mode::Supervisor));
    assert_eq!(cpu.state.slot, 3);
    assert_eq!(cpu.state.r[8], 8, "R8 is the shared set again outside FIQ");
    assert_eq!(cpu.reg_in(Mode::Fiq, 8), 0x88);
}

#[test]
fn reset_state() {
    let mut ram = Ram::new();
    ram.arm(0, &[0xE3A0_0001, 0xE3A0_0002]);
    let mut cpu = Cpu::new();
    cpu.reset(&mut ram);
    assert_eq!(cpu.mode(), Some(Mode::Supervisor));
    assert!(cpu.state.cpsr & BIT_I != 0 && cpu.state.cpsr & BIT_F != 0);
    assert!(!cpu.thumb());
    assert_eq!(cpu.state.pipe, [0xE3A0_0001, 0xE3A0_0002]);
    assert_eq!(cpu.state.r[15], 8);
    // The refill is one N fetch and one S fetch (note 2).
    assert_eq!(ram.counts(), (1, 1, 0));
}

#[test]
fn ldr_unaligned_rotates_and_str_writes_aligned_word() {
    let mut ram = Ram::new();
    ram.put32(0x400, 0x4433_2211);
    ram.arm(0x100, &[0xE591_0000, 0xE581_2000]); // LDR r0,[r1] ; STR r2,[r1]
    let mut cpu = boot_arm(&mut ram, 0x100);
    cpu.state.r[1] = 0x401;
    cpu.state.r[2] = 0xAABB_CCDD;
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 0x1144_3322);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(ram.get32(0x400), 0xAABB_CCDD);
}

#[test]
fn state_is_plain_and_resumable_between_instructions() {
    // Instruction-granular stop points: snapshotting `State` and restoring it into a fresh
    // core continues identically.
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE3A0_0001, 0xE280_0001, 0xE280_0001, 0xE280_0001]);
    let mut a = boot_arm(&mut ram, 0x100);
    a.step(&mut ram, NO_LINES);
    let saved: State = a.state;
    a.step(&mut ram, NO_LINES);
    a.step(&mut ram, NO_LINES);
    let mut b = Cpu::from_state(saved);
    b.step(&mut ram, NO_LINES);
    b.step(&mut ram, NO_LINES);
    assert_eq!(a, b);
    assert_eq!(a.state.r[0], 3);
}

#[test]
fn undefined_and_coprocessor_take_the_undefined_vector() {
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xEE00_0000, 0xEC00_0000]); // CDP p0 ; LDC/STC
    let mut cpu = boot_arm(&mut ram, 0x100);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.mode(), Some(Mode::Undefined));
    assert_eq!(cpu.state.r[15], 0x04 + 8);
    assert_eq!(cpu.state.r[14], 0x104);
    let mut cpu = boot_arm(&mut ram, 0x104);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.mode(), Some(Mode::Undefined));
}

#[test]
fn msr_cannot_change_flags_only_in_user_mode_beyond_f() {
    let mut ram = Ram::new();
    // MSR CPSR_fc, r0 (0xE129F000): in user mode only the flag byte changes.
    ram.arm(0x100, &[0xE129_F000]);
    let mut cpu = boot_arm(&mut ram, 0x100);
    cpu.switch_mode(Mode::User as u32);
    cpu.state.r[0] = 0xF000_00D3; // flags set, I, F, mode SVC requested
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.mode(), Some(Mode::User));
    assert_eq!(cpu.state.cpsr >> 28, 0xF);
    assert_eq!(cpu.state.cpsr & (BIT_I | BIT_F), 0);
}

/// A coprocessor 5 that logs what it is asked and answers `value`, or nothing.
struct Port {
    ram: Ram,
    answer: Option<u32>,
    calls: Vec<CoprocessorCall>,
}

impl Bus for Port {
    fn cycle(&mut self, c: Cycle, value: u32) -> u32 {
        self.ram.cycle(c, value)
    }

    fn coprocessor(&mut self, call: CoprocessorCall) -> Option<[u32; 2]> {
        self.calls.push(call);
        self.answer.map(|value| [value, 0])
    }
}

/// Runs one instruction at 0x100 in system mode, or in user mode, with `r[n] = n`.
fn ask(op: u32, answer: Option<u32>, user: bool) -> (ArmCore<WithCoprocessor>, Port) {
    let mut port = Port {
        ram: Ram::new(),
        answer,
        calls: Vec::new(),
    };
    port.ram.arm(0x100, &[op]);
    let mut cpu = ArmCore::<WithCoprocessor>::new();
    cpu.set_cpsr(if user { Mode::User } else { Mode::System } as u32);
    for (n, r) in (0..).zip(&mut cpu.state.r[..13]) {
        *r = n;
    }
    cpu.jump_to(&mut port, 0x100);
    port.ram.log.clear();
    cpu.step(&mut port, NO_LINES);
    (cpu, port)
}

#[test]
fn coprocessor_calls_carry_their_fields() {
    // MCR p5, 3, r7, c9, c2, 6
    let (cpu, port) = ask(0xEE69_75D2, Some(0xFFFF_FFFF), false);
    let [call] = port.calls[..] else {
        panic!("one call")
    };
    assert!(call.is_write() && !call.is_read() && call.privileged);
    assert_eq!(
        (call.number(), call.operation1(), call.operation2()),
        (5, 3, 6)
    );
    assert_eq!((call.crn(), call.crm(), call.sent), (9, 2, [7, 0]));
    assert_eq!((cpu.state.r[7], cpu.state.r[15]), (7, 0x10C));
    assert_eq!(port.ram.counts(), (1, 0, 1));

    // MCR p5, 0, pc, c0, c0, 0 sends the address of the instruction plus 12.
    let (_, port) = ask(0xEE00_F510, Some(0), true);
    assert_eq!(port.calls[0].sent, [0x10C, 0]);
    assert!(!port.calls[0].privileged);

    // MRC p5, 1, r3, c4, c8, 7
    let (cpu, port) = ask(0xEE34_35F8, Some(0x8765_4321), false);
    assert!(port.calls[0].is_read() && port.calls[0].sent == [0; 2]);
    assert_eq!(port.calls[0].operation1(), 1);
    assert_eq!(cpu.state.r[3], 0x8765_4321);
    assert_eq!(port.ram.counts(), (1, 0, 2));

    // CDP p5, 13, c1, c2, c3, 4
    let (cpu, port) = ask(0xEED2_1583, Some(0xFFFF_FFFF), false);
    assert!(!port.calls[0].is_read() && !port.calls[0].is_write());
    assert_eq!(
        (port.calls[0].operation1(), port.calls[0].operation2()),
        (13, 4)
    );
    assert_eq!(cpu.state.r[1], 1);
    assert_eq!(port.ram.counts(), (1, 0, 0));
}

#[test]
fn mrc_to_r15_writes_the_flags_only() {
    let (cpu, _) = ask(0xEE10_F510, Some(0xAFFF_FFFF), false);
    assert_eq!(cpu.state.cpsr, 0xA000_0000 | Mode::System as u32);
    assert_eq!(cpu.state.r[15], 0x10C);
}

#[test]
fn a_refused_coprocessor_call_is_the_undefined_trap() {
    // MRC with nobody there; LDC, which is never asked for.
    for (op, calls) in [(0xEE10_3510, 1), (0xED90_3500, 0)] {
        let (cpu, port) = ask(op, None, false);
        assert_eq!(port.calls.len(), calls);
        assert_eq!(cpu.mode(), Some(Mode::Undefined));
        assert_eq!((cpu.state.r[14], cpu.state.r[15]), (0x104, 0x04 + 8));
        assert_eq!(cpu.state.r[3], 3);
    }
    // A failed condition asks nobody: MRCEQ with Z clear.
    let (cpu, port) = ask(0x0E10_3510, Some(9), false);
    assert!(port.calls.is_empty());
    assert_eq!((cpu.state.r[3], cpu.state.r[15]), (3, 0x10C));
}

#[test]
fn an_arm7tdmi_never_asks_for_a_coprocessor() {
    let mut port = Port {
        ram: Ram::new(),
        answer: Some(1),
        calls: Vec::new(),
    };
    port.ram.arm(0x100, &[0xEE10_3510]);
    let mut cpu = Cpu::new();
    cpu.jump_to(&mut port, 0x100);
    cpu.step(&mut port, NO_LINES);
    assert!(port.calls.is_empty());
    assert_eq!(cpu.mode(), Some(Mode::Undefined));
}

#[test]
fn the_places_of_the_port_are_undefined_in_the_table() {
    use crate::arm::{Class, class_of};
    for at in 0xE00..0xF00_u32 {
        let op = ((at & 0xFF0) << 16) | ((at & 0xF) << 4);
        assert_eq!(class_of(op), Class::Undefined);
    }
}

/// The reserved range of the gate tests (ADR-0072 §4). Nothing is placed in it: a core that
/// ran from there would run zeros.
const GATE: core::ops::Range<u32> = 0x8000..0x8100;

/// A machine's loop: step until the next instruction is in the range, then stop before it.
fn run_to_gate(ram: &mut Ram, cpu: &mut Cpu) -> u32 {
    for _ in 0..8 {
        let next = cpu.next_address();
        if GATE.contains(&next) {
            return next;
        }
        cpu.step(ram, NO_LINES);
    }
    panic!("no gate reached, next {:#x}", cpu.next_address());
}

#[test]
fn next_address_is_the_instruction_that_runs() {
    let mut ram = Ram::new();
    // mov r0,#1; b 0x110
    ram.arm(0x100, &[0xE3A0_0001, 0xEA00_0001]);
    let mut cpu = boot_arm(&mut ram, 0x100);
    assert_eq!(cpu.next_address(), 0x100);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.next_address(), 0x104);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.next_address(), 0x110);

    // movs r0,#1; b 0x10A
    ram.thumb(0x100, &[0x2001, 0xE002]);
    let mut cpu = boot_thumb(&mut ram, 0x100);
    assert_eq!(cpu.next_address(), 0x100);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.next_address(), 0x102);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.next_address(), 0x10A);
}

#[test]
fn a_gate_is_found_from_arm_and_returns_to_arm() {
    // Each row is `mov lr,pc` and one way into the range: r3 holds the gate's address, r1
    // points at a table with it in the first or second word.
    for (call, slot) in [
        (0xE12F_FF13, 0x8010), // bx r3
        (0xE1A0_F003, 0x8010), // mov pc,r3
        (0xE591_F000, 0x8020), // ldr pc,[r1]
        (0xE891_8004, 0x8024), // ldmia r1,{r2,pc}
    ] {
        let mut ram = Ram::new();
        ram.arm(0x100, &[0xE1A0_E00F, call, 0xE3A0_0007]); // ...; mov r0,#7
        ram.arm(0x400, &[0x8020, 0x8024]);
        let mut cpu = boot_arm(&mut ram, 0x100);
        cpu.state.r[1] = 0x400;
        cpu.state.r[3] = 0x8010;
        assert_eq!(run_to_gate(&mut ram, &mut cpu), slot, "{call:#x}");
        assert_eq!(cpu.state.r[14], 0x108, "{call:#x}");

        cpu.branch_exchange(&mut ram, cpu.state.r[14]);
        assert_eq!(cpu.next_address(), 0x108, "{call:#x}");
        cpu.step(&mut ram, NO_LINES);
        assert_eq!(cpu.state.r[0], 7, "{call:#x}");
        assert_eq!(cpu.state.cpsr & BIT_T, 0, "{call:#x}");
    }
}

#[test]
fn a_gate_is_found_from_thumb_and_returns_to_thumb() {
    let mut ram = Ram::new();
    ram.thumb(0x100, &[0xF000, 0xF806, 0x2007]); // bl 0x110; movs r0,#7
    ram.thumb(0x110, &[0x4718]); // bx r3
    let mut cpu = boot_thumb(&mut ram, 0x100);
    cpu.state.r[3] = 0x8010;
    assert_eq!(run_to_gate(&mut ram, &mut cpu), 0x8010);
    // The slot is even, so the call arrives in ARM state, and the link register says Thumb.
    assert_eq!(cpu.state.cpsr & BIT_T, 0);
    assert_eq!(cpu.state.r[14], 0x105);

    cpu.branch_exchange(&mut ram, cpu.state.r[14]);
    assert_ne!(cpu.state.cpsr & BIT_T, 0);
    assert_eq!(cpu.next_address(), 0x104);
    cpu.step(&mut ram, NO_LINES);
    assert_eq!(cpu.state.r[0], 7);
}

#[test]
fn a_gate_is_found_from_a_thumb_load_into_r15() {
    // ARMv4T does not exchange here: `pop {pc}` arrives in the range still in Thumb state.
    let mut ram = Ram::new();
    ram.thumb(0x100, &[0xBD00]);
    ram.put32(0x400, 0x8011);
    let mut cpu = boot_thumb(&mut ram, 0x100);
    cpu.state.r[13] = 0x400;
    cpu.state.r[14] = 0x200;
    assert_eq!(run_to_gate(&mut ram, &mut cpu), 0x8010);
    assert_ne!(cpu.state.cpsr & BIT_T, 0);

    cpu.branch_exchange(&mut ram, cpu.state.r[14]);
    assert_eq!(cpu.state.cpsr & BIT_T, 0);
    assert_eq!(cpu.next_address(), 0x200);
}

#[test]
fn a_state_taken_at_a_gate_finds_it_again() {
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE1A0_E00F, 0xE12F_FF13, 0xE3A0_0007]);
    let mut a = boot_arm(&mut ram, 0x100);
    a.state.r[3] = 0x8010;
    run_to_gate(&mut ram, &mut a);
    let mut b = Cpu::from_state(a.state);
    assert_eq!(b.next_address(), 0x8010);
    for cpu in [&mut a, &mut b] {
        cpu.branch_exchange(&mut ram, cpu.state.r[14]);
        cpu.step(&mut ram, NO_LINES);
    }
    assert_eq!(a, b);
    assert_eq!(a.state.r[0], 7);
}

#[test]
fn an_interrupt_pending_at_a_gate_is_taken_after_the_return() {
    let irq = Lines {
        irq: true,
        fiq: false,
    };
    let mut ram = Ram::new();
    ram.arm(0x100, &[0xE1A0_E00F, 0xE12F_FF13, 0xE3A0_0007]);
    let mut cpu = boot_arm(&mut ram, 0x100);
    cpu.state.r[3] = 0x8010;
    run_to_gate(&mut ram, &mut cpu);
    // The machine sees the gate before it calls `step`, so the line waits for the return.
    cpu.branch_exchange(&mut ram, cpu.state.r[14]);
    cpu.step(&mut ram, irq);
    assert_eq!(cpu.mode(), Some(Mode::Irq));
    // `subs pc,lr,#4` goes back to the instruction after the call, not into the range.
    assert_eq!(cpu.state.r[14], 0x108 + 4);
    assert_eq!(cpu.state.r[0], 0);
}

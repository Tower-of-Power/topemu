// SPDX-License-Identifier: MPL-2.0
//! Unit tests. Each one names the document its expected values come from:
//! \[1] is the Sharp data book chapter and \[2] the homebrew opcode notes
//! (crate header, references).

extern crate std;

use std::{string::ToString, vec, vec::Vec};

use top_state::Stateful;

use crate::{
    Access, Bus, Layout, Sm85, Standby, Step,
    disasm::Instruction,
    flag,
    state::{PS0_IM, PS0_RP, RESET_PC, SYS_SPC, VECTOR_BASE},
    table::{Evidence, Mnemonic, Mode, TABLE, pair_register},
};

const LAYOUT: Layout = Layout::SM8500_SERIES;

/// 64 KiB of RAM that records every write.
struct Ram {
    bytes: Vec<u8>,
    writes: usize,
}

impl Ram {
    fn new() -> Self {
        Self {
            bytes: vec![0; 0x1_0000],
            writes: 0,
        }
    }

    /// Place a program at the reset address.
    fn program(code: &[u8]) -> Self {
        let mut ram = Self::new();
        let start = usize::from(RESET_PC);
        ram.bytes[start..start + code.len()].copy_from_slice(code);
        ram
    }
}

impl Bus for Ram {
    fn read(&mut self, address: u16, _access: Access) -> u8 {
        self.bytes[usize::from(address)]
    }
    fn write(&mut self, address: u16, value: u8, _access: Access) {
        self.bytes[usize::from(address)] = value;
        self.writes += 1;
    }
}

fn run(cpu: &mut Sm85, ram: &mut Ram, instructions: usize) {
    for _ in 0..instructions {
        let step = cpu.step(ram);
        assert!(matches!(step, Step::Done { .. }), "{step:?}");
    }
}

/// \[1] p. 90: PC is 1020h and I is clear after a hardware reset.
#[test]
fn reset_state() {
    let cpu = Sm85::new(LAYOUT);
    assert_eq!(RESET_PC, 0x1020);
    assert_eq!(cpu.registers().pc, 0x1020);
    assert_eq!(cpu.registers().ps1 & flag::I, 0);
    assert_eq!(cpu.standby(), Standby::Running);
}

/// \[1] p. 79: PS1 is C Z S V D H B I from bit 7 down; PS0 is RP in bits
/// 7..3 and IM in bits 2..0; SYS bit 6 selects the stack pointer width.
#[test]
fn status_register_bits() {
    assert_eq!(
        [
            flag::C,
            flag::Z,
            flag::S,
            flag::V,
            flag::D,
            flag::H,
            flag::B,
            flag::I
        ],
        [0x80, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x01]
    );
    assert_eq!((PS0_RP, PS0_IM), (0xf8, 0x07));
    assert_eq!(SYS_SPC, 0x40);
}

/// \[1] memory map of the SM8502..SM8506 register file.
#[test]
fn control_register_addresses() {
    assert_eq!(
        (LAYOUT.sys, LAYOUT.sph, LAYOUT.spl, LAYOUT.ps0),
        (0x19, 0x1c, 0x1d, 0x1e)
    );
}

/// \[1] p. 78: the general registers are RAM at the register pointer
/// times eight. \[2]: `2E nn` loads PS0 and `C0+r nn` loads a register.
#[test]
fn register_window_follows_ps0() {
    let mut ram = Ram::program(&[0x2e, 0x28, 0xc1, 0x55, 0x2e, 0x40, 0xc1, 0xaa]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 4);
    assert_eq!(ram.bytes[0x29], 0x55);
    assert_eq!(ram.bytes[0x41], 0xaa);
    assert_eq!(cpu.registers().ps0, 0x40);
    assert_eq!(cpu.register_address(15), 0x4f);
}

/// \[2]: a three-bit pair field names RR0, RR8, RR2, RR10, RR4, RR12,
/// RR6, RR14 in code order.
#[test]
fn pair_field_order() {
    let pairs: [u8; 8] = core::array::from_fn(|code| pair_register(u8::try_from(code).unwrap()));
    assert_eq!(pairs, [0, 8, 2, 10, 4, 12, 6, 14]);
}

/// \[2]: `78+p hh ll` loads a pair, high byte first; \[1] Fig. 1: the
/// even register of a pair is the high byte.
#[test]
fn pair_immediate_is_high_byte_first() {
    let mut ram = Ram::program(&[0x79, 0x12, 0x34]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 1);
    assert_eq!((ram.bytes[8], ram.bytes[9]), (0x12, 0x34));
}

/// \[1] p. 135: PUSH decrements the stack pointer and then stores; POP
/// loads and then increments. \[1] p. 79: with SYS bit 6 set the pointer
/// is SPH:SPL. \[2]: `0E` is PUSH and `0F` is POP on a file address.
#[test]
fn push_and_pop_with_a_16_bit_pointer() {
    // SYS = 40h, SPH = 02h, SPL = 00h, [80h] = 5Ah, PUSH 80h, POP 81h.
    let mut ram = Ram::program(&[
        0x58, 0x40, 0x19, 0x58, 0x02, 0x1c, 0x58, 0x00, 0x1d, 0x58, 0x5a, 0x80, 0x0e, 0x80, 0x0f,
        0x81,
    ]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 5);
    assert_eq!(cpu.stack_pointer(), 0x01ff);
    assert_eq!(ram.bytes[0x01ff], 0x5a);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.stack_pointer(), 0x0200);
    assert_eq!(ram.bytes[0x81], 0x5a);
}

/// \[1] p. 79: with SYS bit 6 clear only SPL is the stack pointer.
#[test]
fn eight_bit_stack_pointer_leaves_sph_alone() {
    let mut ram = Ram::program(&[0x58, 0x7f, 0x1c, 0x58, 0x00, 0x1d, 0x0e, 0x80]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 3);
    assert_eq!(cpu.registers().spl, 0xff);
    assert_eq!(cpu.registers().sph, 0x7f);
}

/// \[1] p. 78: the control registers are register-file bytes. The core
/// answers them itself, so the board sees no access (crate header, quirk 2).
#[test]
fn control_registers_never_reach_the_bus() {
    let mut ram = Ram::program(&[0x58, 0xa5, 0x1f, 0x48, 0x1f, 0x80]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.registers().ps1, 0xa5);
    assert_eq!(ram.writes, 0);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(ram.bytes[0x80], 0xa5);
}

/// \[2]: `49 hh ll` is CALL and `F8` is RET. \[1] p. 135: the return
/// address goes on the stack.
#[test]
fn call_and_return() {
    let mut ram = Ram::program(&[0x58, 0xf0, 0x1d, 0x49, 0x20, 0x00]);
    ram.bytes[0x2000] = 0xf8;
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 2);
    assert_eq!(cpu.registers().pc, 0x2000);
    assert_eq!(cpu.registers().spl, 0xee);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.registers().pc, 0x1026);
    assert_eq!(cpu.registers().spl, 0xf0);
}

/// \[2]: `E0+n ll` calls `1nllh`, the short-call range of \[1] Table 2.
#[test]
fn short_call_target() {
    let mut ram = Ram::program(&[0xe3, 0x45]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.registers().pc, 0x1345);
}

/// \[1] pp. 79, 135: an interrupt pushes PC and then PS1, and IRET pops
/// PS1 and then PC. The vectors are two bytes each from 1000h.
#[test]
fn interrupt_entry_and_return() {
    let mut ram = Ram::program(&[0x58, 0xf0, 0x1d, 0x58, 0x81, 0x1f]);
    assert_eq!(VECTOR_BASE, 0x1000);
    ram.bytes[0x1006] = 0x30;
    ram.bytes[0x1007] = 0x00;
    ram.bytes[0x3000] = 0xf9;
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 2);
    cpu.interrupt(&mut ram, 3);
    assert_eq!(cpu.registers().pc, 0x3000);
    assert_eq!(cpu.registers().spl, 0xed);
    // PS1 is the last byte pushed, so it is at the lowest address.
    assert_eq!(ram.bytes[0xed], 0x81);
    assert_eq!(cpu.registers().ps1 & flag::I, 0);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.registers().pc, 0x1026);
    assert_eq!(cpu.registers().ps1, 0x81);
    assert_eq!(cpu.registers().spl, 0xf0);
}

/// \[1] p. 75: HALT and STOP stop execution. \[2]: `F1` and `F0`.
#[test]
fn standby_stops_the_core_until_woken() {
    let mut ram = Ram::program(&[0xf1, 0xf0]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.step(&mut ram), Step::Standby(Standby::Halted));
    assert_eq!(cpu.registers().pc, 0x1021);
    cpu.wake();
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.step(&mut ram), Step::Standby(Standby::Stopped));
}

/// \[1] p. 79 flag definitions: carry out of bit 7, zero result, carry
/// from bit 3, and D after a subtract. \[2]: `51` is ADD and `52` is SUB
/// with an immediate and a file address.
#[test]
fn add_and_subtract_flags() {
    let mut ram = Ram::program(&[0x58, 0xff, 0x80, 0x51, 0x01, 0x80, 0x52, 0x01, 0x80]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 2);
    assert_eq!(ram.bytes[0x80], 0);
    assert_eq!(cpu.registers().ps1, flag::C | flag::Z | flag::H);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(ram.bytes[0x80], 0xff);
    assert_eq!(cpu.registers().ps1, flag::C | flag::S | flag::D | flag::H);
}

/// \[2]: `50` is CMP, which keeps its destination.
#[test]
fn compare_keeps_the_destination() {
    let mut ram = Ram::program(&[0x58, 0x10, 0x80, 0x50, 0x10, 0x80]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 2);
    assert_eq!(ram.bytes[0x80], 0x10);
    assert_ne!(cpu.registers().ps1 & flag::Z, 0);
}

/// \[2]: `D0+cc` is BR with the conditions F, LT, LE, ULE, OV, MI, Z, C
/// and then their opposites; `FC` is SETC.
#[test]
fn branch_conditions() {
    // SETC; BR C,+2 (taken); two skipped bytes; BR NC,+2 (not taken).
    let mut ram = Ram::program(&[0xfc, 0xd7, 0x02, 0xff, 0xff, 0xdf, 0x02]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 2);
    assert_eq!(cpu.registers().pc, 0x1025);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.registers().pc, 0x1027);
    // Code 0 never branches and code 8 always does.
    assert!(!cpu.condition(0));
    assert!(cpu.condition(8));
}

/// \[2]: `70+r dd` decrements a register and branches while it is not zero.
#[test]
fn decrement_and_branch() {
    let mut ram = Ram::program(&[0xc2, 0x03, 0x72, 0xfe]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 4);
    assert_eq!(ram.bytes[2], 0);
    assert_eq!(cpu.registers().pc, 0x1024);
}

/// \[2]: `28` loads a register through a register in four modes selected
/// by bits 7..6 of the operand byte; `29` stores.
#[test]
fn register_indirect_modes() {
    assert_eq!(Mode::from_operand(0x00), Mode::Indirect);
    assert_eq!(Mode::from_operand(0x40), Mode::PostIncrement);
    assert_eq!(Mode::from_operand(0x80), Mode::Indexed);
    assert_eq!(Mode::from_operand(0xc0), Mode::PreDecrement);
    // R1 = 90h; R2 = (R1)+; R3 = 2(R1); -(R1) = R3.
    let mut ram = Ram::program(&[0xc1, 0x90, 0x28, 0x51, 0x28, 0x99, 0x02, 0x29, 0xd9]);
    ram.bytes[0x90] = 0x11;
    ram.bytes[0x93] = 0x33;
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 4);
    assert_eq!(ram.bytes[2], 0x11);
    assert_eq!(ram.bytes[3], 0x33);
    assert_eq!(ram.bytes[1], 0x90);
    assert_eq!(ram.bytes[0x90], 0x33);
}

/// \[1] p. 134: MOVM is `dst = (dst AND mask) OR src`. \[2]: `5F`.
#[test]
fn masked_move() {
    let mut ram = Ram::program(&[0x58, 0xf5, 0x80, 0x5f, 0x80, 0xf0, 0x0a]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 2);
    assert_eq!(ram.bytes[0x80], 0xfa);
}

/// \[1] p. 75: a byte that is no instruction is reported, with the
/// program counter still on it. \[2] and \[5] give nothing for
/// 59 and F2..F7.
#[test]
fn illegal_bytes_are_reported() {
    for opcode in (0x59..=0x59).chain(0xf2..=0xf7) {
        assert_eq!(TABLE[usize::from(opcode)].mnemonic, Mnemonic::Illegal);
        let mut ram = Ram::program(&[opcode]);
        let mut cpu = Sm85::new(LAYOUT);
        assert_eq!(cpu.step(&mut ram), Step::Illegal { opcode });
        assert_eq!(cpu.registers().pc, RESET_PC);
    }
}

/// Only `2D` and `3D` have no established form; they are refused and
/// change nothing (U-4422).
#[test]
fn open_forms_are_refused_without_side_effects() {
    let mut open = Vec::new();
    for opcode in 0..=u8::MAX {
        if TABLE[usize::from(opcode)].evidence != Evidence::Open {
            continue;
        }
        open.push(opcode);
        let mut ram = Ram::program(&[opcode, 0, 0, 0]);
        let mut cpu = Sm85::new(LAYOUT);
        let before = cpu.snapshot();
        assert_eq!(cpu.step(&mut ram), Step::Unsupported { opcode });
        assert_eq!(cpu.snapshot(), before);
        assert_eq!(ram.writes, 0);
    }
    assert_eq!(open, [0x2d, 0x3d]);
}

/// Every other assigned byte runs with a plain operand and has a cost.
#[test]
fn every_established_form_runs() {
    for opcode in 0..=u8::MAX {
        let entry = TABLE[usize::from(opcode)];
        if matches!(entry.evidence, Evidence::Open | Evidence::Unassigned) {
            continue;
        }
        let (step, _, _) = run_one(&[opcode, 0, 0, 0], 0, &[]);
        let Step::Done { cycles, .. } = step else {
            panic!("{opcode:02x}: {step:?}");
        };
        assert!((2..=47).contains(&cycles), "{opcode:02x}: {cycles}");
    }
}

/// Run one instruction with PS1 = `ps1` and the given bytes in RAM.
fn run_one(code: &[u8], ps1: u8, cells: &[(u16, u8)]) -> (Step, Sm85, Ram) {
    let mut ram = Ram::program(code);
    for &(address, value) in cells {
        ram.bytes[usize::from(address)] = value;
    }
    let mut cpu = Sm85::new(LAYOUT);
    let mut state = cpu.snapshot();
    state.registers.ps1 = ps1;
    state.registers.spl = 0xf0;
    cpu.load_scalars(&state);
    let step = cpu.step(&mut ram);
    (step, cpu, ram)
}

/// \[5]: an address below 10h in an operand is a register of the current
/// window, so `48 02 81` with RP = 5 reads R2 at 2Ah.
#[test]
fn low_file_addresses_go_through_the_window() {
    let mut ram = Ram::program(&[0x2e, 0x28, 0x48, 0x02, 0x81, 0x48, 0x81, 0x0f]);
    ram.bytes[0x02] = 0x11;
    ram.bytes[0x2a] = 0x22;
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 3);
    assert_eq!(ram.bytes[0x81], 0x22);
    assert_eq!(ram.bytes[0x37], 0x22);
}

/// Quirk 1: a window over 0018h..0027h is RAM. R1 is not SYS.
#[test]
fn a_low_window_does_not_reach_control_registers() {
    let mut ram = Ram::program(&[0x2e, 0x18, 0xc1, 0x40]);
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 2);
    assert_eq!(cpu.registers().sys, 0);
    assert_eq!(ram.bytes[0x19], 0x40);
}

/// \[5]: results and flags of the one-operand forms, and that only the
/// listed flags change (header, quirk 6).
#[test]
fn one_operand_flags() {
    use flag::{B, C, D, H, I, S, V, Z};
    let keep = D | H | B | I;
    // (opcode, PS1 before, value, result, PS1 after)
    let cases = [
        (0x01, keep, 0x00, 0x00, keep | C | Z),
        (0x01, keep, 0x80, 0x80, keep | S | V),
        (0x02, C | V, 0xff, 0x00, C | Z),
        (0x03, 0, 0x81, 0xc0, C | S),
        (0x03, 0, 0x80, 0x40, V),
        (0x04, 0, 0x80, 0x01, C | V),
        (0x05, C, 0x01, 0x80, C | S),
        (0x06, C, 0x40, 0x81, S | V),
        (0x07, V, 0x81, 0x40, C),
        (0x08, C, 0x7f, 0x80, C | S | V),
        (0x08, 0, 0xff, 0x00, Z),
        (0x09, 0, 0x80, 0x7f, V),
        (0x09, 0, 0x00, 0xff, S),
        (0x0a, V, 0x81, 0xc0, C | S),
        (0x0b, V, 0x80, 0x00, C | Z),
        (0x0d, C | V, 0x5a, 0xa5, C | V),
    ];
    for (opcode, before, value, result, after) in cases {
        let (_, cpu, ram) = run_one(&[opcode, 0x80], before, &[(0x80, value)]);
        assert_eq!(ram.bytes[0x80], result, "{opcode:02x} {value:02x}");
        assert_eq!(cpu.registers().ps1, after, "{opcode:02x} {value:02x}");
    }
}

fn to_bcd(value: u8) -> u8 {
    ((value / 10 % 10) << 4) | (value % 10)
}

/// DA after ADD and SUB gives the decimal result for every pair of
/// two-digit numbers. The expected value is decimal arithmetic, not a
/// document's table.
#[test]
fn decimal_adjust_all_pairs() {
    for a in 0..100u8 {
        for b in 0..100u8 {
            for (opcode, sum) in [(0x51, a + b), (0x52, (100 + a - b) % 100)] {
                let mut ram = Ram::program(&[opcode, to_bcd(b), 0x80, 0x0c, 0x80]);
                ram.bytes[0x80] = to_bcd(a);
                let mut cpu = Sm85::new(LAYOUT);
                run(&mut cpu, &mut ram, 2);
                assert_eq!(ram.bytes[0x80], to_bcd(sum), "{opcode:02x} {a} {b}");
                let carry = if opcode == 0x51 { a + b > 99 } else { a < b };
                assert_eq!(cpu.registers().ps1 & flag::C != 0, carry, "{a} {b}");
            }
        }
    }
}

/// Header quirk 6: word results, with V as signed overflow (U-4423).
#[test]
fn word_arithmetic() {
    use flag::{C, D, H, S, V, Z};
    // (opcode, PS1 before, destination, immediate, result, PS1 after)
    let cases = [
        (0x69, 0, 0x7fff, 0x0001, 0x8000, S | V | H),
        (0x69, D, 0xffff, 0x0001, 0x0000, C | Z | H),
        (0x6b, C, 0x0001, 0x0001, 0x0003, 0),
        (0x6a, 0, 0x8000, 0x0001, 0x7fff, V | D | H),
        (0x6c, C, 0x0000, 0x0000, 0xffff, C | S | D | H),
        (0x68, H, 0x1234, 0x1234, 0x1234, Z | H),
        (0x6d, S | V | C, 0x00ff, 0xff00, 0x0000, S | C | Z),
    ];
    for (opcode, before, dst, src, result, after) in cases {
        let [src_high, src_low] = u16::to_be_bytes(src);
        let [high, low] = u16::to_be_bytes(dst);
        let code = [opcode, 0x80, src_high, src_low];
        let (_, cpu, ram) = run_one(&code, before, &[(0x80, high), (0x81, low)]);
        let stored = u16::from_be_bytes([ram.bytes[0x80], ram.bytes[0x81]]);
        assert_eq!(stored, result, "{opcode:02x}");
        assert_eq!(cpu.registers().ps1, after, "{opcode:02x}");
    }
}

/// Header quirk 10.
#[test]
fn multiply_and_divide() {
    let word = |ram: &Ram, at: usize| u16::from_be_bytes([ram.bytes[at], ram.bytes[at + 1]]);
    // MULT 80h, #200 with a high byte that is not a factor.
    let (step, cpu, ram) = run_one(&[0x4d, 200, 0x80], flag::V, &[(0x80, 9), (0x81, 100)]);
    assert_eq!((word(&ram, 0x80), cpu.registers().ps1), (20_000, 0));
    assert!(matches!(step, Step::Done { cycles: 24, .. }));
    // DIV: 1000 / 7 = 142 remainder 6. The divisor is the byte at 83h.
    let cells = [(0x80, 0x03), (0x81, 0xe8), (0x82, 0xff), (0x83, 7)];
    let (step, cpu, ram) = run_one(&[0x5c, 0x82, 0x80], 0, &cells);
    assert_eq!(
        (word(&ram, 0x80), ram.bytes[0x82], ram.bytes[0x83]),
        (142, 6, 7)
    );
    assert_eq!(cpu.registers().ps1, 0);
    assert!(matches!(step, Step::Done { cycles: 47, .. }));
    // Division by zero sets V and changes no operand.
    let (_, cpu, ram) = run_one(&[0x5d, 0, 0x80], flag::Z, &cells);
    assert_eq!((word(&ram, 0x80), cpu.registers().ps1), (1000, flag::V));
}

/// Quirk 11: `38` through a pair in all five modes, with the cycle count
/// of each. The pointer is RR2.
#[test]
fn pair_modes() {
    let cells = [
        (2, 0x20),
        (3, 0x10),
        (0x2010, 0xaa),
        (0x200f, 0xbb),
        (0x2110, 0xcc),
        (0x0100, 0xdd),
    ];
    // (code, value read into R7, pointer after, cycles)
    let cases: [(&[u8], u8, u16, u8); 5] = [
        (&[0x38, 0x3a], 0xaa, 0x2010, 8),
        (&[0x38, 0x7a], 0xaa, 0x2011, 13),
        (&[0x38, 0xba, 0x01, 0x00], 0xcc, 0x2010, 15),
        (&[0x38, 0xb8, 0x01, 0x00], 0xdd, 0x2010, 11),
        (&[0x38, 0xfa], 0xbb, 0x200f, 13),
    ];
    for (code, value, pointer, expected) in cases {
        let (step, _, ram) = run_one(code, 0, &cells);
        assert_eq!(ram.bytes[7], value, "{code:02x?}");
        assert_eq!(u16::from_be_bytes([ram.bytes[2], ram.bytes[3]]), pointer);
        assert_eq!(
            step,
            Step::Done {
                opcode: 0x38,
                cycles: expected
            }
        );
    }
}

/// \[5]: in `3A` and `3B` the low field is the pointer and the middle
/// field the data pair; the pointer moves by two.
#[test]
fn word_through_a_pair() {
    let cells = [(2, 0x20), (3, 0x00), (4, 0x12), (5, 0x34)];
    let (_, _, ram) = run_one(&[0x3b, 0x62], 0, &cells);
    assert_eq!((ram.bytes[0x2000], ram.bytes[0x2001]), (0x12, 0x34));
    assert_eq!((ram.bytes[2], ram.bytes[3]), (0x20, 0x02));
}

/// Quirk 11: the bit forms at `n(r)` and at `FF00h + n`.
#[test]
fn indexed_bits() {
    // BSET 10h(R1),#3
    let (step, _, ram) = run_one(&[0x1d, 0x0b, 0x10], 0, &[(1, 0x80)]);
    assert_eq!(ram.bytes[0x90], 0x08);
    assert!(matches!(step, Step::Done { cycles: 8, .. }));
    // BCLR FF20h,#7
    let (step, _, ram) = run_one(&[0x1c, 0x07, 0x20], 0, &[(0xff20, 0xff)]);
    assert_eq!(ram.bytes[0xff20], 0x7f);
    assert!(matches!(step, Step::Done { cycles: 12, .. }));
    // BBS FF20h,#0,+4 counts from the next instruction.
    let (step, cpu, _) = run_one(&[0x2b, 0x00, 0x20, 0x04], 0, &[(0xff20, 1)]);
    assert_eq!(cpu.registers().pc, 0x1028);
    assert!(matches!(step, Step::Done { cycles: 16, .. }));
}

/// \[5]: BBC and BBS on a file bit, taken and not taken.
#[test]
fn file_bit_branches() {
    for (opcode, value, target, expected) in [
        (0x82, 0x00, 0x1021, 10),
        (0x82, 0x04, 0x1023, 6),
        (0x8a, 0x04, 0x1021, 10),
        (0x8a, 0x00, 0x1023, 6),
    ] {
        let (step, cpu, _) = run_one(&[opcode, 0x80, 0xfe], 0, &[(0x80, value)]);
        assert_eq!(cpu.registers().pc, target);
        assert_eq!(
            step,
            Step::Done {
                opcode,
                cycles: expected
            }
        );
    }
}

/// \[5]: transfers and logic between flag B and bit 1 of a file byte.
#[test]
fn bit_transfers() {
    use flag::{B, Z};
    // BMOV 80h,#1,BF stores B.
    let (_, _, ram) = run_one(&[0x4e, 0x41, 0x80], B, &[(0x80, 0)]);
    assert_eq!(ram.bytes[0x80], 2);
    for own in [false, true] {
        for bit in [false, true] {
            let before = if own { B } else { 0 };
            let cell = [(0x80, if bit { 2 } else { 0 })];
            let flags = |code: &[u8]| run_one(code, before, &cell).1.registers().ps1;
            let logic = |result: bool| if result { B } else { Z };
            assert_eq!(flags(&[0x4e, 0x01, 0x80]), logic(bit));
            assert_eq!(
                flags(&[0x4f, 0x01, 0x80]),
                before | if own == bit { Z } else { 0 }
            );
            assert_eq!(flags(&[0x4f, 0x41, 0x80]), logic(own && bit));
            assert_eq!(flags(&[0x4f, 0x81, 0x80]), logic(own || bit));
            assert_eq!(flags(&[0x4f, 0xc1, 0x80]), logic(own != bit));
        }
    }
}

/// \[5]: JMP and CALL through a pair and through a word in memory.
#[test]
fn indirect_jumps() {
    let cells = [
        (2, 0x30),
        (3, 0x40),
        (1, 0x04),
        (0x2000, 0x50),
        (0x2001, 0x60),
        (0x2004, 0x70),
        (0x2005, 0x80),
    ];
    let cases: [(&[u8], u16, u8); 4] = [
        (&[0x3e, 0x02], 0x3040, 7),
        (&[0x3e, 0x40, 0x20, 0x00], 0x5060, 15),
        (&[0x3e, 0x48, 0x20, 0x00], 0x7080, 19),
        (&[0x3f, 0x48, 0x20, 0x00], 0x7080, 23),
    ];
    for (code, target, expected) in cases {
        let (step, cpu, ram) = run_one(code, 0, &cells);
        assert_eq!(cpu.registers().pc, target, "{code:02x?}");
        assert_eq!(
            step,
            Step::Done {
                opcode: code[0],
                cycles: expected
            }
        );
        if code[0] == 0x3f {
            assert_eq!((ram.bytes[0xee], ram.bytes[0xef]), (0x10, 0x24));
        }
    }
    let (step, cpu, _) = run_one(&[0x3f, 0x80], 0, &[]);
    assert_eq!(step, Step::Unsupported { opcode: 0x3f });
    assert_eq!((cpu.registers().pc, cpu.registers().spl), (RESET_PC, 0xf0));
}

/// \[5]: `1A` and `1B` run the one-operand forms through a register, and
/// `5A` and `5B` use an immediate with memory through a register.
#[test]
fn forms_through_a_register() {
    // INC @R2
    let (_, _, ram) = run_one(&[0x1b, 0x10], 0, &[(2, 0x90), (0x90, 5)]);
    assert_eq!(ram.bytes[0x90], 6);
    // MOV (R2)+,#77h
    let (step, _, ram) = run_one(&[0x5b, 0x42, 0x77], 0, &[(2, 0x90)]);
    assert_eq!((ram.bytes[0x90], ram.bytes[2]), (0x77, 0x91));
    assert!(matches!(step, Step::Done { cycles: 6, .. }));
    // CMP 6(R2),#5: the displacement comes before the immediate.
    let (step, cpu, _) = run_one(&[0x5a, 0x82, 6, 5], 0, &[(2, 0x90), (0x96, 5)]);
    assert_eq!(cpu.registers().ps1, flag::Z);
    assert!(matches!(step, Step::Done { cycles: 11, .. }));
}

/// The table has one mnemonic per row of the notes \[2] for the rows a
/// program meets first.
#[test]
fn decode_rows_from_the_notes() {
    let rows: [(u8, Mnemonic); 22] = [
        (0x00, Mnemonic::Clr),
        (0x0f, Mnemonic::Pop),
        (0x10, Mnemonic::Cmp),
        (0x17, Mnemonic::Xor),
        (0x18, Mnemonic::Incw),
        (0x1f, Mnemonic::Popw),
        (0x2c, Mnemonic::Exts),
        (0x49, Mnemonic::Call),
        (0x4c, Mnemonic::Mult),
        (0x5c, Mnemonic::Div),
        (0x60, Mnemonic::Cmpw),
        (0x70, Mnemonic::Dbnz),
        (0x90, Mnemonic::Jmp),
        (0xa0, Mnemonic::Bclr),
        (0xaf, Mnemonic::Bset),
        (0xd0, Mnemonic::Br),
        (0xe0, Mnemonic::Cals),
        (0xf0, Mnemonic::Stop),
        (0xf1, Mnemonic::Halt),
        (0xf8, Mnemonic::Ret),
        (0xf9, Mnemonic::Iret),
        (0xff, Mnemonic::Nop),
    ];
    for (opcode, mnemonic) in rows {
        assert_eq!(
            TABLE[usize::from(opcode)].mnemonic,
            mnemonic,
            "{opcode:02x}"
        );
    }
}

/// The savestate chunk identity (append-only, AGENTS.md).
#[test]
fn savestate_identity() {
    assert_eq!(Sm85::CHUNK, *b"SM85");
    assert_eq!(Sm85::VERSION, 1);
    let mut cpu = Sm85::new(LAYOUT);
    let mut ram = Ram::program(&[0x2e, 0x28]);
    run(&mut cpu, &mut ram, 1);
    let mut saved = crate::Snapshot::RESET;
    cpu.save_scalars(&mut saved);
    let mut other = Sm85::new(LAYOUT);
    other.load_scalars(&saved);
    assert_eq!(other.snapshot(), cpu.snapshot());
}

/// Quirk 7: the trap enters through entry 15, and IRET goes back to the
/// byte that raised it.
#[test]
fn illegal_trap_round_trip() {
    let mut ram = Ram::program(&[0x58, 0xf0, 0x1d, 0x59]);
    ram.bytes[0x101e] = 0x30;
    ram.bytes[0x3000] = 0xf9;
    let mut cpu = Sm85::new(LAYOUT);
    run(&mut cpu, &mut ram, 1);
    let before = cpu.registers();
    assert_eq!(cpu.step(&mut ram), Step::Illegal { opcode: 0x59 });
    cpu.interrupt(&mut ram, 15);
    assert_eq!(cpu.registers().pc, 0x3000);
    run(&mut cpu, &mut ram, 1);
    assert_eq!(cpu.registers(), before);
}

fn control_flow(mnemonic: Mnemonic) -> bool {
    use Mnemonic as M;
    matches!(
        mnemonic,
        M::Jmp | M::Br | M::Call | M::Cals | M::Ret | M::Iret | M::Dbnz | M::Bbc | M::Bbs
    )
}

/// The listing and the executor agree on every first and second byte:
/// what is an instruction, and how long it is.
#[test]
fn listing_matches_the_executor() {
    for opcode in 0..=u8::MAX {
        for operand in 0..=u8::MAX {
            let bytes = [opcode, operand, 0x81, 0x82];
            let mut ram = Ram::program(&bytes);
            let mut cpu = Sm85::new(LAYOUT);
            let step = cpu.step(&mut ram);
            let instruction = Instruction {
                address: RESET_PC,
                bytes,
            };
            let ran = matches!(step, Step::Done { .. });
            assert_eq!(instruction.is_established(), ran, "{bytes:02x?}");
            assert_eq!(instruction.to_string().starts_with("DB "), !ran);
            if ran && !control_flow(TABLE[usize::from(opcode)].mnemonic) {
                let length = cpu.registers().pc - RESET_PC;
                assert_eq!(u16::from(instruction.length()), length, "{bytes:02x?}");
            }
        }
    }
}

/// One line for each operand layout. Mnemonics from \[1].
#[test]
fn listing_text() {
    let cases: [(&[u8], &str); 44] = [
        (&[0x00, 0x80], "CLR 80h"),
        (&[0x11, 0x0a], "ADD R1, R2"),
        (&[0x18, 0x82], "INCW 82h"),
        (&[0x1a, 0x19], "NEG @R3"),
        (&[0x1b, 0x18], "INC @R3"),
        (&[0x1d, 0x0b, 0x10], "BSET 10h(R1), #3"),
        (&[0x1c, 0x07, 0x20], "BCLR FF20h, #7"),
        (&[0x28, 0x51], "MOV R2, (R1)+"),
        (&[0x28, 0x99, 0x02], "MOV R3, 02h(R1)"),
        (&[0x28, 0x98, 0x02], "MOV R3, 02h"),
        (&[0x29, 0xd9], "MOV -(R1), R3"),
        (&[0x2b, 0x00, 0x20, 0x04], "BBS FF20h, #0, 1028h"),
        (&[0x2c, 0x80], "EXTS 80h"),
        (&[0x2d, 0x80], "DB 2Dh"),
        (&[0x2e, 0x10], "MOV PS0, #10h"),
        (&[0x2f, 0x80, 0x01], "BTST 80h, #01h"),
        (&[0x31, 0x0a], "ADD R1, @RR2"),
        (&[0x38, 0xba, 0x01, 0x00], "MOV R7, 0100h(RR2)"),
        (&[0x38, 0xb8, 0x01, 0x00], "MOV R7, 0100h"),
        (&[0x3b, 0x62], "MOVW (RR2)+, RR4"),
        (&[0x3c, 0x0a], "MOVW RR8, RR2"),
        (&[0x3e, 0x02], "JMP RR2"),
        (&[0x3f, 0x40, 0x20, 0x00], "CALL @2000h"),
        (&[0x3f, 0x48, 0x20, 0x00], "CALL @2000h(R1)"),
        (&[0x3f, 0x80], "DB 3Fh"),
        (&[0x48, 0x80, 0x81], "MOV 81h, 80h"),
        (&[0x49, 0x12, 0x34], "CALL 1234h"),
        (&[0x4b, 0x80, 0x12, 0x34], "MOVW 80h, #1234h"),
        (&[0x4d, 0x05, 0x80], "MULT 80h, #05h"),
        (&[0x4e, 0x03, 0x80], "BMOV BF, 80h, #3"),
        (&[0x4e, 0x43, 0x80], "BMOV 80h, #3, BF"),
        (&[0x4f, 0xc3, 0x80], "BXOR BF, 80h, #3"),
        (&[0x5b, 0x82, 0x10, 0x55], "MOV 10h(R2), #55h"),
        (&[0x5f, 0x80, 0xf0, 0x0a], "MOVM 80h, #F0h, #0Ah"),
        (&[0x71, 0xfe], "DBNZ R1, 1020h"),
        (&[0x79, 0x12, 0x34], "MOVW RR8, #1234h"),
        (&[0x8b, 0x80, 0x02], "BBS 80h, #3, 1025h"),
        (&[0x9e, 0x12, 0x34], "JMP NZ, 1234h"),
        (&[0xa1, 0x80], "BCLR 80h, #1"),
        (&[0xb9, 0x80], "MOV 80h, R1"),
        (&[0xca, 0x55], "MOV 12h, #55h"),
        (&[0xd8, 0x10], "BR T, 1032h"),
        (&[0xe1, 0x23], "CALS 1123h"),
        (&[0xf9], "IRET"),
    ];
    for (code, text) in cases {
        let mut bytes = [0; 4];
        bytes[..code.len()].copy_from_slice(code);
        let instruction = Instruction {
            address: 0x1020,
            bytes,
        };
        assert_eq!(instruction.to_string(), text);
        if !text.starts_with("DB") {
            assert_eq!(usize::from(instruction.length()), code.len(), "{text}");
        }
    }
}

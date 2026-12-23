// SPDX-License-Identifier: MPL-2.0
//! Unit tests. Each one names the document its expected values come from:
//! \[1] is the Sharp data book chapter and \[2] the homebrew opcode notes
//! (crate header, references).

extern crate std;

use std::{vec, vec::Vec};

use top_state::Stateful;

use crate::{
    Access, Bus, Layout, Sm85, Standby, Step, flag,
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
/// program counter still on it. \[2] lists nothing for 59..5B and F2..F7.
#[test]
fn illegal_bytes_are_reported() {
    for opcode in (0x59..=0x5b).chain(0xf2..=0xf7) {
        assert_eq!(TABLE[usize::from(opcode)].mnemonic, Mnemonic::Illegal);
        let mut ram = Ram::program(&[opcode]);
        let mut cpu = Sm85::new(LAYOUT);
        assert_eq!(cpu.step(&mut ram), Step::Illegal { opcode });
        assert_eq!(cpu.registers().pc, RESET_PC);
    }
}

/// A form the notes do not establish is refused and changes nothing
/// (U-4422). No entry carries a cycle count (U-4421).
#[test]
fn open_forms_are_refused_without_side_effects() {
    for opcode in 0..=u8::MAX {
        let entry = TABLE[usize::from(opcode)];
        assert_eq!(entry.cycles, None);
        if entry.evidence != Evidence::Open {
            continue;
        }
        let mut ram = Ram::program(&[opcode, 0, 0, 0]);
        let mut cpu = Sm85::new(LAYOUT);
        let before = cpu.snapshot();
        assert_eq!(cpu.step(&mut ram), Step::Unsupported { opcode });
        assert_eq!(cpu.snapshot(), before);
        assert_eq!(ram.writes, 0);
    }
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

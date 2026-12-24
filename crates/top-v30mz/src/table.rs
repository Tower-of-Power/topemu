// SPDX-License-Identifier: MPL-2.0
//! Operand encoding of every first opcode byte \[4]: what follows the opcode
//! in the instruction stream. The executor in `cpu` consumes the same bytes;
//! this table serves the disassembler and tools that need instruction
//! lengths without executing.

use top_x86::ea16;

/// What follows a first opcode byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Form {
    /// Nothing: operands are implied or encoded in the opcode itself.
    Implied,
    /// Segment override, `LOCK` or repeat prefix: another opcode follows.
    Prefix,
    /// `ModRM`; the register field is the source.
    RmReg,
    /// `ModRM`; the register field is the destination.
    RegRm,
    /// `ModRM` only: the register field selects a segment register or an
    /// operation, or is unused.
    Rm,
    /// `ModRM`, then an immediate of the operand size (opcode bit 0).
    RmImm,
    /// `ModRM`, then an 8-bit immediate: sign-extended (`0x83`, `0x6B`) or a
    /// shift count (`0xC0`, `0xC1`).
    RmImm8,
    /// `ModRM`, then a 16-bit immediate (`0x69`).
    RmImm16,
    /// `ModRM`; an immediate of the operand size follows only when the
    /// register field is 0 (`TEST`).
    Group3,
    /// Immediate of the operand size (opcode bit 0) for the accumulator.
    AccImm,
    /// Immediate for the register in the low three opcode bits; a word when
    /// opcode bit 3 is set.
    RegImm,
    /// One immediate byte: interrupt number, port, `AAM` / `AAD` base, a
    /// sign-extended value for `PUSH`, or the second byte of a coprocessor
    /// escape. That byte has the shape of a `ModRM` byte, but no displacement
    /// follows it \[9] (U-4361).
    Imm8,
    /// One immediate word.
    Imm16,
    /// A word offset of a direct address.
    Moffs,
    /// A signed 8-bit displacement from the next instruction.
    Rel8,
    /// A 16-bit displacement from the next instruction.
    Rel16,
    /// A far pointer: offset word, then segment word.
    Far,
    /// `ENTER`: a word, then a byte.
    Enter,
    /// Not defined by the instruction set. Runs as a no-operation \[3]\[6] of
    /// one byte \[9] (U-4361).
    Undefined,
}

impl Form {
    /// Whether a `ModRM` byte follows the opcode.
    #[must_use]
    pub const fn has_modrm(self) -> bool {
        matches!(
            self,
            Self::RmReg
                | Self::RegRm
                | Self::Rm
                | Self::RmImm
                | Self::RmImm8
                | Self::RmImm16
                | Self::Group3
        )
    }
}

/// Immediate, displacement and pointer bytes that follow the opcode and its
/// `ModRM` field. `modrm_reg` is the register field of the `ModRM` byte and
/// matters for [`Form::Group3`] only.
#[must_use]
pub const fn trailing_bytes(opcode: u8, modrm_reg: u8) -> u8 {
    let sized = if opcode & 1 == 0 { 1 } else { 2 };
    match FORMS[opcode as usize] {
        Form::Implied | Form::Prefix | Form::RmReg | Form::RegRm | Form::Rm | Form::Undefined => 0,
        Form::RmImm | Form::AccImm => sized,
        Form::Group3 => {
            if modrm_reg == 0 {
                sized
            } else {
                0
            }
        }
        Form::RegImm => {
            if opcode & 8 == 0 {
                1
            } else {
                2
            }
        }
        Form::RmImm8 | Form::Imm8 | Form::Rel8 => 1,
        Form::RmImm16 | Form::Imm16 | Form::Moffs | Form::Rel16 => 2,
        Form::Enter => 3,
        Form::Far => 4,
    }
}

/// Bytes of a `ModRM` field: the byte itself plus its displacement.
#[must_use]
pub const fn modrm_bytes(modrm: u8) -> u8 {
    match ea16(modrm) {
        Some(ea) => 1 + ea.disp.bytes(),
        None => 1,
    }
}

use Form::{
    AccImm as AI, Enter as EN, Far as FP, Group3 as G3, Imm8 as I8, Imm16 as IW, Implied as IM,
    Moffs as MO, Prefix as PX, RegImm as RI, RegRm as GE, Rel8 as J8, Rel16 as JW, Rm as RM,
    RmImm as EI, RmImm8 as E8, RmImm16 as EW, RmReg as EG, Undefined as UD,
};

/// Encoding form of each first opcode byte, sixteen per row.
pub const FORMS: [Form; 256] = [
    EG, EG, GE, GE, AI, AI, IM, IM, EG, EG, GE, GE, AI, AI, IM, UD, // 0x00
    EG, EG, GE, GE, AI, AI, IM, IM, EG, EG, GE, GE, AI, AI, IM, IM, // 0x10
    EG, EG, GE, GE, AI, AI, PX, IM, EG, EG, GE, GE, AI, AI, PX, IM, // 0x20
    EG, EG, GE, GE, AI, AI, PX, IM, EG, EG, GE, GE, AI, AI, PX, IM, // 0x30
    IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, // 0x40
    IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, // 0x50
    IM, IM, RM, UD, UD, UD, UD, UD, IW, EW, I8, E8, IM, IM, IM, IM, // 0x60
    J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, J8, // 0x70
    EI, EI, EI, E8, EG, EG, EG, EG, EG, EG, GE, GE, RM, RM, RM, RM, // 0x80
    IM, IM, IM, IM, IM, IM, IM, IM, IM, IM, FP, IM, IM, IM, IM, IM, // 0x90
    MO, MO, MO, MO, IM, IM, IM, IM, AI, AI, IM, IM, IM, IM, IM, IM, // 0xA0
    RI, RI, RI, RI, RI, RI, RI, RI, RI, RI, RI, RI, RI, RI, RI, RI, // 0xB0
    E8, E8, IW, IM, RM, RM, EI, EI, EN, IM, IW, IM, IM, I8, IM, IM, // 0xC0
    RM, RM, RM, RM, I8, I8, IM, IM, I8, I8, I8, I8, I8, I8, I8, I8, // 0xD0
    J8, J8, J8, J8, I8, I8, I8, I8, JW, JW, FP, J8, IM, IM, IM, IM, // 0xE0
    PX, UD, PX, PX, IM, IM, G3, G3, IM, IM, IM, IM, IM, IM, RM, RM, // 0xF0
];

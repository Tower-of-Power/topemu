// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free instruction decoding from the CPU's opcode table.

use crate::{
    Registers,
    decode::{Mode, OPCODES, Op},
};
use core::fmt;

/// Decode with the register widths recorded at the debugger's current cut.
#[must_use]
pub fn decode(bytes: [u8; 4], pc: u16, regs: Registers) -> Instruction {
    let (op, mode) = OPCODES[usize::from(bytes[0])];
    let len = match mode {
        Mode::Imp | Mode::Acc => 1,
        Mode::Imm if !regs.e && !regs.flag(if op.index_width() { 0x10 } else { 0x20 }) => 3,
        Mode::Abs
        | Mode::AbsX
        | Mode::AbsY
        | Mode::AbsInd
        | Mode::AbsIndLong
        | Mode::AbsIndX
        | Mode::Move
        | Mode::RelLong
        | Mode::Word => 3,
        Mode::Long | Mode::LongX => 4,
        _ => 2,
    };
    Instruction {
        op,
        mode,
        bytes,
        pc,
        bank: regs.k,
        len,
    }
}

/// A decoded instruction with its captured operands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Instruction {
    op: Op,
    mode: Mode,
    bytes: [u8; 4],
    pc: u16,
    bank: u8,
    len: u8,
}

impl Instruction {
    #[must_use]
    pub const fn byte_len(self) -> u8 {
        self.len
    }
}

impl fmt::Display for Instruction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.op)?;
        let [_, lo, hi, bank] = self.bytes;
        let word = u16::from_le_bytes([lo, hi]);
        match self.mode {
            Mode::Imp => Ok(()),
            Mode::Acc => f.write_str(" A"),
            Mode::Imm if self.len == 3 => write!(f, " #${word:04X}"),
            Mode::Imm | Mode::Byte => write!(f, " #${lo:02X}"),
            Mode::Dir => write!(f, " ${lo:02X}"),
            Mode::DirX => write!(f, " ${lo:02X},X"),
            Mode::DirY => write!(f, " ${lo:02X},Y"),
            Mode::Ind => write!(f, " (${lo:02X})"),
            Mode::IndX => write!(f, " (${lo:02X},X)"),
            Mode::IndY => write!(f, " (${lo:02X}),Y"),
            Mode::LongInd => write!(f, " [${lo:02X}]"),
            Mode::LongIndY => write!(f, " [${lo:02X}],Y"),
            Mode::Abs | Mode::Word => write!(f, " ${word:04X}"),
            Mode::AbsX => write!(f, " ${word:04X},X"),
            Mode::AbsY => write!(f, " ${word:04X},Y"),
            Mode::Long => write!(f, " ${bank:02X}{word:04X}"),
            Mode::LongX => write!(f, " ${bank:02X}{word:04X},X"),
            Mode::Stack => write!(f, " ${lo:02X},S"),
            Mode::StackY => write!(f, " (${lo:02X},S),Y"),
            Mode::Rel | Mode::RelLong => {
                let delta = if self.mode == Mode::Rel {
                    i16::from(i8::from_le_bytes([lo]))
                } else {
                    i16::from_le_bytes([lo, hi])
                };
                let target = self
                    .pc
                    .wrapping_add(u16::from(self.len))
                    .wrapping_add_signed(delta);
                write!(f, " ${:02X}:{target:04X}", self.bank)
            }
            Mode::AbsInd => write!(f, " (${word:04X})"),
            Mode::AbsIndLong => write!(f, " [${word:04X}]"),
            Mode::AbsIndX => write!(f, " (${word:04X},X)"),
            Mode::Move => write!(f, " ${hi:02X},${lo:02X}"),
        }
    }
}

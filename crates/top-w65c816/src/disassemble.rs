// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free instruction decoding from the CPU's opcode table.

use crate::{
    Registers,
    decode::{Mode, OPCODES, Op},
};
use core::fmt;

/// Width flags governing immediate operand sizes on the 65C816.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WidthFlags {
    /// Emulation mode (`true` forces `m = true` and `x = true`).
    pub e: bool,
    /// 8-bit accumulator/memory width (`P` bit 5).
    pub m: bool,
    /// 8-bit index register width (`P` bit 4).
    pub x: bool,
}

impl WidthFlags {
    /// Capture live width flags from architectural registers.
    #[must_use]
    pub const fn from_registers(regs: Registers) -> Self {
        Self {
            e: regs.e,
            m: regs.e || regs.flag(0x20),
            x: regs.e || regs.flag(0x10),
        }
    }

    /// Enforce 65C816 emulation-mode width coupling (`E = 1` forces `M = X = 1`).
    #[must_use]
    pub const fn normalized(self) -> Self {
        if self.e {
            Self {
                e: true,
                m: true,
                x: true,
            }
        } else {
            self
        }
    }

    /// Construct synthetic registers carrying `bank` and these normalized widths.
    #[must_use]
    pub const fn to_registers(self, bank: u8) -> Registers {
        let flags = self.normalized();
        let p = (if flags.m { 0x20 } else { 0 }) | (if flags.x { 0x10 } else { 0 });
        Registers {
            a: 0,
            x: 0,
            y: 0,
            s: 0,
            d: 0,
            pc: 0,
            k: bank,
            dbr: 0,
            p,
            e: flags.e,
        }
    }
}

/// Decode with the register widths recorded at the debugger's current cut.
///
/// # Panics
///
/// Never panics by construction; `OPCODES` has 256 entries indexed by `u8`.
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

/// Decode at a 24-bit `bank:pc` using explicit [`WidthFlags`] (for example from
/// a Code/Data Logger hint on an off-PC address).
///
/// # Panics
///
/// Never panics by construction; `OPCODES` has 256 entries indexed by `u8`.
#[must_use]
pub fn decode_with_flags(bytes: [u8; 4], pc: u16, bank: u8, flags: WidthFlags) -> Instruction {
    decode(bytes, pc, flags.to_registers(bank))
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

    /// Whether this instruction is a subroutine call (`JSR` or `JSL`).
    #[must_use]
    pub const fn is_call(self) -> bool {
        matches!(self.op, Op::Jsr | Op::Jsl)
    }

    /// Whether this instruction returns from a call or interrupt (`RTS`, `RTL`, `RTI`).
    #[must_use]
    pub const fn is_return(self) -> bool {
        matches!(self.op, Op::Rts | Op::Rtl | Op::Rti)
    }

    /// Whether this instruction is a software interrupt (`BRK` or `COP`).
    #[must_use]
    pub const fn is_software_interrupt(self) -> bool {
        matches!(self.op, Op::Brk | Op::Cop)
    }

    /// Whether this instruction enters a dormant state (`WAI` or `STP`).
    #[must_use]
    pub const fn is_dormant(self) -> bool {
        matches!(self.op, Op::Wai | Op::Stp)
    }

    /// Whether this instruction's immediate operand width depends on the `M` flag.
    #[must_use]
    pub const fn depends_on_m(self) -> bool {
        matches!(self.mode, Mode::Imm) && !self.op.index_width()
    }

    /// Whether this instruction's immediate operand width depends on the `X` flag.
    #[must_use]
    pub const fn depends_on_x(self) -> bool {
        matches!(self.mode, Mode::Imm) && self.op.index_width()
    }

    /// Static 24-bit branch or direct jump/call target, when known from operands.
    #[must_use]
    pub fn branch_target(self) -> Option<u32> {
        let [_, lo, hi, bank] = self.bytes;
        match self.mode {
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
                let [tlo, thi] = target.to_le_bytes();
                Some(u32::from_le_bytes([tlo, thi, self.bank, 0]))
            }
            Mode::Abs if matches!(self.op, Op::Jmp | Op::Jsr) => {
                Some(u32::from_le_bytes([lo, hi, self.bank, 0]))
            }
            Mode::Long if matches!(self.op, Op::Jml | Op::Jsl) => {
                Some(u32::from_le_bytes([lo, hi, bank, 0]))
            }
            _ => None,
        }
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

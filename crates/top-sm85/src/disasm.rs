// SPDX-License-Identifier: MPL-2.0
//! Instruction text from the decode table.
//!
//! The mnemonics are the data book's \[1]. The operand order is
//! destination, then source. The punctuation is this crate's, close to
//! the data book's addressing-mode names: `@r`, `(r)+`, `n(r)`, `-(r)`.
//! Numbers are hexadecimal with an `h`. A byte that starts no established
//! instruction prints as data, `DB`.

use core::fmt::{self, Write};

use crate::{
    state::{PORT_BASE, SHORT_CALL_BASE},
    table::{Entry, Evidence, Mnemonic, Mode, Shape, TABLE, UNARY, pair_register},
};

/// The longest instruction in bytes.
pub const MAX_LENGTH: usize = 4;

/// The conditions of JMP and BR in opcode order.
const CONDITIONS: [&str; 16] = [
    "F", "LT", "LE", "ULE", "OV", "MI", "Z", "C", "T", "GE", "GT", "UGT", "NOV", "PL", "NZ", "NC",
];

/// One instruction as it lies in memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Instruction {
    /// The address of the first byte.
    pub address: u16,
    /// The first byte and the three after it. Bytes past
    /// [`Instruction::length`] are ignored.
    pub bytes: [u8; MAX_LENGTH],
}

/// Prints a mnemonic: the variant name in capitals.
struct Name(Mnemonic);

struct Capitals<'a, 'b>(&'a mut fmt::Formatter<'b>);

impl Write for Capitals<'_, '_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        text.chars()
            .try_for_each(|letter| self.0.write_char(letter.to_ascii_uppercase()))
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(Capitals(f), "{:?}", self.0)
    }
}

/// Memory through a register or a pair.
struct Memory {
    /// `R` or `RR`.
    kind: &'static str,
    register: u8,
    mode: Mode,
    /// Used in the indexed mode only. The digits differ by kind.
    displacement: u16,
    /// The indexed mode has no index register.
    absolute: bool,
}

impl fmt::Display for Memory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, register) = (self.kind, self.register);
        match self.mode {
            Mode::Indirect => write!(f, "@{kind}{register}"),
            Mode::PostIncrement => write!(f, "({kind}{register})+"),
            Mode::PreDecrement => write!(f, "-({kind}{register})"),
            Mode::Indexed => {
                let digits = 2 * kind.len();
                write!(f, "{:0digits$X}h", self.displacement)?;
                if self.absolute {
                    Ok(())
                } else {
                    write!(f, "({kind}{register})")
                }
            }
        }
    }
}

const fn middle(operand: u8) -> u8 {
    (operand >> 3) & 7
}

impl Instruction {
    const fn entry(self) -> Entry {
        TABLE[self.bytes[0] as usize]
    }

    /// Whether the bytes are an instruction the core executes.
    #[must_use]
    pub const fn is_established(self) -> bool {
        let entry = self.entry();
        if !matches!(entry.evidence, Evidence::Notes | Evidence::Reference) {
            return false;
        }
        let selector = self.bytes[1] >> 6;
        match (entry.mnemonic, entry.shape) {
            (_, Shape::RegReg | Shape::PairPair | Shape::UnaryIndirect) => selector == 0,
            (_, Shape::Indirect) | (Mnemonic::Bmov, Shape::BitFile) => selector < 2,
            _ => true,
        }
    }

    /// The length in bytes. Data has length 1.
    #[must_use]
    pub const fn length(self) -> u8 {
        if !self.is_established() {
            return 1;
        }
        let entry = self.entry();
        let selector = self.bytes[1] >> 6;
        entry.length
            + match entry.shape {
                Shape::RegMemory { .. } | Shape::MemoryImm if selector == 2 => 1,
                Shape::RegPairMemory { .. } | Shape::PairPairMemory { .. } if selector == 2 => 2,
                Shape::Indirect if selector == 1 => 2,
                _ => 0,
            }
    }

    const fn word(self, at: usize) -> u16 {
        u16::from_be_bytes([self.bytes[at], self.bytes[at + 1]])
    }

    /// The target of a relative branch: the offset in the last byte
    /// counts from the next instruction.
    const fn branch_target(self) -> u16 {
        let length = self.length();
        let offset = i8::from_ne_bytes([self.bytes[length as usize - 1]]);
        self.address
            .wrapping_add(length as u16)
            .wrapping_add_signed(offset as i16)
    }

    const fn through_register(self) -> Memory {
        let register = self.bytes[1] & 7;
        Memory {
            kind: "R",
            register,
            mode: Mode::from_operand(self.bytes[1]),
            displacement: self.bytes[2] as u16,
            absolute: register == 0,
        }
    }

    const fn through_pair(self) -> Memory {
        let code = self.bytes[1] & 7;
        Memory {
            kind: "RR",
            register: pair_register(code),
            mode: Mode::from_operand(self.bytes[1]),
            displacement: self.word(2),
            absolute: code == 0,
        }
    }

    /// The operand of the indexed bit forms, without the bit number.
    const fn indexed_bit(self) -> Memory {
        let register = middle(self.bytes[1]);
        Memory {
            kind: if register == 0 { "RR" } else { "R" },
            register,
            mode: Mode::Indexed,
            displacement: if register == 0 {
                0xff00 | self.bytes[2] as u16
            } else {
                self.bytes[2] as u16
            },
            absolute: register == 0,
        }
    }

    /// The instruction the second byte of a group selects.
    const fn operation(self) -> Mnemonic {
        let entry = self.entry();
        match entry.shape {
            Shape::UnaryIndirect => {
                UNARY[(((self.bytes[0] & 1) << 3) | (self.bytes[1] & 7)) as usize]
            }
            _ => entry.mnemonic,
        }
    }
}

impl fmt::Display for Instruction {
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per operand shape keeps the text comparable with the executor"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Shape as S;
        let [opcode, first, second, third] = self.bytes;
        if !self.is_established() {
            return write!(f, "DB {opcode:02X}h");
        }
        let shape = self.entry().shape;
        if shape == S::BitFile && self.entry().mnemonic == Mnemonic::Group {
            let name = ["BCMP", "BAND", "BOR", "BXOR"][usize::from(first >> 6)];
            return write!(f, "{name} BF, {second:02X}h, #{}", first & 7);
        }
        write!(f, "{}", Name(self.operation()))?;
        if shape != S::Implied {
            f.write_char(' ')?;
        }
        let low3 = opcode & 7;
        let (upper, lower) = (middle(first), first & 7);
        let (upper_pair, lower_pair) = (pair_register(upper), pair_register(lower));
        let condition = CONDITIONS[usize::from(opcode & 15)];
        match shape {
            S::Implied | S::Open => Ok(()),
            S::File | S::FilePair => write!(f, "{first:02X}h"),
            S::RegReg => write!(f, "R{upper}, R{lower}"),
            S::RegMemory { store: false } => write!(f, "R{upper}, {}", self.through_register()),
            S::RegMemory { store: true } => write!(f, "{}, R{upper}", self.through_register()),
            S::RegPairMemory { store: false } => write!(f, "R{upper}, {}", self.through_pair()),
            S::RegPairMemory { store: true } => write!(f, "{}, R{upper}", self.through_pair()),
            S::PairPairMemory { store: false } => {
                write!(f, "RR{upper_pair}, {}", self.through_pair())
            }
            S::PairPairMemory { store: true } => {
                write!(f, "{}, RR{upper_pair}", self.through_pair())
            }
            S::PairPair => write!(f, "RR{upper_pair}, RR{lower_pair}"),
            S::IndexBit => write!(f, "{}, #{lower}", self.indexed_bit()),
            S::IndexBitRelative => write!(
                f,
                "{}, #{lower}, {:04X}h",
                self.indexed_bit(),
                self.branch_target()
            ),
            S::UnaryIndirect => write!(f, "@R{upper}"),
            S::BitFile if first >> 6 == 0 => write!(f, "BF, {second:02X}h, #{lower}"),
            S::BitFile => write!(f, "{second:02X}h, #{lower}, BF"),
            S::MemoryImm => {
                let value = self.bytes[usize::from(self.length()) - 1];
                write!(f, "{}, #{value:02X}h", self.through_register())
            }
            S::Indirect if first >> 6 == 0 => write!(f, "RR{lower_pair}"),
            S::Indirect if upper == 0 => write!(f, "@{:04X}h", self.word(2)),
            S::Indirect => write!(f, "@{:04X}h(R{upper})", self.word(2)),
            S::FileFile | S::FilePairPair | S::FileIntoPair => {
                write!(f, "{second:02X}h, {first:02X}h")
            }
            S::ImmFile | S::ImmIntoPair => write!(f, "{second:02X}h, #{first:02X}h"),
            S::FileImm => write!(f, "{first:02X}h, #{second:02X}h"),
            S::FilePairImm16 => write!(f, "{first:02X}h, #{:04X}h", self.word(2)),
            S::Masked { immediate } => {
                let mark = if immediate { "#" } else { "" };
                write!(f, "{first:02X}h, #{second:02X}h, {mark}{third:02X}h")
            }
            S::Ps0Imm => write!(f, "PS0, #{first:02X}h"),
            S::RegRelative => write!(f, "R{low3}, {:04X}h", self.branch_target()),
            S::PairImm16 => write!(f, "RR{}, #{:04X}h", pair_register(low3), self.word(1)),
            S::FileBitRelative => {
                write!(f, "{first:02X}h, #{low3}, {:04X}h", self.branch_target())
            }
            S::FileBit => write!(f, "{first:02X}h, #{low3}"),
            S::ConditionAbsolute => write!(f, "{condition}, {:04X}h", self.word(1)),
            S::ConditionRelative => write!(f, "{condition}, {:04X}h", self.branch_target()),
            S::Absolute => write!(f, "{:04X}h", self.word(1)),
            S::RegFile { store: false } => write!(f, "R{low3}, {first:02X}h"),
            S::RegFile { store: true } => write!(f, "{first:02X}h, R{low3}"),
            S::RegImm => write!(f, "R{low3}, #{first:02X}h"),
            S::PortImm => write!(f, "{:02X}h, #{first:02X}h", PORT_BASE + u16::from(low3)),
            S::ShortCall => {
                let target = SHORT_CALL_BASE | (u16::from(opcode & 15) << 8) | u16::from(first);
                write!(f, "{target:04X}h")
            }
        }
    }
}

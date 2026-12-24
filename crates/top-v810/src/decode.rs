// SPDX-License-Identifier: MPL-2.0
//! Operand extraction and generated instruction forms.

use crate::profile::{PcFx, Profile};

/// Instruction encoding format (spec §1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    I,
    II,
    III,
    IV,
    V,
    VI,
    VII,
}

/// Arithmetic status affected by a form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Flags {
    Keep,
    Add,
    Sub,
    Shift,
    Logic,
    MulDiv,
    System,
    Search,
    Float,
}

/// Runtime phase path selected by a form.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Path {
    Simple,
    Branch,
    Redirect,
    Load,
    Store,
    Input,
    Output,
    Interlocked,
    Cache,
    Search,
    String,
    Abortable,
}

/// Previous instruction class used for pipeline timing (spec §4).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Class {
    #[default]
    Other,
    Load,
    Store,
    Out,
    Long,
}

/// Fixed GPR operands in addition to the encoded registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Implicit {
    None,
    R30Read,
    R30Write,
    R31Write,
    Search,
    String,
}

/// Fixed decode and timing properties. The CPU resolves dynamic paths at issue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Form {
    pub op: Op,
    pub mnemonic: &'static str,
    pub format: Format,
    pub clocks: u8,
    pub flags: Flags,
    pub path: Path,
    pub class: Class,
    pub implicit: Implicit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Selector {
    Form(Op),
    String,
    Float,
}

include!("generated.rs");

/// Decoded instruction, retaining even ignored raw operand bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Instruction {
    pub first: u16,
    pub extension: u16,
    pub op: Op,
}

/// Number of bytes fetched for this primary halfword, including illegal forms.
/// It is the same in every profile.
#[must_use]
pub const fn instruction_len(first: u16) -> u8 {
    match PRIMARY[(first >> 10) as usize] {
        Selector::Float => 4,
        Selector::String => 2,
        Selector::Form(op) => match op.form().format {
            Format::IV | Format::V | Format::VI | Format::VII => 4,
            _ => 2,
        },
    }
}

/// Decode a complete PC-FX instruction. The extension is ignored for short
/// forms.
#[must_use]
pub const fn decode(first: u16, extension: u16) -> Instruction {
    decode_as::<PcFx>(first, extension)
}

/// Decode a complete instruction of one profile.
#[must_use]
pub const fn decode_as<P: Profile>(first: u16, extension: u16) -> Instruction {
    let op = match P::PRIMARY[(first >> 10) as usize] {
        Selector::Form(op) => op,
        Selector::String => STRING[(first & 31) as usize],
        Selector::Float => P::FLOAT[(extension >> 10) as usize],
    };
    Instruction {
        first,
        extension: if instruction_len(first) == 4 {
            extension
        } else {
            0
        },
        op,
    }
}

impl Instruction {
    #[must_use]
    pub const fn byte_len(self) -> u8 {
        instruction_len(self.first)
    }

    #[must_use]
    pub const fn x(self) -> u8 {
        (self.first & 31) as u8
    }

    #[must_use]
    pub const fn y(self) -> u8 {
        ((self.first >> 5) & 31) as u8
    }

    #[must_use]
    pub const fn condition(self) -> u8 {
        ((self.first >> 9) & 15) as u8
    }

    #[must_use]
    pub const fn imm5(self) -> i32 {
        sign_extend(u32::from_le_bytes([self.x(), 0, 0, 0]), 5)
    }

    /// The signed 16-bit immediate or address offset in formats V and VI.
    #[must_use]
    pub const fn imm16(self) -> i32 {
        (self.extension as i16) as i32
    }

    /// Direct control-flow destination, independent of branch predicate.
    #[must_use]
    pub const fn branch_target(self, pc: u32) -> Option<u32> {
        let offset = match self.op.form().format {
            Format::III => sign_extend((self.first & 0x1fe) as u32, 9),
            Format::IV => sign_extend(
                ((self.first as u32 & 0x3ff) << 16) | (self.extension as u32 & 0xfffe),
                26,
            ),
            _ => return None,
        };
        Some(pc.wrapping_add_signed(offset))
    }
}

const fn sign_extend(raw: u32, bits: u32) -> i32 {
    ((raw << (32 - bits)) as i32) >> (32 - bits)
}

/// Evaluate the common Bcond/SETF predicate from PSW's CY/OV/S/Z nibble.
#[must_use]
pub const fn condition(code: u8, psw: u32) -> bool {
    PREDICATES[(code & 15) as usize] & (1 << (psw & 15)) != 0
}

/// Canonical mnemonics for format III, indexed by its four-bit condition.
pub const BRANCH_NAMES: [&str; 16] = [
    "BV", "BC", "BZ", "BNH", "BN", "BR", "BLT", "BLE", "BNV", "BNC", "BNZ", "BH", "BP", "NOP",
    "BGE", "BGT",
];

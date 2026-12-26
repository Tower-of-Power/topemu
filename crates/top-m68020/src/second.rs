// SPDX-License-Identifier: MPL-2.0
//! Second instruction words that select an operation or a register.
//!
//! Every layout below was compared field by field with the instruction
//! format in \[2], and with the fields that Musashi reads \[4],
//! except for `CALLM`, which it does not carry out. Each type reads one word and has no invalid value. The manual draws the unnamed
//! bits as fixed zeros and does not say what the processor does with a one
//! there: they are ignored here (`U-4965`).
//!
//! ```text
//!            bits 15 to 0                               page of [2]
//! MULx.L     0 low:3  signed wide 0000000 high:3        4-137, 4-140
//! DIVx.L     0 quot:3 signed wide 0000000 rem:3         4-94, 4-98
//! CHK2/CMP2  A/D reg:3 check 00000000000                4-72, 4-83
//! MOVES      A/D reg:3 to-memory 00000000000            6-24, 6-25
//! MOVEC      A/D reg:3 control:12                       6-22, 6-23
//! CAS        0000000 update:3 000 compare:3             4-67
//! CAS2       A/D reg:3 000 update:3 000 compare:3       4-68, twice
//! BFxxx      0 reg:3 Do offset:5 Dw width:5             4-33 to 4-46
//! CALLM      00000000 arguments:8                       4-64
//! ```
//!
//! The words after `PACK`, `UNPK` (4-157, 4-196) and `TRAPcc` (4-190) are
//! plain operands with no fields. `RTM` (4-167) has no second word. The
//! coprocessor command or condition word is passed through to the
//! initial CPU-space access without interpretation. With no coprocessor
//! that access faults (official \[1] §§7.2, 7.5.2.2, pp. 7-7–7-24, 7-54).

use crate::state::ControlRegister;

/// Three bits of `word` from bit `low` up.
const fn field(word: u16, low: u16) -> u8 {
    let [_, bits] = ((word >> low) & 7).to_be_bytes();
    bits
}

/// A data or address register named by bits 15 to 12.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GeneralRegister {
    /// True for `An`.
    pub address: bool,
    /// Register number, 0 to 7.
    pub number: u8,
}

impl GeneralRegister {
    /// The register in bits 15 to 12.
    #[must_use]
    pub const fn from_word(word: u16) -> Self {
        Self {
            address: word & 0x8000 != 0,
            number: field(word, 12),
        }
    }
}

/// Second word of `MULU.L`, `MULS.L`, `DIVU.L`, `DIVS.L`, `DIVUL.L` and
/// `DIVSL.L`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LongArithmetic {
    /// Multiplier and low half of the product, or low half of the dividend
    /// and quotient.
    pub low: u8,
    /// High half of the product, or high half of the dividend and
    /// remainder.
    pub high: u8,
    /// `MULS`, `DIVS`.
    pub signed: bool,
    /// The product or the dividend has 64 bits. A divide with this bit
    /// clear and two different registers is `DIVUL` or `DIVSL`.
    pub wide: bool,
}

impl LongArithmetic {
    /// Reads the word.
    #[must_use]
    pub const fn from_word(word: u16) -> Self {
        Self {
            low: field(word, 12),
            high: field(word, 0),
            signed: word & 0x0800 != 0,
            wide: word & 0x0400 != 0,
        }
    }
}

/// Second word of `CHK2` and `CMP2`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoundsCheck {
    /// The register compared with the bounds.
    pub register: GeneralRegister,
    /// `CHK2`: a value outside the bounds takes the `CHK` exception.
    pub trap: bool,
}

impl BoundsCheck {
    /// Reads the word.
    #[must_use]
    pub const fn from_word(word: u16) -> Self {
        Self {
            register: GeneralRegister::from_word(word),
            trap: word & 0x0800 != 0,
        }
    }
}

/// Second word of `MOVES`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AlternateMove {
    /// The register moved.
    pub register: GeneralRegister,
    /// True from the register to memory through `DFC`; false from memory
    /// through `SFC`.
    pub to_memory: bool,
}

impl AlternateMove {
    /// Reads the word.
    #[must_use]
    pub const fn from_word(word: u16) -> Self {
        Self {
            register: GeneralRegister::from_word(word),
            to_memory: word & 0x0800 != 0,
        }
    }
}

/// Second word of `MOVEC`. Bit 0 of the first word is the direction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControlMove {
    /// The general register.
    pub register: GeneralRegister,
    /// The control register.
    pub control: ControlRegister,
}

impl ControlMove {
    /// Reads the word. `None` for a code that names no control register,
    /// which is an illegal instruction.
    #[must_use]
    pub const fn from_word(word: u16) -> Option<Self> {
        match ControlRegister::from_code(word & 0x0FFF) {
            Some(control) => Some(Self {
                register: GeneralRegister::from_word(word),
                control,
            }),
            None => None,
        }
    }
}

/// The second word of `CAS`, and the low half of either extension word of
/// `CAS2`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompareAndSwap {
    /// `Du`: the value written when the comparison is equal.
    pub update: u8,
    /// `Dc`: the value compared, and loaded when it is not equal.
    pub compare: u8,
}

impl CompareAndSwap {
    /// Reads the word.
    #[must_use]
    pub const fn from_word(word: u16) -> Self {
        Self {
            update: field(word, 6),
            compare: field(word, 0),
        }
    }
}

/// Bytes of arguments that `RTM` removes from the stack, from the second
/// word of `CALLM`.
#[must_use]
pub const fn module_arguments(word: u16) -> u8 {
    let [_, count] = word.to_be_bytes();
    count
}

/// An offset or a width of a bit field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FieldValue {
    /// The number itself: an offset 0 to 31 or a width 1 to 32.
    Immediate(u8),
    /// The data register that holds it.
    Register(u8),
}

/// Second word of the eight bit-field instructions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BitField {
    /// Data register of `BFEXTU`, `BFEXTS`, `BFFFO` and `BFINS`.
    pub register: u8,
    /// Distance of the field from the most significant bit of the base.
    pub offset: FieldValue,
    /// Number of bits; an immediate 0 is stored as 32.
    pub width: FieldValue,
}

impl BitField {
    /// Reads the word.
    #[must_use]
    pub const fn from_word(word: u16) -> Self {
        let [_, offset] = ((word >> 6) & 0x1F).to_be_bytes();
        let [_, width] = (word & 0x1F).to_be_bytes();
        Self {
            register: field(word, 12),
            offset: if word & 0x0800 == 0 {
                FieldValue::Immediate(offset)
            } else {
                FieldValue::Register(offset & 7)
            },
            width: if word & 0x0020 != 0 {
                FieldValue::Register(width & 7)
            } else if width == 0 {
                FieldValue::Immediate(32)
            } else {
                FieldValue::Immediate(width)
            },
        }
    }
}

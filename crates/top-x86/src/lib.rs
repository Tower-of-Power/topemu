// SPDX-License-Identifier: MPL-2.0
//! Instruction decoding and flag arithmetic common to the 8086 family.
//!
//! # Overview
//!
//! Pure functions and plain types: no bus, no clock, no register file. A
//! processor crate passes its flags word by value and stores the one it gets
//! back.
//!
//! Values and flags travel as `u32`. Operands may hold anything above their
//! width; results are zero there. Bits of the flags word that a function
//! does not name come back unchanged, so a 16-bit flags register fits after
//! a cast.
//!
//! # What stays in each processor
//!
//! The manuals leave some flags undefined and real chips differ there. This
//! crate gives such a flag one fixed rule, written at the function, and the
//! processor corrects it after the call. Also outside, because they depend
//! on the chip: multiply, divide, decimal adjust, double shifts, bit tests,
//! the masking of shift counts, clock counts, segments, opcode tables and
//! 32-bit addressing.
//!
//! # References
//!
//! 1. Intel, "80386 Programmer's Reference Manual" (1986): section 2.3.4
//!    (flags), section 17.2.1 (`ModRM` byte, 16-bit forms) and the
//!    instruction pages of section 17.2.2. The 8-bit and 16-bit forms are
//!    those of the 8086.

#![no_std]
#![forbid(unsafe_code)]

mod alu;
mod ea;
#[cfg(test)]
mod tests;

pub use alu::{Flagged, add, binary, logic, shift, step, sub, szp};
pub use ea::{Base16, Disp16, Ea16, Index16, ea16};

/// Carry.
pub const CF: u32 = 0x0001;
/// Parity of the low result byte (set when even).
pub const PF: u32 = 0x0004;
/// Auxiliary carry out of bit 3.
pub const AF: u32 = 0x0010;
/// Zero.
pub const ZF: u32 = 0x0040;
/// Sign.
pub const SF: u32 = 0x0080;
/// Overflow.
pub const OF: u32 = 0x0800;

/// Operand width.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Width {
    Byte,
    Word,
    Dword,
}

impl Width {
    #[inline]
    #[must_use]
    pub const fn bits(self) -> u32 {
        match self {
            Self::Byte => 8,
            Self::Word => 16,
            Self::Dword => 32,
        }
    }

    #[inline]
    #[must_use]
    pub const fn bytes(self) -> u32 {
        self.bits() / 8
    }

    /// All bits of the width.
    #[inline]
    #[must_use]
    pub const fn mask(self) -> u32 {
        match self {
            Self::Byte => 0xff,
            Self::Word => 0xffff,
            Self::Dword => 0xffff_ffff,
        }
    }

    /// The top bit of the width.
    #[inline]
    #[must_use]
    pub const fn sign(self) -> u32 {
        match self {
            Self::Byte => 0x80,
            Self::Word => 0x8000,
            Self::Dword => 0x8000_0000,
        }
    }

    /// Sign extension from this width to 32 bits.
    #[inline]
    #[must_use]
    pub const fn sign_extend(self, value: u32) -> u32 {
        ((value & self.mask()) ^ self.sign()).wrapping_sub(self.sign())
    }
}

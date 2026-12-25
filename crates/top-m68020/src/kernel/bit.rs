// SPDX-License-Identifier: MPL-2.0
//! Operand-only single-bit operations for the 68EC020 (`BTST`, `BCHG`,
//! `BCLR`, `BSET`).
//!
//! # Behaviour and quirks
//!
//! 1. Bit zero is the least significant bit (opposite to the bit-field
//!    instructions, where bit zero is the most significant bit). When the
//!    destination is a data register, the bit number is taken modulo 32.
//!    When the destination is memory (or immediate for `BTST`), the bit
//!    number is taken modulo 8 on a byte operand. (Official \[2],
//!    pp. 4-25, 4-27, 4-31 and 4-62.)
//! 2. All four instructions test the selected bit before modifying it and
//!    update only `Z`: `Z` is set if the tested bit was zero and cleared
//!    otherwise. `X`, `N`, `V` and `C` are unchanged. (Official \[2],
//!    pp. 4-25, 4-27, 4-31 and 4-62.)
//! 3. `BTST` leaves the destination unchanged. `BCHG` inverts the bit,
//!    `BCLR` clears it and `BSET` sets it. (Official \[2].)
//!
//! # References
//!
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).

use crate::state::CCR_Z;

/// Which single-bit operation to perform.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BitOp {
    /// `BTST`: test the bit without modifying the operand.
    Test,
    /// `BCHG`: test the bit, then invert it.
    Change,
    /// `BCLR`: test the bit, then clear it.
    Clear,
    /// `BSET`: test the bit, then set it.
    Set,
}

const fn apply_masked(op: BitOp, value: u32, mask: u32, ccr: u16) -> (u32, u16) {
    let status = if value & mask == 0 {
        ccr | CCR_Z
    } else {
        ccr & !CCR_Z
    };
    let result = match op {
        BitOp::Test => value,
        BitOp::Change => value ^ mask,
        BitOp::Clear => value & !mask,
        BitOp::Set => value | mask,
    };
    (result, status)
}

/// Apply `op` to bit `bit` (modulo 32, bit 0 is LSB) of a 32-bit data
/// register, returning the updated register value and condition codes.
#[must_use]
pub const fn apply_register(op: BitOp, value: u32, bit: u32, ccr: u16) -> (u32, u16) {
    let mask = 1u32 << (bit & 31);
    apply_masked(op, value, mask, ccr)
}

/// Apply `op` to bit `bit` (modulo 8, bit 0 is LSB) of an 8-bit memory
/// or immediate operand, returning the updated byte and condition codes.
#[must_use]
pub const fn apply_memory(op: BitOp, value: u8, bit: u32, ccr: u16) -> (u8, u16) {
    let mask = 1u8 << (bit & 7);
    let status = if value & mask == 0 {
        ccr | CCR_Z
    } else {
        ccr & !CCR_Z
    };
    let result = match op {
        BitOp::Test => value,
        BitOp::Change => value ^ mask,
        BitOp::Clear => value & !mask,
        BitOp::Set => value | mask,
    };
    (result, status)
}

#[cfg(test)]
mod tests;

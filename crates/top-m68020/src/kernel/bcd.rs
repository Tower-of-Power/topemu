// SPDX-License-Identifier: MPL-2.0
//! Packed decimal arithmetic and digit conversion for the 68EC020.
//!
//! # Behaviour and quirks
//!
//! 1. ABCD adds source and destination with X. SBCD subtracts source and X
//!    from destination. NBCD subtracts its operand and X from zero. C and X
//!    agree on decimal carry or borrow. A nonzero result clears Z, and a
//!    zero result leaves it unchanged. (Official [2], pp. 4-2, 4-141 and
//!    4-170.)
//! 2. Invalid digits go through the same corrections as valid digits. For
//!    addition, correct the low digit first and apply the upper correction
//!    when the intermediate high digit is above nine. For subtraction,
//!    choose the two corrections from the original low-digit and byte
//!    borrows. C/X report the borrow after the low correction. NBCD is the
//!    subtraction from zero across the entire byte range. (Medium, single
//!    source [9], lines 5790–5823, 6006–6040 and 6119–6147.)
//! 3. N is the sign bit of the corrected byte and V clears on the 68020
//!    profile. The manual leaves both flags undefined. (Medium, single
//!    source [9], lines 29–30, 5808–5823, 6025–6040 and 6132–6147.)
//! 4. PACK adds the 16-bit adjustment before taking the low nibble from
//!    each byte. UNPK expands both nibbles before adding the adjustment.
//!    Adjustment arithmetic wraps at 16 bits. Neither operation changes
//!    the CCR. (Official [2], pp. 4-156 to 4-157 and 4-195 to 4-196.)
//!
//! # Known unknowns
//!
//! See `U-4974` for silicon verification of the undefined `N`/`V` flags,
//! invalid-digit (`> 9`) BCD outcomes, and decimal instruction timing.
//!
//! # References
//!
//! [2] Motorola, *M68000 Family Programmer's Reference Manual*, rev. 1.
//! [9] `WinUAE`, `gencpu.cpp` at
//! `07491870b61a20a4b6febf977dacbc2bec25437e`.

use crate::state::{CCR_C, CCR_N, CCR_X, CCR_Z};

const fn with_flags(result: u8, carry: bool, ccr: u16) -> (u8, u16) {
    let zero = if result == 0 { ccr & CCR_Z } else { 0 };
    let negative = if result & 0x80 == 0 { 0 } else { CCR_N };
    let extend = if carry { CCR_X | CCR_C } else { 0 };
    (result, zero | negative | extend)
}

/// Add two packed decimal bytes and the incoming extend bit.
#[must_use]
pub const fn abcd(src: u8, dst: u8, ccr: u16) -> (u8, u16) {
    let extend = (ccr & CCR_X != 0) as u16;
    let low_sum = (src & 15) as u16 + (dst & 15) as u16 + extend;
    let binary_sum = src as u16 + dst as u16 + extend;
    let low_corrected = binary_sum + if low_sum > 9 { 6 } else { 0 };
    let carry = low_corrected >= 0xa0;
    let corrected = low_corrected + if carry { 0x60 } else { 0 };
    let [_, result] = corrected.to_be_bytes();
    with_flags(result, carry, ccr)
}

/// Subtract the source byte and incoming extend bit from the destination.
#[must_use]
pub const fn sbcd(src: u8, dst: u8, ccr: u16) -> (u8, u16) {
    let extend = (ccr & CCR_X != 0) as i16;
    let digit_borrow = ((dst & 15) as i16) < (src & 15) as i16 + extend;
    let binary_difference = dst as i16 - src as i16 - extend;
    let low_corrected = binary_difference - if digit_borrow { 6 } else { 0 };
    let corrected = low_corrected - if binary_difference < 0 { 0x60 } else { 0 };
    let [_, result] = corrected.to_be_bytes();
    with_flags(result, low_corrected < 0, ccr)
}

/// Subtract the operand and incoming extend bit from zero.
#[must_use]
pub const fn nbcd(dst: u8, ccr: u16) -> (u8, u16) {
    sbcd(dst, 0, ccr)
}

/// Adjust two unpacked digits before packing their low nibbles.
#[must_use]
pub const fn pack(src: u16, adjust: u16) -> u8 {
    let [high, low] = src.wrapping_add(adjust).to_be_bytes();
    (high & 15) << 4 | (low & 15)
}

/// Expand two packed digits to the low nibbles of two bytes, then adjust.
#[must_use]
pub const fn unpack(src: u8, adjust: u16) -> u16 {
    u16::from_be_bytes([src >> 4, src & 15]).wrapping_add(adjust)
}

#[cfg(test)]
mod tests;

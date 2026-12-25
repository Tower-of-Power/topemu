// SPDX-License-Identifier: MPL-2.0
//! The integer formats of the fragment stage (crate header, rules 7, 22, 24, 25 and 40).
//!
//! Everything that is computed for a fragment is computed in signed 64-bit integers. The
//! conversions from the numbers of the vertex stage are here too; they run once for each
//! draw, primitive or corner.

use crate::framebuffer::DEPTH_MAX;
use crate::real::{Wide, clamp01};
use crate::state::F;

/// Fraction bits of a colour component and of a fog factor.
pub const UNIT_BITS: u32 = 16;
/// 1 as a colour component or a fog factor.
pub const ONE: i64 = 1 << UNIT_BITS;
/// Fraction bits of a texture coordinate, where 1 is the width or height of the image.
pub const COORD_BITS: u32 = 32;
/// The same number as a power of two.
pub(crate) const COORD_POWER: i32 = 32;
/// Fraction bits of a depth, which is counted in steps of the depth buffer.
pub const DEPTH_BITS: u32 = 13;
/// The largest depth.
pub const DEPTH_ONE: i64 = (DEPTH_MAX as i64) << DEPTH_BITS;
/// Fraction bits of [`log2`].
pub(crate) const LOG_BITS: u32 = 12;
/// No shifted value is further from zero.
const LIMIT: i64 = 1 << 62;

/// `value / 2^bits`, to the nearest integer and the upper one of two. `bits` is 1 to 62.
pub(crate) const fn rounded(value: i64, bits: u32) -> i64 {
    (value + (1 << (bits - 1))) >> bits
}

/// `value · 2^power`, rounded as [`rounded`] does and held within ±2^62.
pub(crate) fn scaled(value: i64, power: i32) -> i64 {
    let value = value.clamp(-LIMIT, LIMIT);
    let bits = power.unsigned_abs();
    if power < 0 {
        return if bits > 62 { 0 } else { rounded(value, bits) };
    }
    // One bit for the sign, and one that keeps the result below the limit.
    if bits + 1 < value.unsigned_abs().leading_zeros() {
        value << bits
    } else {
        value.signum() * LIMIT
    }
}

/// A number from 0 to 1 as a colour component or a fog factor.
pub(crate) fn unit(value: F) -> i64 {
    Wide::from(clamp01(value))
        .times(Wide::from_int(ONE))
        .to_int()
}

/// A texture coordinate.
pub(crate) fn coord(value: Wide) -> i64 {
    value.scaled(COORD_POWER).to_int().clamp(-LIMIT, LIMIT)
}

/// A window depth.
pub(crate) fn depth(value: F) -> i64 {
    Wide::from(clamp01(value))
        .times(Wide::from_int(DEPTH_ONE))
        .to_int()
}

/// The base 2 logarithm of the magnitude of `value`, rounded down to [`LOG_BITS`] fraction bits.
/// A zero counts as 1.
pub(crate) fn log2(value: i64) -> i64 {
    let value = value.unsigned_abs().max(1);
    let zeros = value.leading_zeros();
    // The significand, in [1, 2) with 31 fraction bits. Squaring it doubles its logarithm,
    // whose integer part is the next bit of the fraction.
    let mut significand = value << zeros >> 32;
    let mut log = i64::from(63 - zeros);
    for _ in 0..LOG_BITS {
        let square = significand * significand;
        let carry = square >> 63;
        significand = square >> (31 + carry);
        log = log << 1 | i64::from(carry == 1);
    }
    log
}

#[cfg(test)]
mod tests;

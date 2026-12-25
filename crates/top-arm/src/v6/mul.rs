// SPDX-License-Identifier: MPL-2.0
//! The multiplies on halfword operands: `ARMv5TE` 16 × 16 and 32 × 16 (`SMULxy`, `SMLAxy`,
//! `SMLALxy`, `SMULWy`, `SMLAWy`) and the `ARMv6` dual forms (`SMUAD`, `SMUSD`, `SMLAD`,
//! `SMLSD`, `SMLALD`, `SMLSLD`). Manual part A, chapter A4.
//!
//! A function that returns `(u32, bool)` gives the result and whether Q is set. These
//! instructions set Q on signed overflow of the accumulation but never saturate: the result
//! is the low 32 bits. The 64-bit accumulate forms wrap and leave Q alone.

/// The signed halfword of `x` that the `x` / `y` bit of the instruction selects.
const fn half(x: u32, top: bool) -> i64 {
    if top {
        (x >> 16) as i16 as i64
    } else {
        x as i16 as i64
    }
}

/// Low word of `sum`, and whether it does not fit in a signed 32-bit word.
const fn wrap_q(sum: i64) -> (u32, bool) {
    (sum as u32, sum != sum as i32 as i64)
}

/// `acc + add` on a `(lo, hi)` register pair, wrapping.
const fn accumulate_pair(acc: (u32, u32), add: i64) -> (u32, u32) {
    let sum = (((acc.1 as u64) << 32) | acc.0 as u64).wrapping_add(add as u64);
    (sum as u32, (sum >> 32) as u32)
}

/// `SMULxy`: `x` selects the half of `Rm`, `y` the half of `Rs`. Q is unaffected.
#[must_use]
pub const fn smul_xy(rm: u32, x: bool, rs: u32, y: bool) -> u32 {
    (half(rm, x) * half(rs, y)) as u32
}

/// `SMLAxy`: [`smul_xy`] plus `Rn`.
#[must_use]
pub const fn smla_xy(rm: u32, x: bool, rs: u32, y: bool, rn: u32) -> (u32, bool) {
    wrap_q(half(rm, x) * half(rs, y) + rn as i32 as i64)
}

/// `SMLALxy`: [`smul_xy`] added to the 64-bit pair `(RdLo, RdHi)`.
#[must_use]
pub const fn smlal_xy(rm: u32, x: bool, rs: u32, y: bool, acc: (u32, u32)) -> (u32, u32) {
    accumulate_pair(acc, half(rm, x) * half(rs, y))
}

/// `SMULWy`: bits 47:16 of `Rm` times the selected half of `Rs`. Q is unaffected.
#[must_use]
pub const fn smulw_y(rm: u32, rs: u32, y: bool) -> u32 {
    ((rm as i32 as i64 * half(rs, y)) >> 16) as u32
}

/// `SMLAWy`: [`smulw_y`] plus `Rn`.
#[must_use]
pub const fn smlaw_y(rm: u32, rs: u32, y: bool, rn: u32) -> (u32, bool) {
    wrap_q(((rm as i32 as i64 * half(rs, y)) >> 16) + rn as i32 as i64)
}

/// The sum (`subtract` false) or difference (true, bottom minus top) of the two halfword
/// products. `swap` is the X bit: the halves of `Rs` are exchanged first.
const fn dual(rm: u32, rs: u32, swap: bool, subtract: bool) -> i64 {
    let rs = if swap { rs.rotate_right(16) } else { rs };
    let bottom = half(rm, false) * half(rs, false);
    let top = half(rm, true) * half(rs, true);
    if subtract { bottom - top } else { bottom + top }
}

/// `SMUAD` and `SMUSD` (`acc` = 0), `SMLAD` and `SMLSD` (`acc` = `Rn`). The overflow test
/// is on the whole sum, so `SMUSD` can never set Q and `SMUAD` does only when all four
/// halfwords are `0x8000`.
#[must_use]
pub const fn smlad(rm: u32, rs: u32, acc: u32, swap: bool, subtract: bool) -> (u32, bool) {
    wrap_q(dual(rm, rs, swap, subtract) + acc as i32 as i64)
}

/// `SMLALD` and `SMLSLD`: the dual product added to the 64-bit pair `(RdLo, RdHi)`.
#[must_use]
pub const fn smlald(rm: u32, rs: u32, acc: (u32, u32), swap: bool, subtract: bool) -> (u32, u32) {
    accumulate_pair(acc, dual(rm, rs, swap, subtract))
}

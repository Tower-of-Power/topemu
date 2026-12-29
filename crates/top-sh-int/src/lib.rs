// SPDX-License-Identifier: MPL-2.0
//! Shared `SuperH` integer instruction semantics (SH-2 / SH-4 common subset).
//!
//! # Overview
//!
//! Pure, stateless, zero-dependency, `#[inline(always)]` helpers for the
//! architectural integer operations that are bit-for-bit identical between
//! Hitachi SH-2 (`top-sh7604`) and Hitachi/Renesas SH-4 (`top-sh7750`) per
//! Decision D2 (`docs/research/dc/plan.md`, ticket SH4-26).
//!
//! Every helper operates strictly on register values and status bits. Nothing
//! here owns clocks, pipelines, exceptions, memory buses, caches, MMU, FPU,
//! register banks, or savestate layouts.
//!
//! # Shared operations
//!
//! - **Status register bit constants** ([`sr`]): `T`, `S`, `Q`, `M`.
//! - **Instruction field extractors**: [`rn`], [`rm`], [`disp4`], [`imm8`],
//!   [`simm8`], [`simm12`].
//! - **Swap, extract, and extension**: [`swap_b`], [`swap_w`], [`xtrct`],
//!   [`exts_b`], [`exts_w`], [`extu_b`], [`extu_w`].
//! - **Carry, borrow, overflow, negate, decrement**: [`addc`], [`addv`],
//!   [`subc`], [`subv`], [`neg`], [`negc`], [`dt`].
//! - **Comparisons and bit test**: [`cmp_eq`], [`cmp_hs`], [`cmp_hi`],
//!   [`cmp_ge`], [`cmp_gt`], [`cmp_pz`], [`cmp_pl`], [`cmp_str`], [`tst`],
//!   [`tas_byte`].
//! - **Fixed shifts and rotates**: [`shll`], [`shal`], [`shlr`], [`shar`],
//!   [`rotl`], [`rotr`], [`rotcl`], [`rotcr`], [`shll2`], [`shll8`],
//!   [`shll16`], [`shlr2`], [`shlr8`], [`shlr16`].
//! - **Division step**: [`div0u`], [`div0s`], [`div1_step`], [`div1`].
//! - **Multiply and multiply-accumulate**: [`mulu_w`], [`muls_w`], [`mul_l`],
//!   [`dmulu_l`], [`dmuls_l`], [`mac_w_unsat`], [`mac_w_sat`],
//!   [`mac_l_unsat`].
//!
//! # Intentional divergences kept in the chip crates
//!
//! 1. **`DIV1` with aliased operands (`m == n`).** The SH-1/SH-2 programming
//!    manual (\[1] §6.19) shifts `Rn` before reading `Rm`, so `DIV1 Rn,Rn`
//!    uses the shifted value as the divisor (`top-sh7604` writes `r[n]` first
//!    and passes the post-shift `r[m]` to [`div1_step`]). The SH-4 manual
//!    (\[2] DIV1) reads `Rm` before the shift (`top-sh7750` calls [`div1`]).
//! 2. **`MAC.W` saturation `MACH` bit 0 (U-0182 / U-5206).** [`mac_w_sat`]
//!    returns `(clamped_macl, overflowed)`. `top-sh7604` conditionally sets
//!    `MACH |= 1` under `IsaHypotheses::macw_overflow_flag` (U-0182);
//!    `top-sh7750` leaves `MACH` unchanged (U-5206).
//! 3. **`MAC.L` with `SR.S = 1` (U-5206).** `top-sh7604` saturates the full
//!    64-bit `MACH:MACL` into the signed 48-bit range `[-2^47, 2^47 - 1]`;
//!    `top-sh7750` first sign-extends the low 48 bits of `MACH:MACL` before
//!    adding and clamping. Those differ when bits 63:48 of `MACH:MACL` are
//!    not a sign extension of bit 47, so saturated `MAC.L` stays separate in
//!    each chip crate.
//! 4. **SH-4-only instructions.** Dynamic shifts (`SHAD`, `SHLD`), `CLRS`/
//!    `SETS`, banked register transfers, cache/MMU/FPU operations, and all
//!    pipeline, timing, bus, and exception rules stay in `top-sh7750`.
//!
//! # Known unknowns
//!
//! - U-0182 (`top-sh7604`): whether saturated `MAC.W` on SH-2 sets `MACH` bit 0.
//! - U-5206 (`top-sh7750`): `MACH` after saturated `MAC.W` and `MAC.L` on SH-4.
//!
//! # References
//!
//! 1. Hitachi, *SH-1/SH-2 Programming Manual*, §§2–6 (individual integer
//!    instruction descriptions, especially §6.19 DIV1, §6.29 MAC.L, §6.31
//!    MAC.W).
//! 2. Renesas, *SH-4 Software Manual* (REJ09B0318-0600 rev. 6.00, 2006),
//!    §1.1 table 1.1 (SH-2 upward compatibility), §2 (programming model),
//!    and §9 (individual integer instruction descriptions).
//! 3. `docs/research/dc/plan.md` (Decision D2 and ticket SH4-26) and
//!    `docs/research/dc/README.md` ("What `top-sh7604` can share, and what it
//!    cannot").

#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::inline_always
)]

/// Status register (SR) bit positions shared identically by SH-2 and SH-4.
pub mod sr {
    /// True/false condition, carry, borrow (SR bit 0).
    pub const T: u32 = 1 << 0;
    /// Saturation enable for `MAC.W` / `MAC.L` (SR bit 1).
    pub const S: u32 = 1 << 1;
    /// Divide-step flag Q (SR bit 8).
    pub const Q: u32 = 1 << 8;
    /// Divide-step divisor-sign flag M (SR bit 9).
    pub const M: u32 = 1 << 9;
    /// Combined `M | Q | T` mask (`0x301`) cleared by `DIV0U` and written by `DIV0S`.
    pub const DIV_MASK: u32 = M | Q | T;
    /// Combined `Q | T` mask (`0x101`) written by `DIV1`.
    pub const DIV1_MASK: u32 = Q | T;
}

// ---------------------------------------------------------------------------
// Instruction word field extractors
// ---------------------------------------------------------------------------

/// Destination / first register number `n`, bits 11:8.
#[inline(always)]
#[must_use]
pub const fn rn(word: u16) -> usize {
    ((word >> 8) & 0xF) as usize
}

/// Source / second register number `m`, bits 7:4.
#[inline(always)]
#[must_use]
pub const fn rm(word: u16) -> usize {
    ((word >> 4) & 0xF) as usize
}

/// Zero-extended 4-bit displacement, bits 3:0 (unscaled).
#[inline(always)]
#[must_use]
pub const fn disp4(word: u16) -> u32 {
    (word & 0xF) as u32
}

/// Zero-extended 8-bit immediate or displacement, bits 7:0.
#[inline(always)]
#[must_use]
pub const fn imm8(word: u16) -> u32 {
    (word & 0xFF) as u32
}

/// Sign-extended 8-bit immediate or branch displacement, bits 7:0.
#[inline(always)]
#[must_use]
pub const fn simm8(word: u16) -> i32 {
    word as u8 as i8 as i32
}

/// Sign-extended 12-bit branch displacement (`BRA`, `BSR`), bits 11:0 (unscaled).
#[inline(always)]
#[must_use]
pub const fn simm12(word: u16) -> i32 {
    ((word as i32) << 20) >> 20
}

// ---------------------------------------------------------------------------
// Swap, extract, and extension
// ---------------------------------------------------------------------------

/// `SWAP.B Rm,Rn`: swaps the lower two bytes of `rm`, preserving the upper halfword.
#[inline(always)]
#[must_use]
pub const fn swap_b(rm: u32) -> u32 {
    (rm & 0xFFFF_0000) | ((rm as u16).swap_bytes() as u32)
}

/// `SWAP.W Rm,Rn`: swaps the upper and lower 16-bit halfwords of `rm`.
#[inline(always)]
#[must_use]
pub const fn swap_w(rm: u32) -> u32 {
    rm.rotate_left(16)
}

/// `XTRCT Rm,Rn`: forms `(rm << 16) | (rn >> 16)` (middle 32 bits of `Rm:Rn`).
#[inline(always)]
#[must_use]
pub const fn xtrct(rn: u32, rm: u32) -> u32 {
    (rm << 16) | (rn >> 16)
}

/// `EXTS.B Rm,Rn`: sign-extends the low 8 bits of `rm` to 32 bits.
#[inline(always)]
#[must_use]
pub const fn exts_b(rm: u32) -> u32 {
    rm as u8 as i8 as u32
}

/// `EXTS.W Rm,Rn`: sign-extends the low 16 bits of `rm` to 32 bits.
#[inline(always)]
#[must_use]
pub const fn exts_w(rm: u32) -> u32 {
    rm as u16 as i16 as u32
}

/// `EXTU.B Rm,Rn`: zero-extends the low 8 bits of `rm` to 32 bits.
#[inline(always)]
#[must_use]
pub const fn extu_b(rm: u32) -> u32 {
    rm & 0xFF
}

/// `EXTU.W Rm,Rn`: zero-extends the low 16 bits of `rm` to 32 bits.
#[inline(always)]
#[must_use]
pub const fn extu_w(rm: u32) -> u32 {
    rm & 0xFFFF
}

// ---------------------------------------------------------------------------
// Arithmetic with carry, borrow, overflow, negate, decrement-and-test
// ---------------------------------------------------------------------------

/// `ADDC Rm,Rn`: computes `rn + rm + t`, returning `(sum, carry)`.
#[inline(always)]
#[must_use]
pub const fn addc(rn: u32, rm: u32, t: bool) -> (u32, bool) {
    let sum = (rn as u64) + (rm as u64) + (t as u64);
    (sum as u32, (sum >> 32) != 0)
}

/// `ADDV Rm,Rn`: signed 32-bit `rn + rm`, returning `(sum, overflow)`.
#[inline(always)]
#[must_use]
pub const fn addv(rn: u32, rm: u32) -> (u32, bool) {
    let (sum, overflow) = (rn as i32).overflowing_add(rm as i32);
    (sum as u32, overflow)
}

/// `SUBC Rm,Rn`: computes `rn - rm - t`, returning `(difference, borrow)`.
#[inline(always)]
#[must_use]
pub const fn subc(rn: u32, rm: u32, t: bool) -> (u32, bool) {
    let diff = rn.wrapping_sub(rm).wrapping_sub(t as u32);
    let borrow = (rn as u64) < (rm as u64) + (t as u64);
    (diff, borrow)
}

/// `SUBV Rm,Rn`: signed 32-bit `rn - rm`, returning `(difference, overflow)`.
#[inline(always)]
#[must_use]
pub const fn subv(rn: u32, rm: u32) -> (u32, bool) {
    let (diff, overflow) = (rn as i32).overflowing_sub(rm as i32);
    (diff as u32, overflow)
}

/// `NEG Rm,Rn`: two's-complement negation `0 - rm` (does not affect `T`).
#[inline(always)]
#[must_use]
pub const fn neg(rm: u32) -> u32 {
    rm.wrapping_neg()
}

/// `NEGC Rm,Rn`: computes `0 - rm - t`, returning `(difference, borrow)`.
#[inline(always)]
#[must_use]
pub const fn negc(rm: u32, t: bool) -> (u32, bool) {
    subc(0, rm, t)
}

/// `DT Rn`: decrements `rn` by 1, returning `(rn.wrapping_sub(1), result == 0)`.
#[inline(always)]
#[must_use]
pub const fn dt(rn: u32) -> (u32, bool) {
    (rn.wrapping_sub(1), rn == 1)
}

// ---------------------------------------------------------------------------
// Comparisons, TST, and TAS.B
// ---------------------------------------------------------------------------

/// `CMP/EQ Rm,Rn` (and `CMP/EQ #imm,R0` with sign-extended immediate).
#[inline(always)]
#[must_use]
pub const fn cmp_eq(rn: u32, rm: u32) -> bool {
    rn == rm
}

/// `CMP/HS Rm,Rn`: unsigned `rn >= rm`.
#[inline(always)]
#[must_use]
pub const fn cmp_hs(rn: u32, rm: u32) -> bool {
    rn >= rm
}

/// `CMP/HI Rm,Rn`: unsigned `rn > rm`.
#[inline(always)]
#[must_use]
pub const fn cmp_hi(rn: u32, rm: u32) -> bool {
    rn > rm
}

/// `CMP/GE Rm,Rn`: signed `rn >= rm`.
#[inline(always)]
#[must_use]
pub const fn cmp_ge(rn: u32, rm: u32) -> bool {
    (rn as i32) >= (rm as i32)
}

/// `CMP/GT Rm,Rn`: signed `rn > rm`.
#[inline(always)]
#[must_use]
pub const fn cmp_gt(rn: u32, rm: u32) -> bool {
    (rn as i32) > (rm as i32)
}

/// `CMP/PZ Rn`: signed `rn >= 0`.
#[inline(always)]
#[must_use]
pub const fn cmp_pz(rn: u32) -> bool {
    (rn as i32) >= 0
}

/// `CMP/PL Rn`: signed `rn > 0`.
#[inline(always)]
#[must_use]
pub const fn cmp_pl(rn: u32) -> bool {
    (rn as i32) > 0
}

/// `CMP/STR Rm,Rn`: true if any corresponding byte pair of `rn` and `rm` is equal.
#[inline(always)]
#[must_use]
pub const fn cmp_str(rn: u32, rm: u32) -> bool {
    let diff = rn ^ rm;
    (diff.wrapping_sub(0x0101_0101) & !diff & 0x8080_8080) != 0
}

/// `TST Rm,Rn` / `TST #imm,R0` / `TST.B #imm,@(R0,GBR)`: true iff `(lhs & rhs) == 0`.
#[inline(always)]
#[must_use]
pub const fn tst(lhs: u32, rhs: u32) -> bool {
    (lhs & rhs) == 0
}

/// `TAS.B @Rn`: returns `(byte | 0x80, byte == 0)`.
#[inline(always)]
#[must_use]
pub const fn tas_byte(byte: u8) -> (u8, bool) {
    (byte | 0x80, byte == 0)
}

// ---------------------------------------------------------------------------
// Fixed shifts and rotates (shared SH-2 / SH-4 subset)
// ---------------------------------------------------------------------------

/// `SHLL Rn`: logical left shift by 1, returning `(rn << 1, old_msb)`.
#[inline(always)]
#[must_use]
pub const fn shll(rn: u32) -> (u32, bool) {
    (rn << 1, (rn >> 31) != 0)
}

/// `SHAL Rn`: arithmetic left shift by 1 (identical to [`shll`]).
#[inline(always)]
#[must_use]
pub const fn shal(rn: u32) -> (u32, bool) {
    shll(rn)
}

/// `SHLR Rn`: logical right shift by 1, returning `(rn >> 1, old_lsb)`.
#[inline(always)]
#[must_use]
pub const fn shlr(rn: u32) -> (u32, bool) {
    (rn >> 1, (rn & 1) != 0)
}

/// `SHAR Rn`: arithmetic right shift by 1, returning `((rn as i32) >> 1, old_lsb)`.
#[inline(always)]
#[must_use]
pub const fn shar(rn: u32) -> (u32, bool) {
    (((rn as i32) >> 1) as u32, (rn & 1) != 0)
}

/// `ROTL Rn`: rotate left by 1, returning `(rn.rotate_left(1), old_msb)`.
#[inline(always)]
#[must_use]
pub const fn rotl(rn: u32) -> (u32, bool) {
    (rn.rotate_left(1), (rn >> 31) != 0)
}

/// `ROTR Rn`: rotate right by 1, returning `(rn.rotate_right(1), old_lsb)`.
#[inline(always)]
#[must_use]
pub const fn rotr(rn: u32) -> (u32, bool) {
    (rn.rotate_right(1), (rn & 1) != 0)
}

/// `ROTCL Rn`: rotate left by 1 through `T`, returning `((rn << 1) | t, old_msb)`.
#[inline(always)]
#[must_use]
pub const fn rotcl(rn: u32, t: bool) -> (u32, bool) {
    ((rn << 1) | (t as u32), (rn >> 31) != 0)
}

/// `ROTCR Rn`: rotate right by 1 through `T`, returning `((rn >> 1) | (t << 31), old_lsb)`.
#[inline(always)]
#[must_use]
pub const fn rotcr(rn: u32, t: bool) -> (u32, bool) {
    ((rn >> 1) | ((t as u32) << 31), (rn & 1) != 0)
}

/// `SHLL2 Rn`: logical left shift by 2 (`T` unchanged).
#[inline(always)]
#[must_use]
pub const fn shll2(rn: u32) -> u32 {
    rn << 2
}

/// `SHLL8 Rn`: logical left shift by 8 (`T` unchanged).
#[inline(always)]
#[must_use]
pub const fn shll8(rn: u32) -> u32 {
    rn << 8
}

/// `SHLL16 Rn`: logical left shift by 16 (`T` unchanged).
#[inline(always)]
#[must_use]
pub const fn shll16(rn: u32) -> u32 {
    rn << 16
}

/// `SHLR2 Rn`: logical right shift by 2 (`T` unchanged).
#[inline(always)]
#[must_use]
pub const fn shlr2(rn: u32) -> u32 {
    rn >> 2
}

/// `SHLR8 Rn`: logical right shift by 8 (`T` unchanged).
#[inline(always)]
#[must_use]
pub const fn shlr8(rn: u32) -> u32 {
    rn >> 8
}

/// `SHLR16 Rn`: logical right shift by 16 (`T` unchanged).
#[inline(always)]
#[must_use]
pub const fn shlr16(rn: u32) -> u32 {
    rn >> 16
}

// ---------------------------------------------------------------------------
// Division step (DIV0U, DIV0S, DIV1)
// ---------------------------------------------------------------------------

/// `DIV0U`: clears `SR.M`, `SR.Q`, and `SR.T`, preserving all other `SR` bits.
#[inline(always)]
#[must_use]
pub const fn div0u(sr: u32) -> u32 {
    sr & !sr::DIV_MASK
}

/// `DIV0S Rm,Rn`: sets `Q = msb(rn)`, `M = msb(rm)`, and `T = Q ^ M`,
/// preserving all other `SR` bits.
#[inline(always)]
#[must_use]
pub const fn div0s(rn: u32, rm: u32, sr: u32) -> u32 {
    (sr & !sr::DIV_MASK) | ((rn >> 31) << 8) | ((rm >> 31) << 9) | ((rn ^ rm) >> 31)
}

/// Core `DIV1` arithmetic step given `old_msb = rn >> 31`, the pre-shifted
/// dividend `shifted = (rn << 1) | (sr & SR_T)`, the `divisor`, and `sr`.
///
/// Returns `(new_rn, new_sr)` with only `SR.Q` and `SR.T` updated.
///
/// Separating `shifted` and `divisor` lets `top-sh7604` preserve the SH-2
/// §6.19 aliasing rule (when `m == n`, `divisor` is the post-shift `Rn`) while
/// `top-sh7750` uses [`div1`] (which passes the pre-shift `Rm`).
#[inline(always)]
#[must_use]
pub const fn div1_step(old_msb: u32, shifted: u32, divisor: u32, sr: u32) -> (u32, u32) {
    let mode = (sr >> 9) & 1;
    let subtract = ((sr >> 8) & 1) == mode;
    let (result, event) = if subtract {
        shifted.overflowing_sub(divisor)
    } else {
        shifted.overflowing_add(divisor)
    };
    let q = (old_msb & 1) ^ (event as u32) ^ mode;
    let new_sr = (sr & !sr::DIV1_MASK) | (q << 8) | ((q == mode) as u32);
    (result, new_sr)
}

/// `DIV1 Rm,Rn` with pre-shift divisor `rm` (SH-4 semantics, and SH-2 whenever
/// `m != n`). Returns `(new_rn, new_sr)`.
#[inline(always)]
#[must_use]
pub const fn div1(rn: u32, rm: u32, sr: u32) -> (u32, u32) {
    div1_step(rn >> 31, (rn << 1) | (sr & sr::T), rm, sr)
}

// ---------------------------------------------------------------------------
// Multiply and multiply-accumulate
// ---------------------------------------------------------------------------

/// `MULU.W Rm,Rn`: unsigned 16×16 → 32-bit product written to `MACL`.
#[inline(always)]
#[must_use]
pub const fn mulu_w(rn: u32, rm: u32) -> u32 {
    (rn & 0xFFFF) * (rm & 0xFFFF)
}

/// `MULS.W Rm,Rn`: signed 16×16 → 32-bit product written to `MACL`.
#[inline(always)]
#[must_use]
pub const fn muls_w(rn: u32, rm: u32) -> u32 {
    ((rn as i16 as i32) * (rm as i16 as i32)) as u32
}

/// `MUL.L Rm,Rn`: low 32 bits of `rn * rm` written to `MACL`.
#[inline(always)]
#[must_use]
pub const fn mul_l(rn: u32, rm: u32) -> u32 {
    rn.wrapping_mul(rm)
}

/// `DMULU.L Rm,Rn`: unsigned 32×32 → 64-bit product, returning `(mach, macl)`.
#[inline(always)]
#[must_use]
pub const fn dmulu_l(rn: u32, rm: u32) -> (u32, u32) {
    let prod = (rn as u64) * (rm as u64);
    ((prod >> 32) as u32, prod as u32)
}

/// `DMULS.L Rm,Rn`: signed 32×32 → 64-bit product, returning `(mach, macl)`.
#[inline(always)]
#[must_use]
pub const fn dmuls_l(rn: u32, rm: u32) -> (u32, u32) {
    let prod = ((rn as i32 as i64) * (rm as i32 as i64)) as u64;
    ((prod >> 32) as u32, prod as u32)
}

/// `MAC.W @Rm+,@Rn+` with `SR.S = 0`: signed 16×16 product added to 64-bit
/// `MACH:MACL` modulo `2^64`, returning `(new_mach, new_macl)`.
#[inline(always)]
#[must_use]
pub const fn mac_w_unsat(mac_hi: u32, mac_lo: u32, left: u32, right: u32) -> (u32, u32) {
    let prod = (left as i16 as i64) * (right as i16 as i64);
    let acc = (((mac_hi as u64) << 32) | (mac_lo as u64)) as i64;
    let sum = acc.wrapping_add(prod);
    ((sum >> 32) as u32, sum as u32)
}

/// `MAC.W @Rm+,@Rn+` with `SR.S = 1`: signed 16×16 product added to signed
/// 32-bit `macl` with clamping to `[i32::MIN, i32::MAX]`.
///
/// Returns `(clamped_macl, overflowed)`. Callers decide whether `overflowed`
/// sets `MACH` bit 0 (SH-2 hypothesis U-0182 vs SH-4 U-5206).
#[inline(always)]
#[must_use]
pub const fn mac_w_sat(macl: u32, left: u32, right: u32) -> (u32, bool) {
    let prod = (left as i16 as i64) * (right as i16 as i64);
    let sum = (macl as i32 as i64) + prod;
    let min = i32::MIN as i64;
    let max = i32::MAX as i64;
    if sum < min {
        (i32::MIN as u32, true)
    } else if sum > max {
        (i32::MAX as u32, true)
    } else {
        (sum as u32, false)
    }
}

/// `MAC.L @Rm+,@Rn+` with `SR.S = 0`: signed 32×32 product added to 64-bit
/// `MACH:MACL` modulo `2^64`, returning `(new_mach, new_macl)`.
#[inline(always)]
#[must_use]
pub const fn mac_l_unsat(mac_hi: u32, mac_lo: u32, left: u32, right: u32) -> (u32, u32) {
    let prod = (left as i32 as i64) * (right as i32 as i64);
    let acc = (((mac_hi as u64) << 32) | (mac_lo as u64)) as i64;
    let sum = acc.wrapping_add(prod);
    ((sum >> 32) as u32, sum as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDGE_U32: [u32; 12] = [
        0,
        1,
        2,
        0x7F,
        0x80,
        0x7FFF,
        0x8000,
        0xFFFF,
        0x7FFF_FFFF,
        0x8000_0000,
        0x8000_0001,
        0xFFFF_FFFF,
    ];

    #[test]
    fn instruction_field_extractors() {
        assert_eq!(rn(0x3A5E), 0xA);
        assert_eq!(rm(0x3A5E), 0x5);
        assert_eq!(disp4(0x3A5E), 0xE);
        assert_eq!(imm8(0xE1FF), 0xFF);
        assert_eq!(simm8(0xE17F), 127);
        assert_eq!(simm8(0xE180), -128);
        assert_eq!(simm8(0xE1FF), -1);
        assert_eq!(simm12(0xA7FF), 2047);
        assert_eq!(simm12(0xA800), -2048);
        assert_eq!(simm12(0xAFFF), -1);
        assert_eq!(simm12(0xA000), 0);
    }

    #[test]
    fn swap_xtrct_and_extend_edges() {
        assert_eq!(swap_b(0x1234_5678), 0x1234_7856);
        assert_eq!(swap_b(0xFF34_5678), 0xFF34_7856);
        assert_eq!(swap_b(0x0000_00FF), 0x0000_FF00);
        assert_eq!(swap_w(0x1234_5678), 0x5678_1234);
        assert_eq!(swap_w(0x0000_FFFF), 0xFFFF_0000);
        assert_eq!(xtrct(0x1234_5678, 0x9ABC_DEF0), 0xDEF0_1234);
        assert_eq!(xtrct(0xFFFF_0000, 0x0000_AAAA), 0xAAAA_FFFF);

        assert_eq!(exts_b(0x0000_007F), 0x0000_007F);
        assert_eq!(exts_b(0x0000_0080), 0xFFFF_FF80);
        assert_eq!(exts_b(0x1234_56FF), 0xFFFF_FFFF);
        assert_eq!(exts_w(0x0000_7FFF), 0x0000_7FFF);
        assert_eq!(exts_w(0x0000_8000), 0xFFFF_8000);
        assert_eq!(exts_w(0xDEAD_FFFF), 0xFFFF_FFFF);
        assert_eq!(extu_b(0xFFFF_FF80), 0x0000_0080);
        assert_eq!(extu_w(0xFFFF_8000), 0x0000_8000);
    }

    #[test]
    fn addc_subc_negc_exhaustive_edges() {
        for &a in &EDGE_U32 {
            for &b in &EDGE_U32 {
                for t in [false, true] {
                    // ADDC matches overflowing_add chain.
                    let (p, c1) = a.overflowing_add(b);
                    let (s, c2) = p.overflowing_add(u32::from(t));
                    assert_eq!(addc(a, b, t), (s, c1 | c2), "addc({a:#x}, {b:#x}, {t})");

                    // SUBC matches overflowing_sub chain.
                    let (p, b1) = a.overflowing_sub(b);
                    let (d, b2) = p.overflowing_sub(u32::from(t));
                    assert_eq!(subc(a, b, t), (d, b1 | b2), "subc({a:#x}, {b:#x}, {t})");
                }
            }
            for t in [false, true] {
                assert_eq!(negc(a, t), subc(0, a, t), "negc({a:#x}, {t})");
            }
            assert_eq!(neg(a), 0_u32.wrapping_sub(a));
        }

        // Canonical corner cases.
        assert_eq!(addc(u32::MAX, 0, true), (0, true));
        assert_eq!(addc(u32::MAX, u32::MAX, true), (u32::MAX, true));
        assert_eq!(addc(u32::MAX, u32::MAX, false), (u32::MAX - 1, true));
        assert_eq!(subc(0, 0, true), (u32::MAX, true));
        assert_eq!(subc(0, 0, false), (0, false));
        assert_eq!(subc(0, u32::MAX, true), (0, true));
        assert_eq!(subc(u32::MAX, u32::MAX, true), (u32::MAX, true));
        assert_eq!(negc(0, false), (0, false));
        assert_eq!(negc(0, true), (u32::MAX, true));
        assert_eq!(negc(u32::MAX, true), (0, true));
        assert_eq!(neg(i32::MIN as u32), i32::MIN as u32);
    }

    #[test]
    fn addv_subv_dt_edges() {
        let min = i32::MIN as u32;
        let max = i32::MAX as u32;
        assert_eq!(addv(max, 1), (min, true));
        assert_eq!(addv(max, max), (0xFFFF_FFFE, true));
        assert_eq!(addv(min, min), (0, true));
        assert_eq!(addv(min, max), (u32::MAX, false));
        assert_eq!(addv(u32::MAX, 1), (0, false));

        assert_eq!(subv(min, 1), (max, true));
        assert_eq!(subv(max, u32::MAX), (min, true));
        assert_eq!(subv(min, max), (1, true));
        assert_eq!(subv(min, min), (0, false));
        assert_eq!(subv(0, min), (min, true));

        assert_eq!(dt(1), (0, true));
        assert_eq!(dt(0), (u32::MAX, false));
        assert_eq!(dt(2), (1, false));
        assert_eq!(dt(min), (max, false));
    }

    #[test]
    fn comparisons_tst_and_tas() {
        let min = i32::MIN as u32;
        let max = i32::MAX as u32;
        assert!(cmp_eq(min, min) && !cmp_eq(min, max));
        assert!(cmp_hs(min, 1) && !cmp_hs(1, min) && cmp_hs(1, 1));
        assert!(cmp_hi(min, 1) && !cmp_hi(1, 1));
        assert!(!cmp_ge(min, 1) && cmp_ge(1, min) && cmp_ge(min, min));
        assert!(!cmp_gt(min, 1) && cmp_gt(1, min) && !cmp_gt(max, max));
        assert!(cmp_pz(0) && cmp_pz(max) && !cmp_pz(min) && !cmp_pz(u32::MAX));
        assert!(!cmp_pl(0) && cmp_pl(1) && cmp_pl(max) && !cmp_pl(min));

        // CMP/STR: verify SWAR against byte-by-byte equality across all byte lanes
        // including adjacent 0x01 / 0x00 / 0x80 / 0xFF patterns that stress borrows.
        let patterns: [u32; 16] = [
            0x0000_0000,
            0x0101_0101,
            0x0001_0001,
            0x0100_0100,
            0x8080_8080,
            0x7F7F_7F7F,
            0xFFFF_FFFF,
            0x1122_3344,
            0x11AA_BBCC,
            0xAA22_BBCC,
            0xAABB_33CC,
            0xAABB_CC44,
            0x2211_4433,
            0x0102_0304,
            0x0002_0304,
            0x0201_0403,
        ];
        for &a in &patterns {
            for &b in &patterns {
                let expected = a
                    .to_be_bytes()
                    .iter()
                    .zip(b.to_be_bytes())
                    .any(|(l, r)| *l == r);
                assert_eq!(cmp_str(a, b), expected, "cmp_str({a:#010x}, {b:#010x})");
            }
        }

        assert!(tst(0xF0F0_F0F0, 0x0F0F_0F0F));
        assert!(!tst(0x8000_0000, 0x8000_0000));
        assert_eq!(tas_byte(0x00), (0x80, true));
        assert_eq!(tas_byte(0x01), (0x81, false));
        assert_eq!(tas_byte(0x80), (0x80, false));
        assert_eq!(tas_byte(0xFF), (0xFF, false));
    }

    #[test]
    fn shifts_and_rotates() {
        assert_eq!(shll(0x8000_0001), (2, true));
        assert_eq!(shll(0x4000_0001), (0x8000_0002, false));
        assert_eq!(shal(0x8000_0001), shll(0x8000_0001));

        assert_eq!(shlr(0x8000_0001), (0x4000_0000, true));
        assert_eq!(shlr(0x8000_0002), (0x4000_0001, false));

        assert_eq!(shar(0x8000_0001), (0xC000_0000, true));
        assert_eq!(shar(0x8000_0000), (0xC000_0000, false));
        assert_eq!(shar(0x7FFF_FFFF), (0x3FFF_FFFF, true));
        assert_eq!(shar(0xFFFF_FFFF), (0xFFFF_FFFF, true));

        assert_eq!(rotl(0x8000_0000), (1, true));
        assert_eq!(rotl(0x4000_0000), (0x8000_0000, false));
        assert_eq!(rotr(0x0000_0001), (0x8000_0000, true));
        assert_eq!(rotr(0x0000_0002), (0x0000_0001, false));

        assert_eq!(rotcl(0x8000_0000, true), (1, true));
        assert_eq!(rotcl(0x8000_0000, false), (0, true));
        assert_eq!(rotcl(0x0000_0000, true), (1, false));

        assert_eq!(rotcr(0x0000_0002, true), (0x8000_0001, false));
        assert_eq!(rotcr(0x0000_0001, true), (0x8000_0000, true));
        assert_eq!(rotcr(0x0000_0001, false), (0, true));

        assert_eq!(shll2(0x1234_5678), 0x48D1_59E0);
        assert_eq!(shll8(0x1234_5678), 0x3456_7800);
        assert_eq!(shll16(0x1234_5678), 0x5678_0000);
        assert_eq!(shlr2(0x8000_0004), 0x2000_0001);
        assert_eq!(shlr8(0x8012_3456), 0x0080_1234);
        assert_eq!(shlr16(0x8012_3456), 0x0000_8012);
    }

    #[test]
    fn div0u_div0s_and_div1_all_flag_combinations() {
        // Preserve unrelated SR bits (e.g. IMASK = 0xF, S = 1, MD/RB/BL on SH-4).
        let base_sr = 0x7000_00F2;
        assert_eq!(div0u(base_sr | sr::DIV_MASK), base_sr);

        // All 4 sign combinations for DIV0S.
        assert_eq!(div0s(0x0000_0001, 0x0000_0001, base_sr), base_sr);
        assert_eq!(
            div0s(0x8000_0000, 0x0000_0001, base_sr),
            base_sr | sr::Q | sr::T
        );
        assert_eq!(
            div0s(0x0000_0001, 0x8000_0000, base_sr),
            base_sr | sr::M | sr::T
        );
        assert_eq!(
            div0s(0x8000_0000, 0x8000_0000, base_sr),
            base_sr | sr::Q | sr::M
        );

        // Canonical manual cases:
        // 1. DIV0U then DIV1 with Rn=0, Rm=1 -> Rn=0xFFFFFFFF, Q=1, T=0.
        assert_eq!(div1(0, 1, base_sr), (u32::MAX, base_sr | sr::Q));
        // 2. SH-4 pre-shift alias: DIV1 R1,R1 with R1=0x4000_0000, Q=M=0, T=1.
        assert_eq!(
            div1(0x4000_0000, 0x4000_0000, base_sr | sr::T),
            (0x4000_0001, base_sr | sr::T)
        );
        // 3. SH-2 post-shift alias: DIV1 R1,R1 with R1=0x8000_0001, Q=M=0, T=0.
        let rn_val = 0x8000_0001_u32;
        let shifted = rn_val << 1;
        assert_eq!(
            div1_step(rn_val >> 31, shifted, shifted, base_sr),
            (0, base_sr | sr::Q)
        );

        // Exhaustive check of all 16 (old_msb, Q, M, T) combinations against the
        // manual truth table.
        for old_msb in [0_u32, 1] {
            for q_in in [false, true] {
                for m_in in [false, true] {
                    for t_in in [false, true] {
                        let sr_in = base_sr
                            | (u32::from(q_in) << 8)
                            | (u32::from(m_in) << 9)
                            | u32::from(t_in);
                        let dividend = (old_msb << 31) | 0x1234_5678;
                        let divisor = 0x9ABC_DEF0;
                        let (res, sr_out) = div1(dividend, divisor, sr_in);

                        let shifted = (dividend << 1) | u32::from(t_in);
                        let (exp_res, event) = if q_in == m_in {
                            shifted.overflowing_sub(divisor)
                        } else {
                            shifted.overflowing_add(divisor)
                        };
                        let exp_q = (old_msb != 0) ^ event ^ m_in;
                        let exp_t = exp_q == m_in;
                        let exp_sr =
                            (sr_in & !sr::DIV1_MASK) | (u32::from(exp_q) << 8) | u32::from(exp_t);
                        assert_eq!((res, sr_out), (exp_res, exp_sr));
                    }
                }
            }
        }
    }

    #[test]
    fn multiply_and_mac_edges() {
        assert_eq!(mulu_w(0xDEAD_FFFF, 0xBEEF_FFFF), 0xFFFE_0001);
        assert_eq!(mulu_w(0xFFFF_0000, 0xFFFF_FFFF), 0);

        assert_eq!(muls_w(0xDEAD_8000, 0xBEEF_8000), 0x4000_0000);
        assert_eq!(muls_w(0x0000_FFFF, 0x0000_0002), 0xFFFF_FFFE);

        assert_eq!(mul_l(u32::MAX, u32::MAX), 1);
        assert_eq!(mul_l(0x1234_5678, 0x9ABC_DEF0), 0x242D_2080);

        assert_eq!(dmulu_l(u32::MAX, u32::MAX), (0xFFFF_FFFE, 1));
        assert_eq!(dmulu_l(u32::MAX, 2), (1, 0xFFFF_FFFE));

        assert_eq!(dmuls_l(u32::MAX, 2), (0xFFFF_FFFF, 0xFFFF_FFFE));
        assert_eq!(
            dmuls_l(i32::MIN as u32, i32::MIN as u32),
            (0x4000_0000, 0x0000_0000)
        );
        assert_eq!(
            dmuls_l(i32::MAX as u32, i32::MIN as u32),
            (0xC000_0000, 0x8000_0000)
        );

        // MAC.W unsaturated (S = 0): 64-bit wrapping accumulate.
        assert_eq!(mac_w_unsat(0xFFFF_FFFF, 0xFFFF_FFFF, 1, 1), (0, 0));
        assert_eq!(mac_w_unsat(0, 0, 0xFFFF, 2), (0xFFFF_FFFF, 0xFFFF_FFFE));
        assert_eq!(
            mac_w_unsat(0x7FFF_FFFF, 0xFFFF_FFFF, 0x8000, 0x8000),
            (0x8000_0000, 0x3FFF_FFFF)
        );

        // MAC.W saturated (S = 1): 32-bit clamping with overflow signal.
        assert_eq!(mac_w_sat(0x7FFF_FFFF, 2, 1), (0x7FFF_FFFF, true));
        assert_eq!(mac_w_sat(0x7FFF_FFFF, 0, 5), (0x7FFF_FFFF, false));
        assert_eq!(mac_w_sat(0x8000_0000, 0xFFFF, 1), (0x8000_0000, true));
        assert_eq!(mac_w_sat(0x8000_0000, 0, 1), (0x8000_0000, false));
        assert_eq!(mac_w_sat(0x7FFF_FFFE, 1, 1), (0x7FFF_FFFF, false));
        assert_eq!(mac_w_sat(0x7FFF_FFFE, 2, 1), (0x7FFF_FFFF, true));
        assert_eq!(mac_w_sat(0x8000_0001, 0xFFFF, 1), (0x8000_0000, false));
        assert_eq!(mac_w_sat(0x8000_0001, 0xFFFE, 1), (0x8000_0000, true));
        // Largest positive product (-32768 * -32768 = +2^30) from 0x4000_0000 overflows.
        assert_eq!(mac_w_sat(0x4000_0000, 0x8000, 0x8000), (0x7FFF_FFFF, true));
        // Largest positive product from 0x3FFF_FFFF hits exact i32::MAX without overflow.
        assert_eq!(mac_w_sat(0x3FFF_FFFF, 0x8000, 0x8000), (0x7FFF_FFFF, false));

        // MAC.L unsaturated (S = 0): 64-bit wrapping accumulate.
        assert_eq!(mac_l_unsat(0xFFFF_FFFF, 0xFFFF_FFFF, 1, 1), (0, 0));
        assert_eq!(
            mac_l_unsat(0, 0, i32::MIN as u32, i32::MIN as u32),
            (0x4000_0000, 0)
        );
        assert_eq!(
            mac_l_unsat(0xFFFF_FFFF, 0xFFFF_FFFF, u32::MAX, 2),
            (0xFFFF_FFFF, 0xFFFF_FFFD)
        );
    }
}

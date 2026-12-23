// SPDX-License-Identifier: MPL-2.0
//! Saturating arithmetic (`QADD`, `QSUB`, `QDADD`, `QDSUB`, `SSAT`, `USAT` and their 16-bit
//! forms). Manual part A, chapter A4, the pseudo-code functions `SignedSat`, `UnsignedSat`
//! and `SignedDoesSat`.
//!
//! Every function returns the result and whether saturation happened; the caller ORs the
//! second value into the sticky Q flag (crate header, quirk 1).

/// Clamp `value` to a signed field of `bits` bits (1..=32).
#[must_use]
pub const fn signed_sat(value: i64, bits: u32) -> (i32, bool) {
    let max = (1_i64 << (bits - 1)) - 1;
    let min = -(1_i64 << (bits - 1));
    if value > max {
        (max as i32, true)
    } else if value < min {
        (min as i32, true)
    } else {
        (value as i32, false)
    }
}

/// Clamp `value` to an unsigned field of `bits` bits (0..=31): the range `0..2^bits - 1`.
#[must_use]
pub const fn unsigned_sat(value: i64, bits: u32) -> (u32, bool) {
    let max = (1_i64 << bits) - 1;
    if value > max {
        (max as u32, true)
    } else if value < 0 {
        (0, true)
    } else {
        (value as u32, false)
    }
}

/// `QADD`: `Rd = SignedSat(Rm + Rn, 32)`.
#[must_use]
pub const fn qadd(rm: u32, rn: u32) -> (u32, bool) {
    let (r, q) = signed_sat(rm as i32 as i64 + rn as i32 as i64, 32);
    (r as u32, q)
}

/// `QSUB`: `Rd = SignedSat(Rm - Rn, 32)`.
#[must_use]
pub const fn qsub(rm: u32, rn: u32) -> (u32, bool) {
    let (r, q) = signed_sat(rm as i32 as i64 - rn as i32 as i64, 32);
    (r as u32, q)
}

/// `QDADD`: `Rd = SignedSat(Rm + SignedSat(Rn * 2, 32), 32)` (quirk 4).
#[must_use]
pub const fn qdadd(rm: u32, rn: u32) -> (u32, bool) {
    let (doubled, q1) = signed_sat(rn as i32 as i64 * 2, 32);
    let (r, q2) = signed_sat(rm as i32 as i64 + doubled as i64, 32);
    (r as u32, q1 || q2)
}

/// `QDSUB`: `Rd = SignedSat(Rm - SignedSat(Rn * 2, 32), 32)` (quirk 4).
#[must_use]
pub const fn qdsub(rm: u32, rn: u32) -> (u32, bool) {
    let (doubled, q1) = signed_sat(rn as i32 as i64 * 2, 32);
    let (r, q2) = signed_sat(rm as i32 as i64 - doubled as i64, 32);
    (r as u32, q1 || q2)
}

/// The shifted operand of `SSAT` and `USAT`: `LSL #imm` when `asr` is false, `ASR #imm`
/// otherwise, where an arithmetic amount of 0 means 32 (quirk 6).
#[must_use]
pub const fn sat_operand(rm: u32, asr: bool, imm: u32) -> i32 {
    if asr {
        let amount = if imm == 0 { 31 } else { imm };
        // ASR #32 equals ASR #31 for a 32-bit value: every bit becomes the sign.
        (rm as i32) >> amount
    } else {
        (rm << imm) as i32
    }
}

/// `SSAT`: saturate the shifted operand to `sat_imm + 1` signed bits (`sat_imm` is the
/// 5-bit field of the instruction).
#[must_use]
pub const fn ssat(operand: i32, sat_imm: u32) -> (u32, bool) {
    let (r, q) = signed_sat(operand as i64, sat_imm + 1);
    (r as u32, q)
}

/// `USAT`: saturate the shifted operand to `sat_imm` unsigned bits.
#[must_use]
pub const fn usat(operand: i32, sat_imm: u32) -> (u32, bool) {
    unsigned_sat(operand as i64, sat_imm)
}

/// `SSAT16`: both halfwords of `rm` saturated to `sat_imm + 1` signed bits (`sat_imm` is the
/// 4-bit field).
#[must_use]
pub const fn ssat16(rm: u32, sat_imm: u32) -> (u32, bool) {
    let (lo, q1) = signed_sat(rm as u16 as i16 as i64, sat_imm + 1);
    let (hi, q2) = signed_sat((rm >> 16) as u16 as i16 as i64, sat_imm + 1);
    (
        ((hi as u32 & 0xFFFF) << 16) | (lo as u32 & 0xFFFF),
        q1 || q2,
    )
}

/// `USAT16`: both halfwords of `rm`, read as signed, saturated to `sat_imm` unsigned bits.
#[must_use]
pub const fn usat16(rm: u32, sat_imm: u32) -> (u32, bool) {
    let (lo, q1) = unsigned_sat(rm as u16 as i16 as i64, sat_imm);
    let (hi, q2) = unsigned_sat((rm >> 16) as u16 as i16 as i64, sat_imm);
    (((hi & 0xFFFF) << 16) | (lo & 0xFFFF), q1 || q2)
}

// SPDX-License-Identifier: MPL-2.0
//! Pure arithmetic helpers of the integer core: shifter, add with carry, modified immediates,
//! saturation and condition codes. Everything here follows the pseudo-code of the Arm manuals
//! (references 2 and 5 of the header) and has no state.

/// The N flag of `APSR`.
pub const N: u32 = 1 << 31;
/// The Z flag.
pub const Z: u32 = 1 << 30;
/// The C flag.
pub const C: u32 = 1 << 29;
/// The V flag.
pub const V: u32 = 1 << 28;
/// The sticky Q flag.
pub const Q: u32 = 1 << 27;

/// The shift kinds of the shifter. `Rrx` is rotate right by one through the carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    Lsl,
    Lsr,
    Asr,
    Ror,
    Rrx,
}

/// Shifts `value` by `amount` (already reduced as the instruction needs: 0..=255) and returns the
/// result and the carry out. `carry_in` is returned unchanged by a zero amount.
#[must_use]
pub fn shift_c(value: u32, kind: Shift, amount: u32, carry_in: bool) -> (u32, bool) {
    match kind {
        Shift::Lsl => match amount {
            0 => (value, carry_in),
            1..=31 => (value << amount, (value >> (32 - amount)) & 1 != 0),
            32 => (0, value & 1 != 0),
            _ => (0, false),
        },
        Shift::Lsr => match amount {
            0 => (value, carry_in),
            1..=31 => (value >> amount, (value >> (amount - 1)) & 1 != 0),
            32 => (0, value >> 31 != 0),
            _ => (0, false),
        },
        Shift::Asr => match amount {
            0 => (value, carry_in),
            1..=31 => (
                ((value as i32) >> amount) as u32,
                (value >> (amount - 1)) & 1 != 0,
            ),
            _ => {
                let fill = ((value as i32) >> 31) as u32;
                (fill, fill & 1 != 0)
            }
        },
        Shift::Ror => {
            if amount == 0 {
                (value, carry_in)
            } else {
                let rotated = value.rotate_right(amount & 31);
                (rotated, rotated >> 31 != 0)
            }
        }
        Shift::Rrx => ((u32::from(carry_in) << 31) | (value >> 1), value & 1 != 0),
    }
}

/// Decodes the type and imm5 of an immediate shift (`DecodeImmShift`): LSR and ASR by 0 mean 32,
/// ROR by 0 means RRX.
#[must_use]
pub fn decode_imm_shift(kind: u32, imm5: u32) -> (Shift, u32) {
    match kind & 3 {
        0 => (Shift::Lsl, imm5),
        1 => (Shift::Lsr, if imm5 == 0 { 32 } else { imm5 }),
        2 => (Shift::Asr, if imm5 == 0 { 32 } else { imm5 }),
        _ => {
            if imm5 == 0 {
                (Shift::Rrx, 1)
            } else {
                (Shift::Ror, imm5)
            }
        }
    }
}

/// `AddWithCarry`: returns the 32-bit sum, the carry out and the signed overflow.
#[must_use]
pub fn add_with_carry(x: u32, y: u32, carry_in: bool) -> (u32, bool, bool) {
    let unsigned = u64::from(x) + u64::from(y) + u64::from(carry_in);
    let signed = i64::from(x as i32) + i64::from(y as i32) + i64::from(carry_in);
    let result = unsigned as u32;
    (
        result,
        u64::from(result) != unsigned,
        i64::from(result as i32) != signed,
    )
}

/// `ThumbExpandImm_C` for the 12-bit modified immediate. `None` is the unpredictable encoding
/// (a replicated pattern with a zero byte), which the core reports as undefined.
#[must_use]
pub fn thumb_expand_imm_c(imm12: u32, carry_in: bool) -> Option<(u32, bool)> {
    let byte = imm12 & 0xFF;
    if imm12 >> 10 & 3 == 0 {
        let value = match imm12 >> 8 & 3 {
            0 => byte,
            pattern => {
                if byte == 0 {
                    return None;
                }
                match pattern {
                    1 => byte << 16 | byte,
                    2 => byte << 24 | byte << 8,
                    _ => byte << 24 | byte << 16 | byte << 8 | byte,
                }
            }
        };
        Some((value, carry_in))
    } else {
        let unrotated = 0x80 | (imm12 & 0x7F);
        let rotated = unrotated.rotate_right(imm12 >> 7 & 0x1F);
        Some((rotated, rotated >> 31 != 0))
    }
}

/// `SignedSatQ`: saturates `value` to `bits` signed bits (1..=32). Returns the result and
/// whether it saturated.
#[must_use]
pub fn sat_signed(value: i32, bits: u32) -> (u32, bool) {
    let max = if bits >= 32 {
        i64::from(i32::MAX)
    } else {
        (1i64 << (bits - 1)) - 1
    };
    let min = -max - 1;
    let v = i64::from(value);
    if v > max {
        (max as u32, true)
    } else if v < min {
        (min as u32, true)
    } else {
        (value as u32, false)
    }
}

/// `UnsignedSatQ`: saturates the signed `value` to `bits` unsigned bits (0..=31). Returns the
/// result and whether it saturated.
#[must_use]
pub fn sat_unsigned(value: i32, bits: u32) -> (u32, bool) {
    let max = (1i64 << bits) - 1;
    let v = i64::from(value);
    if v > max {
        (max as u32, true)
    } else if v < 0 {
        (0, true)
    } else {
        (value as u32, false)
    }
}

/// `ConditionPassed` for the condition code `cond` against the flags in `apsr`.
#[must_use]
pub fn cond_passed(cond: u32, apsr: u32) -> bool {
    let n = apsr & N != 0;
    let z = apsr & Z != 0;
    let c = apsr & C != 0;
    let v = apsr & V != 0;
    match cond & 15 {
        0 => z,
        1 => !z,
        2 => c,
        3 => !c,
        4 => n,
        5 => !n,
        6 => v,
        7 => !v,
        8 => c && !z,
        9 => !c || z,
        10 => n == v,
        11 => n != v,
        12 => !z && n == v,
        13 => z || n != v,
        _ => true,
    }
}

/// A mask of `width` low bits (1..=32).
#[must_use]
pub fn low_mask(width: u32) -> u32 {
    if width >= 32 {
        u32::MAX
    } else {
        (1u32 << width) - 1
    }
}

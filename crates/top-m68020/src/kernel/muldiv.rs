// SPDX-License-Identifier: MPL-2.0
//! Integer multiply and divide for the 68EC020.
//!
//! # Behaviour and quirks
//!
//! 1. Word multiply has a 32-bit product. Long multiply writes the low half
//!    alone or the complete 64-bit product. N/Z describe the stored width.
//!    A narrow long product sets V when it does not fit its signed or
//!    unsigned width. All forms clear C and keep X. (Official [2], pp. 4-135
//!    to 4-140; stored-width flags also in [9], lines 1338–1403.)
//! 2. Division truncates toward zero and a signed remainder has the
//!    dividend's sign. N/Z on success describe the quotient at its stored
//!    width. On overflow V is set. Faults return no register writes;
//!    quotient/remainder aliasing is resolved by the caller, with the
//!    quotient winning. C clears and X survives every outcome.
//!    (Official [2], pp. 4-92 to 4-99.)
//! 3. Unsigned word divide by zero sets V and takes N/Z from the upper 16
//!    bits of the dividend. Signed word divide by zero sets Z and clears
//!    N/V. (Medium, single source [9], lines 885–898.)
//! 4. On unsigned word quotient overflow, N tracks dividend bit 31 and Z
//!    clears. On signed word overflow, N/Z come from the low eight bits of
//!    the absolute quotient if its magnitude fits an unsigned word. Above
//!    that range both flags clear. (Medium, single source [9], lines 918–993.)
//! 5. Unsigned long divide by zero sets V and takes N/Z from the low
//!    32 bits of the dividend. Signed long divide by zero sets Z, clears N
//!    and keeps V. (Medium, single source [9], lines 1239–1263.)
//! 6. Unsigned long quotient overflow takes N/Z from the low half of the
//!    dividend, as does signed long overflow with a 32-bit dividend.
//!    (Medium, single source [9], lines 1211–1236.)
//! 7. On signed long overflow with a 64-bit dividend, N normally tracks
//!    whether the two dividend halves have different sign bits. N clears
//!    for a zero half, or when the high half and divisor are negative and
//!    the high half is closer to zero. Z is preserved because the reference
//!    leaves part of its behaviour unresolved. (Medium, single source for
//!    N [9], lines 1182–1210.)
//! 8. The manual leaves aliased wide multiply destinations undefined.
//!    The reference writes the high half last on its 68020 profile.
//!    [`mul_l`] returns both halves with flags from the complete product;
//!    [`apply_mul_l`] writes the high half last when `high_reg == low_reg`.
//!    (Medium, single source [9], lines 1350–1362 and 1380–1392.)
//!
//! # Known unknowns
//!
//! - `U-4913` (`docs/unknowns/U-4913-cd32-ec020-muldiv-undefined-flags.md`):
//!   silicon `N`/`Z`/`V` values on word/long divide overflow and divide by
//!   zero (including `Z` on signed 64-bit divide overflow) and aliased wide
//!   `MULx.L` destination order.
//!
//! [2] Motorola, *M68000 Family Programmer's Reference Manual*, rev. 1.
//! [9] `WinUAE`, `newcpu_common.cpp` at
//! `07491870b61a20a4b6febf977dacbc2bec25437e`. Undefined-flag choices above
//! use its 68020 profile.

use crate::state::{CCR_N, CCR_V, CCR_X, CCR_Z};

/// Divide result and the new CCR bits. Faults leave both operands intact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Div {
    /// Quotient and remainder, each right-aligned in its result width.
    Ok {
        /// Quotient bits.
        quotient: u32,
        /// Remainder bits, or zero when the caller discards the remainder.
        remainder: u32,
        /// Result condition codes.
        ccr: u16,
    },
    /// The quotient does not fit the destination width.
    Overflow {
        /// Condition codes after overflow.
        ccr: u16,
    },
    /// The caller raises the divide-by-zero exception.
    DivideByZero {
        /// Condition codes at exception entry.
        ccr: u16,
    },
}

const fn nz(value: u64, sign_bit: u64) -> u16 {
    if value == 0 {
        CCR_Z
    } else if value & sign_bit != 0 {
        CCR_N
    } else {
        0
    }
}

const fn signed32(value: u32) -> i32 {
    i32::from_be_bytes(value.to_be_bytes())
}

const fn signed64(value: u64) -> i64 {
    i64::from_be_bytes(value.to_be_bytes())
}

const fn halves(value: u64) -> (u32, u32) {
    let [high3, high2, high1, high0, low3, low2, low1, low0] = value.to_be_bytes();
    (
        u32::from_be_bytes([high3, high2, high1, high0]),
        u32::from_be_bytes([low3, low2, low1, low0]),
    )
}

/// Multiply two 16-bit operands into a 32-bit product.
#[must_use]
pub fn mul_w(src: u16, dst: u16, signed: bool, ccr: u16) -> (u32, u16) {
    let product = if signed {
        let lhs = i32::from(i16::from_be_bytes(src.to_be_bytes()));
        let rhs = i32::from(i16::from_be_bytes(dst.to_be_bytes()));
        u32::from_be_bytes((lhs * rhs).to_be_bytes())
    } else {
        u32::from(src) * u32::from(dst)
    };
    (product, (ccr & CCR_X) | nz(u64::from(product), 1 << 31))
}

/// Multiply two 32-bit operands. Returns `(high, low, ccr)`. The caller
/// ignores the high half in the narrow form and applies register write order
/// when the wide form names the same destination twice.
#[must_use]
pub fn mul_l(src: u32, dst: u32, signed: bool, wide: bool, ccr: u16) -> (u32, u32, u16) {
    let product = if signed {
        let product = i64::from(signed32(src)) * i64::from(signed32(dst));
        u64::from_be_bytes(product.to_be_bytes())
    } else {
        u64::from(src) * u64::from(dst)
    };
    let (high, low) = halves(product);
    let status = if wide {
        nz(product, 1 << 63)
    } else {
        let fits = if signed {
            i32::try_from(signed64(product)).is_ok()
        } else {
            high == 0
        };
        nz(u64::from(low), 1 << 31) | if fits { 0 } else { CCR_V }
    };
    (high, low, (ccr & CCR_X) | status)
}

/// Write a long-multiply result into `D0..D7`. Writes the low half first and,
/// for wide forms, the high half last so the high half wins when
/// `high_reg == low_reg` (quirk 8, `U-4913`).
pub fn apply_mul_l(
    regs: &mut [u32; 8],
    high_reg: usize,
    low_reg: usize,
    high: u32,
    low: u32,
    wide: bool,
) {
    regs[low_reg] = low;
    if wide {
        regs[high_reg] = high;
    }
}

/// Write a successful long-divide result into `D0..D7`. Writes the remainder
/// first (when `keep_remainder` is set) and the quotient last so the quotient
/// wins when `rem_reg == quot_reg` (quirk 2). Fault outcomes leave `regs`
/// untouched.
pub fn apply_div_l(
    regs: &mut [u32; 8],
    rem_reg: usize,
    quot_reg: usize,
    result: Div,
    keep_remainder: bool,
) {
    if let Div::Ok {
        quotient,
        remainder,
        ..
    } = result
    {
        if keep_remainder {
            regs[rem_reg] = remainder;
        }
        regs[quot_reg] = quotient;
    }
}

/// Divide a 32-bit dividend by a 16-bit divisor. Use [`pack_div_w`] to pack
/// the returned 16-bit remainder above the returned 16-bit quotient.
#[must_use]
pub fn div_w(dividend: u32, divisor: u16, signed: bool, ccr: u16) -> Div {
    let extend = ccr & CCR_X;
    if divisor == 0 {
        let status = if signed {
            CCR_Z
        } else {
            CCR_V | nz(u64::from(dividend >> 16), 1 << 15)
        };
        return Div::DivideByZero {
            ccr: extend | status,
        };
    }

    let result = if signed {
        let dividend = i64::from(signed32(dividend));
        let divisor = i64::from(i16::from_be_bytes(divisor.to_be_bytes()));
        let quotient = dividend / divisor;
        let Ok(word) = i16::try_from(quotient) else {
            let magnitude = quotient.unsigned_abs();
            let status = if u16::try_from(magnitude).is_ok() {
                nz(magnitude & 0xff, 0x80)
            } else {
                0
            };
            return Div::Overflow {
                ccr: extend | CCR_V | status,
            };
        };
        let remainder = dividend % divisor;
        let [.., high, low] = remainder.to_be_bytes();
        (
            u16::from_be_bytes(word.to_be_bytes()),
            u16::from_be_bytes([high, low]),
        )
    } else {
        let divisor = u32::from(divisor);
        let Ok(quotient) = u16::try_from(dividend / divisor) else {
            return Div::Overflow {
                ccr: extend | CCR_V | (nz(u64::from(dividend), 1 << 31) & CCR_N),
            };
        };
        let [.., high, low] = (dividend % divisor).to_be_bytes();
        (quotient, u16::from_be_bytes([high, low]))
    };
    Div::Ok {
        quotient: u32::from(result.0),
        remainder: u32::from(result.1),
        ccr: extend | nz(u64::from(result.0), 1 << 15),
    }
}

/// Pack a word-divide remainder into the upper 16 bits and quotient into the
/// lower 16 bits, matching the 32-bit `Dn` layout written by `DIVU.W`/`DIVS.W`.
#[must_use]
pub const fn pack_div_w(quotient: u32, remainder: u32) -> u32 {
    ((remainder & 0xffff) << 16) | (quotient & 0xffff)
}

/// Divide a 32- or 64-bit dividend by a 32-bit divisor. A narrow dividend
/// comes from `low`; a wide one joins `high:low`. The caller sets
/// `keep_remainder` for forms that write the remainder, including DIVUL
/// and DIVSL. If the outputs alias, it only needs to write the quotient.
#[must_use]
pub fn div_l(
    high: u32,
    low: u32,
    divisor: u32,
    signed: bool,
    wide: bool,
    keep_remainder: bool,
    ccr: u16,
) -> Div {
    let extend = ccr & CCR_X;
    if divisor == 0 {
        let status = if signed {
            CCR_Z | (ccr & CCR_V)
        } else {
            CCR_V | nz(u64::from(low), 1 << 31)
        };
        return Div::DivideByZero {
            ccr: extend | status,
        };
    }

    let joined = (u64::from(high) << 32) | u64::from(low);
    let (quotient, remainder) = if signed {
        let dividend = if wide {
            signed64(joined)
        } else {
            i64::from(signed32(low))
        };
        let divisor = i64::from(signed32(divisor));
        let Some(quotient) = dividend
            .checked_div(divisor)
            .and_then(|value| i32::try_from(value).ok())
        else {
            let status = if wide {
                signed_wide_overflow(high, low, divisor, ccr)
            } else {
                nz(u64::from(low), 1 << 31)
            };
            return Div::Overflow {
                ccr: extend | CCR_V | status,
            };
        };
        (
            u32::from_be_bytes(quotient.to_be_bytes()),
            halves(u64::from_be_bytes((dividend % divisor).to_be_bytes())).1,
        )
    } else {
        let dividend = if wide { joined } else { u64::from(low) };
        let divisor = u64::from(divisor);
        let Ok(quotient) = u32::try_from(dividend / divisor) else {
            return Div::Overflow {
                ccr: extend | CCR_V | nz(u64::from(low), 1 << 31),
            };
        };
        (quotient, halves(dividend % divisor).1)
    };
    Div::Ok {
        quotient,
        remainder: if keep_remainder { remainder } else { 0 },
        ccr: extend | nz(u64::from(quotient), 1 << 31),
    }
}

fn signed_wide_overflow(high: u32, low: u32, divisor: i64, ccr: u16) -> u16 {
    let upper = i64::from(signed32(high));
    let different_signs = (high ^ low) & 0x8000_0000 != 0;
    let negative_prefix_in_range = upper < 0 && upper > divisor && divisor < 0;
    let negative = high != 0 && low != 0 && !negative_prefix_in_range && different_signs;
    // UNDEFINED: preserve incoming Z because the reference lacks a complete rule.
    (ccr & CCR_Z) | if negative { CCR_N } else { 0 }
}

#[cfg(test)]
mod tests;

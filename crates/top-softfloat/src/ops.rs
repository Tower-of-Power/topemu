// SPDX-License-Identifier: MPL-2.0
//! The operations (IEEE 754 sections 5 to 7).

use core::cmp::Ordering;

use crate::format::{exponent_max, fraction_mask, infinity, magnitude, pack, zero};
use crate::round::Exact;
use crate::{Class, Env, Flags, Float, Rounding};

/// Result of a conversion to a signed integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToInt {
    Value(i64),
    /// The rounded value, or an infinity, does not fit.
    OutOfRange {
        negative: bool,
    },
    Nan,
}

fn exact<F: Float>(x: F) -> Exact {
    let (quantum, significand) = magnitude(x);
    Exact {
        negative: x.is_negative(),
        quantum,
        significand: u128::from(significand),
        sticky: false,
    }
}

/// Shift a non-zero significand left until it has `length` bits.
fn widen(mut x: Exact, length: i32) -> Exact {
    let shift = length - x.length();
    x.significand <<= shift;
    x.quantum -= shift;
    x
}

/// Exact sum of two non-zero magnitudes of at most 106 bits; `None` when they cancel.
fn sum(a: Exact, b: Exact) -> Option<Exact> {
    // Bit 126 stays free for the carry.
    let (a, b) = (widen(a, 126), widen(b, 126));
    let (mut large, small) = if (a.quantum, a.significand) >= (b.quantum, b.significand) {
        (a, b)
    } else {
        (b, a)
    };
    let shift = (large.quantum - small.quantum) as u32;
    let shifted = small.significand.checked_shr(shift).unwrap_or(0);
    // A bit can only be lost at a distance of 20 or more, where cancellation removes at most
    // one leading bit; `Exact::round` then still has the bits it needs.
    large.sticky = shifted.checked_shl(shift).unwrap_or(0) != small.significand;
    if large.negative == small.negative {
        large.significand += shifted;
    } else {
        // The exact difference lies just below when something was cut off.
        large.significand -= shifted + u128::from(large.sticky);
        if large.significand == 0 {
            return None;
        }
    }
    Some(large)
}

impl Env {
    /// The default NaN, positive.
    #[must_use]
    pub fn default_nan<D: Float>(self) -> D {
        let quiet = 1 << (D::FRACTION - 1);
        let fraction = if self.nan.quiet_bit { quiet } else { quiet - 1 };
        pack(false, exponent_max::<D>(), fraction)
    }

    /// True for a NaN that is signalling under [`Env::nan`].
    #[must_use]
    pub fn is_signalling<F: Float>(self, x: F) -> bool {
        let quiet = x.raw() >> (F::FRACTION - 1) & 1 != 0;
        x.classify() == Class::Nan && quiet != self.nan.quiet_bit
    }

    /// Result and flags when an operand is NaN.
    fn nan_result<S: Float, D: Float>(self, operands: &[S]) -> Option<(D, Flags)> {
        let first = *operands.iter().find(|x| x.classify() == Class::Nan)?;
        let signalling = operands.iter().any(|&x| self.is_signalling(x));
        let flags = Flags::INVALID_SIGNALLING.when(signalling);
        // Clearing the bit of an inverted signalling NaN could leave an infinity.
        let keep = self.nan.propagate && (self.nan.quiet_bit || !self.is_signalling(first));
        if !keep {
            return Some((self.default_nan(), flags));
        }
        let payload = first.raw() & fraction_mask::<S>();
        let mut fraction = if D::FRACTION >= S::FRACTION {
            payload << (D::FRACTION - S::FRACTION)
        } else {
            payload >> (S::FRACTION - D::FRACTION)
        };
        if self.nan.quiet_bit {
            fraction |= 1 << (D::FRACTION - 1);
        } else if fraction == 0 {
            return Some((self.default_nan(), flags));
        }
        let value = pack(first.is_negative(), exponent_max::<D>(), fraction);
        Some((value, flags))
    }

    fn invalid<D: Float>(self, reason: Flags) -> (D, Flags) {
        (self.default_nan(), reason)
    }

    /// Sign of an exact zero sum of two numbers.
    fn zero_sum<D: Float>(self, a: bool, b: bool) -> (D, Flags) {
        let negative = if a == b {
            a
        } else {
            self.rounding == Rounding::Down
        };
        (zero(negative), Flags::NONE)
    }

    /// `a + b`.
    #[must_use]
    pub fn add<S: Float, D: Float>(self, a: S, b: S) -> (D, Flags) {
        if let Some(result) = self.nan_result(&[a, b]) {
            return result;
        }
        let (sa, sb) = (a.is_negative(), b.is_negative());
        match (a.classify(), b.classify()) {
            (Class::Infinity, Class::Infinity) if sa != sb => {
                self.invalid(Flags::INVALID_INF_MINUS_INF)
            }
            (Class::Infinity, _) => (infinity(sa), Flags::NONE),
            (_, Class::Infinity) => (infinity(sb), Flags::NONE),
            (Class::Zero, Class::Zero) => self.zero_sum(sa, sb),
            (Class::Zero, _) => exact(b).round(self),
            (_, Class::Zero) => exact(a).round(self),
            _ => match sum(exact(a), exact(b)) {
                Some(x) => x.round(self),
                None => self.zero_sum(sa, sb),
            },
        }
    }

    /// `a - b`. A NaN `b` keeps its sign.
    #[must_use]
    pub fn sub<S: Float, D: Float>(self, a: S, b: S) -> (D, Flags) {
        if b.classify() == Class::Nan {
            self.add(a, b)
        } else {
            self.add(a, b.negate())
        }
    }

    /// `a * b`.
    #[must_use]
    pub fn mul<S: Float, D: Float>(self, a: S, b: S) -> (D, Flags) {
        if let Some(result) = self.nan_result(&[a, b]) {
            return result;
        }
        let negative = a.is_negative() != b.is_negative();
        match (a.classify(), b.classify()) {
            (Class::Infinity, Class::Zero) | (Class::Zero, Class::Infinity) => {
                self.invalid(Flags::INVALID_INF_TIMES_ZERO)
            }
            (Class::Infinity, _) | (_, Class::Infinity) => (infinity(negative), Flags::NONE),
            (Class::Zero, _) | (_, Class::Zero) => (zero(negative), Flags::NONE),
            _ => product(a, b).round(self),
        }
    }

    /// `a * c + b`, rounded once (crate notes 4 and 5).
    #[must_use]
    pub fn mul_add<S: Float, D: Float>(self, a: S, c: S, b: S) -> (D, Flags) {
        let inf_times_zero = matches!(
            (a.classify(), c.classify()),
            (Class::Infinity, Class::Zero) | (Class::Zero, Class::Infinity)
        );
        if let Some((value, flags)) = self.nan_result(&[a, b, c]) {
            return (
                value,
                flags | Flags::INVALID_INF_TIMES_ZERO.when(inf_times_zero),
            );
        }
        if inf_times_zero {
            return self.invalid(Flags::INVALID_INF_TIMES_ZERO);
        }
        let (sp, sb) = (a.is_negative() != c.is_negative(), b.is_negative());
        let infinite = a.classify() == Class::Infinity || c.classify() == Class::Infinity;
        let null = a.classify() == Class::Zero || c.classify() == Class::Zero;
        match b.classify() {
            Class::Infinity if infinite && sp != sb => self.invalid(Flags::INVALID_INF_MINUS_INF),
            _ if infinite => (infinity(sp), Flags::NONE),
            Class::Infinity => (infinity(sb), Flags::NONE),
            Class::Zero if null => self.zero_sum(sp, sb),
            _ if null => exact(b).round(self),
            Class::Zero => product(a, c).round(self),
            _ => match sum(product(a, c), exact(b)) {
                Some(x) => x.round(self),
                None => self.zero_sum(sp, sb),
            },
        }
    }

    /// `a / b`.
    #[must_use]
    pub fn div<S: Float, D: Float>(self, a: S, b: S) -> (D, Flags) {
        if let Some(result) = self.nan_result(&[a, b]) {
            return result;
        }
        let negative = a.is_negative() != b.is_negative();
        match (a.classify(), b.classify()) {
            (Class::Infinity, Class::Infinity) => self.invalid(Flags::INVALID_INF_OVER_INF),
            (Class::Zero, Class::Zero) => self.invalid(Flags::INVALID_ZERO_OVER_ZERO),
            (Class::Infinity, _) => (infinity(negative), Flags::NONE),
            (Class::Zero, _) | (_, Class::Infinity) => (zero(negative), Flags::NONE),
            (_, Class::Zero) => (infinity(negative), Flags::DIVIDE_BY_ZERO),
            _ => {
                // 128 bits over at most 53 leave a quotient of at least 75.
                let (a, b) = (widen(exact(a), 128), exact(b));
                Exact {
                    negative,
                    quantum: a.quantum - b.quantum,
                    significand: a.significand / b.significand,
                    sticky: a.significand % b.significand != 0,
                }
                .round(self)
            }
        }
    }

    /// Square root. The root of negative zero is negative zero.
    #[must_use]
    pub fn sqrt<S: Float, D: Float>(self, x: S) -> (D, Flags) {
        if let Some(result) = self.nan_result(&[x]) {
            return result;
        }
        let negative = x.is_negative();
        match x.classify() {
            Class::Zero => (zero(negative), Flags::NONE),
            _ if negative => self.invalid(Flags::INVALID_SQRT),
            Class::Infinity => (infinity(false), Flags::NONE),
            _ => {
                let x = exact(x);
                // An even quantum halves exactly.
                let odd = (x.quantum - (128 - x.length())) & 1;
                let x = widen(x, 128 - odd);
                let root = x.significand.isqrt();
                Exact {
                    negative,
                    quantum: x.quantum / 2,
                    significand: root,
                    sticky: root * root != x.significand,
                }
                .round(self)
            }
        }
    }

    /// Convert between formats, or round a value again to its own format (exact).
    #[must_use]
    pub fn convert<S: Float, D: Float>(self, x: S) -> (D, Flags) {
        if let Some(result) = self.nan_result(&[x]) {
            return result;
        }
        match x.classify() {
            Class::Zero => (zero(x.is_negative()), Flags::NONE),
            Class::Infinity => (infinity(x.is_negative()), Flags::NONE),
            _ => exact(x).round(self),
        }
    }

    /// Convert a signed integer.
    #[must_use]
    pub fn from_signed<D: Float>(self, value: i64) -> (D, Flags) {
        if value == 0 {
            return (zero(false), Flags::NONE);
        }
        Exact {
            negative: value < 0,
            quantum: 0,
            significand: u128::from(value.unsigned_abs()),
            sticky: false,
        }
        .round(self)
    }

    /// Convert to a signed integer of `width` bits, 1 to 64 (crate note 7). A value that does
    /// not fit reports [`Flags::INVALID_INTEGER`] and nothing else.
    #[must_use]
    pub fn to_signed<S: Float>(self, x: S, width: u32) -> (ToInt, Flags) {
        debug_assert!((1..=64).contains(&width));
        let negative = x.is_negative();
        let out_of_range = (ToInt::OutOfRange { negative }, Flags::INVALID_INTEGER);
        match x.classify() {
            Class::Nan => {
                let signalling = Flags::INVALID_SIGNALLING.when(self.is_signalling(x));
                return (ToInt::Nan, Flags::INVALID_INTEGER | signalling);
            }
            Class::Zero => return (ToInt::Value(0), Flags::NONE),
            Class::Infinity => return out_of_range,
            _ => {}
        }
        let x = exact(x);
        if x.quantum + x.length() > 65 {
            return out_of_range;
        }
        let (rounded, inexact, up) = x.round_at(0, self.rounding);
        let limit = (1_u128 << (width - 1)) - u128::from(!negative);
        if rounded > limit {
            return out_of_range;
        }
        #[allow(
            clippy::cast_possible_truncation,
            reason = "at most 2^63 after the range check"
        )]
        let bits = rounded as i64;
        let value = if negative { bits.wrapping_neg() } else { bits };
        let flags = Flags::INEXACT.when(inexact) | Flags::ROUNDED_UP.when(up);
        (ToInt::Value(value), flags)
    }

    /// Round to an integral value in the same format, with the sign of `x` on a zero result.
    #[must_use]
    pub fn round_to_integral<F: Float>(self, x: F) -> (F, Flags) {
        if let Some(result) = self.nan_result(&[x]) {
            return result;
        }
        let value = exact(x);
        if matches!(x.classify(), Class::Zero | Class::Infinity) || value.quantum >= 0 {
            return (x, Flags::NONE);
        }
        let (rounded, inexact, up) = value.round_at(0, self.rounding);
        let flags = Flags::INEXACT.when(inexact) | Flags::ROUNDED_UP.when(up);
        if rounded == 0 {
            return (zero(value.negative), flags);
        }
        let integral = Exact {
            quantum: 0,
            significand: rounded,
            ..value
        };
        (integral.round(self).0, flags)
    }

    /// Compare. `None` means unordered. A signalling NaN is invalid; `ordered` makes a quiet one
    /// invalid too ([`Flags::INVALID_COMPARE`]).
    #[must_use]
    pub fn compare<F: Float>(self, a: F, b: F, ordered: bool) -> (Option<Ordering>, Flags) {
        if a.classify() == Class::Nan || b.classify() == Class::Nan {
            let signalling = self.is_signalling(a) || self.is_signalling(b);
            let flags =
                Flags::INVALID_SIGNALLING.when(signalling) | Flags::INVALID_COMPARE.when(ordered);
            return (None, flags);
        }
        (Some(key(a).cmp(&key(b))), Flags::NONE)
    }
}

/// Exact product of two non-zero finite numbers, at most 106 bits.
fn product<F: Float>(a: F, b: F) -> Exact {
    let (qa, ma) = magnitude(a);
    let (qb, mb) = magnitude(b);
    Exact {
        negative: a.is_negative() != b.is_negative(),
        quantum: qa + qb,
        significand: u128::from(ma) * u128::from(mb),
        sticky: false,
    }
}

/// A number whose order is the order of the values; both zeros map to 0.
fn key<F: Float>(x: F) -> i64 {
    let sign = 1 << (F::FRACTION + F::EXPONENT);
    let size = (x.raw() & (sign - 1)) as i64;
    if x.is_negative() { -size } else { size }
}

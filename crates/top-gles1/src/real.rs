// SPDX-License-Identifier: MPL-2.0
//! The pipeline's arithmetic (crate header, rule 10): binary32 state, computed by
//! `top-softfloat`, so every host gets the same bits.

use top_softfloat::{Env, F32, F64, ToInt};

use crate::state::{F, F_ONE, F_ZERO};

const ENV: Env = Env::new();

/// `a + b`.
pub fn add(a: F, b: F) -> F {
    ENV.add::<F32, F32>(F32(a), F32(b)).0.0
}

/// `a * b`.
pub fn mul(a: F, b: F) -> F {
    ENV.mul::<F32, F32>(F32(a), F32(b)).0.0
}

/// `a / b`.
fn div(a: F, b: F) -> F {
    ENV.div::<F32, F32>(F32(a), F32(b)).0.0
}

/// The nearest binary32 to an integer.
pub fn from_int(value: i32) -> F {
    ENV.from_signed::<F32>(i64::from(value)).0.0
}

/// `numerator / denominator`, rounded once. Both must be below 2^24 in magnitude.
pub fn ratio(numerator: i32, denominator: i32) -> F {
    div(from_int(numerator), from_int(denominator))
}

/// The integer nearest to `x`, or `None` when an `i32` cannot hold it.
pub fn to_int(x: F) -> Option<i32> {
    match ENV.to_signed(F32(x), 32).0 {
        ToInt::Value(value) => i32::try_from(value).ok(),
        _ => None,
    }
}

/// A binary64 value for the intermediate steps of a command that computes one matrix.
#[derive(Clone, Copy)]
pub struct Wide(F64);

impl Wide {
    pub const ZERO: Self = Self(F64(0));
    pub const ONE: Self = Self(F64(0x3FF0_0000_0000_0000));

    pub fn from(x: F) -> Self {
        Self(ENV.convert::<F32, F64>(F32(x)).0)
    }

    pub fn from_int(value: i64) -> Self {
        Self(ENV.from_signed::<F64>(value).0)
    }

    /// The nearest integer, the even one of two. Values out of range, and a NaN, give the
    /// nearest end.
    pub fn to_int(self) -> i64 {
        match ENV.to_signed(self.0, 64).0 {
            ToInt::Value(value) => value,
            ToInt::OutOfRange { negative: true } | ToInt::Nan => i64::MIN,
            ToInt::OutOfRange { negative: false } => i64::MAX,
        }
    }

    pub fn round(self) -> F {
        ENV.convert::<F64, F32>(self.0).0.0
    }

    pub fn plus(self, b: Self) -> Self {
        Self(ENV.add(self.0, b.0).0)
    }

    pub fn minus(self, b: Self) -> Self {
        Self(ENV.sub(self.0, b.0).0)
    }

    pub fn times(self, b: Self) -> Self {
        Self(ENV.mul(self.0, b.0).0)
    }

    /// `self / b`, rounded once to binary32.
    pub fn over(self, b: Self) -> F {
        ENV.div::<F64, F32>(self.0, b.0).0.0
    }

    pub fn divided_by(self, b: Self) -> Self {
        Self(ENV.div(self.0, b.0).0)
    }

    pub fn root(self) -> Self {
        Self(ENV.sqrt(self.0).0)
    }

    pub fn negated(self) -> Self {
        Self(F64(self.0.0 ^ 1 << 63))
    }

    pub fn is_zero(self) -> bool {
        self.0.0 << 1 == 0
    }

    /// `self · 2^power`, for a power within ±1000; one further out is taken as ±1000.
    pub fn scaled(self, power: i32) -> Self {
        let exponent = 1023 + i64::from(power.clamp(-1000, 1000));
        self.times(Self(F64(exponent.unsigned_abs() << 52)))
    }

    /// The power of two at or below the magnitude of a normal number; 1024 for an infinity or a
    /// NaN.
    pub fn exponent(self) -> i32 {
        i32::try_from(self.0.0 << 1 >> 53).unwrap_or(0) - 1023
    }

    /// `self < b`; false for a NaN.
    pub fn is_below(self, b: Self) -> bool {
        ENV.compare(self.0, b.0, false).0 == Some(core::cmp::Ordering::Less)
    }

    /// The larger of `self` and 0. A NaN stays one.
    pub fn or_zero(self) -> Self {
        if self.is_below(Self::ZERO) {
            Self::ZERO
        } else {
            self
        }
    }

    /// `self` to the power `exponent`, for a base of zero or more. The power 0 of any base is 1.
    pub fn power(self, exponent: Self) -> Self {
        if exponent.is_zero() {
            Self::ONE
        } else if Self::ZERO.is_below(self) {
            exp2_q48(Self::from_int(self.log2_q48()).times(exponent))
        } else {
            Self::ZERO
        }
    }

    /// e to the power `self`.
    pub fn exp(self) -> Self {
        /// log2(e) in binary64, rounded to nearest, times 2^48.
        const LOG2_E_Q48: Wide = Wide(F64(0x3FF7_1547_652B_82FE + (48 << 52)));
        exp2_q48(self.times(LOG2_E_Q48))
    }

    /// The integer part, rounded down, and the fraction in [0, 1). A number without a fraction
    /// bit, too large for an integer or not a number at all has the fraction 0.
    pub fn floor(self) -> (i64, Self) {
        let nearest = self.to_int();
        let below = if self.is_below(Self::from_int(nearest)) {
            nearest.saturating_sub(1)
        } else {
            nearest
        };
        let fraction = self.minus(Self::from_int(below));
        if fraction.0.0 == Self::ONE.0.0 {
            // Just below an integer, and rounded to it.
            (below + 1, Self::ZERO)
        } else if fraction.is_below(Self::ONE) && !fraction.is_below(Self::ZERO) {
            (below, fraction)
        } else {
            (below, Self::ZERO)
        }
    }

    /// The base 2 logarithm of a normal positive number, times 2^48 and rounded down.
    pub fn log2_q48(self) -> i64 {
        let bits = self.0.0;
        let exponent = i64::try_from(bits >> 52).unwrap_or(0) - 1023;
        // The significand, in [1, 2) with 62 fraction bits. Squaring it doubles its logarithm,
        // whose integer part is the next bit of the fraction.
        let mut significand = (bits << 12 >> 2) | 1 << 62;
        let mut log = exponent;
        for _ in 0..48 {
            let square = (u128::from(significand) * u128::from(significand)) >> 62;
            let carry = square >> 63;
            significand = u64::try_from(square >> carry).unwrap_or(u64::MAX);
            log = log << 1 | i64::from(carry == 1);
        }
        log
    }

    /// `value / 2^60`.
    fn from_q60(value: i64) -> Self {
        let scale = F64((1023 - 60) << 52);
        Self(ENV.from_signed::<F64>(value).0).times(Self(scale))
    }
}

/// 2 to the power `y / 2^48`. Exponents beyond ±1000 are taken as ±1000, which no binary32
/// result can tell apart.
fn exp2_q48(y: Wide) -> Wide {
    const FRACTION: u32 = 48;
    const LIMIT: i64 = 1000 << FRACTION;
    /// ln 2 with 60 fraction bits, rounded to nearest.
    const LN2_Q60: i128 = 0x0B17_217F_7D1C_F79B;

    let y = match ENV.to_signed(y.0, 64).0 {
        ToInt::Value(value) => value.clamp(-LIMIT, LIMIT),
        ToInt::OutOfRange { negative: true } => -LIMIT,
        ToInt::OutOfRange { negative: false } => LIMIT,
        ToInt::Nan => return Wide(ENV.default_nan()),
    };
    let whole = y >> FRACTION;
    let x = (i128::from(y & ((1 << FRACTION) - 1)) * LN2_Q60) >> FRACTION;
    // The exponential series, until its terms are below 2^-60.
    let mut term: i128 = 1 << 60;
    let mut sum = 0;
    let mut n = 0;
    while term != 0 {
        sum += term;
        n += 1;
        term = ((term * x) >> 60) / n;
    }
    let scale = u64::try_from(1023 + whole).unwrap_or(0) << 52;
    Wide::from_q60(i64::try_from(sum).unwrap_or(i64::MAX)).times(Wide(F64(scale)))
}

/// Sine and cosine of an angle in degrees.
///
/// The angle is reduced modulo 360 in integers, exactly, so multiples of 90 degrees give
/// exact results and large angles lose nothing. The remainder, at most 45 degrees, goes
/// through the Taylor series with 60 fraction bits.
pub fn sin_cos_degrees(angle: F) -> (Wide, Wide) {
    /// Fraction bits of the reduced angle.
    const FRACTION: i32 = 40;
    const QUARTER: u64 = 90 << FRACTION;
    /// π / 180 with 64 fraction bits, rounded to nearest.
    const RADIANS_Q64: i128 = 0x0477_D1A8_94A7_4E45;
    /// π / 180 in binary64, rounded to nearest.
    const RADIANS: Wide = Wide(F64(0x3F91_DF46_A252_9D39));
    /// 2^-12, as binary32. Below it the cosine rounds to 1 and the sine to the angle itself.
    const SMALL: u32 = 0x3980_0000;

    let magnitude = angle & 0x7FFF_FFFF;
    if magnitude >= 0x7F80_0000 {
        let nan = Wide(ENV.default_nan());
        return (nan, nan);
    }
    if magnitude < SMALL {
        return (Wide::from(angle).times(RADIANS), Wide::ONE);
    }
    // Normal numbers only from here on: `SMALL` is one.
    let mut reduced = u64::from(magnitude & 0x007F_FFFF | 0x0080_0000);
    let exponent = (magnitude >> 23) as i32 - 150;
    for _ in 0..exponent + FRACTION {
        reduced = (reduced << 1) % (4 * QUARTER);
    }
    let quarter = reduced / QUARTER;
    let rest = reduced % QUARTER;
    let mirrored = rest > QUARTER / 2;
    let rest = if mirrored { QUARTER - rest } else { rest };
    let radians = (i128::from(rest) * RADIANS_Q64) >> (FRACTION + 64 - 60);

    let (mut sin, mut cos) = (taylor_q60(radians, 1), taylor_q60(radians, 0));
    if mirrored {
        core::mem::swap(&mut sin, &mut cos);
    }
    let (sin, cos) = match quarter {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    };
    let sin = if angle >> 31 == 1 { -sin } else { sin };
    (Wide::from_q60(sin), Wide::from_q60(cos))
}

/// The sine (`first` = 1) or cosine (`first` = 0) series for `x` in [0, π/4], 60 fraction bits.
fn taylor_q60(x: i128, first: i128) -> i64 {
    let square = (x * x) >> 60;
    let mut term = if first == 1 { x } else { 1 << 60 };
    let mut sum = term;
    let mut power = first;
    // The term after x^20 is below 2^-60.
    while power < 20 {
        power += 2;
        term = -((term * square) >> 60) / (power * (power - 1));
        sum += term;
    }
    i64::try_from(sum).unwrap_or(1 << 60)
}

/// True when `a` and `b` are equal numbers; zeros of both signs are equal.
pub fn equal(a: F, b: F) -> bool {
    ENV.compare(F32(a), F32(b), false).0 == Some(core::cmp::Ordering::Equal)
}

/// False for an infinity or a NaN.
pub fn is_finite(x: F) -> bool {
    x & 0x7F80_0000 != 0x7F80_0000
}

/// True for a zero of either sign.
pub fn is_zero(x: F) -> bool {
    x << 1 == 0
}

/// `x` clamped to [0, 1]; a NaN becomes 0 (crate header, rule 8).
pub fn clamp01(x: F) -> F {
    if is_positive(x) {
        // Positive singles order as their bit patterns do.
        x.min(F_ONE)
    } else {
        F_ZERO
    }
}

/// True for a number above zero, infinity included; false for a NaN.
pub fn is_positive(x: F) -> bool {
    const INFINITY: F = 0x7F80_0000;
    (1..=INFINITY).contains(&x)
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: MPL-2.0
//! The pipeline's arithmetic (crate header, rule 10): binary32 state, computed by
//! `top-softfloat`, so every host gets the same bits.

use top_softfloat::{Env, F32, F64, ToInt};

use crate::state::F;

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
    pub const ONE: Self = Self(F64(0x3FF0_0000_0000_0000));

    pub fn from(x: F) -> Self {
        Self(ENV.convert::<F32, F64>(F32(x)).0)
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

    /// `value / 2^60`.
    fn from_q60(value: i64) -> Self {
        let scale = F64((1023 - 60) << 52);
        Self(ENV.from_signed::<F64>(value).0).times(Self(scale))
    }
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

/// True for a zero of either sign.
pub fn is_zero(x: F) -> bool {
    x << 1 == 0
}

/// True for a number above zero, infinity included; false for a NaN.
pub fn is_positive(x: F) -> bool {
    const INFINITY: F = 0x7F80_0000;
    (1..=INFINITY).contains(&x)
}

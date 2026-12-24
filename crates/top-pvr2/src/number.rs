// SPDX-License-Identifier: MPL-2.0
//! # Numbers of the renderer
//!
//! ## Overview
//!
//! Coordinates, depths and texture positions are floating-point numbers.
//! [`Real`] does their arithmetic in integers, so that a picture has the same
//! bits on every host.
//!
//! ## Behaviour and quirks
//!
//! 1. Every operation rounds once, to the nearest single-precision number. How
//!    many bits the chip keeps is not known. (U-5223)
//! 2. Something that is not a number compares as unequal to everything, itself
//!    included. (IEEE 754, confidence low for this chip)

use core::cmp::Ordering;
use core::ops::{Add, Div, Mul, Neg, Sub};

use top_softfloat::{Class, Env, F32, Float};

const ENV: Env = Env::new();
const SIGN: u32 = 1 << 31;

/// A single-precision number, as its bits.
#[derive(Clone, Copy, Debug, Default)]
pub struct Real(pub u32);

impl Real {
    pub const ZERO: Self = Self(0);
    pub const HALF: Self = Self(0x3F00_0000);
    pub const ONE: Self = Self(0x3F80_0000);
    pub const INFINITY: Self = Self(0x7F80_0000);

    #[must_use]
    pub fn from_whole(value: u32) -> Self {
        let (result, _): (F32, _) = ENV.from_signed(i64::from(value));
        Self(result.0)
    }

    #[must_use]
    pub fn is_nan(self) -> bool {
        F32(self.0).classify() == Class::Nan
    }

    #[must_use]
    pub const fn abs(self) -> Self {
        Self(self.0 & !SIGN)
    }

    /// The smaller one. `self` when they do not compare.
    #[must_use]
    pub fn min(self, other: Self) -> Self {
        if other < self { other } else { self }
    }

    /// The larger one. `self` when they do not compare.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        if other > self { other } else { self }
    }

    /// The whole part, or the nearest value that fits. Negative numbers and
    /// what is not a number give 0.
    #[must_use]
    pub fn whole(self) -> u32 {
        if self.is_nan() || self.0 & SIGN != 0 {
            return 0;
        }
        let exponent = self.0 >> 23;
        let significand = self.0 & 0x007F_FFFF | 0x0080_0000;
        // The significand has 23 bits after the point; the bias is 127.
        match exponent {
            0..127 => 0,
            127..150 => significand >> (150 - exponent),
            150..159 => significand << (exponent - 150),
            _ => u32::MAX,
        }
    }

    /// The whole part with its sign, or the nearest value that fits. What is
    /// not a number gives 0.
    #[must_use]
    pub fn truncated(self) -> i32 {
        let size = i32::try_from(self.abs().whole()).unwrap_or(i32::MAX);
        if self.0 & SIGN == 0 { size } else { -size }
    }

    /// Two to the power of `exponent`, for exponents from -149 to 127.
    #[must_use]
    pub const fn power_of_two(exponent: i32) -> Self {
        let place = exponent + 126;
        if place >= 0 {
            Self((place.unsigned_abs() + 1) << 23)
        } else {
            Self(0x0080_0000 >> place.unsigned_abs())
        }
    }

    /// Orders all numbers as integers; both zeros give 0.
    const fn key(self) -> i64 {
        let size = (self.0 & !SIGN) as i64;
        if self.0 & SIGN == 0 { size } else { -size }
    }
}

impl PartialEq for Real {
    fn eq(&self, other: &Self) -> bool {
        self.partial_cmp(other) == Some(Ordering::Equal)
    }
}

impl PartialOrd for Real {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        (!self.is_nan() && !other.is_nan()).then(|| self.key().cmp(&other.key()))
    }
}

impl Neg for Real {
    type Output = Self;
    fn neg(self) -> Self {
        Self(self.0 ^ SIGN)
    }
}

impl Add for Real {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        let (result, _): (F32, _) = ENV.add(F32(self.0), F32(other.0));
        Self(result.0)
    }
}

impl Sub for Real {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        let (result, _): (F32, _) = ENV.sub(F32(self.0), F32(other.0));
        Self(result.0)
    }
}

impl Mul for Real {
    type Output = Self;
    fn mul(self, other: Self) -> Self {
        let (result, _): (F32, _) = ENV.mul(F32(self.0), F32(other.0));
        Self(result.0)
    }
}

impl Div for Real {
    type Output = Self;
    fn div(self, other: Self) -> Self {
        let (result, _): (F32, _) = ENV.div(F32(self.0), F32(other.0));
        Self(result.0)
    }
}

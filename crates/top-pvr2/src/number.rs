// SPDX-License-Identifier: MPL-2.0
//! # Numbers of the renderer
//!
//! ## Overview
//!
//! Coordinates, depths and texture positions are floating-point numbers.
//! [`Real`] is their one type. Its arithmetic comes from `top-hostfloat`, which
//! gives a picture the same bits on every host (ADR-0068). No other file of the
//! crate names that crate.
//!
//! ## Behaviour and quirks
//!
//! 1. Every operation rounds once, to the nearest single-precision number. How
//!    many bits the chip keeps is not known. (U-5223)
//! 2. Something that is not a number compares as unequal to everything, itself
//!    included. (IEEE 754, confidence low for this chip)
//! 3. Whatever is not a number has one encoding, `7FC0_0000`. Its sign and the
//!    rest of its bits are lost when it is read. (ADR-0068 rule N4)

use core::ops::{Add, Div, Mul, Neg, Sub};

use top_hostfloat::H32;

/// A single-precision number.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Real(H32);

impl Real {
    pub const ZERO: Self = Self::from_bits(0);
    pub const HALF: Self = Self::from_bits(0x3F00_0000);
    pub const ONE: Self = Self::from_bits(0x3F80_0000);
    pub const INFINITY: Self = Self::from_bits(0x7F80_0000);

    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(H32::from_bits(bits))
    }

    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0.bits()
    }

    #[must_use]
    pub fn from_whole(value: u32) -> Self {
        Self(H32::from_i64(i64::from(value)))
    }

    #[must_use]
    pub const fn is_nan(self) -> bool {
        self.0.is_nan()
    }

    #[must_use]
    pub const fn abs(self) -> Self {
        Self(self.0.abs())
    }

    /// The smaller one. `self` when they do not compare or are equal.
    #[must_use]
    pub fn min(self, other: Self) -> Self {
        if other < self { other } else { self }
    }

    /// The larger one. `self` when they do not compare or are equal.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        if other > self { other } else { self }
    }

    /// The whole part, or the nearest value that fits. Negative numbers and
    /// what is not a number give 0.
    #[must_use]
    pub fn whole(self) -> u32 {
        u32::try_from(self.0.to_i64().max(0)).unwrap_or(u32::MAX)
    }

    /// The whole part with its sign, or the nearest value that fits. What is
    /// not a number gives 0.
    #[must_use]
    pub fn truncated(self) -> i32 {
        self.0.to_i32()
    }

    /// Two to the power of `exponent`, for exponents from -149 to 127.
    #[must_use]
    pub const fn power_of_two(exponent: i32) -> Self {
        let place = exponent + 126;
        Self::from_bits(if place >= 0 {
            (place.unsigned_abs() + 1) << 23
        } else {
            0x0080_0000 >> place.unsigned_abs()
        })
    }
}

impl Default for Real {
    fn default() -> Self {
        Self::ZERO
    }
}

impl Neg for Real {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl Add for Real {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }
}

impl Sub for Real {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self(self.0 - other.0)
    }
}

impl Mul for Real {
    type Output = Self;
    fn mul(self, other: Self) -> Self {
        Self(self.0 * other.0)
    }
}

impl Div for Real {
    type Output = Self;
    fn div(self, other: Self) -> Self {
        Self(self.0 / other.0)
    }
}

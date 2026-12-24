// SPDX-License-Identifier: MPL-2.0
//! The host's arithmetic. The architecture lint allows this file, and no other in the core, to
//! name the host's numbers, and checks every name it uses against a closed list.
#![allow(
    clippy::float_arithmetic,
    clippy::cast_lossless,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "each operation here rounds once, or saturates, as crate notes 1 and 2 say"
)]

use super::{NAN32, NAN64};

#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub(super) struct Single(f32);

#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub(super) struct Double(f64);

impl Single {
    #[inline]
    pub(super) const fn from_bits(bits: u32) -> Self {
        Self(f32::from_bits(bits))
    }

    #[inline]
    pub(super) const fn bits(self) -> u32 {
        if self.is_nan() {
            NAN32
        } else {
            self.0.to_bits()
        }
    }

    #[inline]
    pub(super) const fn is_nan(self) -> bool {
        self.0.is_nan()
    }

    #[inline]
    pub(super) fn add(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }

    #[inline]
    pub(super) fn sub(self, other: Self) -> Self {
        Self(self.0 - other.0)
    }

    #[inline]
    pub(super) fn mul(self, other: Self) -> Self {
        Self(self.0 * other.0)
    }

    #[inline]
    pub(super) fn div(self, other: Self) -> Self {
        Self(self.0 / other.0)
    }

    #[inline]
    pub(super) fn from_i32(value: i32) -> Self {
        Self(value as f32)
    }

    #[inline]
    pub(super) fn from_i64(value: i64) -> Self {
        Self(value as f32)
    }

    #[inline]
    pub(super) fn to_i32(self) -> i32 {
        self.0 as i32
    }

    #[inline]
    pub(super) fn to_i64(self) -> i64 {
        self.0 as i64
    }

    #[inline]
    pub(super) fn widen(self) -> Double {
        Double(self.0 as f64)
    }
}

impl Double {
    #[inline]
    pub(super) const fn from_bits(bits: u64) -> Self {
        Self(f64::from_bits(bits))
    }

    #[inline]
    pub(super) const fn bits(self) -> u64 {
        if self.is_nan() {
            NAN64
        } else {
            self.0.to_bits()
        }
    }

    #[inline]
    pub(super) const fn is_nan(self) -> bool {
        self.0.is_nan()
    }

    #[inline]
    pub(super) fn add(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }

    #[inline]
    pub(super) fn sub(self, other: Self) -> Self {
        Self(self.0 - other.0)
    }

    #[inline]
    pub(super) fn mul(self, other: Self) -> Self {
        Self(self.0 * other.0)
    }

    #[inline]
    pub(super) fn div(self, other: Self) -> Self {
        Self(self.0 / other.0)
    }

    #[inline]
    pub(super) fn from_i32(value: i32) -> Self {
        Self(value as f64)
    }

    #[inline]
    pub(super) fn from_i64(value: i64) -> Self {
        Self(value as f64)
    }

    #[inline]
    pub(super) fn to_i32(self) -> i32 {
        self.0 as i32
    }

    #[inline]
    pub(super) fn to_i64(self) -> i64 {
        self.0 as i64
    }

    #[inline]
    pub(super) fn narrow(self) -> Single {
        Single(self.0 as f32)
    }
}

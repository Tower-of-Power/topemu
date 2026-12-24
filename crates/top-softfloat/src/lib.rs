// SPDX-License-Identifier: MPL-2.0
//! Deterministic IEEE 754 arithmetic in integers: binary32 and binary64.
//!
//! # Used in
//!
//! Floating-point units of emulated processors. The crate knows no processor and no system
//! family; what differs between processors is a field of [`Env`].
//!
//! # Overview
//!
//! Guest results must be the same bits on every host, so nothing here uses host floating
//! point. Each operation computes an exact integer significand, plus one *sticky* bit that says
//! whether a non-zero remainder was cut off below it, and passes it to the single rounding
//! routine in `round`. No result is ever rounded twice.
//!
//! Every operation takes operands of format `S` and rounds once to format `D`. That covers
//! processors whose single-precision instructions read double-precision registers.
//!
//! # Behaviour and quirks
//!
//! 1. **Rounding.** The four directions of IEEE 754-1985, in [`Rounding`]. \[1]
//! 2. **Tininess.** The standard lets an implementation detect underflow before or after
//!    rounding. [`Env::tiny_after_rounding`] selects it. \[1]
//! 3. **NaN encoding.** The 1985 standard does not say which value of the first fraction bit
//!    marks a quiet NaN. [`NanRule::quiet_bit`] selects it. Propagating an operand or always
//!    returning the default NaN is [`NanRule::propagate`]. \[1]\[2]
//! 4. **Operand order of a fused multiply-add.** When several operands are NaN the first of
//!    multiplicand, addend, multiplier wins, the order the `PowerPC` manuals give. \[2]
//! 5. **Infinity times zero plus a quiet NaN** returns the NaN and still reports
//!    [`Flags::INVALID_INF_TIMES_ZERO`]. IEEE 754-2008 leaves the report to the implementation.
//! 6. **Trapped overflow and underflow.** With [`Env::wrap_overflow`] or
//!    [`Env::wrap_underflow`] set, an out-of-range result is delivered with its exponent moved
//!    by 192 (binary32) or 1536 (binary64), as the 1985 standard asks for enabled traps. \[1] A binary64 value narrowed to binary32 can
//!    still be out of range after that; it is then delivered as if the trap were disabled.
//! 7. **Integers out of range.** Processors return different values, so [`Env::to_signed`]
//!    reports the reason in [`ToInt`] and the caller chooses the value.
//!
//! Flushing denormals, "unimplemented operation" traps and estimate instructions belong to the
//! processor crates. They can test operands and results with [`Float::classify`].
//!
//! # References
//!
//! 1. IEEE 754-1985, *Standard for Binary Floating-Point Arithmetic*, sections 3 to 8.
//! 2. *`PowerPC` Microprocessor Family: The Programming Environments for 32-Bit
//!    Microprocessors*, section 3.3.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "exponents and field widths are small; bit patterns are reinterpreted on purpose"
)]

mod format;
mod ops;
mod round;

pub use format::{Class, F32, F64, Float};
pub use ops::ToInt;

/// Rounding direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Rounding {
    /// To nearest, ties to the even significand.
    #[default]
    Nearest,
    /// Toward zero.
    Zero,
    /// Toward positive infinity.
    Up,
    /// Toward negative infinity.
    Down,
}

/// How NaN results are formed (crate note 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NanRule {
    /// Value of the first fraction bit in a quiet NaN: `true` for the encoding IEEE 754-2008
    /// recommends, `false` for the older inverted one.
    pub quiet_bit: bool,
    /// Return the first NaN operand, made quiet. When `false`, and for a signalling operand
    /// under the inverted encoding, the result is the default NaN.
    pub propagate: bool,
}

/// The parameters of an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Env {
    pub rounding: Rounding,
    pub nan: NanRule,
    /// Underflow is detected on the rounded result instead of the exact one (note 2).
    pub tiny_after_rounding: bool,
    /// Deliver an overflowed result with a wrapped exponent (note 6).
    pub wrap_overflow: bool,
    /// Deliver a tiny result with a wrapped exponent (note 6).
    pub wrap_underflow: bool,
}

impl Env {
    /// Round to nearest, propagate NaNs in the common encoding, detect underflow before
    /// rounding, no traps.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            rounding: Rounding::Nearest,
            nan: NanRule {
                quiet_bit: true,
                propagate: true,
            },
            tiny_after_rounding: false,
            wrap_overflow: false,
            wrap_underflow: false,
        }
    }

    /// The same parameters with another rounding direction.
    #[must_use]
    pub const fn with_rounding(mut self, rounding: Rounding) -> Self {
        self.rounding = rounding;
        self
    }
}

impl Default for Env {
    fn default() -> Self {
        Self::new()
    }
}

/// Status of one operation: the five IEEE flags, the reason of an invalid operation, and the
/// direction the significand was rounded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Flags(u16);

impl Flags {
    /// No flag.
    pub const NONE: Self = Self(0);
    /// The delivered result differs from the exact one.
    pub const INEXACT: Self = Self(1);
    pub const UNDERFLOW: Self = Self(1 << 1);
    pub const OVERFLOW: Self = Self(1 << 2);
    pub const DIVIDE_BY_ZERO: Self = Self(1 << 3);
    /// Set with every one of the `INVALID_*` reasons.
    pub const INVALID: Self = Self(1 << 4);
    /// The magnitude of the significand was increased by rounding.
    pub const ROUNDED_UP: Self = Self(1 << 5);
    pub const INVALID_SIGNALLING: Self = Self(1 << 6 | 1 << 4);
    pub const INVALID_INF_MINUS_INF: Self = Self(1 << 7 | 1 << 4);
    pub const INVALID_INF_TIMES_ZERO: Self = Self(1 << 8 | 1 << 4);
    pub const INVALID_INF_OVER_INF: Self = Self(1 << 9 | 1 << 4);
    pub const INVALID_ZERO_OVER_ZERO: Self = Self(1 << 10 | 1 << 4);
    pub const INVALID_SQRT: Self = Self(1 << 11 | 1 << 4);
    pub const INVALID_COMPARE: Self = Self(1 << 12 | 1 << 4);
    pub const INVALID_INTEGER: Self = Self(1 << 13 | 1 << 4);

    /// The five IEEE flags, without the reasons and the rounding direction.
    pub const IEEE: Self = Self(0x1f);

    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// True when every bit of `other` is set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    const fn when(self, condition: bool) -> Self {
        if condition { self } else { Self::NONE }
    }
}

impl core::ops::BitOr for Flags {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        self.union(other)
    }
}

#[cfg(test)]
mod tests;

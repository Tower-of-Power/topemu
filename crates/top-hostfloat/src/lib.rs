// SPDX-License-Identifier: MPL-2.0
//! Binary32 and binary64 numbers that use the host's arithmetic and still have the same bits on
//! every host (ADR-0068 section 2).
//!
//! # Used in
//!
//! Renderers whose chip or interface works in floating point. The crates that may name this one
//! are the row `host_float` of `tools/arch_lint.d/top-hostfloat.toml`.
//!
//! # Overview
//!
//! [`H32`] and [`H64`] hide a host number. Their operations are the ones whose result Rust
//! \[1]\[2] and LLVM \[3] fix to the bit: addition, subtraction, multiplication, division,
//! comparison and conversion. A result that is a binary32 or binary64 number is rounded once, to
//! nearest, ties to even, with subnormal numbers kept.
//!
//! The host's numbers are named in `host.rs` only, and the architecture lint allows a closed
//! list of names there. `soft.rs` has the same operations over `top-softfloat`. Hosts that are
//! not proven use it. The tests run both against `top-softfloat` and pin a digest.
//!
//! # Behaviour and quirks
//!
//! 1. **NaN.** The host does not fix the sign and payload of a NaN. \[1]\[3] `from_bits` and
//!    `bits` turn each one into the positive quiet NaN without payload, so nothing else can be
//!    seen. Do not save or compare anything but `bits`.
//! 2. **Conversion to an integer** cuts toward zero, gives the nearest end of the range for a
//!    value that does not fit, and 0 for a NaN.
//! 3. **Minimum and maximum** are absent, because the library functions do not fix the sign of
//!    a zero. Write a comparison and say what a NaN gives.
//! 4. **Square root** is computed in integers by `top-softfloat`. `core` has none that is
//!    stable. It is slow: use it for a vertex, not for a pixel.
//! 5. **Hosts.** `x86_64` with SSE2 and `aarch64` with NEON use the host's arithmetic. Every
//!    other target uses the soft path, until it passes the tests of this crate itself.
//! 6. **Floating-point mode.** If foreign code leaves the thread in another rounding mode or
//!    flushes subnormal numbers, results are not defined. \[2] [`environment_holds`] detects it.
//!    A session whose machine uses this crate must check it before and after each run
//!    (`FloatMode` in `top-session`). This crate never restores the mode.
//!
//! # References
//!
//! 1. Rust 1.98.1, `library/core/src/primitive_docs.rs`, primitive type `f32`.
//! 2. Rust RFC 3514, *Float semantics*.
//! 3. LLVM 22.1.8 Language Reference, "Floating-Point Semantics" and "Behavior of
//!    Floating-Point NaN values".

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate std;

use core::fmt;
use core::ops::{Add, Div, Mul, Neg, Sub};

use top_softfloat::{F32, F64};

mod environment;
#[cfg(any(
    all(target_arch = "x86_64", target_feature = "sse2"),
    all(target_arch = "aarch64", target_feature = "neon")
))]
mod host;
#[cfg(any(
    test,
    not(any(
        all(target_arch = "x86_64", target_feature = "sse2"),
        all(target_arch = "aarch64", target_feature = "neon")
    ))
))]
mod soft;

#[cfg(any(
    all(target_arch = "x86_64", target_feature = "sse2"),
    all(target_arch = "aarch64", target_feature = "neon")
))]
use host as chosen;
#[cfg(not(any(
    all(target_arch = "x86_64", target_feature = "sse2"),
    all(target_arch = "aarch64", target_feature = "neon")
)))]
use soft as chosen;

pub use environment::environment_holds;

/// The only NaN that leaves the crate (note 1).
const NAN32: u32 = 0x7FC0_0000;
const NAN64: u64 = 0x7FF8_0000_0000_0000;

/// A binary32 number.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub struct H32(chosen::Single);

/// A binary64 number.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub struct H64(chosen::Double);

macro_rules! number {
    ($name:ident, $inner:ident, $bits:ident, $soft:ident) => {
        impl $name {
            /// The number with this encoding (note 1).
            #[inline]
            #[must_use]
            pub const fn from_bits(bits: $bits) -> Self {
                Self(chosen::$inner::from_bits(bits))
            }

            /// The encoding (note 1).
            #[inline]
            #[must_use]
            pub const fn bits(self) -> $bits {
                self.0.bits()
            }

            #[inline]
            #[must_use]
            pub const fn is_nan(self) -> bool {
                self.0.is_nan()
            }

            #[inline]
            #[must_use]
            pub const fn abs(self) -> Self {
                Self::from_bits(self.bits() & ($bits::MAX >> 1))
            }

            /// The square root (note 4). A negative number gives a NaN, minus zero itself.
            #[must_use]
            pub fn sqrt(self) -> Self {
                let (root, _): ($soft, _) = top_softfloat::Env::new().sqrt($soft(self.bits()));
                Self::from_bits(root.0)
            }

            #[inline]
            #[must_use]
            pub fn from_i32(value: i32) -> Self {
                Self(chosen::$inner::from_i32(value))
            }

            #[inline]
            #[must_use]
            pub fn from_i64(value: i64) -> Self {
                Self(chosen::$inner::from_i64(value))
            }

            /// The whole part (note 2).
            #[inline]
            #[must_use]
            pub fn to_i32(self) -> i32 {
                self.0.to_i32()
            }

            /// The whole part (note 2).
            #[inline]
            #[must_use]
            pub fn to_i64(self) -> i64 {
                self.0.to_i64()
            }
        }

        impl Add for $name {
            type Output = Self;
            #[inline]
            fn add(self, other: Self) -> Self {
                Self(self.0.add(other.0))
            }
        }

        impl Sub for $name {
            type Output = Self;
            #[inline]
            fn sub(self, other: Self) -> Self {
                Self(self.0.sub(other.0))
            }
        }

        impl Mul for $name {
            type Output = Self;
            #[inline]
            fn mul(self, other: Self) -> Self {
                Self(self.0.mul(other.0))
            }
        }

        impl Div for $name {
            type Output = Self;
            #[inline]
            fn div(self, other: Self) -> Self {
                Self(self.0.div(other.0))
            }
        }

        impl Neg for $name {
            type Output = Self;
            #[inline]
            fn neg(self) -> Self {
                Self::from_bits(self.bits() ^ !($bits::MAX >> 1))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({:#x})"), self.bits())
            }
        }
    };
}

number!(H32, Single, u32, F32);
number!(H64, Double, u64, F64);

impl H32 {
    /// The same number in binary64. Exact.
    #[inline]
    #[must_use]
    pub fn widen(self) -> H64 {
        H64(self.0.widen())
    }
}

impl H64 {
    /// The nearest binary32 number.
    #[inline]
    #[must_use]
    pub fn narrow(self) -> H32 {
        H32(self.0.narrow())
    }
}

#[cfg(test)]
mod tests;

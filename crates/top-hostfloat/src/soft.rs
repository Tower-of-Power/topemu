// SPDX-License-Identifier: MPL-2.0
//! The operations of `host.rs`, computed in integers.

use core::cmp::Ordering;

use top_softfloat::{Env, F32, F64, NanRule, Rounding, ToInt};

use super::{NAN32, NAN64};

/// Every NaN result is the default one, so the hidden payload does not depend on the operands.
const ENV: Env = Env {
    nan: NanRule {
        quiet_bit: true,
        propagate: false,
    },
    ..Env::new()
};

/// The value of a conversion to an integer with these ends (crate note 2).
fn saturated(result: ToInt, low: i64, high: i64) -> i64 {
    match result {
        ToInt::Value(value) => value,
        ToInt::OutOfRange { negative: true } => low,
        ToInt::OutOfRange { negative: false } => high,
        ToInt::Nan => 0,
    }
}

macro_rules! soft {
    ($name:ident, $format:ident, $bits:ident, $nan:ident, $infinity:literal) => {
        #[derive(Clone, Copy)]
        pub(super) struct $name($format);

        impl $name {
            pub(super) const fn from_bits(bits: $bits) -> Self {
                Self($format(bits))
            }

            pub(super) const fn bits(self) -> $bits {
                if self.is_nan() { $nan } else { self.0.0 }
            }

            pub(super) const fn is_nan(self) -> bool {
                self.0.0 & ($bits::MAX >> 1) > $infinity
            }

            pub(super) fn add(self, other: Self) -> Self {
                Self(ENV.add(self.0, other.0).0)
            }

            pub(super) fn sub(self, other: Self) -> Self {
                Self(ENV.sub(self.0, other.0).0)
            }

            pub(super) fn mul(self, other: Self) -> Self {
                Self(ENV.mul(self.0, other.0).0)
            }

            pub(super) fn div(self, other: Self) -> Self {
                Self(ENV.div(self.0, other.0).0)
            }

            pub(super) fn from_i32(value: i32) -> Self {
                Self::from_i64(i64::from(value))
            }

            pub(super) fn from_i64(value: i64) -> Self {
                Self(ENV.from_signed(value).0)
            }

            #[allow(clippy::cast_possible_truncation, reason = "the value has 32 bits")]
            pub(super) fn to_i32(self) -> i32 {
                let (result, _) = ENV.with_rounding(Rounding::Zero).to_signed(self.0, 32);
                saturated(result, i64::from(i32::MIN), i64::from(i32::MAX)) as i32
            }

            pub(super) fn to_i64(self) -> i64 {
                let (result, _) = ENV.with_rounding(Rounding::Zero).to_signed(self.0, 64);
                saturated(result, i64::MIN, i64::MAX)
            }
        }

        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                self.partial_cmp(other) == Some(Ordering::Equal)
            }
        }

        impl PartialOrd for $name {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                ENV.compare(self.0, other.0, false).0
            }
        }
    };
}

soft!(Single, F32, u32, NAN32, 0x7F80_0000);
soft!(Double, F64, u64, NAN64, 0x7FF0_0000_0000_0000);

impl Single {
    pub(super) fn widen(self) -> Double {
        Double(ENV.convert(self.0).0)
    }
}

impl Double {
    pub(super) fn narrow(self) -> Single {
        Single(ENV.convert(self.0).0)
    }
}

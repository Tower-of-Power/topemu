// SPDX-License-Identifier: MPL-2.0
//! The two storage formats and their fields (IEEE 754 section 3).

/// What a stored value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    Zero,
    /// Non-zero with the minimum exponent and no hidden bit.
    Subnormal,
    Normal,
    Infinity,
    /// Quiet or signalling; [`crate::NanRule`] tells them apart.
    Nan,
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for super::F32 {}
    impl Sealed for super::F64 {}
}

/// A storage format. Implemented by [`F32`] and [`F64`] only.
pub trait Float: Copy + Eq + sealed::Sealed {
    /// Stored fraction bits.
    const FRACTION: u32;
    /// Exponent bits.
    const EXPONENT: u32;

    /// The bits, zero-extended.
    fn raw(self) -> u64;
    /// From the low bits of `raw`; higher bits are ignored.
    fn from_raw(raw: u64) -> Self;

    #[must_use]
    fn is_negative(self) -> bool {
        self.raw() >> (Self::FRACTION + Self::EXPONENT) & 1 != 0
    }

    /// The value with its sign inverted, NaNs included.
    #[must_use]
    fn negate(self) -> Self {
        Self::from_raw(self.raw() ^ 1 << (Self::FRACTION + Self::EXPONENT))
    }

    #[must_use]
    fn classify(self) -> Class {
        let fraction = self.raw() & fraction_mask::<Self>();
        match (biased::<Self>(self), fraction) {
            (0, 0) => Class::Zero,
            (0, _) => Class::Subnormal,
            (e, 0) if e == exponent_max::<Self>() => Class::Infinity,
            (e, _) if e == exponent_max::<Self>() => Class::Nan,
            _ => Class::Normal,
        }
    }
}

/// binary32 as its 32 bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct F32(pub u32);

/// binary64 as its 64 bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct F64(pub u64);

impl Float for F32 {
    const FRACTION: u32 = 23;
    const EXPONENT: u32 = 8;
    fn raw(self) -> u64 {
        u64::from(self.0)
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the contract keeps the low bits"
    )]
    fn from_raw(raw: u64) -> Self {
        Self(raw as u32)
    }
}

impl Float for F64 {
    const FRACTION: u32 = 52;
    const EXPONENT: u32 = 11;
    fn raw(self) -> u64 {
        self.0
    }
    fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
}

pub const fn fraction_mask<F: Float>() -> u64 {
    (1 << F::FRACTION) - 1
}

/// Largest biased exponent: infinities and NaNs.
pub const fn exponent_max<F: Float>() -> i32 {
    (1 << F::EXPONENT) - 1
}

pub const fn bias<F: Float>() -> i32 {
    (1 << (F::EXPONENT - 1)) - 1
}

/// Exponent of the last significand bit of the smallest numbers.
pub const fn min_quantum<F: Float>() -> i32 {
    1 - bias::<F>() - F::FRACTION as i32
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the mask keeps at most 11 bits"
)]
pub fn biased<F: Float>(x: F) -> i32 {
    (x.raw() >> F::FRACTION) as i32 & exponent_max::<F>()
}

/// Assemble a value. A `significand` that has the hidden bit is stored with `biased` as its
/// exponent; one that does not is a subnormal or zero and needs `biased` = 0.
pub fn pack<F: Float>(negative: bool, biased: i32, significand: u64) -> F {
    let sign = u64::from(negative) << (F::FRACTION + F::EXPONENT);
    let exponent = (biased as u64) << F::FRACTION;
    F::from_raw(sign | exponent | significand & fraction_mask::<F>())
}

pub fn zero<F: Float>(negative: bool) -> F {
    pack(negative, 0, 0)
}

pub fn infinity<F: Float>(negative: bool) -> F {
    pack(negative, exponent_max::<F>(), 0)
}

/// The exact value `significand * 2^quantum` of a finite number, without its sign.
pub fn magnitude<F: Float>(x: F) -> (i32, u64) {
    let fraction = x.raw() & fraction_mask::<F>();
    match biased(x) {
        0 => (min_quantum::<F>(), fraction),
        e => (min_quantum::<F>() + e - 1, fraction | 1 << F::FRACTION),
    }
}

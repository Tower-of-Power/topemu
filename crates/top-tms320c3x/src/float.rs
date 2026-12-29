// SPDX-License-Identifier: MPL-2.0
//! TI arithmetic. Internal significands use signed units of 2^-31.
//! The binary point moves only at the common normalization boundary.
use crate::regs::{N, UF, V, Z};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Float(u64);

/// Arithmetic result with transient flags, before applying instruction masks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Result40 {
    pub value: Float,
    pub flags: u32,
}

impl Float {
    pub const ZERO: Self = Self(0x0080_0000_0000);
    pub const MAX: Self = Self(0x007f_7fff_ffff);
    pub const MIN: Self = Self(0x007f_8000_0000);

    #[must_use]
    pub const fn raw(bits: u64) -> Self {
        Self(bits & 0x00ff_ffff_ffff)
    }
    #[must_use]
    pub const fn bits(self) -> u64 {
        self.0
    }
    #[must_use]
    pub fn from_ti32(word: u32) -> Self {
        Self(u64::from(word) << 8)
    }
    #[must_use]
    pub const fn to_ti32(self) -> u32 {
        (self.0 >> 8) as u32
    }
    #[must_use]
    pub fn from_external(word: u16) -> Self {
        Self::from_ti32(u32::from(word) << 16)
    }
    #[must_use]
    pub fn from_short(word: u16) -> Self {
        let exponent = (word as i16) >> 12;
        if exponent == -8 {
            Self::ZERO
        } else {
            Self((u64::from(exponent as u8) << 32) | (u64::from(word & 0xfff) << 20))
        }
    }
    fn exponent(self) -> i32 {
        i32::from((self.0 >> 32) as i8)
    }
    #[must_use]
    pub fn is_zero(self) -> bool {
        self.exponent() == -128
    }
    fn significand(self) -> i64 {
        if self.is_zero() {
            return 0;
        }
        let stored = i64::from(self.0 as i32);
        if stored < 0 {
            stored - (1 << 31)
        } else {
            stored + (1 << 31)
        }
    }
    pub(crate) fn result(self) -> Result40 {
        let flags = if self.is_zero() {
            Z
        } else if self.0 & (1 << 31) != 0 {
            N
        } else {
            0
        };
        Result40 { value: self, flags }
    }
    fn normalize(m: i64, mut exponent: i32) -> Result40 {
        if m == 0 {
            return Self::ZERO.result();
        }
        // Count bits above the last sign repetition. Complementing negatives
        // puts exact negative powers of two in the preceding exponent bin.
        let magnitude = if m < 0 { !m } else { m };
        let shift = 32 - magnitude.leading_zeros() as i32;
        exponent += shift;
        if exponent < -127 {
            return Result40 {
                value: Self::ZERO,
                flags: UF | if m < 0 { N } else { 0 },
            };
        }
        if exponent > 127 {
            return Result40 {
                value: if m < 0 { Self::MIN } else { Self::MAX },
                flags: V | if m < 0 { N } else { 0 },
            };
        }
        let scaled = if shift < 0 { m << (-shift) } else { m >> shift };
        let fraction = (scaled as u32 & 0x7fff_ffff) | (u32::from(m < 0) << 31);
        Self((u64::from(exponent as u8) << 32) | u64::from(fraction)).result()
    }
    #[must_use]
    pub fn from_i32(n: i32) -> Self {
        Self::normalize(i64::from(n), 31).value
    }
    #[must_use]
    pub fn fix(self) -> (i32, u32) {
        let m = self.significand();
        let e = self.exponent();
        let n = if e > 31 {
            if m < 0 { i64::MIN } else { i64::MAX }
        } else {
            m >> (31 - e).min(63)
        };
        let clipped = n.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
        (clipped as i32, if n == clipped { 0 } else { V })
    }
    #[must_use]
    pub fn to_i32(self) -> i32 {
        self.fix().0
    }
    #[must_use]
    pub fn norm(self) -> Result40 {
        Self::normalize(i64::from(self.0 as i32), self.exponent())
    }
    #[must_use]
    pub fn rnd(self) -> Result40 {
        if self.is_zero() {
            return Result40 {
                value: Self::ZERO,
                flags: UF,
            };
        }
        let mut r = Self::normalize(self.significand() + 128, self.exponent());
        r.value.0 &= !255;
        r
    }
    fn sum(self, rhs: Self, subtract: bool) -> Result40 {
        let e = self.exponent().max(rhs.exponent());
        let aligned = |v: Self| v.significand() >> (e - v.exponent()).min(63);
        Self::normalize(
            if subtract {
                aligned(self) - aligned(rhs)
            } else {
                aligned(self) + aligned(rhs)
            },
            e,
        )
    }
    #[must_use]
    pub fn addf(self, rhs: Self) -> Result40 {
        self.sum(rhs, false)
    }
    #[must_use]
    pub fn subf(self, rhs: Self) -> Result40 {
        self.sum(rhs, true)
    }
    #[must_use]
    pub fn cmpf(self, rhs: Self) -> u32 {
        self.subf(rhs).flags
    }
    #[must_use]
    pub fn mpyf(self, rhs: Self) -> Result40 {
        let product = (self.significand() >> 8) * (rhs.significand() >> 8);
        Self::normalize(product, self.exponent() + rhs.exponent() - 15)
    }
    #[must_use]
    pub fn absf(self) -> Result40 {
        Self::normalize(self.significand().abs(), self.exponent())
    }
    #[must_use]
    pub fn negf(self) -> Result40 {
        Self::normalize(-self.significand(), self.exponent())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_short_formats() {
        for word in 0..=u16::MAX {
            let extended = Float::from_short(word);
            let e = i32::from(word >> 12);
            let power = if e >= 8 { e - 16 } else { e };
            let single = if power == -8 {
                0x8000_0000
            } else {
                (power as u32) << 24 | u32::from(word & 4095) << 12
            };
            assert_eq!(extended.to_ti32(), single);
            assert_eq!(Float::from_external(word).bits(), u64::from(word) << 24);
        }
    }
    #[test]
    fn normalized_integers_and_products() {
        for n in -256..=256 {
            let x = Float::from_i32(n);
            assert_eq!(x.to_i32(), n);
            assert_eq!(x.addf(x.negf().value).flags, Z);
            for k in -32..=32 {
                let y = Float::from_i32(k);
                assert_eq!(x.mpyf(y).value, Float::from_i32(n * k));
                assert_eq!(x.subf(y).value, Float::from_i32(n - k));
                assert_eq!(x.addf(y).value, Float::from_i32(n + k));
            }
        }
        for n in [i32::MIN, i32::MAX, -1, 0, 1] {
            assert_eq!(Float::from_i32(n).fix(), (n, 0));
        }
        assert_eq!(Float::MAX.fix(), (i32::MAX, V));
        assert_eq!(Float::MIN.fix(), (i32::MIN, V));
    }
    #[test]
    fn ti_examples_and_boundaries() {
        for (n, bits) in [
            (0, 0x8000_0000),
            (1, 0),
            (-1, 0xff80_0000),
            (-2, 0x0080_0000),
        ] {
            assert_eq!(Float::from_i32(n).to_ti32(), bits);
        }
        let half = Float::from_ti32(0xff00_0000);
        assert_eq!(half.addf(half).value.bits(), 0);
        assert_eq!(Float::from_ti32(0x00c0_0000).to_i32(), -2);
        assert_eq!(
            Float::raw(0x005c_8000_f971).absf().value.bits(),
            0x005c_7fff_068f
        );
        assert_eq!(
            Float::MIN.absf(),
            Result40 {
                value: Float::MAX,
                flags: V
            }
        );
        assert_eq!(Float::from_ti32(0x8100_0000).mpyf(half).flags, UF);
        assert_eq!(Float::raw(0x0080_0000_0001).norm().flags, UF);
        assert_eq!(Float::ZERO.norm().flags, Z);
        assert_eq!(Float::ZERO.rnd().flags, UF);
        for guard in 0..=255 {
            let x = Float::raw(guard);
            assert_eq!(x.mpyf(x).value.bits(), 0);
            assert_eq!(x.rnd().value.to_ti32(), u32::from(guard >= 128));
            assert_eq!(
                Float::raw(0xc000_0000 | guard).rnd().value.to_ti32(),
                0x00c0_0000 + u32::from(guard >= 128)
            );
        }
        for e in -127_i32..=127 {
            let x = Float::from_ti32((e as u32) << 24);
            assert_eq!(x.mpyf(Float::raw(0)).value, x);
            assert_eq!(x.cmpf(x), Z);
            if e > -127 {
                assert_eq!(x.negf().value.negf().value, x);
            }
        }
    }
}

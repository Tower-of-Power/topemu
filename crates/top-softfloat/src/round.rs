// SPDX-License-Identifier: MPL-2.0
//! The only place where a result loses precision.

use crate::format::{bias, exponent_max, infinity, min_quantum, pack};
use crate::{Env, Flags, Float, Rounding};

/// A non-zero magnitude `(significand + r) * 2^quantum`, where `r` is zero, or lies strictly
/// between 0 and 1 when `sticky` is set. A sticky value must carry at least two more
/// significand bits than the format it is rounded to.
#[derive(Clone, Copy, Debug)]
pub struct Exact {
    pub negative: bool,
    pub quantum: i32,
    pub significand: u128,
    pub sticky: bool,
}

impl Exact {
    pub const fn length(&self) -> i32 {
        128 - self.significand.leading_zeros() as i32
    }

    /// Round to a multiple of `2^quantum`. Returns the multiple, whether it is inexact and
    /// whether the magnitude grew.
    pub fn round_at(&self, quantum: i32, rounding: Rounding) -> (u128, bool, bool) {
        let shift = quantum - self.quantum;
        if shift <= 0 {
            debug_assert!(!self.sticky && self.length() - shift <= 128);
            return (self.significand << -shift, false, false);
        }
        // `above_half` and `half` describe the part that is cut off.
        let (kept, rest, half) = match shift {
            1..128 => {
                let kept = self.significand >> shift;
                (kept, self.significand - (kept << shift), 1 << (shift - 1))
            }
            128 => (0, self.significand, 1 << 127),
            // Below a quarter of the quantum: only "not zero" matters.
            _ => (0, 1, 2),
        };
        let inexact = rest != 0 || self.sticky;
        let up = match rounding {
            Rounding::Nearest => rest > half || rest == half && (self.sticky || kept & 1 != 0),
            Rounding::Zero => false,
            Rounding::Up => inexact && !self.negative,
            Rounding::Down => inexact && self.negative,
        };
        (kept + u128::from(up), inexact, up)
    }

    /// Round once to format `D` (IEEE 754 sections 4 and 7).
    pub fn round<D: Float>(mut self, env: Env) -> (D, Flags) {
        let precision = D::FRACTION as i32 + 1;
        let wrap = 3 << (D::EXPONENT - 2);
        let unbounded = self.quantum + self.length() - precision;
        let tiny = unbounded < min_quantum::<D>()
            && !(env.tiny_after_rounding && {
                let (rounded, ..) = self.round_at(unbounded, env.rounding);
                unbounded + 1 == min_quantum::<D>() && rounded >> precision != 0
            });
        let quantum = if tiny && env.wrap_underflow && unbounded + wrap >= min_quantum::<D>() {
            self.quantum += wrap;
            unbounded + wrap
        } else {
            unbounded.max(min_quantum::<D>())
        };
        let (mut significand, inexact, up) = self.round_at(quantum, env.rounding);
        let mut biased = quantum - min_quantum::<D>() + 1;
        if significand >> precision != 0 {
            significand >>= 1;
            biased += 1;
        }
        let mut flags = Flags::INEXACT.when(inexact) | Flags::ROUNDED_UP.when(up);
        flags = flags | Flags::UNDERFLOW.when(tiny && (inexact || env.wrap_underflow));
        if biased >= exponent_max::<D>() {
            flags = flags | Flags::OVERFLOW;
            if env.wrap_overflow && biased - wrap < exponent_max::<D>() {
                biased -= wrap;
            } else {
                let to_infinity = match env.rounding {
                    Rounding::Nearest => true,
                    Rounding::Zero => false,
                    Rounding::Up => !self.negative,
                    Rounding::Down => self.negative,
                };
                let value = if to_infinity {
                    infinity(self.negative)
                } else {
                    pack(self.negative, 2 * bias::<D>(), u64::MAX)
                };
                return (value, flags | Flags::INEXACT);
            }
        }
        if significand >> (precision - 1) == 0 {
            biased = 0;
        }
        #[allow(
            clippy::cast_possible_truncation,
            reason = "at most 53 significand bits remain"
        )]
        let significand = significand as u64;
        (pack(self.negative, biased, significand), flags)
    }
}

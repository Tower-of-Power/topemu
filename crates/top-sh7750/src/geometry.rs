// SPDX-License-Identifier: MPL-2.0
//! SH-4 instructions for 3D geometry: FIPR, FTRV, FSRRA and FSCA.
//!
//! # Overview
//!
//! All four are approximations that trade accuracy for speed. **\[2] §6.6 and
//! \[4]; high unless stated.**
//!
//! | Instruction | Result |
//! |---|---|
//! | FIPR FVm,FVn | inner product of two vectors, to the last register of FVn |
//! | FTRV XMTRX,FVn | the 4 × 4 matrix in the back bank times FVn, to FVn |
//! | FSRRA FRn | 1 / square root of FRn |
//! | FSCA FPUL,DRn | sine and cosine of FPUL / 65536 turns, to the pair DRn |
//!
//! # Behaviour and quirks
//!
//! 1. **Sums of products.** Each product is cut to 28 bits. The four are lined
//!    up with the largest one in 30 bits, added, and rounded once. (\[4], high;
//!    which way the two first steps round is not documented, they cut off here,
//!    U-5205)
//! 2. **Small products are lost** next to large ones, even when the large ones
//!    cancel out. (\[2] §6.6.1 and the example of §6.7.2)
//! 3. **Special operands of FIPR and FTRV.** A signalling NaN, zero times
//!    infinity, and infinities of both signs are invalid operations. Another
//!    NaN gives the quiet NaN, without a cause of its own.
//! 4. **Denormals in FIPR and FTRV** with FPSCR.DN clear are used as they are.
//!    \[2] gives their number of significant digits and \[4] does not list the FPU
//!    error for these instructions. (medium, U-5205)
//! 5. **Inexact** is always reported by FIPR, FTRV and FSCA, and by FSRRA for a
//!    positive normal operand.
//! 6. **Traps.** FTRV traps when invalid, overflow, underflow or inexact is
//!    enabled, whatever the operands are. FIPR does for underflow and inexact,
//!    and for overflow when a product has an exponent of FC or more. (medium for
//!    the last limit, U-5208)
//! 7. **FSRRA.** Zero gives an infinity of its sign and a division by zero, a
//!    negative number is an invalid operation, and a positive denormal raises
//!    the FPU error with FPSCR.DN clear. The result here is the nearest number;
//!    the chip promises an error of at most 2^-21. (U-5201)
//! 8. **FSCA** uses the low 16 bits of FPUL. The results here are the nearest
//!    numbers; the chip promises an error of at most 2^-21. (U-5201)
//! 9. FPSCR.PR must be clear for all four. This model does not look at it.
//!    (U-5202)
//!
//! # Known unknowns
//!
//! U-5201, U-5202, U-5205 and U-5208.
//!
//! # References
//!
//! See the crate root header: \[2] section 6 (FPU), \[4].
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "no number here is near the limits of its type"
)]
use top_softfloat::{Class, Env, F32, F64, Float};

use crate::decode::{self, Op};
use crate::fpu::{Cause, FpuTrap, Unit, exponent, is, signed_zero};
use crate::regs::{Registers, fpscr};

type Vector = [F32; 4];

/// A product that is not zero: `significand` × 2^(`top` - 28).
#[derive(Clone, Copy)]
struct Product {
    negative: bool,
    /// Exponent above the leading bit.
    top: i32,
    /// 28 bits, the highest one set.
    significand: u64,
}

impl Product {
    fn new(a: F32, b: F32) -> Option<Self> {
        let parts = |x: F32| {
            let fraction = u64::from(x.0 & 0x7F_FFFF);
            match exponent(x) {
                0 => (fraction, -149),
                exponent => (fraction | 0x80_0000, exponent - 150),
            }
        };
        let ((a_significand, a_quantum), (b_significand, b_quantum)) = (parts(a), parts(b));
        let product = a_significand * b_significand;
        // At most 48 bits.
        let length = product.checked_ilog2()? + 1;
        let significand = if length > 28 {
            product >> (length - 28)
        } else {
            product << (28 - length)
        };
        Some(Self {
            negative: a.is_negative() != b.is_negative(),
            top: a_quantum + b_quantum + length as i32,
            significand,
        })
    }

    /// The value in units of 2^(`top` - 30), cut off (quirk 1).
    fn aligned(self, top: i32) -> i64 {
        let distance = top.abs_diff(self.top);
        let value = (self.significand << 2).checked_shr(distance).unwrap_or(0) as i64;
        if self.negative { -value } else { value }
    }
}

/// The inner product (quirks 1 to 5).
fn inner_product(unit: Unit, a: Vector, b: Vector) -> (F32, Cause) {
    let env = unit.env;
    let (a, b) = (a.map(|x| unit.operand(x)), b.map(|x| unit.operand(x)));
    let pairs = [0, 1, 2, 3].map(|n| (a[n], b[n]));
    let negative = |(a, b): (F32, F32)| a.is_negative() != b.is_negative();

    let mut infinities = [false; 2];
    let mut invalid = false;
    let mut nan = false;
    for (a, b) in pairs {
        invalid |= env.is_signalling(a) || env.is_signalling(b);
        nan |= is(a, Class::Nan) || is(b, Class::Nan);
        if is(a, Class::Infinity) || is(b, Class::Infinity) {
            invalid |= is(a, Class::Zero) || is(b, Class::Zero);
            infinities[usize::from(negative((a, b)))] = true;
        }
    }
    if invalid || (!nan && infinities == [true; 2]) {
        return (env.default_nan(), fpscr::INVALID | fpscr::INEXACT);
    }
    if nan {
        return (env.default_nan(), fpscr::INEXACT);
    }
    if infinities != [false; 2] {
        let sign = u32::from(infinities[1]) << 31;
        return (F32(sign | 0x7F80_0000), fpscr::INEXACT);
    }

    let products = pairs.map(|(a, b)| Product::new(a, b));
    let Some(top) = products.iter().flatten().map(|item| item.top).max() else {
        // Zeros only.
        return (signed_zero(pairs.into_iter().all(negative)), fpscr::INEXACT);
    };
    let sum: i64 = products
        .iter()
        .flatten()
        .map(|product| product.aligned(top))
        .sum();
    // The sum fits a double, so only the conversion rounds.
    let sum: F64 = scaled(env, sum, top - 30);
    let (value, cause) = unit.deliver::<F32>(env.convert(sum));
    (value, cause | fpscr::INEXACT)
}

/// `value` × 2^`exponent`, for a result that is a normal number or zero.
fn scaled<F: Float>(env: Env, value: i64, exponent: i32) -> F {
    let (value, _): (F, _) = env.from_signed(value);
    if is(value, Class::Zero) {
        return value;
    }
    let step = i64::from(exponent) << F::FRACTION;
    F::from_raw(value.raw().wrapping_add_signed(step))
}

fn enabled(unit: Unit, causes: Cause) -> bool {
    unit.enable & causes != 0
}

/// FIPR FVm,FVn.
fn fipr(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let vector = |number: usize| [0, 1, 2, 3].map(|n| F32(regs.fr[4 * number + n]));
    let (a, b) = (vector(decode::fv_n(word)), vector(decode::fv_m(word)));
    let large = a
        .iter()
        .zip(&b)
        .any(|(&a, &b)| exponent(a) + exponent(b) - 127 >= 0xFC);
    let early = enabled(unit, fpscr::UNDERFLOW | fpscr::INEXACT)
        || (large && enabled(unit, fpscr::OVERFLOW));
    let (value, cause) = inner_product(unit, a, b);
    unit.report(regs, cause, early)?;
    regs.fr[4 * decode::fv_n(word) + 3] = value.0;
    Ok(())
}

/// FTRV XMTRX,FVn. The matrix is stored column by column.
fn ftrv(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let first = 4 * decode::fv_n(word);
    let vector = [0, 1, 2, 3].map(|n| F32(regs.fr[first + n]));
    let results = [0, 1, 2, 3].map(|row| {
        let row = [0, 1, 2, 3].map(|column| F32(regs.xf[4 * column + row]));
        inner_product(unit, row, vector)
    });
    let cause = results.iter().fold(0, |all, (_, cause)| all | cause);
    let early = enabled(
        unit,
        fpscr::INVALID | fpscr::OVERFLOW | fpscr::UNDERFLOW | fpscr::INEXACT,
    );
    unit.report(regs, cause, early)?;
    for (n, (value, _)) in results.into_iter().enumerate() {
        regs.fr[first + n] = value.0;
    }
    Ok(())
}

/// FSRRA FRn (quirk 7).
fn fsrra(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let env = Env::new();
    let field = decode::n(word);
    let x = unit.operand(F32(regs.fr[field]));
    let invalid = (unit.env.default_nan(), fpscr::INVALID);
    let (value, cause) = match x.classify() {
        Class::Nan if unit.env.is_signalling(x) => invalid,
        Class::Nan => (unit.env.default_nan(), 0),
        Class::Zero => (F32(x.0 | 0x7F80_0000), fpscr::DIVIDE_BY_ZERO),
        _ if x.is_negative() => invalid,
        Class::Infinity => (F32(0), 0),
        Class::Subnormal => (x, fpscr::FPU_ERROR),
        Class::Normal => {
            let (root, _): (F64, _) = env.sqrt(x);
            let one = F64(0x3FF0_0000_0000_0000);
            let (inverse, _): (F64, _) = env.div(one, root);
            let (value, _) = env.convert(inverse);
            (value, fpscr::INEXACT)
        }
    };
    unit.report(regs, cause, false)?;
    regs.fr[field] = value.0;
    Ok(())
}

/// FSCA FPUL,DRn (quirk 8).
fn fsca(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    unit.report(regs, fpscr::INEXACT, false)?;
    let angle = regs.fpul & 0xFFFF;
    let first = 2 * decode::dr_n(word);
    regs.fr[first] = sine(angle).0;
    regs.fr[first + 1] = sine(angle + QUARTER).0;
    Ok(())
}

/// A quarter of a turn.
const QUARTER: u32 = 0x4000;
/// Fraction bits of the numbers in [`sine_of_quarter`].
const SCALE: u32 = 62;
const PI: u128 = 14_488_038_916_154_245_685;

/// The sine of `angle` / 65536 turns, rounded to nearest.
fn sine(angle: u32) -> F32 {
    let place = angle % QUARTER;
    let half_turn = angle / (2 * QUARTER) % 2 == 1;
    let magnitude = if angle / QUARTER % 2 == 0 {
        sine_of_quarter(place)
    } else {
        sine_of_quarter(QUARTER - place)
    };
    let value = if half_turn { -magnitude } else { magnitude };
    scaled(Env::new(), value, -(SCALE as i32))
}

/// The sine of `angle` from 0 to a quarter turn, from its power series. It goes
/// up to an eighth of a turn; beyond that the cosine of the rest is used.
fn sine_of_quarter(angle: u32) -> i64 {
    let radians = |angle: u32| multiply_shift(u128::from(angle), PI, 15);
    let value = if angle <= QUARTER / 2 {
        let x = radians(angle);
        multiply_shift(x.into(), series(x, 19).into(), SCALE)
    } else {
        series(radians(QUARTER - angle), 18)
    };
    value as i64
}

/// 1 - x²/(n(n-1)) × (1 - x²/((n-2)(n-3)) × ...), written from the inside out:
/// the cosine of `x` for an even `last`, the sine divided by `x` for an odd one.
fn series(x: u64, last: u64) -> u64 {
    const ONE: u64 = 1 << SCALE;
    let square = u128::from(multiply_shift(x.into(), x.into(), SCALE));
    let mut value = ONE;
    let mut n = last;
    while n > 1 {
        value = ONE - multiply_shift(square, value.into(), SCALE) / (n * (n - 1));
        n -= 2;
    }
    value
}

/// `a` × `b` / 2^`shift`, for a result of at most 64 bits.
const fn multiply_shift(a: u128, b: u128, shift: u32) -> u64 {
    ((a * b) >> shift) as u64
}

/// Runs FIPR, FTRV, FSRRA or FSCA. Returns `Ok(false)` for another `op`.
pub(crate) fn execute(regs: &mut Registers, op: Op, word: u16) -> Result<bool, FpuTrap> {
    match op {
        Op::Fipr => fipr(regs, word)?,
        Op::Ftrv => ftrv(regs, word)?,
        Op::Fsrra => fsrra(regs, word)?,
        Op::Fsca => fsca(regs, word)?,
        _ => return Ok(false),
    }
    Ok(true)
}

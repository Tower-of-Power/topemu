// SPDX-License-Identifier: MPL-2.0
//! SH-4 FPU arithmetic: add, subtract, multiply, divide, square root,
//! multiply-add, compare and the conversions, in single and double
//! precision, with the FPSCR cause, flag and enable fields.
//!
//! # Overview
//!
//! **Official · \[1] FPU chapter and instruction descriptions, read through
//! \[4]; high unless stated.** [`execute_fpu`] runs one instruction. The
//! arithmetic itself is `top-softfloat`: integers only, the same bits on
//! every host. This module adds what is particular to the SH-4: the operand
//! classes, the denormal rules, the FPSCR fields and the trap conditions.
//! The forms that only move or flip bits are in [`crate::isa`], and FIPR,
//! FTRV, FSRRA and FSCA are in [`crate::geometry`].
//!
//! # Behaviour and quirks
//!
//! 1. **Precision.** FPSCR.PR selects double. The register field of a double
//!    is even; the low bit of an odd field is ignored here (U-5202). FMAC
//!    exists in single precision only, FCNVSD and FCNVDS with PR set only;
//!    this model runs them whatever PR says (U-5202).
//! 2. **Rounding.** FPSCR.RM 0 is to nearest, 1 toward zero. The other two
//!    values are reserved; this model looks at the low bit only.
//! 3. **NaN.** A NaN is *signalling* when the first fraction bit is set, the
//!    opposite of the usual encoding. Every NaN result is the quiet NaN
//!    `7FBFFFFF`, or `7FF7FFFF_FFFFFFFF` in double. A signalling operand
//!    is an invalid operation.
//! 4. **Denormals, FPSCR.DN set.** A denormalised operand counts as a zero
//!    of its sign. A denormalised result becomes a zero of its sign and
//!    reports underflow and inexact (**medium** for the flags, U-5205).
//! 5. **Denormals, FPSCR.DN clear.** A denormalised operand raises the FPU
//!    error exception, which has no enable bit. NaN operands go first, and
//!    so does a division of a denormal by zero. FCMP and FTRC take
//!    denormals as they are and never raise it. The square root of a
//!    negative denormal is an invalid operation.
//! 6. **FPSCR fields.** Every instruction here replaces the cause field and
//!    adds the causes to the sticky flag field.
//! 7. **Traps.** A cause whose enable bit is set raises the FPU exception;
//!    the destination and T keep their values, cause and flag are written.
//!    With normal operands the arithmetic forms also trap *before* they know
//!    the result: always when inexact is enabled, and on exponent ranges
//!    when overflow or underflow is enabled. The ranges are in
//!    [`Watch`] (**medium**, U-5208).
//! 8. **FTRC** truncates whatever RM says and does not report inexact. Out
//!    of range gives `7FFFFFFF` or `80000000` by sign, a NaN gives
//!    `80000000`, all as invalid operations.
//! 9. **FCMP/GT** treats a quiet NaN as invalid, FCMP/EQ only a signalling
//!    one. Unordered clears T.
//! 10. **FMAC** rounds once.
//!
//! # Known unknowns
//!
//! - U-5205 for denormal results, U-5208 for the early traps.
//!
//! # References
//!
//! See the crate root header: \[1] FPU chapter (data formats, FPSCR,
//! exceptions), \[4].
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
use core::cmp::Ordering;

use top_softfloat::{Class, Env, F32, F64, Flags, Float, NanRule, Rounding, ToInt};

use crate::decode::{self, Op};
use crate::geometry;
use crate::regs::{Registers, fpscr, sr};

/// The instruction ended in an FPU exception. FPSCR is written, the
/// destination is not.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FpuTrap;

/// Cause bits as [`fpscr::INEXACT`] and its neighbours name them.
pub(crate) type Cause = u32;

/// A format with its registers: FRn, or DRn from the upper three bits of
/// the field.
trait Operand: Float {
    fn get(regs: &Registers, field: usize) -> Self;
    fn set(self, regs: &mut Registers, field: usize);
}

impl Operand for F32 {
    fn get(regs: &Registers, field: usize) -> Self {
        Self(regs.fr[field])
    }
    fn set(self, regs: &mut Registers, field: usize) {
        regs.fr[field] = self.0;
    }
}

impl Operand for F64 {
    fn get(regs: &Registers, field: usize) -> Self {
        Self(regs.dr(field >> 1))
    }
    fn set(self, regs: &mut Registers, field: usize) {
        regs.set_dr(field >> 1, self.0);
    }
}

/// Exponent ranges that make an enabled overflow or underflow trap before
/// the result is known (quirk 7).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Watch {
    overflow: bool,
    underflow: bool,
}

/// Biased exponent of a value.
pub(crate) fn exponent<F: Float>(x: F) -> i32 {
    ((x.raw() >> F::FRACTION) & ((1 << F::EXPONENT) - 1)) as i32
}

/// The largest biased exponent of a finite value: FE or 7FE.
fn top<F: Float>() -> i32 {
    (1 << F::EXPONENT) - 2
}

fn bias<F: Float>() -> i32 {
    top::<F>() / 2
}

impl Watch {
    /// Sum of two values, with the sign of a subtraction already applied.
    fn sum<F: Float>(a: F, b: F) -> Self {
        let same_sign = a.is_negative() == b.is_negative();
        let highest = exponent(a).max(exponent(b));
        // One more than the fraction width: 18 or 35 hexadecimal.
        let low = F::FRACTION as i32 + 1;
        Self {
            overflow: same_sign && highest >= top::<F>(),
            underflow: !same_sign && highest <= low,
        }
    }

    fn product<F: Float>(a: F, b: F) -> Self {
        let sum = exponent(a) + exponent(b) - bias::<F>();
        Self {
            overflow: sum >= top::<F>(),
            underflow: sum <= 0,
        }
    }

    fn quotient<F: Float>(a: F, b: F) -> Self {
        let difference = exponent(a) - exponent(b) + bias::<F>();
        Self {
            overflow: difference > top::<F>(),
            underflow: difference <= 1,
        }
    }

    /// FR0 × FRm + FRn.
    fn multiply_add(a: F32, c: F32, b: F32) -> Self {
        let product = exponent(a) + exponent(c) - bias::<F32>();
        let addend = exponent(b);
        Self {
            overflow: product >= 0xFD || addend >= 0xFD,
            underflow: product <= 0x2E || addend <= 0x2E,
        }
    }

    /// Double to single.
    fn narrow(x: F64) -> Self {
        Self {
            overflow: exponent(x) >= 0x47E,
            underflow: exponent(x) <= 0x380,
        }
    }
}

/// The parts of FPSCR the arithmetic looks at.
#[derive(Clone, Copy)]
pub(crate) struct Unit {
    pub(crate) env: Env,
    flush: bool,
    pub(crate) enable: Cause,
}

impl Unit {
    pub(crate) fn new(value: u32) -> Self {
        Self {
            env: Env {
                rounding: if value & 1 == 0 {
                    Rounding::Nearest
                } else {
                    Rounding::Zero
                },
                nan: NanRule {
                    quiet_bit: false,
                    propagate: false,
                },
                tiny_after_rounding: true,
                wrap_overflow: false,
                wrap_underflow: false,
            },
            flush: value & fpscr::DN != 0,
            enable: (value & fpscr::ENABLE_MASK) >> fpscr::ENABLE_SHIFT,
        }
    }

    /// The operand as the arithmetic sees it (quirk 4).
    pub(crate) fn operand<F: Float>(self, x: F) -> F {
        if self.flush && x.classify() == Class::Subnormal {
            signed_zero(x.is_negative())
        } else {
            x
        }
    }

    /// The result and its causes, with a denormal flushed (quirk 4).
    pub(crate) fn deliver<F: Float>(self, (value, flags): (F, Flags)) -> (F, Cause) {
        // The five IEEE bits are in FPSCR order.
        let cause = Cause::from(flags.intersection(Flags::IEEE).bits());
        if self.flush && value.classify() == Class::Subnormal {
            let zero = signed_zero(value.is_negative());
            return (zero, cause | fpscr::UNDERFLOW | fpscr::INEXACT);
        }
        (value, cause)
    }

    /// True when an enabled condition traps before the result is known.
    fn early(self, watch: Watch) -> bool {
        self.enable & fpscr::INEXACT != 0
            || (self.enable & fpscr::OVERFLOW != 0 && watch.overflow)
            || (self.enable & fpscr::UNDERFLOW != 0 && watch.underflow)
    }

    /// Writes the cause and flag fields and says whether the destination may
    /// be written (quirks 6 and 7).
    pub(crate) fn report(
        self,
        regs: &mut Registers,
        cause: Cause,
        early: bool,
    ) -> Result<(), FpuTrap> {
        let sticky = cause & !fpscr::FPU_ERROR;
        regs.fpscr = (regs.fpscr & !fpscr::CAUSE_MASK)
            | (cause << fpscr::CAUSE_SHIFT)
            | (sticky << fpscr::FLAG_SHIFT);
        if early || cause & (self.enable | fpscr::FPU_ERROR) != 0 {
            Err(FpuTrap)
        } else {
            Ok(())
        }
    }

    /// Reports, and writes `value` to the register when nothing trapped.
    fn finish<F: Operand>(
        self,
        regs: &mut Registers,
        field: usize,
        (value, cause): (F, Cause),
        early: bool,
    ) -> Result<(), FpuTrap> {
        self.report(regs, cause, early)?;
        value.set(regs, field);
        Ok(())
    }
}

pub(crate) fn signed_zero<F: Float>(negative: bool) -> F {
    F::from_raw(u64::from(negative) << (F::FRACTION + F::EXPONENT))
}

pub(crate) fn is<F: Float>(x: F, class: Class) -> bool {
    x.classify() == class
}

/// FADD, FSUB, FMUL and FDIV: FRn op FRm to FRn.
fn binary<F: Operand>(regs: &mut Registers, op: Op, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let field = decode::n(word);
    let a = unit.operand(F::get(regs, field));
    let b = unit.operand(F::get(regs, decode::m(word)));
    let nan = is(a, Class::Nan) || is(b, Class::Nan);
    let by_zero = matches!(op, Op::Fdiv) && is(b, Class::Zero);
    // Without DN an operand can still be denormalised here (quirk 5).
    if !nan && !by_zero && (is(a, Class::Subnormal) || is(b, Class::Subnormal)) {
        return unit.report(regs, fpscr::FPU_ERROR, false);
    }
    let (result, watch): ((F, Flags), _) = match op {
        Op::Fadd => (unit.env.add(a, b), Watch::sum(a, b)),
        Op::Fsub => (unit.env.sub(a, b), Watch::sum(a, b.negate())),
        Op::Fmul => (unit.env.mul(a, b), Watch::product(a, b)),
        _ => (unit.env.div(a, b), Watch::quotient(a, b)),
    };
    let normal = is(a, Class::Normal) && is(b, Class::Normal);
    let early = normal && unit.early(watch);
    unit.finish(regs, field, unit.deliver(result), early)
}

fn square_root<F: Operand>(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let field = decode::n(word);
    let x = unit.operand(F::get(regs, field));
    if is(x, Class::Subnormal) && !x.is_negative() {
        return unit.report(regs, fpscr::FPU_ERROR, false);
    }
    let early = is(x, Class::Normal) && !x.is_negative() && unit.early(Watch::default());
    unit.finish::<F>(regs, field, unit.deliver(unit.env.sqrt(x)), early)
}

/// FMAC FR0,FRm,FRn. The checks run in the documented order.
fn multiply_add(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let field = decode::n(word);
    let a = unit.operand(F32::get(regs, 0));
    let c = unit.operand(F32::get(regs, decode::m(word)));
    let b = unit.operand(F32::get(regs, field));
    let signalling = [a, b, c].iter().any(|&x| unit.env.is_signalling(x));
    let invalid_product = (is(a, Class::Infinity) && is(c, Class::Zero))
        || (is(a, Class::Zero) && is(c, Class::Infinity));
    let error = if signalling || is(a, Class::Nan) || is(c, Class::Nan) {
        false
    } else {
        is(a, Class::Subnormal)
            || is(c, Class::Subnormal)
            || (is(b, Class::Subnormal) && !invalid_product)
    };
    if error {
        return unit.report(regs, fpscr::FPU_ERROR, false);
    }
    let normal = is(a, Class::Normal)
        && is(c, Class::Normal)
        && (is(b, Class::Normal) || is(b, Class::Zero));
    let early = normal && unit.early(Watch::multiply_add(a, c, b));
    let result = unit.deliver::<F32>(unit.env.mul_add(a, c, b));
    unit.finish(regs, field, result, early)
}

fn compare<F: Operand>(regs: &mut Registers, op: Op, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let a = unit.operand(F::get(regs, decode::n(word)));
    let b = unit.operand(F::get(regs, decode::m(word)));
    let greater = matches!(op, Op::FcmpGt);
    let (order, flags) = unit.env.compare(a, b, greater);
    let cause = Cause::from(flags.intersection(Flags::IEEE).bits());
    unit.report(regs, cause, false)?;
    let wanted = if greater {
        Ordering::Greater
    } else {
        Ordering::Equal
    };
    regs.sr = (regs.sr & !sr::T) | u32::from(order == Some(wanted));
    Ok(())
}

/// FTRC (quirk 8).
fn truncate<F: Operand>(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let x = F::get(regs, decode::n(word));
    let (value, _) = unit.env.with_rounding(Rounding::Zero).to_signed(x, 32);
    let (value, cause) = match value {
        ToInt::Value(value) => (value as u32, 0),
        ToInt::OutOfRange { negative: false } => (0x7FFF_FFFF, fpscr::INVALID),
        ToInt::OutOfRange { negative: true } | ToInt::Nan => (0x8000_0000, fpscr::INVALID),
    };
    unit.report(regs, cause, false)?;
    regs.fpul = value;
    Ok(())
}

/// FLOAT. Only the single form can be inexact.
fn from_integer<F: Operand>(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let value = i64::from(regs.fpul as i32);
    let early = F::FRACTION < 32 && unit.early(Watch::default());
    let result = unit.deliver::<F>(unit.env.from_signed(value));
    unit.finish(regs, decode::n(word), result, early)
}

/// FCNVSD: FPUL to DRn, always exact.
fn widen(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let x = unit.operand(F32(regs.fpul));
    if is(x, Class::Subnormal) {
        return unit.report(regs, fpscr::FPU_ERROR, false);
    }
    let result = unit.deliver::<F64>(unit.env.convert(x));
    unit.finish(regs, decode::n(word), result, false)
}

/// FCNVDS: DRm to FPUL.
fn narrow(regs: &mut Registers, word: u16) -> Result<(), FpuTrap> {
    let unit = Unit::new(regs.fpscr);
    let x = unit.operand(F64::get(regs, decode::n(word)));
    if is(x, Class::Subnormal) {
        return unit.report(regs, fpscr::FPU_ERROR, false);
    }
    let early = is(x, Class::Normal) && unit.early(Watch::narrow(x));
    let (value, cause) = unit.deliver::<F32>(unit.env.convert(x));
    unit.report(regs, cause, early)?;
    regs.fpul = value.0;
    Ok(())
}

/// Runs one FPU arithmetic instruction. Returns `Ok(false)`, with nothing
/// changed, when `op` is not one.
///
/// # Errors
///
/// [`FpuTrap`] when the instruction raises the FPU exception.
pub fn execute_fpu(regs: &mut Registers, op: Op, word: u16) -> Result<bool, FpuTrap> {
    let double = regs.fpscr & fpscr::PR != 0;
    match op {
        Op::Fadd | Op::Fsub | Op::Fmul | Op::Fdiv if double => binary::<F64>(regs, op, word)?,
        Op::Fadd | Op::Fsub | Op::Fmul | Op::Fdiv => binary::<F32>(regs, op, word)?,
        Op::Fsqrt if double => square_root::<F64>(regs, word)?,
        Op::Fsqrt => square_root::<F32>(regs, word)?,
        Op::Fmac => multiply_add(regs, word)?,
        Op::FcmpEq | Op::FcmpGt if double => compare::<F64>(regs, op, word)?,
        Op::FcmpEq | Op::FcmpGt => compare::<F32>(regs, op, word)?,
        Op::Ftrc if double => truncate::<F64>(regs, word)?,
        Op::Ftrc => truncate::<F32>(regs, word)?,
        Op::Float if double => from_integer::<F64>(regs, word)?,
        Op::Float => from_integer::<F32>(regs, word)?,
        Op::Fcnvsd => widen(regs, word)?,
        Op::Fcnvds => narrow(regs, word)?,
        _ => return geometry::execute(regs, op, word),
    }
    Ok(true)
}

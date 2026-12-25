// SPDX-License-Identifier: MPL-2.0
//! Binary32 floating-point operations via `top-softfloat`, including the
//! V810's non-IEEE reserved-operand, overflow-wrap, and underflow-flush rules.

use core::cmp::Ordering;

use top_softfloat::{Class, Env, F32, Flags, Float, NanRule, Rounding, ToInt};

use crate::{Op, psw};

const SIGN: u32 = 1 << 31;

/// V810 floating-point environment: round-to-nearest-even, tininess after
/// rounding, and IEEE 754 trapped exponent wrapping (+192 / -192). Wrapping
/// overflow delivers the V810's adjusted exponent; wrapping underflow ensures
/// every tiny result (including exact subnormals) raises [`Flags::UNDERFLOW`]
/// so it flushes to signed zero with `FUD | FPR`.
const V810_ENV: Env = Env {
    rounding: Rounding::Nearest,
    nan: NanRule {
        quiet_bit: true,
        propagate: true,
    },
    tiny_after_rounding: true,
    wrap_overflow: true,
    wrap_underflow: true,
};

pub(crate) struct Outcome {
    pub value: Option<u32>,
    // None means no ordinary flag write. CY is preserved for conversion to i32.
    pub flags: Option<(u32, u32)>,
    pub sticky: u32,
    pub trap: Option<u16>,
}

impl Outcome {
    const fn killed(sticky: u32, code: u16) -> Self {
        Self {
            value: None,
            flags: None,
            sticky,
            trap: Some(code),
        }
    }

    fn float(bits: u32, sticky: u32, trap: Option<u16>) -> Self {
        let flags = if bits & !SIGN == 0 {
            psw::Z
        } else if bits & SIGN != 0 {
            psw::S | psw::CY
        } else {
            0
        };
        Self {
            value: Some(bits),
            flags: Some((psw::ARITH, flags)),
            sticky,
            trap,
        }
    }
}

fn check_operand(bits: u32) -> Option<F32> {
    let value = F32(bits);
    matches!(value.classify(), Class::Zero | Class::Normal).then_some(value)
}

fn finish_float(value: F32, flags: Flags) -> Outcome {
    if flags.contains(Flags::INVALID_ZERO_OVER_ZERO) {
        return Outcome::killed(psw::FIV, 0xff70);
    }
    if flags.contains(Flags::DIVIDE_BY_ZERO) {
        return Outcome::killed(psw::FZD, 0xff68);
    }
    let bits = value.0;
    if flags.contains(Flags::UNDERFLOW) {
        return Outcome::float(bits & SIGN, psw::FUD | psw::FPR, None);
    }
    let mut status = if flags.contains(Flags::INEXACT) {
        psw::FPR
    } else {
        0
    };
    let trap = if flags.contains(Flags::OVERFLOW) {
        status |= psw::FOV;
        Some(0xff64)
    } else {
        None
    };
    Outcome::float(bits, status, trap)
}

fn to_integer(value: F32, rounding: Rounding) -> Outcome {
    let (converted, flags) = V810_ENV.with_rounding(rounding).to_signed(value, 32);
    let ToInt::Value(signed) = converted else {
        return Outcome::killed(psw::FIV, 0xff70);
    };
    let Ok(result) = i32::try_from(signed) else {
        return Outcome::killed(psw::FIV, 0xff70);
    };
    let bits = result as u32;
    Outcome {
        value: Some(bits),
        flags: Some((psw::Z | psw::S | psw::OV, psw::sign_zero(bits))),
        sticky: if flags.contains(Flags::INEXACT) {
            psw::FPR
        } else {
            0
        },
        trap: None,
    }
}

fn compare(a: F32, b: F32) -> Outcome {
    let (order, _) = V810_ENV.compare(a, b, false);
    Outcome {
        value: None,
        flags: Some((
            psw::ARITH,
            match order.expect("reserved operands already rejected") {
                Ordering::Less => psw::S | psw::CY,
                Ordering::Equal => psw::Z,
                Ordering::Greater => 0,
            },
        )),
        sticky: 0,
        trap: None,
    }
}

pub(crate) fn execute(op: Op, a: u32, b: u32) -> Outcome {
    if op == Op::CvtWs {
        let (value, flags) = V810_ENV.from_signed::<F32>(i64::from(b as i32));
        return finish_float(value, flags);
    }
    let Some(b) = check_operand(b) else {
        return Outcome::killed(psw::FRO, 0xff60);
    };
    if matches!(op, Op::CvtSw | Op::TrncSw) {
        let rounding = if op == Op::CvtSw {
            Rounding::Nearest
        } else {
            Rounding::Zero
        };
        return to_integer(b, rounding);
    }
    let Some(a) = check_operand(a) else {
        return Outcome::killed(psw::FRO, 0xff60);
    };
    match op {
        Op::Cmpf => compare(a, b),
        Op::Addf => {
            let (value, flags) = V810_ENV.add::<F32, F32>(a, b);
            finish_float(value, flags)
        }
        Op::Subf => {
            let (value, flags) = V810_ENV.sub::<F32, F32>(a, b);
            finish_float(value, flags)
        }
        Op::Mulf => {
            let (value, flags) = V810_ENV.mul::<F32, F32>(a, b);
            finish_float(value, flags)
        }
        Op::Divf => {
            let (value, flags) = V810_ENV.div::<F32, F32>(a, b);
            finish_float(value, flags)
        }
        _ => unreachable!("only FPP arithmetic forms reach the floating-point unit"),
    }
}

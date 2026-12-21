// SPDX-License-Identifier: MPL-2.0
//! Integer-only binary32 operations, including the V810's non-IEEE traps.

use crate::{Op, psw};

const SIGN: u32 = 1 << 31;
const FRACTION: u32 = 0x7f_ffff;

#[derive(Clone, Copy)]
struct Number {
    negative: bool,
    significand: u32,
    scale: i32,
}

impl Number {
    fn decode(bits: u32) -> Option<Self> {
        let exponent = ((bits >> 23) & 255) as i32;
        let fraction = bits & FRACTION;
        let significand = match exponent {
            0 if fraction == 0 => 0,
            1..=254 => (1 << 23) | fraction,
            _ => return None,
        };
        Some(Self {
            negative: bits & SIGN != 0,
            significand,
            scale: exponent - 150,
        })
    }

    fn from_integer(bits: u32) -> Self {
        let integer = bits as i32;
        Self {
            negative: integer < 0,
            significand: integer.unsigned_abs(),
            scale: 0,
        }
    }
}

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

fn round(magnitude: u128, shift: i32, sticky: bool, nearest: bool) -> (u128, bool) {
    if shift <= 0 {
        return (magnitude << shift.unsigned_abs(), sticky);
    }
    if shift >= 128 {
        // This path is used only for conversion to integer (24-bit input).
        return (0, magnitude != 0 || sticky);
    }
    let half = 1_u128 << (shift - 1);
    let discarded = magnitude & ((half << 1) - 1);
    let kept = magnitude >> shift;
    let increment =
        nearest && (discarded > half || (discarded == half && (sticky || kept & 1 != 0)));
    (kept + u128::from(increment), discarded != 0 || sticky)
}

fn pack(negative: bool, magnitude: u128, scale: i32, sticky: bool) -> Outcome {
    let sign = if negative { SIGN } else { 0 };
    if magnitude == 0 {
        return Outcome::float(sign, 0, None);
    }
    let high_bit = 127 - magnitude.leading_zeros() as i32;
    let mut exponent = scale + high_bit;
    let (mut sig, inexact) = round(magnitude, high_bit - 23, sticky, true);
    if sig == 1 << 24 {
        sig >>= 1;
        exponent += 1;
    }
    if exponent < -126 {
        return Outcome::float(sign, psw::FUD | psw::FPR, None);
    }
    let mut status = if inexact { psw::FPR } else { 0 };
    let trap = if exponent > 127 {
        exponent -= 192;
        status |= psw::FOV;
        Some(0xff64)
    } else {
        None
    };
    Outcome::float(
        sign | (((exponent + 127) as u32) << 23) | (sig as u32 & FRACTION),
        status,
        trap,
    )
}

fn add(mut a: Number, mut b: Number) -> Outcome {
    if a.significand == 0 && b.significand == 0 {
        return pack(a.negative && b.negative, 0, 0, false);
    }
    if (a.scale, a.significand) < (b.scale, b.significand) {
        core::mem::swap(&mut a, &mut b);
    }
    if b.significand == 0 {
        return pack(a.negative, u128::from(a.significand), a.scale, false);
    }
    let difference = a.scale - b.scale;
    // At this distance even the narrower spacing below a power of two
    // cannot change the nearest result. The small operand still sets FPR.
    if difference > 100 {
        return pack(a.negative, u128::from(a.significand), a.scale, true);
    }
    let a_magnitude = u128::from(a.significand) << difference;
    let b_magnitude = u128::from(b.significand);
    let magnitude = if a.negative == b.negative {
        a_magnitude + b_magnitude
    } else {
        a_magnitude - b_magnitude
    };
    pack(a.negative && magnitude != 0, magnitude, b.scale, false)
}

fn to_integer(value: Number, nearest: bool) -> Outcome {
    // At scale > 8 any nonzero magnitude exceeds the signed range.
    if value.scale > 8 {
        return Outcome::killed(psw::FIV, 0xff70);
    }
    let (magnitude, inexact) = round(u128::from(value.significand), -value.scale, false, nearest);
    let signed = if value.negative {
        -(magnitude as i64)
    } else {
        magnitude as i64
    };
    let Ok(result) = i32::try_from(signed) else {
        return Outcome::killed(psw::FIV, 0xff70);
    };
    Outcome {
        value: Some(result as u32),
        flags: Some((psw::Z | psw::S | psw::OV, psw::sign_zero(result as u32))),
        sticky: if inexact { psw::FPR } else { 0 },
        trap: None,
    }
}

fn compare(a: Number, b: Number) -> Outcome {
    use core::cmp::Ordering;
    let order = match (
        a.significand == 0 && b.significand == 0,
        a.negative,
        b.negative,
    ) {
        (true, _, _) => Ordering::Equal,
        (false, true, false) => Ordering::Less,
        (false, false, true) => Ordering::Greater,
        (false, false, false) => (a.scale, a.significand).cmp(&(b.scale, b.significand)),
        (false, true, true) => (b.scale, b.significand).cmp(&(a.scale, a.significand)),
    };
    Outcome {
        value: None,
        flags: Some((
            psw::ARITH,
            match order {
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
        let b = Number::from_integer(b);
        return pack(b.negative, u128::from(b.significand), b.scale, false);
    }
    let Some(mut b) = Number::decode(b) else {
        return Outcome::killed(psw::FRO, 0xff60);
    };
    if matches!(op, Op::CvtSw | Op::TrncSw) {
        return to_integer(b, op == Op::CvtSw);
    }
    let Some(a) = Number::decode(a) else {
        return Outcome::killed(psw::FRO, 0xff60);
    };
    let negative = a.negative ^ b.negative;
    match op {
        Op::Cmpf => compare(a, b),
        Op::Addf | Op::Subf => {
            b.negative ^= op == Op::Subf;
            add(a, b)
        }
        Op::Mulf => pack(
            negative,
            u128::from(a.significand) * u128::from(b.significand),
            a.scale + b.scale,
            false,
        ),
        Op::Divf if b.significand == 0 => {
            if a.significand == 0 {
                Outcome::killed(psw::FIV, 0xff70)
            } else {
                Outcome::killed(psw::FZD, 0xff68)
            }
        }
        Op::Divf => {
            let dividend = u128::from(a.significand) << 64;
            let divisor = u128::from(b.significand);
            pack(
                negative,
                dividend / divisor,
                a.scale - b.scale - 64,
                dividend % divisor != 0,
            )
        }
        _ => unreachable!("only FPP arithmetic forms reach the floating-point unit"),
    }
}

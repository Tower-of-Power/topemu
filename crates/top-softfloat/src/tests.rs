// SPDX-License-Identifier: MPL-2.0
//! NaNs, invalid operations, trapped results and integer limits. Rounding is covered by
//! `tests/oracle.rs`.

use crate::{Env, F32, F64, Flags, Float, NanRule, Rounding, ToInt};

const ENV: Env = Env::new();
const INVERTED: Env = Env {
    nan: NanRule {
        quiet_bit: false,
        propagate: true,
    },
    ..Env::new()
};
const ONE: F64 = F64(0x3FF0_0000_0000_0000);
const ZERO: F64 = F64(0);
const INF: F64 = F64(0x7FF0_0000_0000_0000);
const QUIET: F64 = F64(0x7FF8_0000_0000_0000);
const SNAN: F64 = F64(0xFFF0_0000_2000_0001);

#[test]
fn nan_operands() {
    let quieted = F64(0xFFF8_0000_2000_0001);
    let payload = F64(0x7FF8_0000_0000_0005);
    assert_eq!(ENV.add(ONE, SNAN), (quieted, Flags::INVALID_SIGNALLING));
    assert_eq!(ENV.sub(ONE, SNAN), (quieted, Flags::INVALID_SIGNALLING));
    assert_eq!(ENV.add(payload, QUIET), (payload, Flags::NONE));
    assert_eq!(ENV.mul(QUIET, payload), (QUIET, Flags::NONE));
    // Multiplicand, addend, multiplier.
    assert_eq!(ENV.mul_add(ONE, QUIET, payload), (payload, Flags::NONE));
    assert_eq!(ENV.mul_add(QUIET, ONE, payload), (QUIET, Flags::NONE));
    assert_eq!(
        ENV.mul_add(INF, ZERO, payload),
        (payload, Flags::INVALID_INF_TIMES_ZERO)
    );
    // The payload moves with the most significant bits.
    let narrow = (F32(0xFFC0_0001), Flags::INVALID_SIGNALLING);
    assert_eq!(ENV.convert(SNAN), narrow);
    assert_eq!(
        ENV.convert::<_, F64>(F32(0x7F80_0001)).0,
        F64(0x7FF8_0000_2000_0000)
    );
}

#[test]
fn inverted_nan_encoding() {
    let nan = INVERTED.div(ZERO, ZERO);
    assert_eq!(
        nan,
        (F64(0x7FF7_FFFF_FFFF_FFFF), Flags::INVALID_ZERO_OVER_ZERO)
    );
    assert_eq!(INVERTED.default_nan::<F32>(), F32(0x7FBF_FFFF));
    assert!(INVERTED.is_signalling(QUIET) && !INVERTED.is_signalling(SNAN));
    assert_eq!(INVERTED.add(SNAN, ONE), (SNAN, Flags::NONE));
    assert_eq!(INVERTED.add::<_, F64>(QUIET, ONE).0, INVERTED.default_nan());
    // The payload is lost: an infinity must not appear.
    let tiny_payload = F64(0x7FF0_0000_0000_0001);
    assert_eq!(
        INVERTED.convert(tiny_payload),
        (F32(0x7FBF_FFFF), Flags::NONE)
    );
}

#[test]
fn invalid_reasons() {
    let minus_inf = INF.negate();
    let nan = ENV.default_nan::<F64>();
    assert_eq!(nan, QUIET);
    assert_eq!(ENV.add(INF, minus_inf), (nan, Flags::INVALID_INF_MINUS_INF));
    assert_eq!(ENV.sub(INF, INF), (nan, Flags::INVALID_INF_MINUS_INF));
    assert_eq!(ENV.mul(ZERO, INF), (nan, Flags::INVALID_INF_TIMES_ZERO));
    assert_eq!(ENV.div(INF, INF), (nan, Flags::INVALID_INF_OVER_INF));
    assert_eq!(ENV.sqrt(ONE.negate()), (nan, Flags::INVALID_SQRT));
    assert_eq!(ENV.sqrt(ZERO.negate()), (ZERO.negate(), Flags::NONE));
    assert_eq!(
        ENV.div(ONE, ZERO.negate()),
        (minus_inf, Flags::DIVIDE_BY_ZERO)
    );
    let fused = ENV.mul_add(INF, ONE, minus_inf);
    assert_eq!(fused, (nan, Flags::INVALID_INF_MINUS_INF));
    assert_eq!(ENV.compare(QUIET, ONE, false), (None, Flags::NONE));
    assert_eq!(
        ENV.compare(QUIET, ONE, true),
        (None, Flags::INVALID_COMPARE)
    );
    let both = Flags::INVALID_SIGNALLING | Flags::INVALID_COMPARE;
    assert_eq!(ENV.compare(ONE, SNAN, true), (None, both));
}

#[test]
fn signs_of_zero() {
    let down = ENV.with_rounding(Rounding::Down);
    assert_eq!(ENV.sub(ONE, ONE), (ZERO, Flags::NONE));
    assert_eq!(down.sub(ONE, ONE), (ZERO.negate(), Flags::NONE));
    let minus = ZERO.negate();
    assert_eq!(ENV.add(minus, minus), (minus, Flags::NONE));
    assert_eq!(ENV.mul_add(ONE, minus, minus), (minus, Flags::NONE));
    assert_eq!(
        ENV.compare(ZERO, minus, true).0,
        Some(core::cmp::Ordering::Equal)
    );
}

#[test]
fn a_fused_result_is_rounded_once() {
    // (1 + 2^-52)^2 - (1 + 2^-51) = 2^-104, lost when the product is rounded first.
    let a = F64(ONE.0 + 1);
    let b = F64(ONE.0 + 2).negate();
    assert_eq!(ENV.mul_add(a, a, b), (F64((1023 - 104) << 52), Flags::NONE));
    let product: (F64, _) = ENV.mul(a, a);
    assert_eq!(ENV.add::<_, F64>(product.0, b).0, ZERO);
}

#[test]
fn trapped_results_wrap_their_exponent() {
    let env = Env {
        wrap_overflow: true,
        wrap_underflow: true,
        ..ENV
    };
    // 2^1000 * 2^1000 = 2^2000, delivered as 2^(2000 - 1536).
    let big = F64((1023 + 1000) << 52);
    assert_eq!(
        env.mul(big, big),
        (F64((1023 + 464) << 52), Flags::OVERFLOW)
    );
    // 2^-1000 squared, delivered as 2^(-2000 + 1536); the flag needs no lost bit.
    let small = F64((1023 - 1000) << 52);
    assert_eq!(
        env.mul(small, small),
        (F64((1023 - 464) << 52), Flags::UNDERFLOW)
    );
    let narrow = F64((1023 + 200) << 52);
    assert_eq!(env.convert(narrow), (F32((127 + 8) << 23), Flags::OVERFLOW));
    // Too far away for the wrapped exponent.
    let overflow = Flags::OVERFLOW | Flags::INEXACT;
    assert_eq!(env.convert::<_, F32>(big).0, F32(0x7F80_0000));
    assert!(env.convert::<_, F32>(big).1.contains(overflow));
    let underflow = Flags::UNDERFLOW | Flags::INEXACT;
    assert_eq!(env.convert(small), (F32(0), underflow));
}

#[test]
fn tininess_before_and_after_rounding() {
    let after = Env {
        tiny_after_rounding: true,
        ..ENV
    };
    // 2^-1022 - 2^-1076 is below the smallest normal number; rounded to 53 bits with an
    // unbounded exponent it becomes that number.
    let normal = F64(1 << 52);
    let a = F64((1023 - 500) << 52);
    let c = F64((1023 - 576) << 52).negate();
    let up = Flags::INEXACT | Flags::ROUNDED_UP;
    assert_eq!(ENV.mul_add(a, c, normal), (normal, up | Flags::UNDERFLOW));
    assert_eq!(after.mul_add(a, c, normal), (normal, up));
}

#[test]
fn integer_limits() {
    let two_31 = F64((1023 + 31) << 52);
    let two_63 = F64((1023 + 63) << 52);
    let high = (
        ToInt::OutOfRange { negative: false },
        Flags::INVALID_INTEGER,
    );
    let low = (ToInt::OutOfRange { negative: true }, Flags::INVALID_INTEGER);
    assert_eq!(ENV.to_signed(two_31, 32), high);
    let minimum = (ToInt::Value(i64::from(i32::MIN)), Flags::NONE);
    assert_eq!(ENV.to_signed(two_31.negate(), 32), minimum);
    assert_eq!(ENV.to_signed(two_63, 64), high);
    assert_eq!(
        ENV.to_signed(two_63.negate(), 64),
        (ToInt::Value(i64::MIN), Flags::NONE)
    );
    assert_eq!(ENV.to_signed(INF.negate(), 32), low);
    let both = Flags::INVALID_INTEGER | Flags::INVALID_SIGNALLING;
    assert_eq!(ENV.to_signed(SNAN, 32), (ToInt::Nan, both));
    // -2147483648.5 fits after rounding toward zero, not toward negative infinity.
    let edge = F64(0xC1E0_0000_0010_0000);
    let zero = ENV.with_rounding(Rounding::Zero);
    assert_eq!(
        zero.to_signed(edge, 32).0,
        ToInt::Value(i64::from(i32::MIN))
    );
    assert_eq!(ENV.with_rounding(Rounding::Down).to_signed(edge, 32), low);
}

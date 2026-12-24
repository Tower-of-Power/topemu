// SPDX-License-Identifier: MPL-2.0
//! The integer arithmetic of the renderer against the numbers of the host.
#![allow(clippy::float_cmp)]

use top_pvr2::number::Real;

const VALUES: [f32; 14] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.5,
    0.999_999_9,
    3.75,
    -640.25,
    8_388_609.0,
    4_294_967_040.0,
    1.0e-40,
    3.0e38,
    f32::INFINITY,
    f32::NAN,
];

fn real(value: f32) -> Real {
    Real(value.to_bits())
}

#[test]
fn arithmetic_and_order() {
    let same = |result: Real, expected: f32| {
        let result = f32::from_bits(result.0);
        result.to_bits() == expected.to_bits() || result.is_nan() && expected.is_nan()
    };
    for a in VALUES {
        for b in VALUES {
            let (x, y) = (real(a), real(b));
            assert!(same(x + y, a + b), "{a} + {b}");
            assert!(same(x - y, a - b), "{a} - {b}");
            assert!(same(x * y, a * b), "{a} * {b}");
            assert!(same(x / y, a / b), "{a} / {b}");
            assert_eq!(x.partial_cmp(&y), a.partial_cmp(&b), "{a} ? {b}");
            assert_eq!(x == y, a == b, "{a} = {b}");
        }
    }
}

#[test]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole_parts() {
    for value in VALUES {
        assert_eq!(real(value).whole(), value as u32, "{value}");
        assert_eq!(real(value).truncated(), value as i32, "{value}");
    }
    assert_eq!(Real::from_whole(2047), real(2047.0));
    for (exponent, value) in [(0, 1.0), (7, 128.0), (-126, f32::MIN_POSITIVE)] {
        assert_eq!(Real::power_of_two(exponent), real(value));
    }
    assert_eq!(Real::power_of_two(-128), real(f32::MIN_POSITIVE / 4.0));
    assert_eq!(Real::HALF, real(0.5));
    assert_eq!(Real::ONE, real(1.0));
    assert_eq!(Real::INFINITY, real(f32::INFINITY));
    assert_eq!(real(2.0).min(real(-3.0)), real(-3.0));
    assert_eq!(real(2.0).max(real(-3.0)), real(2.0));
}

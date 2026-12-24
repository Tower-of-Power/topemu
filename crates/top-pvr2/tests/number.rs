// SPDX-License-Identifier: MPL-2.0
//! The arithmetic of the renderer against the numbers of the host.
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
    Real::from_bits(value.to_bits())
}

#[test]
fn arithmetic_and_order() {
    let same = |result: Real, expected: f32| {
        let expected = if expected.is_nan() {
            0x7FC0_0000
        } else {
            expected.to_bits()
        };
        result.bits() == expected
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
    for value in [-4.0e9, f32::NEG_INFINITY] {
        assert_eq!(real(value).whole(), 0);
        assert_eq!(real(value).truncated(), i32::MIN);
    }
    assert_eq!(real(2.0).min(real(-3.0)), real(-3.0));
    assert_eq!(real(2.0).max(real(-3.0)), real(2.0));
}

#[test]
fn not_a_number() {
    for bits in [0x7F80_0001, 0x7FFF_FFFF, 0xFFC0_0000, 0xFF80_1234] {
        let value = Real::from_bits(bits);
        assert!(value.is_nan() && value.partial_cmp(&value).is_none());
        assert_eq!(value.bits(), 0x7FC0_0000);
        assert_eq!((-value).bits(), 0x7FC0_0000);
        assert_eq!((value.whole(), value.truncated()), (0, 0));
        assert!(value.min(Real::ONE).is_nan() && value.max(Real::ONE).is_nan());
        assert_eq!(Real::ONE.min(value), Real::ONE);
        assert_eq!(Real::ONE.max(value), Real::ONE);
    }
}

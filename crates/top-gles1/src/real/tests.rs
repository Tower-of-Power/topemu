// SPDX-License-Identifier: MPL-2.0
//! Expected values: decimal arithmetic with 60 digits, rounded to the nearest binary32.

use super::*;

fn wide(x: f32) -> Wide {
    Wide::from(x.to_bits())
}

#[test]
fn powers() {
    for (base, exponent, want) in [
        // Exact ones.
        (0.5, 2.0, 0x3E80_0000),
        (4.0, 0.5, 0x4000_0000),
        (1.0, 128.0, F_ONE),
        (0.5, 128.0, 0x0020_0000),
        // Rounded ones.
        (0.6, 3.5, 0x3E2B_5413),
        (0.6, 128.0, 0x104B_6EE6),
        (1.5, 0.5, 0x3F9C_C471),
        // The edges.
        (0.0, 0.0, F_ONE),
        (0.0, 1.0, F_ZERO),
        (3.0, 0.0, F_ONE),
        // Far below and above binary32.
        (0.001, 128.0, F_ZERO),
        (1.0e30, 128.0, 0x7F80_0000),
    ] {
        let got = wide(base).power(wide(exponent)).round();
        assert_eq!(got, want, "{base}^{exponent}: {got:#x}");
    }
}

#[test]
fn exponentials() {
    for (x, want) in [
        (0.0, F_ONE),
        (-1.0, 0x3EBC_5AB2),
        (-2.5, 0x3DA8_1C2E),
        (-6.25, 0x3AFD_074B),
        (-25.0, 0x2D74_51BD),
        (-1000.0, F_ZERO),
        (f32::NEG_INFINITY, F_ZERO),
        (f32::INFINITY, 0x7F80_0000),
    ] {
        let got = wide(x).exp().round();
        assert_eq!(got, want, "exp({x}): {got:#x}");
    }
    let nan = wide(f32::NAN).exp().round();
    assert_eq!(clamp01(nan), F_ZERO);
}

#[test]
fn floors() {
    for (x, whole, fraction) in [
        (2.75, 2, 0.75),
        (-2.75, -3, 0.25),
        (3.0, 3, 0.0),
        (-3.0, -3, 0.0),
        (0.5, 0, 0.5),
        (1.5, 1, 0.5),
        // Too close to 1 for the fraction: the next integer.
        (-1.0e-30, 0, 0.0),
        (1.0e30, i64::MAX, 0.0),
        (f32::INFINITY, i64::MAX, 0.0),
        (f32::NAN, i64::MIN, 0.0),
    ] {
        let (got, rest) = wide(x).floor();
        assert_eq!((got, rest.round()), (whole, f32::to_bits(fraction)), "{x}");
    }
}

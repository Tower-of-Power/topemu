// SPDX-License-Identifier: MPL-2.0
//! Expected values: equations 3.22 to 3.24 worked out apart from this crate.

use super::*;
use crate::state::{Context, F_ZERO};

fn f(x: f32) -> F {
    x.to_bits()
}

/// Fog on, with this mode, density, start and end.
fn fog(mode: u32, density: f32, start: f32, end: f32) -> Fog {
    Fog {
        enabled: true,
        mode,
        density: f(density),
        start: f(start),
        end: f(end),
        ..Context::initial().fog
    }
}

/// The factor `distance` in front of the eye. The view is along -z.
fn at(fog: &Fog, distance: f32) -> F {
    fog.factor(&[F_ZERO, F_ZERO, f(distance) | 1 << 31, F_ONE])
}

#[test]
fn linear() {
    let fog = fog(fog::LINEAR, 1.0, 2.0, 10.0);
    for (distance, want) in [
        (0.0, 1.0),
        (2.0, 1.0),
        (4.0, 0.75),
        (6.0, 0.5),
        (10.0, 0.0),
        (50.0, 0.0),
    ] {
        assert_eq!(at(&fog, distance), f(want), "{distance}");
    }
}

#[test]
fn linear_with_equal_ends_is_a_step() {
    let fog = fog(fog::LINEAR, 1.0, 5.0, 5.0);
    assert_eq!(at(&fog, 4.0), F_ONE);
    assert_eq!(at(&fog, 5.0), F_ZERO);
    assert_eq!(at(&fog, 6.0), F_ZERO);
}

#[test]
fn exponential() {
    let fog = fog(fog::EXP, 0.5, 0.0, 0.0);
    assert_eq!(at(&fog, 0.0), F_ONE);
    // e^-1 and e^-2.5.
    assert_eq!(at(&fog, 2.0), 0x3EBC_5AB2);
    assert_eq!(at(&fog, 5.0), 0x3DA8_1C2E);
}

#[test]
fn exponential_squared() {
    let fog = fog(fog::EXP2, 0.5, 0.0, 0.0);
    assert_eq!(at(&fog, 0.0), F_ONE);
    // e^-1 and e^-6.25.
    assert_eq!(at(&fog, 2.0), 0x3EBC_5AB2);
    assert_eq!(at(&fog, 5.0), 0x3AFD_074B);
}

#[test]
fn the_distance_is_to_the_eye() {
    let fog = fog(fog::LINEAR, 1.0, 0.0, 14.0);
    // |(2, 3, -6)| = 7, also as a homogeneous point.
    let half = f(0.5);
    assert_eq!(fog.factor(&[f(2.0), f(3.0), f(-6.0), F_ONE]), half);
    assert_eq!(fog.factor(&[f(4.0), f(6.0), f(-12.0), f(2.0)]), half);
    // A point at infinity is all fog.
    assert_eq!(fog.factor(&[F_ONE, F_ZERO, F_ZERO, F_ZERO]), F_ZERO);
}

#[test]
fn disabled_fog_is_clear() {
    let mut fog = fog(fog::EXP, 1.0, 0.0, 1.0);
    fog.enabled = false;
    assert_eq!(at(&fog, 100.0), F_ONE);
}

#[test]
fn blending() {
    let mut fog = fog(fog::EXP, 1.0, 0.0, 1.0);
    fog.color = [1.0, 0.5, 0.0, 1.0].map(f);
    let part = |x| unit(f(x));
    let color = [0.0, 0.5, 1.0, 0.25].map(part);
    let veil = fog.veil();
    assert_eq!(veil.blend(color, ONE), color);
    let want = [0.75, 0.5, 0.25, 0.25].map(part);
    assert_eq!(veil.blend(color, part(0.25)), want);
    assert_eq!(veil.blend(color, 0), [1.0, 0.5, 0.0, 0.25].map(part));
    fog.enabled = false;
    assert_eq!(fog.veil().blend(color, 0), color);
}

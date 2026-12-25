// SPDX-License-Identifier: MPL-2.0
//! Expected values are worked out by hand from §2.10.1 and equation 2.6.

use super::*;
use crate::consts::capability;
use crate::state::F_ONE;

fn f(x: f32) -> F {
    x.to_bits()
}

/// A 640 × 480 viewport.
fn context() -> Context {
    let mut context = Context::initial();
    context.viewport(0, 0, 640, 480);
    context
}

fn at(context: &Context, clip: [f32; 4]) -> (i64, i64, F) {
    let window = context.window(&clip.map(f));
    (window.x, window.y, window.z)
}

#[test]
fn the_corners_of_the_volume_are_the_edges_of_the_surface() {
    let c = context();
    let (right, top) = (640 << SUBPIXEL_BITS, 480 << SUBPIXEL_BITS);
    assert_eq!(at(&c, [-1.0, -1.0, -1.0, 1.0]), (0, 0, f(0.0)));
    assert_eq!(at(&c, [1.0, 1.0, 1.0, 1.0]), (right, top, F_ONE));
    assert_eq!(at(&c, [-1.0, 1.0, 0.0, 1.0]), (0, top, f(0.5)));
    // The same after the division by w.
    assert_eq!(at(&c, [3.0, -3.0, 3.0, 3.0]), (right, 0, F_ONE));
    assert_eq!(at(&c, [0.0, 0.0, 0.0, 7.0]), (right / 2, top / 2, f(0.5)));
}

#[test]
fn an_odd_viewport_away_from_the_origin() {
    let mut c = Context::initial();
    c.viewport(-3, 10, 5, 1);
    let unit = 1 << SUBPIXEL_BITS;
    assert_eq!(at(&c, [-1.0, -1.0, 0.0, 1.0]).0, -3 * unit);
    assert_eq!(at(&c, [1.0, 1.0, 0.0, 1.0]).0, 2 * unit);
    // Centre: -3 + 5 / 2 and 10 + 1 / 2.
    let (x, y, _) = at(&c, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!((x, y), (-unit / 2, 10 * unit + unit / 2));
}

#[test]
fn positions_round_to_the_nearest_step() {
    let mut c = Context::initial();
    // Two pixels wide: x runs over 32 steps, 16 of them for each unit.
    c.viewport(0, 0, 2, 2);
    for (x, want) in [
        (0.0, 16),
        (0.03, 16),
        (0.0325, 17),
        // Halfway: to the even step.
        (0.03125, 16),
        (0.09375, 18),
        (-0.0325, 15),
    ] {
        assert_eq!(at(&c, [x, 0.0, 0.0, 1.0]).0, want, "{x}");
    }
}

#[test]
fn depth_range() {
    let mut c = context();
    c.depth_range(f(0.25), f(0.75));
    assert_eq!(at(&c, [0.0, 0.0, -1.0, 1.0]).2, f(0.25));
    assert_eq!(at(&c, [0.0, 0.0, 1.0, 1.0]).2, f(0.75));
    // Near beyond far is allowed: depth runs backwards.
    c.depth_range(f(1.0), f(0.0));
    assert_eq!(at(&c, [0.0, 0.0, -2.0, 2.0]).2, f(1.0));
    assert_eq!(at(&c, [0.0, 0.0, 1.0, 2.0]).2, f(0.25));
}

fn corners(points: &[(i64, i64)]) -> alloc::vec::Vec<Window> {
    let z = f(0.0);
    points.iter().map(|&(x, y)| Window { x, y, z }).collect()
}

#[test]
fn area() {
    let square = corners(&[(1, 1), (4, 1), (4, 3), (1, 3)]);
    assert_eq!(doubled_area(&square), 12);
    assert_eq!(doubled_area(&corners(&[(0, 0), (0, 2), (5, 0)])), -10);
    assert_eq!(doubled_area(&corners(&[(0, 0), (2, 2), (5, 5)])), 0);
    assert_eq!(doubled_area(&[]), 0);
}

#[test]
fn both_windings() {
    let mut c = context();
    let counter = corners(&[(0, 0), (8, 0), (0, 8)]);
    let clockwise = corners(&[(0, 0), (0, 8), (8, 0)]);
    let edge_on = corners(&[(0, 0), (4, 4), (8, 8)]);
    assert!(c.shows_front(&counter));
    assert!(!c.shows_front(&clockwise));
    assert!(!c.shows_front(&edge_on));
    c.front_face(face::CW);
    assert!(!c.shows_front(&counter));
    assert!(c.shows_front(&clockwise));
    assert!(!c.shows_front(&edge_on));
}

#[test]
fn culling() {
    let mut c = context();
    // Off at first; the mode is then BACK.
    assert!(!c.is_culled(true) && !c.is_culled(false));
    c.set_enabled(capability::CULL_FACE, true);
    for (mode, front, back) in [
        (face::BACK, false, true),
        (face::FRONT, true, false),
        (face::FRONT_AND_BACK, true, true),
    ] {
        c.cull_face(mode);
        assert_eq!((c.is_culled(true), c.is_culled(false)), (front, back));
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Expected values are worked out by hand from §2.11 and §2.12.7.

#![allow(
    clippy::float_arithmetic,
    reason = "positions are written as decimals, exact in binary"
)]

use super::*;
use crate::limits::TEXTURE_UNITS;
use crate::state::{F_ONE, F_ZERO};

fn f(x: f32) -> F {
    x.to_bits()
}

/// A vertex at `clip` whose every other value is `value`.
fn vertex(clip: [f32; 4], value: f32) -> Processed {
    let four = [f(value); 4];
    Processed {
        eye: four,
        clip: clip.map(f),
        front: four,
        back: four,
        tex_coord: [four; TEXTURE_UNITS],
        fog: f(value),
        point_size: f(value),
    }
}

/// Coordinate `value` on `axis`, `w` = 1.
fn on_axis(axis: usize, value: f32) -> [f32; 4] {
    let mut clip = [0.0, 0.0, 0.0, 1.0];
    clip[axis] = value;
    clip
}

const CENTRE: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

#[test]
fn points_at_each_plane() {
    for (axis, upper) in PLANES {
        let side = if upper { 1.0 } else { -1.0 };
        // The boundary belongs to the volume.
        assert!(point(&vertex(on_axis(axis, side), 0.0)));
        let beyond = f32::from_bits(f(side) + 1);
        assert!(!point(&vertex(on_axis(axis, beyond), 0.0)));
    }
}

#[test]
fn points_behind_or_at_the_eye() {
    assert!(!point(&vertex([0.0, 0.0, 0.0, -1.0], 0.0)));
    assert!(!point(&vertex([0.0; 4], 0.0)));
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for i in 0..4 {
            let mut clip = CENTRE;
            clip[i] = bad;
            assert!(!point(&vertex(clip, 0.0)), "{bad} at {i}");
        }
    }
}

#[test]
fn lines_at_each_plane() {
    for (axis, upper) in PLANES {
        let side = if upper { 1.0 } else { -1.0 };
        let centre = vertex(CENTRE, 0.0);
        let outer = vertex(on_axis(axis, 4.0 * side), 8.0);
        // A quarter of the way out, with a quarter of every value.
        let edge = vertex(on_axis(axis, side), 2.0);
        assert_eq!(line([centre, outer]), Some([centre, edge]));
        assert_eq!(line([outer, centre]), Some([edge, centre]));
        // Fully outside, and fully inside.
        let far = vertex(on_axis(axis, 5.0 * side), 0.0);
        assert_eq!(line([outer, far]), None);
        assert_eq!(line([centre, edge]), Some([centre, edge]));
    }
}

#[test]
fn a_line_cut_at_both_ends() {
    let ends = [
        vertex([-2.0, 0.0, 0.0, 1.0], 0.0),
        vertex([2.0, 0.0, 0.0, 1.0], 4.0),
    ];
    let want = [
        vertex([-1.0, 0.0, 0.0, 1.0], 1.0),
        vertex([1.0, 0.0, 0.0, 1.0], 3.0),
    ];
    assert_eq!(line(ends), Some(want));
    // Past a corner of the volume: outside no single plane, but never inside.
    let ends = [
        vertex([-3.0, 0.0, 0.0, 1.0], 0.0),
        vertex([0.0, 3.0, 0.0, 1.0], 0.0),
    ];
    assert_eq!(line(ends), None);
}

#[test]
fn a_line_from_behind_the_eye() {
    let ends = [
        vertex([0.0, 0.0, 0.0, 1.0], 0.0),
        vertex([0.0, 0.0, -1.0, -1.0], 3.0),
    ];
    // Inside the near plane (w + z) by 1, outside by 2: a third of the way.
    let [start, end] = line(ends).unwrap();
    assert_eq!(start, ends[0]);
    assert_eq!(end.fog, F_ONE);
    let third = f(1.0 / 3.0);
    assert_eq!(end.clip, [F_ZERO, F_ZERO, third | 1 << 31, third]);
    // Both ends behind.
    let behind = [
        vertex([0.0, 0.0, 0.0, -1.0], 0.0),
        vertex([1.0, 0.0, 0.0, -2.0], 0.0),
    ];
    assert_eq!(line(behind), None);
}

#[test]
fn a_triangle_inside_is_untouched() {
    let corners = [
        vertex([-1.0, -1.0, -1.0, 1.0], 0.1),
        vertex([1.0, -1.0, 0.3, 1.0], 0.2),
        vertex([0.0, 1.0, 1.0, 1.0], 0.3),
    ];
    assert_eq!(triangle(corners), corners);
}

#[test]
fn triangles_at_each_plane() {
    for (axis, upper) in PLANES {
        let side = if upper { 1.0 } else { -1.0 };
        let other = (axis + 1) % 3;
        let at = |out: f32, across: f32, value: f32| {
            let mut clip = on_axis(axis, out * side);
            clip[other] = across;
            vertex(clip, value)
        };
        // One corner outside: its two edges are cut halfway, which leaves four corners.
        let corners = [at(0.0, -1.0, 0.0), at(2.0, 0.0, 4.0), at(0.0, 1.0, 0.0)];
        let want = [
            at(0.0, -1.0, 0.0),
            at(1.0, -0.5, 2.0),
            at(1.0, 0.5, 2.0),
            at(0.0, 1.0, 0.0),
        ];
        assert_eq!(triangle(corners), want, "{axis} {upper}");
        // Two corners outside: three are left.
        let corners = [at(0.0, 0.0, 0.0), at(2.0, -1.0, 4.0), at(2.0, 1.0, 4.0)];
        let want = [at(0.0, 0.0, 0.0), at(1.0, -0.5, 2.0), at(1.0, 0.5, 2.0)];
        assert_eq!(triangle(corners), want, "{axis} {upper}");
        // All outside, or touching the plane with one corner only.
        let corners = [at(2.0, 0.0, 0.0), at(3.0, 0.0, 0.0), at(2.0, 1.0, 0.0)];
        assert!(triangle(corners).is_empty());
        let corners = [at(1.0, 0.0, 0.0), at(3.0, 0.0, 0.0), at(2.0, 1.0, 0.0)];
        assert!(triangle(corners).is_empty());
    }
}

#[test]
fn a_corner_on_the_plane_is_not_doubled() {
    let corners = [
        vertex([1.0, 0.0, 0.0, 1.0], 0.0),
        vertex([2.0, 1.0, 0.0, 1.0], 0.0),
        vertex([0.0, 0.5, 0.0, 1.0], 0.0),
    ];
    let polygon = triangle(corners);
    assert_eq!(polygon.len(), 3);
    assert_eq!(polygon[0], corners[0]);
    assert_eq!(polygon[1].clip, [1.0, 0.75, 0.0, 1.0].map(f));
    assert_eq!(polygon[2], corners[2]);
}

#[test]
fn a_triangle_around_the_volume_becomes_its_face() {
    let corners = [
        vertex([-10.0, -10.0, 0.0, 1.0], 0.0),
        vertex([10.0, -10.0, 0.0, 1.0], 0.0),
        vertex([0.0, 20.0, 0.0, 1.0], 0.0),
    ];
    let polygon = triangle(corners);
    for corner in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]] {
        assert!(
            polygon.iter().any(|c| c.clip[..2] == corner.map(f)),
            "{corner:?}"
        );
    }
    assert_eq!(polygon.len(), 4);
}

#[test]
fn triangles_behind_and_around_the_eye() {
    let behind = [
        vertex([0.0, 0.0, 0.0, -1.0], 0.0),
        vertex([1.0, 0.0, 0.0, -1.0], 0.0),
        vertex([0.0, 1.0, 0.0, -1.0], 0.0),
    ];
    assert!(triangle(behind).is_empty());
    // One corner behind: what is left lies in front of the eye and inside the volume.
    let through = [
        vertex([-0.5, 0.0, 0.0, 1.0], 0.0),
        vertex([0.5, 0.0, 0.0, 1.0], 0.0),
        vertex([0.0, 0.5, 0.0, -1.0], 0.0),
    ];
    let polygon = triangle(through);
    assert!(polygon.len() >= 3);
    assert!(before_the_eye(&polygon));
    // A corner in the eye itself.
    let mut edge_on = through;
    edge_on[2] = vertex([0.0; 4], 0.0);
    assert!(triangle(edge_on).is_empty());
    edge_on[2] = vertex([0.0, f32::NAN, 0.0, 1.0], 0.0);
    assert!(triangle(edge_on).is_empty());
}

#[test]
fn a_common_edge_gives_common_points() {
    // Numbers without exact halves, so that a different order would round differently.
    let shared = [
        vertex([0.1, 0.3, 0.2, 1.1], 0.7),
        vertex([3.3, 2.7, 0.9, 1.3], 0.1),
    ];
    let left = triangle([shared[0], shared[1], vertex([-0.7, 0.9, 0.1, 1.0], 0.3)]);
    let right = triangle([shared[1], shared[0], vertex([0.6, -0.4, 0.3, 1.0], 0.9)]);
    let common = left.iter().filter(|c| right.contains(c)).count();
    assert_eq!(common, 2, "{left:?} {right:?}");
}

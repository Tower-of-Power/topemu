// SPDX-License-Identifier: MPL-2.0
//! Clipping to the view volume (§2.11, §2.12.7; crate header, rule 19).
//!
//! The volume is `-w ≤ x, y, z ≤ w` in clip coordinates. Flat shading comes before clipping:
//! the caller gives the corners their common colour first. The client-defined plane is not
//! applied, because this console has none (crate header, rule 5).

use alloc::vec::Vec;

use crate::real::{Wide, is_finite, is_positive};
use crate::state::F;
use crate::transform::Processed;

/// The six planes: the coordinate each one limits, and whether it is the upper limit.
const PLANES: [(usize, bool); 6] = [
    (0, false),
    (0, true),
    (1, false),
    (1, true),
    (2, false),
    (2, true),
];

/// How far `vertex` is inside a plane; below zero it is outside.
fn inside(vertex: &Processed, (axis, upper): (usize, bool)) -> Wide {
    let [value, w] = [vertex.clip[axis], vertex.clip[3]].map(Wide::from);
    if upper { w.minus(value) } else { w.plus(value) }
}

/// The point `t` of the way from `a` to `b`, with everything that belongs to it.
fn blend(a: &Processed, b: &Processed, t: Wide) -> Processed {
    let mix = |a: F, b: F| {
        let (a, b) = (Wide::from(a), Wide::from(b));
        a.plus(t.times(b.minus(a))).round()
    };
    let mix4 = |a: &[F; 4], b: &[F; 4]| core::array::from_fn(|i| mix(a[i], b[i]));
    Processed {
        eye: mix4(&a.eye, &b.eye),
        clip: mix4(&a.clip, &b.clip),
        front: mix4(&a.front, &b.front),
        back: mix4(&a.back, &b.back),
        tex_coord: core::array::from_fn(|unit| mix4(&a.tex_coord[unit], &b.tex_coord[unit])),
        fog: mix(a.fog, b.fog),
        point_size: mix(a.point_size, b.point_size),
    }
}

/// Where the edge from `a`, at distance `da` inside, to `b`, at `db` below zero, meets the
/// plane.
fn crossing(a: (&Processed, Wide), b: (&Processed, Wide)) -> Processed {
    blend(a.0, b.0, a.1.divided_by(a.1.minus(b.1)))
}

fn finite(corners: &[Processed]) -> bool {
    corners.iter().all(|c| c.clip.iter().all(|&x| is_finite(x)))
}

fn before_the_eye(corners: &[Processed]) -> bool {
    corners.iter().all(|c| is_positive(c.clip[3]))
}

/// True when the point is in the volume.
#[must_use]
pub fn point(vertex: &Processed) -> bool {
    finite(core::slice::from_ref(vertex))
        && is_positive(vertex.clip[3])
        && PLANES
            .iter()
            .all(|&plane| !inside(vertex, plane).is_below(Wide::ZERO))
}

/// The part of a line segment in the volume, in the same direction.
#[must_use]
pub fn line(mut ends: [Processed; 2]) -> Option<[Processed; 2]> {
    if !finite(&ends) {
        return None;
    }
    for plane in PLANES {
        let [a, b] = [&ends[0], &ends[1]].map(|end| (end, inside(end, plane)));
        match [a, b].map(|end| end.1.is_below(Wide::ZERO)) {
            [false, false] => {}
            [false, true] => ends[1] = crossing(a, b),
            [true, false] => ends[0] = crossing(b, a),
            [true, true] => return None,
        }
    }
    before_the_eye(&ends).then_some(ends)
}

/// The part of a triangle in the volume: a convex polygon of 3 to 9 corners in the same
/// winding, or nothing.
#[must_use]
pub fn triangle(corners: [Processed; 3]) -> Vec<Processed> {
    let mut polygon = Vec::from(corners);
    if !finite(&polygon) {
        return Vec::new();
    }
    for plane in PLANES {
        let distances: Vec<Wide> = polygon.iter().map(|c| inside(c, plane)).collect();
        if !distances.iter().any(|d| d.is_below(Wide::ZERO)) {
            continue;
        }
        let mut kept = Vec::with_capacity(polygon.len() + 1);
        for (i, corner) in polygon.iter().enumerate() {
            let next = (i + 1) % polygon.len();
            let (a, b) = ((corner, distances[i]), (&polygon[next], distances[next]));
            match [a, b].map(|end| end.1.is_below(Wide::ZERO)) {
                [false, false] => kept.push(*corner),
                [false, true] => {
                    kept.push(*corner);
                    // A corner on the plane is its own crossing.
                    if !a.1.is_zero() {
                        kept.push(crossing(a, b));
                    }
                }
                [true, false] if !b.1.is_zero() => kept.push(crossing(b, a)),
                [true, _] => {}
            }
        }
        polygon = kept;
    }
    if polygon.len() < 3 || !before_the_eye(&polygon) {
        polygon.clear();
    }
    polygon
}

#[cfg(test)]
mod tests;

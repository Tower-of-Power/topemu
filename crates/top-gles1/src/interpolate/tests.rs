// SPDX-License-Identifier: MPL-2.0
//! Expected values come from equation 3.6 in exact fractions.

use super::*;
use crate::state::{F_ONE, F_ZERO};

fn f(x: f32) -> F {
    x.to_bits()
}

/// A corner with this `w`; the values that vary are `value` and multiples of it.
fn corner(w: f32, value: f32) -> Processed {
    Processed {
        eye: [F_ZERO; 4],
        clip: [F_ZERO, F_ZERO, F_ZERO, f(w)],
        front: [f(value), F_ZERO, F_ONE, f(0.3)],
        back: [F_ZERO, f(value), f(0.3), F_ONE],
        tex_coord: [
            [f(value), F_ONE, F_ZERO, F_ONE],
            [f(value), F_ONE, F_ZERO, f(2.0)],
        ],
        fog: f(value),
        point_size: F_ONE,
    }
}

/// `n / d`, rounded once.
fn ratio(n: i32, d: i32) -> F {
    crate::real::ratio(n, d)
}

#[test]
fn equal_w_is_linear() {
    let corners = [corner(2.0, 0.0), corner(2.0, 1.0), corner(2.0, 0.5)];
    let corners = corners.each_ref();
    let values = Interpolator::new(corners, [0.0, 1.0, 0.25].map(f), true).at([3, 1, 4]);
    // (0 · 3 + 1 · 1 + 0.5 · 4) / 8 and (1 + 0.25 · 4) / 8.
    assert_eq!(values.fog, f(0.375));
    assert_eq!(values.depth, f(0.25));
    assert_eq!(values.color, [f(0.375), F_ZERO, F_ONE, f(0.3)]);
    // The second unit has q = 2 everywhere.
    assert_eq!(
        values.tex_coord,
        [[0.375, 1.0], [0.1875, 0.5]].map(|c| c.map(f))
    );
}

#[test]
fn a_different_w_bends_all_but_the_depth() {
    let corners = [corner(1.0, 0.0), corner(4.0, 1.0), corner(3.0, 0.25)];
    let corners = corners.each_ref();
    let at = |weights| Interpolator::new(corners, [0.0, 1.0, 0.5].map(f), true).at(weights);
    // Halfway along the first edge: (1/4) / (1 + 1/4).
    let values = at([5, 5, 0]);
    assert_eq!(values.fog, ratio(1, 5));
    assert_eq!(values.color[0], ratio(1, 5));
    assert_eq!(values.tex_coord[0], [ratio(1, 5), F_ONE]);
    assert_eq!(values.depth, f(0.5));
    // 2, 3 and 6 parts: (3/4 + 6/3 · 1/4) / (2 + 3/4 + 6/3) = 5/19; depth 6/11.
    let values = at([2, 3, 6]);
    assert_eq!(values.fog, ratio(5, 19));
    assert_eq!(values.depth, ratio(6, 11));
}

#[test]
fn a_corner_gives_its_own_values() {
    let corners = [corner(0.7, 0.1), corner(1.9, 0.6), corner(5.3, 0.9)];
    let corners = corners.each_ref();
    let depth = [0.1, 0.2, 0.7].map(f);
    let interpolator = Interpolator::new(corners, depth, true);
    for i in 0..3 {
        let mut weights = [0; 3];
        weights[i] = 12_345;
        let values = interpolator.at(weights);
        assert_eq!(values.color, corners[i].front);
        assert_eq!(values.fog, corners[i].fog);
        assert_eq!(values.depth, depth[i]);
    }
}

#[test]
fn a_constant_stays_constant() {
    let corners = [corner(0.7, 0.6), corner(1.9, 0.6), corner(5.3, 0.6)];
    let corners = corners.each_ref();
    let interpolator = Interpolator::new(corners, [f(0.7); 3], true);
    for weights in [[1, 1, 1], [3, 7, 11], [1 << 70, 5, 1 << 40]] {
        let values = interpolator.at(weights);
        assert_eq!(values.color, corners[0].front);
        assert_eq!(values.depth, f(0.7));
        assert_eq!(values.tex_coord[0], [f(0.6), F_ONE]);
    }
}

#[test]
fn the_side_chooses_the_colour() {
    let corners = [corner(1.0, 0.5), corner(1.0, 0.5), corner(1.0, 0.5)];
    let corners = corners.each_ref();
    let back = Interpolator::new(corners, [F_ZERO; 3], false).at([1, 2, 1]);
    assert_eq!(back.color, corners[0].back);
}

#[test]
fn flat_shading_takes_the_last_corner() {
    let mut context = Context::initial();
    let smooth = [corner(1.0, 0.1), corner(1.0, 0.2), corner(1.0, 0.3)];
    let mut corners = smooth;
    context.flatten(&mut corners);
    assert_eq!(corners, smooth);
    context.shade_model(shade::FLAT);
    context.flatten(&mut corners);
    for (corner, before) in corners.iter().zip(&smooth) {
        assert_eq!(corner.front, smooth[2].front);
        assert_eq!(corner.back, smooth[2].back);
        // Only the colours are common.
        assert_eq!(corner.fog, before.fog);
        assert_eq!(corner.tex_coord, before.tex_coord);
    }
}

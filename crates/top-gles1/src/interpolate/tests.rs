// SPDX-License-Identifier: MPL-2.0
//! Expected values come from equation 3.6 in exact fractions.

use super::*;
use crate::fixed::ONE;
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

/// `n / d` as a colour component.
fn part(n: i32, d: i32) -> i64 {
    unit(crate::real::ratio(n, d))
}

/// `n / d` as a texture coordinate.
fn place(n: i32, d: i32) -> i64 {
    fixed::coord(Wide::from(crate::real::ratio(n, d)))
}

/// `n / d` as a depth.
fn deep(n: i32, d: i32) -> i64 {
    fixed::depth(crate::real::ratio(n, d))
}

fn new(corners: &[Processed; 3], depth: [f32; 3], front: bool) -> Interpolator {
    let steps = [[-1, 1, 0], [-1, 0, 1]];
    Interpolator::new(corners.each_ref(), depth.map(f), front, &steps, [true; 2])
}

#[track_caller]
fn assert_near(got: i64, want: i64, off: u64) {
    assert!(got.abs_diff(want) <= off, "{got} {want}");
}

#[test]
fn equal_w_is_linear() {
    let corners = [corner(2.0, 0.0), corner(2.0, 1.0), corner(2.0, 0.5)];
    let values = new(&corners, [0.0, 1.0, 0.25], true).at([3, 1, 4]);
    // (0 · 3 + 1 · 1 + 0.5 · 4) / 8 and (1 + 0.25 · 4) / 8.
    assert_eq!(values.fog, part(3, 8));
    assert_eq!(values.depth, deep(1, 4));
    assert_eq!(values.color, [part(3, 8), 0, ONE, unit(f(0.3))]);
    // The second unit has q = 2 everywhere.
    assert_eq!(
        values.tex_coord,
        [[(3, 8), (1, 1)], [(3, 16), (1, 2)]].map(|c| c.map(|(n, d)| place(n, d)))
    );
}

#[test]
fn a_different_w_bends_all_but_the_depth() {
    let corners = [corner(1.0, 0.0), corner(4.0, 1.0), corner(3.0, 0.25)];
    let at = |weights| new(&corners, [0.0, 1.0, 0.5], true).at(weights);
    // Halfway along the first edge: (1/4) / (1 + 1/4).
    let values = at([5, 5, 0]);
    assert_eq!(values.fog, part(1, 5));
    assert_eq!(values.color[0], part(1, 5));
    assert_near(values.tex_coord[0][0], place(1, 5), 16);
    assert_eq!(values.tex_coord[0][1], place(1, 1));
    assert_eq!(values.depth, deep(1, 2));
    // 2, 3 and 6 parts: (3/4 + 6/3 · 1/4) / (2 + 3/4 + 6/3) = 5/19; depth 6/11.
    let values = at([2, 3, 6]);
    assert_eq!(values.fog, part(5, 19));
    // 6/11 of 65535 · 2^13 is 292834210.9.
    assert_eq!(values.depth, 292_834_211);
}

#[test]
fn a_corner_gives_its_own_values() {
    let corners = [corner(0.7, 0.1), corner(1.9, 0.6), corner(5.3, 0.9)];
    let depth = [0.1, 0.2, 0.7];
    let interpolator = new(&corners, depth, true);
    for i in 0..3 {
        let mut weights = [0; 3];
        weights[i] = 12_345;
        let values = interpolator.at(weights);
        assert_eq!(values.color, corners[i].front.map(unit));
        assert_eq!(values.fog, unit(corners[i].fog));
        assert_eq!(values.depth, fixed::depth(f(depth[i])));
    }
}

#[test]
fn a_constant_stays_constant() {
    let corners = [corner(0.7, 0.6), corner(1.9, 0.6), corner(5.3, 0.6)];
    let interpolator = new(&corners, [0.7; 3], true);
    let first = interpolator.at([1, 0, 0]);
    assert_eq!(first.color, corners[0].front.map(unit));
    assert_eq!(first.depth, fixed::depth(f(0.7)));
    assert_near(first.tex_coord[0][0], fixed::coord(Wide::from(f(0.6))), 16);
    assert_eq!(first.tex_coord[0][1], place(1, 1));
    // The last is as large as the weights of a line can be.
    for weights in [[1, 1, 1], [3, 7, 11], [1 << 32, 5, (1 << 32) - 5]] {
        assert_eq!(interpolator.at(weights), first);
        let slopes = interpolator.slopes(weights, first.tex_coord[0], 0).unwrap();
        assert_eq!(slopes.steps, [[0; 2]; 2]);
    }
}

// A whole texel or a half one must come out as such, or the nearest texel is a matter of luck.
#[test]
fn coordinates_on_texel_edges_are_exact_after_rounding() {
    let mut corners = [corner(1.0, 0.0), corner(1.0, 1.0), corner(1.0, 0.0)];
    corners[2].tex_coord[0][1] = F_ZERO;
    corners[0].tex_coord[0][1] = F_ZERO;
    let interpolator = new(&corners, [0.0; 3], true);
    // 640 pixels for 640 of 1024 texels, less a common factor.
    for pixel in 0..=640_i64 {
        let s = interpolator.at([640 - pixel, pixel, 0]).tex_coord[0][0];
        // In 256ths of a texel: pixel · 1024 · 256 / 640, to the nearest.
        let want = (pixel * 1024 * 256 * 2 + 640).div_euclid(2 * 640);
        assert_eq!(scaled(s, 18 - COORD_POWER), want, "{pixel}");
    }
}

#[test]
fn q_below_zero_at_a_corner_does_not_disturb_the_rest() {
    // Q goes from 1 to -1, and s / q is 1/2 wherever Q is above zero.
    let mut corners = [corner(1.0, 0.5), corner(1.0, -0.5), corner(1.0, 0.5)];
    for (corner, q) in corners.iter_mut().zip([1.0, -1.0, 1.0]) {
        corner.tex_coord[0][3] = f(q);
    }
    let interpolator = new(&corners, [0.0; 3], true);
    for weights in [[1, 0, 0], [3, 1, 0], [100, 99, 0], [0, 40, 41]] {
        assert_near(
            interpolator.at(weights).tex_coord[0][0],
            place(1, 2),
            1 << 12,
        );
    }
    // Where Q is zero there is a value too.
    let _ = interpolator.at([1, 1, 0]);
}

#[test]
fn numbers_out_of_all_proportion_do_not_overflow() {
    for (w, value) in [
        (1.0e-38, 3.0e38),
        (3.0e38, 3.0e38),
        (3.0e38, 1.0e-38),
        (1.0, f32::INFINITY),
        (1.0, f32::NAN),
    ] {
        for q in [0.0, -1.0, 1.0e-38, 3.0e38, f32::NAN] {
            let mut corners = [corner(1.0, 1.0), corner(w, value), corner(2.0, 0.0)];
            corners[1].tex_coord[0][3] = f(q);
            let interpolator = new(&corners, [0.0, 1.0, 1.0], true);
            for weights in [[1, 1, 1], [1 << 32, 1 << 32, 0], [0, 1 << 32, 0], [0, 0, 1]] {
                let values = interpolator.at(weights);
                assert!(values.color.iter().all(|c| (0..=ONE).contains(c)));
                let _ = interpolator.slopes(weights, values.tex_coord[0], 0);
            }
        }
    }
}

#[test]
fn a_unit_without_a_texture_has_no_coordinates() {
    let corners = [corner(1.0, 0.5), corner(1.0, 0.5), corner(1.0, 0.5)];
    let steps = [[0; 3]; 2];
    let interpolator =
        Interpolator::new(corners.each_ref(), [F_ZERO; 3], true, &steps, [false, true]);
    assert_eq!(interpolator.at([1, 2, 1]).tex_coord[0], [0; 2]);
    assert!(interpolator.slopes([1, 2, 1], [0; 2], 0).is_none());
}

#[test]
fn the_side_chooses_the_colour() {
    let corners = [corner(1.0, 0.5), corner(1.0, 0.5), corner(1.0, 0.5)];
    let back = new(&corners, [0.0; 3], false).at([1, 2, 1]);
    assert_eq!(back.color, corners[0].back.map(unit));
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

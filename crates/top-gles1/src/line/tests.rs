// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::*;
use crate::raster::COVERED;
use crate::state::F_ZERO;

const BOUNDS: Bounds = Bounds { x: 0..8, y: 0..8 };

fn ends(coords: [i64; 4]) -> [Window; 2] {
    let [ax, ay, bx, by] = coords;
    [(ax, ay), (bx, by)].map(|(x, y)| Window { x, y, z: F_ZERO })
}

fn pixels(coords: [i64; 4], width: i64) -> Vec<(i32, i32)> {
    let mut found = Vec::new();
    plain(&ends(coords), width, &BOUNDS, |f| found.push((f.x, f.y)));
    found.sort_unstable();
    found
}

fn covered(coords: [i64; 4], width: i64) -> Vec<(i32, i32, u32)> {
    let mut found = Vec::new();
    smooth(&ends(coords), width, &BOUNDS, |f, part| {
        found.push((f.x, f.y, part));
    });
    found
}

/// The definition of §3.4.1, with a small number for its tiny amount: whether the moved
/// segment meets the diamond of a pixel and does not end in it.
fn leaves_diamond([ax, ay, bx, by]: [i64; 4], x: i32, y: i32) -> bool {
    // Less than any distance between a corner of a diamond and a line of the largest viewport.
    const ONE: i128 = 1 << 44;
    const TINY: i128 = 1 << 20;
    let place =
        |value: i64, pixel: i32, less: i128| i128::from(value - center(pixel.into())) * ONE - less;
    let a = [place(ax, x, TINY), place(ay, y, 1)];
    let b = [place(bx, x, TINY), place(by, y, 1)];
    let half = i128::from(PIXEL / 2) * ONE;
    // t runs from a to b. Each side of the diamond bounds it from below or from above, by a
    // fraction with a positive denominator.
    let (mut above, mut below) = ((-1, 1), (2, 1));
    let less = |p: (i128, i128), q: (i128, i128)| p.0 * q.1 < q.0 * p.1;
    let mut b_is_inside = true;
    for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
        let [from, to] = [a, b].map(|p| sx * p[0] + sy * p[1]);
        b_is_inside &= to < half;
        let bound = (half - from, to - from);
        if bound.1 > 0 && less(bound, below) {
            below = bound;
        } else if bound.1 < 0 {
            let bound = (-bound.0, -bound.1);
            if less(above, bound) {
                above = bound;
            }
        } else if bound.1 == 0 && from >= half {
            return false;
        }
    }
    !b_is_inside && less(above, below) && less(above, (1, 1)) && less((0, 1), below)
}

#[test]
fn plain_lines_follow_the_diamond_exit_rule() {
    let mut seed = 1_u32;
    let mut next = |step: i64| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        i64::from(seed >> 16) % (128 / step) * step
    };
    // Coarse steps make ends that lie on the sides and corners of diamonds.
    for step in [1, 4, 8, 16] {
        for _ in 0..1500 {
            let coords = [next(step), next(step), next(step), next(step)];
            let expected: Vec<_> = (0..8)
                .flat_map(|x| (0..8).map(move |y| (x, y)))
                .filter(|&(x, y)| leaves_diamond(coords, x, y))
                .collect();
            assert_eq!(pixels(coords, 1), expected, "{coords:?}");
        }
    }
}

#[test]
fn plain_lines_of_the_largest_viewport_follow_it_too() {
    let mut seed = 3_u32;
    let mut next = |bits: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (i64::from(seed >> 15) & ((1 << bits) - 1)) - (1 << bits) / 2 + 64
    };
    let mut total = 0;
    for bits in 8..=16 {
        for _ in 0..400 {
            // Through the surface: two ends on opposite sides of a point in it.
            let [dx, dy] = [next(bits), next(bits)];
            let [x, y] = [next(7), next(7)];
            let coords = [x - dx / 2, y - dy / 2, x + dx / 2, y + dy / 2];
            let expected: Vec<_> = (0..8)
                .flat_map(|x| (0..8).map(move |y| (x, y)))
                .filter(|&(x, y)| leaves_diamond(coords, x, y))
                .collect();
            assert_eq!(pixels(coords, 1), expected, "{coords:?}");
            total += expected.len();
        }
    }
    assert!(total > 5_000, "{total}");
}

/// The coverage of a smooth line in integers that no viewport can fill: a sub-pixel square
/// counts when its centre is between the ends and within half the width of the line.
fn covered_in_128_bits(coords: [i64; 4], width: i64) -> Vec<(i32, i32, u32)> {
    let [ax, ay, bx, by] = coords.map(i128::from);
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    let is_inside = |x: i128, y: i128| {
        let (x, y) = (2 * x + 1 - 2 * ax, 2 * y + 1 - 2 * ay);
        let across = x * dy - y * dx;
        (0..=2 * length).contains(&(x * dx + y * dy))
            && across * across <= i128::from(width * width) * length
    };
    let mut found = Vec::new();
    for y in 0..8 {
        for x in 0..8 {
            let part = (0..256)
                .filter(|i| is_inside(i128::from(x) * 16 + i % 16, i128::from(y) * 16 + i / 16))
                .count();
            if part > 0 {
                found.push((x, y, u32::try_from(part).unwrap()));
            }
        }
    }
    found
}

#[test]
fn smooth_coverage_is_what_it_was_without_a_limit() {
    let far = i64::from(crate::limits::MAX_VIEWPORT) * PIXEL / 2;
    for (coords, width) in [
        ([5, 9, 101, 77], 23),
        ([120, 3, 8, 90], 16),
        ([64, 130, 64, -9], 40),
        ([-far, -far, far, far], 16),
        ([-far, far, far, -far + 77], 1024 * 16),
        ([far, 31, -far, 90], 37),
        ([3000, -far, -2900, far], 300),
    ] {
        let expected = covered_in_128_bits(coords, width);
        assert!(!expected.is_empty(), "{coords:?}");
        assert_eq!(covered(coords, width), expected, "{coords:?} {width}");
    }
}

// Rule 4 of §3.4.1.
#[test]
fn joined_lines_draw_their_common_end_once() {
    let whole = pixels([3, 5, 120, 83], 1);
    // (42, 31) is on the line: a third of the way.
    let mut parts = pixels([3, 5, 42, 31], 1);
    parts.extend(pixels([42, 31, 120, 83], 1));
    parts.sort_unstable();
    assert_eq!(parts, whole);
    assert_eq!(whole.len(), 7);
}

#[test]
fn a_line_without_length_draws_nothing() {
    assert!(pixels([24, 24, 24, 24], 3).is_empty());
    assert!(covered([24, 24, 24, 24], 48).is_empty());
}

#[test]
fn wide_lines_stack_in_the_minor_direction() {
    // Through the centres of row 4, from column 1 to column 3.
    let line = [24, 72, 56, 72];
    assert_eq!(pixels(line, 1), [(1, 4), (2, 4)]);
    let rows = |from, to| (1..3).flat_map(move |x| (from..to).map(move |y| (x, y)));
    assert_eq!(pixels(line, 3), rows(3, 6).collect::<Vec<_>>());
    // For an even width the segment moves to row 3.5, between two rows: the lower one.
    assert_eq!(pixels(line, 2), rows(3, 5).collect::<Vec<_>>());
    // Upright, the copies go to the right.
    let line = [72, 24, 72, 56];
    assert_eq!(
        pixels(line, 3),
        (3..6)
            .flat_map(|x| (1..3).map(move |y| (x, y)))
            .collect::<Vec<_>>()
    );
}

#[test]
fn only_pixels_in_bounds() {
    // The largest viewport around the surface.
    let far = i64::from(crate::limits::MAX_VIEWPORT) * PIXEL / 2;
    assert_eq!(pixels([-far, 40, far, 40], 1).len(), 8);
    assert_eq!(pixels([-far, -far, far, far], 1).len(), 8);
    assert_eq!(pixels([24, 8, 56, 8], 1024).len(), 2 * 8);
    assert_eq!(covered([-far, 40, far, 40], 16).len(), 8);
}

#[test]
fn weights_follow_equation_3_3() {
    let line = ends([8, 8, 72, 40]);
    let steps = weight_steps(&line);
    let mut found = Vec::new();
    plain(&line, 1, &BOUNDS, |f| found.push(f));
    let length = 64 * 64 + 32 * 32;
    for f in &found {
        let (x, y) = (i64::from(f.x) * 16, i64::from(f.y) * 16);
        let t = x * 64 + y * 32;
        assert_eq!(f.weights, [length - t, t, 0]);
    }
    assert_eq!(steps, [[-1024, 1024, 0], [-512, 512, 0]]);
    // The first centre is before the start, and the last one of a smooth line after its end.
    let mut found = Vec::new();
    smooth(&ends([12, 8, 34, 8]), 16, &BOUNDS, |f, _| found.push(f));
    assert_eq!(found[0].weights, [22 * 22, 0, 0]);
    assert_eq!(found[2].weights, [0, 22 * 22, 0]);
}

#[test]
fn smooth_lines_cover_a_rectangle() {
    // One pixel wide on the centres of row 1.
    let full = |x| (x, 1, COVERED);
    assert_eq!(covered([0, 24, 48, 24], 16), [0, 1, 2].map(full));
    // Two pixels wide: half of the rows next to it.
    let half = COVERED / 2;
    assert_eq!(
        covered([16, 24, 32, 24], 32),
        [(1, 0, half), (1, 1, COVERED), (1, 2, half)]
    );
    // A quarter of a pixel is cut off at each end.
    assert_eq!(covered([4, 24, 28, 24], 16), [(0, 1, 192), (1, 1, 192)]);
}

#[test]
fn smooth_coverage_adds_up_to_the_area() {
    // 5 pixels long (3, 4, 5) and 2 wide.
    let line = [40, 32, 88, 96];
    let total: u32 = covered(line, 32).iter().map(|c| c.2).sum();
    assert!(total.abs_diff(10 * COVERED) < COVERED / 8, "{total}");
}

#[test]
fn widths_are_rounded_and_limited() {
    let mut raster = Raster::initial();
    for (width, plain, smooth) in [
        (0.25_f32, 1, 16),
        (1.0, 1, 16),
        (2.75, 3, 44),
        (1.0e9, 1024, 1024 * 16),
    ] {
        raster.line_width = width.to_bits();
        assert_eq!(raster.plain_line_width(), plain);
        assert_eq!(raster.smooth_line_width(), smooth);
    }
}

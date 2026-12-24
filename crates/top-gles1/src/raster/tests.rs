// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::state::F_ZERO;
use crate::window::doubled_area;
use alloc::vec;
use alloc::vec::Vec;

/// A corner in sub-pixel units.
fn at((x, y): (i64, i64)) -> Window {
    Window { x, y, z: F_ZERO }
}

/// A corner in whole pixels.
fn pixel(x: i64, y: i64) -> Window {
    at((x * PIXEL, y * PIXEL))
}

fn bounds(width: i32, height: i32) -> Bounds {
    Bounds {
        x: 0..width,
        y: 0..height,
    }
}

fn covered(corners: [Window; 3], bounds: &Bounds) -> Vec<(i32, i32)> {
    let mut pixels = Vec::new();
    triangle(&corners, bounds, |f| pixels.push((f.x, f.y)));
    pixels
}

/// A small generator with a fixed start, for shapes nobody chose.
struct Lcg(u32);

impl Lcg {
    fn below(&mut self, limit: u32) -> i64 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        i64::from((self.0 >> 8) % limit)
    }
}

#[test]
fn a_half_square_owns_its_left_edge_and_not_its_diagonal() {
    // The diagonal goes through the centres (0, 3), (1, 2), (2, 1) and (3, 0). It is the upper
    // right side of this triangle, so they are not its own.
    let lower = [pixel(0, 0), pixel(4, 0), pixel(0, 4)];
    let want = [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (0, 2)];
    assert_eq!(covered(lower, &bounds(8, 8)), want);
    // It is the lower left side of the other half.
    let upper = [pixel(4, 0), pixel(4, 4), pixel(0, 4)];
    let pixels = covered(upper, &bounds(8, 8));
    assert_eq!(pixels.len(), 10);
    for on_the_diagonal in [(0, 3), (1, 2), (2, 1), (3, 0)] {
        assert!(pixels.contains(&on_the_diagonal));
    }
}

#[test]
fn horizontal_edges_through_centres() {
    let half = PIXEL / 2;
    // Rows 0 and 2 have their centres on the bottom and the top edge.
    let square = [
        at((0, half)),
        at((3 * PIXEL, half)),
        at((3 * PIXEL, 2 * PIXEL + half)),
        at((0, 2 * PIXEL + half)),
    ];
    let mut rows = Vec::new();
    polygon(&square, &bounds(3, 4), |_, f| {
        if f.x == 0 {
            rows.push(f.y);
        }
    });
    rows.sort_unstable();
    assert_eq!(rows, [1, 2]);
}

#[test]
fn every_order_of_the_corners_covers_the_same() {
    let corners = [at((5, 3)), at((130, 40)), at((37, 121))];
    let want = covered(corners, &bounds(9, 9));
    assert!(want.len() > 20);
    for [i, j, k] in [[1, 2, 0], [2, 0, 1], [0, 2, 1], [2, 1, 0], [1, 0, 2]] {
        let corners = [corners[i], corners[j], corners[k]];
        assert_eq!(covered(corners, &bounds(9, 9)), want);
    }
}

#[test]
fn weights_name_the_centre() {
    let corners = [at((5, 3)), at((130, 40)), at((37, 121))];
    for order in [[0, 1, 2], [0, 2, 1], [2, 1, 0]] {
        let corners = order.map(|i: usize| corners[i]);
        let area = doubled_area(&corners).abs();
        triangle(&corners, &bounds(9, 9), |f| {
            assert_eq!(f.weights.iter().sum::<i64>(), area);
            let place = |value: fn(&Window) -> i64| -> i64 {
                corners
                    .iter()
                    .zip(f.weights)
                    .map(|(corner, weight)| value(corner) * weight)
                    .sum()
            };
            let center = |pixel: i32| i64::from(pixel) * PIXEL + PIXEL / 2;
            assert_eq!(place(|c| c.x), center(f.x) * area);
            assert_eq!(place(|c| c.y), center(f.y) * area);
        });
    }
}

/// Every pixel of a square is drawn once by the fan of triangles around a point in it.
#[test]
fn a_fan_covers_each_pixel_once() {
    const SIZE: usize = 12;
    let limit = PIXEL * 12;
    let mut random = Lcg(1);
    for round in 0..200 {
        // Even rounds use whole and half pixels, where centres fall on edges.
        let step = if round % 2 == 0 { PIXEL / 2 } else { 1 };
        let steps = u32::try_from(limit / step + 1).unwrap();
        let mut any = || random.below(steps) * step;
        let hub = at((any(), any()));
        // Around the outline, with a free point on each side.
        let ring = [
            at((0, 0)),
            at((any(), 0)),
            at((limit, 0)),
            at((limit, any())),
            at((limit, limit)),
            at((any(), limit)),
            at((0, limit)),
            at((0, any())),
        ];
        let mut count = vec![0; SIZE * SIZE];
        for (i, &corner) in ring.iter().enumerate() {
            let next = ring[(i + 1) % ring.len()];
            // Each triangle in an orientation of its own.
            let corners = if i % 3 == 0 {
                [hub, next, corner]
            } else {
                [corner, next, hub]
            };
            for (x, y) in covered(corners, &bounds(12, 12)) {
                count[usize::try_from(y).unwrap() * SIZE + usize::try_from(x).unwrap()] += 1;
            }
        }
        assert!(count.iter().all(|&n| n == 1), "round {round}: {count:?}");
    }
}

#[test]
fn a_polygon_covers_what_its_triangles_do() {
    let corners = [
        at((20, 0)),
        at((90, 10)),
        at((120, 70)),
        at((60, 125)),
        at((3, 60)),
    ];
    // From any first corner the cuts differ and the pixels do not.
    let mut want = Vec::new();
    for turn in 0..corners.len() {
        let mut corners = corners;
        corners.rotate_left(turn);
        let mut pixels = Vec::new();
        polygon(&corners, &bounds(8, 8), |names, f| {
            assert_eq!(names[0], 0);
            pixels.push((f.y, f.x));
        });
        pixels.sort_unstable();
        if turn == 0 {
            want = pixels;
        } else {
            assert_eq!(pixels, want, "{turn}");
        }
    }
    assert!(want.len() > 20);
}

#[test]
fn bounds_cut_without_moving_anything() {
    let corners = [pixel(-20, -10), pixel(30, 3), pixel(4, 40)];
    let whole = covered(
        corners,
        &Bounds {
            x: -50..50,
            y: -50..50,
        },
    );
    let window = Bounds { x: 2..9, y: 1..5 };
    let inside = |&(x, y): &(i32, i32)| window.x.contains(&x) && window.y.contains(&y);
    let want: Vec<_> = whole.into_iter().filter(inside).collect();
    assert_eq!(want.len(), 28);
    assert_eq!(covered(corners, &window), want);
    for empty in [Bounds { x: 3..3, y: 0..9 }, Bounds { x: 0..9, y: 60..70 }] {
        assert!(covered(corners, &empty).is_empty());
    }
}

#[test]
fn nothing_between_the_centres() {
    let bounds = bounds(8, 8);
    assert!(covered([pixel(0, 0), pixel(3, 3), pixel(6, 6)], &bounds).is_empty());
    assert!(covered([at((9, 9)), at((15, 9)), at((9, 15))], &bounds).is_empty());
    assert_eq!(
        covered([at((7, 7)), at((15, 7)), at((7, 15))], &bounds),
        [(0, 0)]
    );
}

#[test]
fn the_largest_viewport_does_not_overflow() {
    // Around the surface, and as far from the origin as a viewport can start.
    for start in [-SIDE / 2, i64::from(i32::MIN) * PIXEL] {
        let end = start + SIDE;
        let corners = [
            at((start, start)),
            at((end, start)),
            at((start + SIDE / 2, end)),
        ];
        let first = i32::try_from((start + SIDE / 2) / PIXEL).unwrap();
        let bounds = Bounds {
            x: first..first + 3,
            y: first..first + 2,
        };
        assert_eq!(covered(corners, &bounds).len(), 6);
    }
}

/// The side of the largest viewport.
const SIDE: i64 = crate::limits::MAX_VIEWPORT as i64 * PIXEL;

/// The rule of coverage (rule 21) and the weights as they were before the viewport had a limit:
/// for each pixel alone, in integers that no viewport can fill.
fn covered_in_128_bits(corners: &[Window; 3], bounds: &Bounds) -> Vec<(i32, i32, [i128; 3])> {
    let place = |corner: &Window| [corner.x, corner.y].map(i128::from);
    let [a, b, c] = [0, 1, 2].map(|i| place(&corners[i]));
    let value = |from: [i128; 2], to: [i128; 2], at: [i128; 2]| {
        (to[0] - from[0]) * (at[1] - from[1]) - (to[1] - from[1]) * (at[0] - from[0])
    };
    let sign = value(a, b, c).signum();
    let mut found = Vec::new();
    for y in bounds.y.clone() {
        for x in bounds.x.clone() {
            let at = [x, y].map(|pixel| i128::from(pixel) * 16 + 8);
            let edges = [(b, c), (c, a), (a, b)];
            let weights = edges.map(|(from, to)| value(from, to, at) * sign);
            let owns = edges.iter().zip(weights).all(|(&(from, to), weight)| {
                let [dx, dy] = [0, 1].map(|i| (to[i] - from[i]) * sign);
                weight > 0 || (weight == 0 && (dy < 0 || (dy == 0 && dx < 0)))
            });
            if sign != 0 && owns {
                found.push((x, y, weights));
            }
        }
    }
    found
}

#[test]
fn coverage_is_what_it_was_without_a_limit() {
    let mut random = Lcg(7);
    let mut total = 0;
    // Sizes from two pixels to the largest viewport, on whole, half and single units.
    for bits in 5..=16 {
        for round in 0..150 {
            let step = [1, PIXEL / 2, PIXEL][round % 3];
            let steps = u32::try_from((1 << bits) / step + 1).unwrap();
            let mut any = || random.below(steps) * step - (1 << bits) / 2;
            let corners = [at((any(), any())), at((any(), any())), at((any(), any()))];
            let bounds = Bounds {
                x: -20..20,
                y: -12..12,
            };
            let mut found = Vec::new();
            triangle(&corners, &bounds, |f| {
                found.push((f.x, f.y, f.weights.map(i128::from)));
            });
            assert_eq!(found, covered_in_128_bits(&corners, &bounds), "{corners:?}");
            total += found.len();
        }
    }
    assert!(total > 100_000, "{total}");
}

#[test]
fn weights_grow_by_their_steps() {
    let corners = [at((5, 3)), at((130, 40)), at((37, 121))];
    for order in [[0, 1, 2], [0, 2, 1]] {
        let corners = order.map(|i: usize| corners[i]);
        let mut found = Vec::new();
        triangle(&corners, &bounds(9, 9), |f| found.push(f));
        let [x, y] = weight_steps(&corners);
        let first = found[0];
        for f in &found {
            let [right, up] = [f.x - first.x, f.y - first.y].map(i64::from);
            let want = [0, 1, 2].map(|i| first.weights[i] + x[i] * right + y[i] * up);
            assert_eq!(f.weights, want);
        }
    }
}

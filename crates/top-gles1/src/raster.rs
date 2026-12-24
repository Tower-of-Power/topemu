// SPDX-License-Identifier: MPL-2.0
//! Which pixels a polygon covers (§3.5.1; crate header, rule 21).

use core::ops::Range;

use crate::limits::SUBPIXEL_BITS;
use crate::window::Window;

/// Sub-pixel units in one pixel.
const PIXEL: i64 = 1 << SUBPIXEL_BITS;

/// The pixels that may be drawn: the surface, less what the scissor removes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub x: Range<i32>,
    pub y: Range<i32>,
}

/// One covered pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fragment {
    pub x: i32,
    pub y: i32,
    /// Barycentric coordinates of the pixel's centre, for the three corners in order. They are
    /// not divided by their sum, which is twice the area of the triangle.
    pub weights: [i128; 3],
}

/// The line through two corners. Its value is zero on the line and positive to its left.
struct Edge {
    dx: i128,
    dy: i128,
    /// The value at the centre of the first pixel, less one when centres on the line are not
    /// covered.
    start: i128,
    /// What `start` was lowered by.
    bias: i128,
}

impl Edge {
    fn new(a: &Window, b: &Window, center: (i64, i64)) -> Self {
        let [dx, dy] = [b.x - a.x, b.y - a.y].map(i128::from);
        // The inside is to the left. An edge going down has it to its right on the screen, so
        // it is a left edge; one going towards -x has it below, so it is a top edge.
        let owns_centers = dy < 0 || (dy == 0 && dx < 0);
        let bias = i128::from(!owns_centers);
        let value = dx * i128::from(center.1 - a.y) - dy * i128::from(center.0 - a.x);
        Self {
            dx,
            dy,
            start: value - bias,
            bias,
        }
    }

    /// The value `column` and `row` pixels away from the first, still lowered.
    fn at(&self, column: i128, row: i128) -> i128 {
        self.start + (self.dx * row - self.dy * column) * i128::from(PIXEL)
    }
}

/// The pixels, within `range`, whose centres are between the lowest and highest of `values`.
fn span(values: [i64; 3], range: &Range<i32>) -> Range<i32> {
    let low = values.iter().min().copied().unwrap_or(0);
    let high = values.iter().max().copied().unwrap_or(0);
    let clamp = |pixel: i64| {
        let pixel = pixel.clamp(range.start.into(), range.end.into());
        i32::try_from(pixel).unwrap_or(range.end)
    };
    // The first centre at or after `low`, and the first after `high`.
    let first = (low - PIXEL / 2 + PIXEL - 1).div_euclid(PIXEL);
    let end = (high - PIXEL / 2).div_euclid(PIXEL) + 1;
    clamp(first)..clamp(end)
}

/// How much the weights of [`Fragment`] grow from one pixel to the next, in x and in y.
#[must_use]
pub fn weight_steps(corners: &[Window; 3]) -> [[i128; 3]; 2] {
    let [a, b, c] = corners;
    let sign = crate::window::doubled_area(corners).signum() * i128::from(PIXEL);
    let edges = [(b, c), (c, a), (a, b)];
    [
        edges.map(|(from, to)| i128::from(from.y - to.y) * sign),
        edges.map(|(from, to)| i128::from(to.x - from.x) * sign),
    ]
}

/// Call `emit` for every pixel of a triangle, row by row from the lowest `y`. Both windings
/// are drawn; a triangle without area has no pixels.
pub fn triangle(corners: &[Window; 3], bounds: &Bounds, mut emit: impl FnMut(Fragment)) {
    if bounds.x.is_empty() || bounds.y.is_empty() {
        return;
    }
    let [a, b, c] = corners;
    let clockwise = crate::window::doubled_area(corners) < 0;
    let (b, c) = if clockwise { (c, b) } else { (b, c) };

    let columns = span([a.x, b.x, c.x], &bounds.x);
    let rows = span([a.y, b.y, c.y], &bounds.y);
    let center = |pixel: i32| i64::from(pixel) * PIXEL + PIXEL / 2;
    let first = (center(columns.start), center(rows.start));
    // The weight of a corner is the value of the opposite edge.
    let edges = [(b, c), (c, a), (a, b)].map(|(from, to)| Edge::new(from, to, first));
    for (row, y) in (0..).zip(rows) {
        for (column, x) in (0..).zip(columns.clone()) {
            let values = [0, 1, 2].map(|i| edges[i].at(column, row));
            if values.iter().any(|&value| value < 0) {
                continue;
            }
            let [a, b, c] = [0, 1, 2].map(|i| values[i] + edges[i].bias);
            let weights = if clockwise { [a, c, b] } else { [a, b, c] };
            emit(Fragment { x, y, weights });
        }
    }
}

/// Call `emit` for every pixel of a convex polygon, as [`triangle`] does. The first argument
/// names the three corners that the weights belong to.
pub fn polygon(corners: &[Window], bounds: &Bounds, mut emit: impl FnMut([usize; 3], Fragment)) {
    for last in 2..corners.len() {
        let names = [0, last - 1, last];
        triangle(&names.map(|i| corners[i]), bounds, |fragment| {
            emit(names, fragment);
        });
    }
}

#[cfg(test)]
mod tests;

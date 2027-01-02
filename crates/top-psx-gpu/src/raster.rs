// SPDX-License-Identifier: MPL-2.0
//! Which pixels a shape covers, and the colour and texture coordinates at
//! each of them (crate header, notes 14 to 17).

use crate::gpu::signed11;
use crate::pixel::{Canvas, FRACTION, Sample, Slope};
use crate::setup::{Shape, Vertex};

/// Draws one shape.
pub(crate) fn draw<const ROWS: usize>(canvas: &mut Canvas<'_, ROWS>, shape: &Shape, shaded: bool) {
    match shape {
        Shape::Triangle(corners) => triangle(canvas, corners, shaded),
        Shape::Line(ends) => line(canvas, *ends),
        Shape::Rectangle { corner, size, flip } => rectangle(canvas, corner, *size, *flip),
    }
}

/// Division by a positive number, rounded up.
const fn ceil_div(value: i32, by: i32) -> i32 {
    -(-value).div_euclid(by)
}

/// The colour and texture gradients of a triangle (note 16).
struct Plane {
    origin: Vertex,
    across: [i32; 5],
    down: [i32; 5],
}

impl Plane {
    /// `None` if the triangle has no area.
    fn new(corners: &[Vertex; 3]) -> Option<Self> {
        let [a, b, c] = corners;
        let (bx, by) = (b.x - a.x, b.y - a.y);
        let (cx, cy) = (c.x - a.x, c.y - a.y);
        let area = bx * cy - cx * by;
        if area == 0 {
            return None;
        }
        // Differences between the plain values: the halves cancel out.
        let [from_a, from_b, from_c] = corners.map(|corner| corner.parts());
        let mut across = [0; 5];
        let mut down = [0; 5];
        for part in 0..5 {
            let (to_b, to_c) = (from_b[part] - from_a[part], from_c[part] - from_a[part]);
            across[part] = ((to_b * cy - to_c * by) << FRACTION) / area;
            down[part] = ((to_c * bx - to_b * cx) << FRACTION) / area;
        }
        let mut origin = a;
        if b.x <= a.x {
            origin = b;
        }
        if c.x < origin.x || (c.x == b.x && b.x <= a.x) {
            origin = c;
        }
        Some(Self {
            origin: *origin,
            across,
            down,
        })
    }

    fn at(&self, x: i32, y: i32) -> Sample {
        let mut sample = Sample::of(&self.origin);
        sample.advance(&self.across, x - self.origin.x);
        sample.advance(&self.down, y - self.origin.y);
        sample
    }
}

/// The first column at or right of the edge from `a` down to `b`.
const fn edge(a: &Vertex, b: &Vertex, y: i32) -> i32 {
    a.x + ceil_div((b.x - a.x) * (y - a.y), b.y - a.y)
}

fn triangle<const ROWS: usize>(canvas: &mut Canvas<'_, ROWS>, corners: &[Vertex; 3], shaded: bool) {
    let Some(plane) = Plane::new(corners) else {
        return;
    };
    let mut sorted = *corners;
    sorted.sort_unstable_by_key(|corner| corner.y);
    let [top, middle, bottom] = sorted;
    let slope = Slope::new(plane.across);
    for y in top.y..bottom.y {
        let line = signed11(y as u32);
        if !canvas.has_line(line) {
            canvas.clipped_row(line, y < plane.origin.y);
            continue;
        }
        let long = edge(&top, &bottom, y);
        let short = if y < middle.y {
            edge(&top, &middle, y)
        } else {
            edge(&middle, &bottom, y)
        };
        let left = long.min(short);
        // The span is placed by its first column (note 15).
        let shift = signed11(left as u32) - left;
        let columns = canvas.columns(left + shift, long.max(short) + shift);
        canvas.span(&columns, false, shaded);
        if !columns.is_empty() {
            let sample = plane.at(columns.start - shift, y);
            canvas.row(&columns, line, sample, &slope);
        }
    }
}

/// Draws a line (note 17).
fn line<const ROWS: usize>(canvas: &mut Canvas<'_, ROWS>, [mut start, mut end]: [Vertex; 2]) {
    if start.x > end.x {
        core::mem::swap(&mut start, &mut end);
    }
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    let steps = dx.max(dy.abs());
    canvas.work += 2 * steps as u32;
    let mut sample = Sample::of(&start);
    let mut change = [0; 5];
    if steps > 0 {
        for (part, slope) in change.iter_mut().take(3).enumerate() {
            let whole = i32::from(end.colour[part]) - i32::from(start.colour[part]);
            *slope = (whole << FRACTION) / steps;
        }
    }
    let slope = Slope::new(change);
    for step in 0..=steps {
        let (mut x, mut y) = (start.x, start.y);
        if steps > 0 {
            x += (2 * step * dx + steps - 1) / (2 * steps);
            y += (2 * step * dy.abs() + steps) / (2 * steps) * dy.signum();
        }
        let (x, y) = (signed11(x as u32), signed11(y as u32));
        let columns = canvas.columns(x, x + 1);
        if canvas.has_line(y) && !columns.is_empty() {
            canvas.row(&columns, y, sample, &slope);
        }
        sample.advance(&change, 1);
    }
}

fn rectangle<const ROWS: usize>(
    canvas: &mut Canvas<'_, ROWS>,
    corner: &Vertex,
    (width, height): (i32, i32),
    flip: (bool, bool),
) {
    let mut first = *corner;
    // Backwards, u starts at the odd column of its pair (note 14).
    first.texel[0] |= u8::from(flip.0);
    let step = |backwards: bool| (if backwards { -1 } else { 1 }) << FRACTION;
    let across = [0, 0, 0, step(flip.0), 0];
    let down = [0, 0, 0, 0, step(flip.1)];
    let slope = Slope::new(across);
    for y in corner.y..corner.y + height {
        if !canvas.has_line(y) {
            continue;
        }
        let columns = canvas.columns(corner.x, corner.x + width);
        canvas.span(&columns, true, false);
        if !columns.is_empty() {
            let mut sample = Sample::of(&first);
            sample.advance(&across, columns.start - corner.x);
            sample.advance(&down, y - corner.y);
            canvas.row(&columns, y, sample, &slope);
        }
    }
}

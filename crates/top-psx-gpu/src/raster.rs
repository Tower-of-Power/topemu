// SPDX-License-Identifier: MPL-2.0
//! Which pixels a shape covers, and the colour and texture coordinates at
//! each of them (crate header, notes 14 to 17).

use crate::gpu::signed11;
use crate::pixel::Canvas;
use crate::setup::{Shape, Vertex};

/// Fraction bits of an interpolated value.
const FRACTION: u32 = 12;
/// One half in that format.
const HALF: i32 = 1 << (FRACTION - 1);

/// Draws one shape.
pub(crate) fn draw(canvas: &mut Canvas<'_>, shape: &Shape, shaded: bool) {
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

/// The colour and the texture coordinates at one pixel, as fixed-point
/// numbers of which the eight integer bits count.
#[derive(Clone, Copy)]
struct Sample([i32; 5]);

impl Sample {
    fn of(vertex: &Vertex) -> Self {
        Self(vertex.parts().map(|part| (part << FRACTION) + HALF))
    }

    /// Moves by a number of steps. Overflow only touches bits above the
    /// eight that count.
    fn advance(&mut self, slope: &[i32; 5], steps: i32) {
        for (value, slope) in self.0.iter_mut().zip(slope) {
            *value = value.wrapping_add(slope.wrapping_mul(steps));
        }
    }

    fn parts(self) -> ([u8; 3], [u8; 2]) {
        let [red, green, blue, column, row] = self.0.map(|value| (value >> FRACTION) as u8);
        ([red, green, blue], [column, row])
    }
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

fn triangle(canvas: &mut Canvas<'_>, corners: &[Vertex; 3], shaded: bool) {
    let Some(plane) = Plane::new(corners) else {
        return;
    };
    let mut sorted = *corners;
    sorted.sort_unstable_by_key(|corner| corner.y);
    let [top, middle, bottom] = sorted;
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
        let mut sample = plane.at(columns.start - shift, y);
        for x in columns {
            let (colour, texel) = sample.parts();
            canvas.plot(x, line, colour, texel);
            sample.advance(&plane.across, 1);
        }
    }
}

/// Draws a line (note 17).
fn line(canvas: &mut Canvas<'_>, [mut start, mut end]: [Vertex; 2]) {
    if start.x > end.x {
        core::mem::swap(&mut start, &mut end);
    }
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    let steps = dx.max(dy.abs());
    canvas.work += 2 * steps as u32;
    let mut sample = Sample::of(&start);
    let mut slope = [0; 5];
    if steps > 0 {
        for (part, slope) in slope.iter_mut().take(3).enumerate() {
            let change = i32::from(end.colour[part]) - i32::from(start.colour[part]);
            *slope = (change << FRACTION) / steps;
        }
    }
    for step in 0..=steps {
        let (mut x, mut y) = (start.x, start.y);
        if steps > 0 {
            x += (2 * step * dx + steps - 1) / (2 * steps);
            y += (2 * step * dy.abs() + steps) / (2 * steps) * dy.signum();
        }
        let (x, y) = (signed11(x as u32), signed11(y as u32));
        if canvas.has_line(y) && !canvas.columns(x, x + 1).is_empty() {
            canvas.plot(x, y, sample.parts().0, [0; 2]);
        }
        sample.advance(&slope, 1);
    }
}

fn rectangle(
    canvas: &mut Canvas<'_>,
    corner: &Vertex,
    (width, height): (i32, i32),
    flip: (bool, bool),
) {
    let [first_u, first_v] = corner.texel;
    let texel = |first: u8, distance: i32, backwards: bool| {
        let distance = distance as u8;
        if backwards {
            first.wrapping_sub(distance)
        } else {
            first.wrapping_add(distance)
        }
    };
    // Backwards, u starts at the odd column of its pair (note 14).
    let first_u = first_u | u8::from(flip.0);
    for y in corner.y..corner.y + height {
        if !canvas.has_line(y) {
            continue;
        }
        let v = texel(first_v, y - corner.y, flip.1);
        let columns = canvas.columns(corner.x, corner.x + width);
        canvas.span(&columns, true, false);
        for x in columns {
            let u = texel(first_u, x - corner.x, flip.0);
            canvas.plot(x, y, corner.colour, [u, v]);
        }
    }
}

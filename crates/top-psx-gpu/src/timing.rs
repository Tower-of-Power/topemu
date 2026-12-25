// SPDX-License-Identifier: MPL-2.0
//! How long a command holds the chip, in system clocks (crate header,
//! note 26).

use crate::setup::{Primitive, Shape, Vertex};

/// Clocks a polygon takes before its first pixel, by corners (three, four),
/// shading and texture.
const POLYGON: [[[u32; 2]; 2]; 2] = [[[50, 130], [200, 295]], [[50, 215], [335, 495]]];
const RECTANGLE: u32 = 50;
/// By shading.
const LINE: [u32; 2] = [60, 124];

/// Pixels of a line of video memory that a copy reads from one page.
const PAGE: u32 = 128;

/// The drawing area, both corners included.
pub(crate) struct Area {
    pub(crate) first: (u32, u32),
    pub(crate) last: (u32, u32),
}

impl Area {
    /// The nearest position inside, where the right and lower edge are the
    /// first position outside.
    fn nearest(&self, (x, y): (i32, i32)) -> (i32, i32) {
        let near = |value: i32, first: u32, last: u32| {
            let first = first as i32;
            value.clamp(first, (last as i32 + 1).max(first))
        };
        (
            near(x, self.first.0, self.last.0),
            near(y, self.first.1, self.last.1),
        )
    }

    /// Width and height of the part of a box that lies inside.
    fn part(&self, from: (i32, i32), to: (i32, i32)) -> (u32, u32) {
        let (from, to) = (self.nearest(from), self.nearest(to));
        (from.0.abs_diff(to.0), from.1.abs_diff(to.1))
    }
}

/// Clocks of a drawing command. `command` is its first byte; `reads` says
/// that the chip reads each pixel before it writes it.
pub(crate) fn drawing(primitive: &Primitive, command: u8, area: &Area, reads: bool) -> u32 {
    let bit = |bit: u8| usize::from(command >> bit & 1);
    let (shaded, textured) = (bit(4), bit(2));
    let start = match command >> 5 {
        1 => POLYGON[bit(3)][shaded][textured],
        2 => LINE[shaded],
        _ => RECTANGLE,
    };
    let plain = shaded == 0 && textured == 0;
    primitive.shapes().fold(start, |sum, shape| {
        sum + match shape {
            Shape::Triangle(corners) => triangle(corners, area, plain, reads),
            Shape::Line([a, b]) => line(a, b, area, reads),
            Shape::Rectangle { corner, size, .. } => {
                let end = (corner.x + size.0, corner.y + size.1);
                rectangle(area.part((corner.x, corner.y), end), reads)
            }
        }
    })
}

/// The corners are moved into the drawing area, which gives too little for a
/// triangle that is partly outside.
fn triangle(corners: &[Vertex; 3], area: &Area, plain: bool, reads: bool) -> u32 {
    let [a, b, c] = corners.map(|corner| area.nearest((corner.x, corner.y)));
    let twice = (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
    let pixels = twice.unsigned_abs() / 2;
    let lines = a.1.max(b.1).max(c.1).abs_diff(a.1.min(b.1).min(c.1));
    // Quarters of a clock for a pixel, and clocks for a line.
    let (pixel, start) = match (plain, reads) {
        (true, false) => (2, 2),
        (true, true) => (3, 5),
        (false, false) => (4, 2),
        (false, true) => (4, 3),
    };
    (pixels * pixel).div_ceil(4) + lines * start
}

/// A clock for each step along the longer side, and more for each line.
fn line(a: &Vertex, b: &Vertex, area: &Area, reads: bool) -> u32 {
    let from = (a.x.min(b.x), a.y.min(b.y));
    let to = (a.x.max(b.x) + 1, a.y.max(b.y) + 1);
    let (width, height) = area.part(from, to);
    if width == 0 || height == 0 {
        return 0;
    }
    width.max(height) + (height * if reads { 13 } else { 8 }).div_ceil(2)
}

fn rectangle((width, height): (u32, u32), reads: bool) -> u32 {
    // Quarters of a clock.
    let line = if reads { 32 + width * 3 } else { 8 + width * 2 };
    (line * height).div_ceil(4)
}

/// Clocks of a fill.
pub(crate) const fn fill(width: u32, height: u32) -> u32 {
    10 + 5 * height + width * height / 12
}

/// Clocks of a copy inside video memory.
pub(crate) const fn copy(width: u32, height: u32) -> u32 {
    80 + 24 * height * width.div_ceil(PAGE) + width * height * 10 / 9
}

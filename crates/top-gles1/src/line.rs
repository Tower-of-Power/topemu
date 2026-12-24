// SPDX-License-Identifier: MPL-2.0
//! Line segments (§3.4; crate header, rules 32 to 34).
//!
//! The weights of a [`Fragment`] are those of the two ends, with a third that is always zero,
//! so that a line is interpolated as a polygon whose last corner takes no part.

use crate::limits::{MAX_WIDTH, SUBPIXEL_BITS};
use crate::raster::{Bounds, Fragment, clamped, coverage};
use crate::real::Wide;
use crate::state::Raster;
use crate::window::Window;

const PIXEL: i64 = 1 << SUBPIXEL_BITS;

impl Raster {
    /// The width of plain lines in pixels.
    #[must_use]
    pub fn plain_line_width(&self) -> i64 {
        Wide::from(self.line_width).to_int().clamp(1, MAX_WIDTH)
    }

    /// The width of smooth lines in sub-pixel units.
    #[must_use]
    pub fn smooth_line_width(&self) -> i64 {
        let units = Wide::from(self.line_width).times(Wide::from_int(PIXEL));
        units.to_int().clamp(PIXEL, MAX_WIDTH * PIXEL)
    }
}

/// The centre of a pixel along one axis.
const fn center(pixel: i64) -> i64 {
    pixel * PIXEL + PIXEL / 2
}

/// The segment as an origin and a direction: what equation 3.3 needs.
struct Segment {
    origin: [i64; 2],
    along: [i64; 2],
}

impl Segment {
    fn new([a, b]: &[Window; 2]) -> Self {
        Self {
            origin: [a.x, a.y],
            along: [b.x - a.x, b.y - a.y],
        }
    }

    fn squared_length(&self) -> i128 {
        let [dx, dy] = self.along.map(i128::from);
        dx * dx + dy * dy
    }

    /// The weights at the centre of a pixel (equation 3.3), held between the two ends.
    fn weights(&self, pixel: [i64; 2]) -> [i128; 3] {
        let length = self.squared_length();
        let part =
            |i: usize| i128::from(center(pixel[i]) - self.origin[i]) * i128::from(self.along[i]);
        let t = (part(0) + part(1)).clamp(0, length);
        [length - t, t, 0]
    }
}

/// How much the weights of [`Fragment`] grow from one pixel to the next, in x and in y.
#[must_use]
pub fn weight_steps(ends: &[Window; 2]) -> [[i128; 3]; 2] {
    Segment::new(ends).along.map(|d| {
        let step = i128::from(d) * i128::from(PIXEL);
        [-step, step, 0]
    })
}

/// Whether the diamond of a pixel contains `end` once it is moved by the tiny amounts of
/// §3.4.1: down along x, and by far less down along y.
fn is_in_diamond(end: [i64; 2], pixel: [i64; 2]) -> bool {
    let [x, y] = [0, 1].map(|i| end[i] - center(pixel[i]));
    let distance = x.abs() + y.abs();
    distance < PIXEL / 2 || (distance == PIXEL / 2 && x > 0)
}

/// Call `emit` for every pixel of a plain segment, `width` pixels wide: those whose diamond the
/// segment leaves before its end.
pub fn plain(ends: &[Window; 2], width: i64, bounds: &Bounds, mut emit: impl FnMut(Fragment)) {
    let segment = Segment::new(ends);
    let [dx, dy] = segment.along;
    if (dx, dy) == (0, 0) {
        return;
    }
    let major = usize::from(dy.abs() > dx.abs());
    let minor = 1 - major;
    let ends = [&ends[0], &ends[1]].map(|end| {
        let mut end = [end.x, end.y];
        // A wide line is a stack of thin ones, of which this is the lowest.
        end[minor] -= (width - 1) * PIXEL / 2;
        end
    });
    let forward = segment.along[major] > 0;
    // The move of the ends takes a line that rises over a corner between pixels to the upper
    // one. All others go to the lower one, or to the left one.
    let rises = major == 0 && dx.signum() == dy.signum();

    let limits = [&bounds.x, &bounds.y];
    // An end on the border of two columns is, once moved, in the lower one.
    let low = (ends[0][major].min(ends[1][major]) - 1).div_euclid(PIXEL);
    let high = ends[0][major].max(ends[1][major]).div_euclid(PIXEL);
    for column in clamped(low..high + 1, limits[major]) {
        let column = i64::from(column);
        // Where the line through both ends meets the middle of the column.
        let run = i128::from(segment.along[major].abs());
        let distance = i128::from(center(column) - ends[0][major]);
        let rise = i128::from(segment.along[minor]) * i128::from(segment.along[major].signum());
        let place = i128::from(ends[0][minor]) * run + rise * distance;
        let row_size = run * i128::from(PIXEL);
        let mut row = place.div_euclid(row_size);
        if place.rem_euclid(row_size) == 0 && !rises {
            row -= 1;
        }
        let Ok(row) = i64::try_from(row) else {
            continue;
        };
        let mut pixel = [column; 2];
        pixel[minor] = row;
        let has_left = |end: [i64; 2]| {
            let before_middle = (end[major] <= center(column)) == forward;
            !before_middle && !is_in_diamond(end, pixel)
        };
        if has_left(ends[0]) || !has_left(ends[1]) {
            continue;
        }
        let weights = segment.weights(pixel);
        for row in clamped(row..row + width, limits[minor]) {
            pixel[minor] = row.into();
            if let [Ok(x), Ok(y)] = pixel.map(i32::try_from) {
                emit(Fragment { x, y, weights });
            }
        }
    }
}

/// Call `emit` for every pixel that a smooth segment covers, with its coverage in parts of
/// [`crate::raster::COVERED`]. The segment is a rectangle, `width` sub-pixel units wide.
pub fn smooth(
    ends: &[Window; 2],
    width: i64,
    bounds: &Bounds,
    mut emit: impl FnMut(Fragment, u32),
) {
    let segment = Segment::new(ends);
    let [dx, dy] = segment.along.map(i128::from);
    let length = segment.squared_length();
    if length == 0 {
        return;
    }
    // Everything below is in halves of a sub-pixel unit. A place is near enough when its
    // distance from the line, times the length, is at most this.
    let squared = i128::from(width * width) * length;
    let reach = i128::try_from(squared.unsigned_abs().isqrt()).unwrap_or(i128::MAX);
    let relative =
        |place: [i64; 2]| [0, 1].map(|i| i128::from(place[i]) - 2 * i128::from(segment.origin[i]));
    let across = |place| {
        let [x, y] = relative(place);
        (x * dy - y * dx).abs()
    };
    let is_inside = |place| {
        let [x, y] = relative(place);
        (0..=2 * length).contains(&(x * dx + y * dy)) && across(place) <= reach
    };
    let range = |a: i64, b: i64| {
        let edge = |end: i64| end.div_euclid(2 * PIXEL);
        edge(2 * a.min(b) - width)..edge(2 * a.max(b) + width) + 1
    };
    // How far a corner of a pixel can be from the line when its centre is just beyond.
    let slack = i128::from(PIXEL) * (dx.abs() + dy.abs());
    let columns = clamped(range(ends[0].x, ends[1].x), &bounds.x);
    for y in clamped(range(ends[0].y, ends[1].y), &bounds.y) {
        for x in columns.clone() {
            let pixel = [x, y].map(i64::from);
            if across(pixel.map(|p| 2 * center(p))) > reach + slack {
                continue;
            }
            let covered = coverage(x, y, is_inside);
            if covered > 0 {
                let weights = segment.weights(pixel);
                emit(Fragment { x, y, weights }, covered);
            }
        }
    }
}

#[cfg(test)]
mod tests;

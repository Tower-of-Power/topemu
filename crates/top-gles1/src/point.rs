// SPDX-License-Identifier: MPL-2.0
//! Points and point sprites (§3.3; crate header, rules 32 and 33).

use crate::fixed::COORD_BITS;
use crate::limits::{MAX_WIDTH, SUBPIXEL_BITS};
use crate::raster::{Bounds, COVERED, clamped, coverage};
use crate::real::{Wide, is_zero};
use crate::state::{Context, Raster};
use crate::transform::Processed;
use crate::window::Window;

const PIXEL: i64 = 1 << SUBPIXEL_BITS;

impl Raster {
    /// The size of a point after distance attenuation and both limits, in pixels.
    fn derived_size(&self, vertex: &Processed) -> Wide {
        let [constant, linear, square] = self.point_attenuation;
        let mut size = Wide::from(vertex.point_size);
        if [linear, square].iter().all(|&x| is_zero(x)) {
            size = size.divided_by(Wide::from(constant).root());
        } else {
            let distance = crate::fog::distance(&vertex.eye);
            let [a, b, c] = self.point_attenuation.map(Wide::from);
            let factor = a.plus(distance.times(b.plus(distance.times(c))));
            size = size.divided_by(factor.root());
        }
        let [min, max] = [self.point_size_min, self.point_size_max].map(Wide::from);
        if size.is_below(min) {
            size = min;
        }
        if max.is_below(size) { max } else { size }
    }
}

impl Context {
    /// The width of a point in sub-pixel units: whole pixels, unless smoothing or point
    /// sprites are on.
    #[must_use]
    pub fn point_width(&self, vertex: &Processed) -> i64 {
        let size = self.raster.derived_size(vertex);
        if self.raster.point_sprite || self.raster.point_smooth {
            let units = size.times(Wide::from_int(PIXEL)).to_int();
            units.clamp(PIXEL, MAX_WIDTH * PIXEL)
        } else {
            size.to_int().clamp(1, MAX_WIDTH) * PIXEL
        }
    }
}

/// Call `emit` for every pixel whose centre is in the square of side `width` around `center`.
/// A centre on the lower or left side is outside, and one on the upper or right side inside,
/// which is what §3.3.1 asks of points of whole widths.
pub fn square(center: &Window, width: i64, bounds: &Bounds, mut emit: impl FnMut(i32, i32)) {
    let range = |middle: i64| {
        let edge = |offset: i64| (2 * middle + offset + PIXEL).div_euclid(2 * PIXEL);
        edge(-width)..edge(width)
    };
    let columns = clamped(range(center.x), &bounds.x);
    for y in clamped(range(center.y), &bounds.y) {
        for x in columns.clone() {
            emit(x, y);
        }
    }
}

/// Call `emit` for every pixel that the disc of diameter `width` around `center` covers, with
/// its coverage in parts of [`COVERED`].
pub fn disc(center: &Window, width: i64, bounds: &Bounds, mut emit: impl FnMut(i32, i32, u32)) {
    let range = |middle: i64| {
        let edge = |offset: i64| (2 * middle + offset).div_euclid(2 * PIXEL);
        edge(-width)..edge(width) + 1
    };
    let columns = clamped(range(center.x), &bounds.x);
    for y in clamped(range(center.y), &bounds.y) {
        for x in columns.clone() {
            let covered = coverage(x, y, |[x, y]| {
                let (x, y) = (x - 2 * center.x, y - 2 * center.y);
                x * x + y * y <= width * width
            });
            if covered > 0 {
                debug_assert!(covered <= COVERED, "more than the whole pixel");
                emit(x, y, covered);
            }
        }
    }
}

/// The texture coordinates of a point sprite at the centre of a pixel: s grows to the right
/// and t downwards. They have [`COORD_BITS`] fraction bits.
#[must_use]
pub fn sprite_coord(center: &Window, width: i64, x: i32, y: i32) -> [i64; 2] {
    let middle = |pixel: i32| 2 * i64::from(pixel) * PIXEL + PIXEL;
    // 1/2 ± distance / width, over a common denominator.
    let [s, t] = [
        width + middle(x) - 2 * center.x,
        width - middle(y) + 2 * center.y,
    ];
    [s, t].map(|n| ((n << COORD_BITS) + width).div_euclid(2 * width))
}

#[cfg(test)]
mod tests;

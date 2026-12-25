// SPDX-License-Identifier: MPL-2.0
//! Window coordinates, facing and culling (§2.10.1, §2.12.1, §3.5.1; crate header, rule 20).

use crate::consts::face;
use crate::limits::SUBPIXEL_BITS;
use crate::real::Wide;
use crate::state::{Context, F};

/// A point of the window. The origin is the lower left corner and y grows upwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// In units of 2^-[`SUBPIXEL_BITS`] pixels.
    pub x: i64,
    /// In the same units.
    pub y: i64,
    /// Depth, from 0 to 1.
    pub z: F,
}

/// Twice the signed area of a polygon (equation 2.6), in squared sub-pixel units. It is
/// positive when the corners run counter-clockwise. The polygon is within a viewport, whose
/// limit keeps the result below 2^33.
#[must_use]
pub fn doubled_area(corners: &[Window]) -> i64 {
    let Some((first, others)) = corners.split_first() else {
        return 0;
    };
    // From the first corner, so that the place of the viewport does not matter.
    let side = |corner: &Window| (corner.x - first.x, corner.y - first.y);
    others
        .iter()
        .zip(others.iter().skip(1))
        .map(|(b, c)| {
            let (b, c) = (side(b), side(c));
            b.0 * c.1 - c.0 * b.1
        })
        .sum()
}

impl Context {
    /// Clip coordinates to window coordinates, by the perspective division and the viewport.
    /// `clip` is in the view volume with a `w` above zero, as [`crate::clip`] leaves it.
    #[must_use]
    pub fn window(&self, clip: &[F; 4]) -> Window {
        /// Sub-pixel units in half a pixel.
        const HALF: i64 = 1 << (SUBPIXEL_BITS - 1);
        let [x, y, z, w] = clip.map(Wide::from);
        let [left, bottom, width, height] = self.raster.viewport.map(i64::from);
        // (size / 2) · d + (start + size / 2), all doubled to stay in integers.
        let place = |clip: Wide, start: i64, size: i64| {
            clip.divided_by(w)
                .times(Wide::from_int(size))
                .plus(Wide::from_int(2 * start + size))
                .times(Wide::from_int(HALF))
                .to_int()
        };
        let [near, far] = self.raster.depth_range.map(Wide::from);
        let two = Wide::ONE.plus(Wide::ONE);
        Window {
            x: place(x, left, width),
            y: place(y, bottom, height),
            z: far
                .minus(near)
                .times(z.divided_by(w))
                .plus(near.plus(far))
                .over(two),
        }
    }

    /// Whether a polygon shows its front (§2.12.1). One without area shows its back.
    #[must_use]
    pub fn shows_front(&self, corners: &[Window]) -> bool {
        let area = doubled_area(corners);
        if self.raster.front_face == face::CW {
            area < 0
        } else {
            area > 0
        }
    }

    /// Whether culling removes a polygon that shows this side.
    #[must_use]
    pub fn is_culled(&self, front: bool) -> bool {
        self.raster.cull_enabled
            && match self.raster.cull_face {
                face::FRONT => front,
                face::BACK => !front,
                _ => true,
            }
    }
}

#[cfg(test)]
mod tests;

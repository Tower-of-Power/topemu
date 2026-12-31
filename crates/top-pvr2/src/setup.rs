// SPDX-License-Identifier: MPL-2.0
//! # Triangle setup
//!
//! ## Overview
//!
//! The chip has no edge walker. It makes a plane equation for every edge and
//! every interpolated value of a triangle, and evaluates them at each pixel of
//! the tile. (official \[1] §3.3, confidence high) [`Setup::new`] makes the
//! edges and the depth plane of a [`Primitive`], or drops it by its culling
//! mode. [`Plane`] serves the shading stage too.
//!
//! All coordinates here count from the corner of the tile.
//!
//! ## Behaviour and quirks
//!
//! 1. The determinant is twice the area on the screen, positive for corners
//!    that go clockwise. (size: official \[1] §3.7.9.1, confidence medium; sign:
//!    reference \[2], confidence medium)
//! 2. With culling mode 1 to 3 a primitive goes when the size of its determinant
//!    is below `FPU_CULL_VAL`. Mode 2 also drops negative ones and mode 3
//!    positive ones. (official \[1] §3.7.9.1, confidence high)
//! 3. The odd triangles of a strip count with the opposite sign. (follows from
//!    the strip, and \[2], confidence high)
//! 4. A quad is culled by its first three corners, which also give its planes.
//!    (\[2], confidence medium)
//! 5. A pixel belongs to a primitive when its sampling point is inside or on an
//!    edge. Neighbours share the pixels on their common edge. (\[2], confidence
//!    low, U-5238)
//! 6. The sampling point is the centre of the pixel or its corner, by bit 0 of
//!    `HALF_OFFSET`. (official \[1] §8.4.2, confidence high)
//! 7. A coordinate that is not a number counts as 0. (\[2], confidence low)
//! 8. A primitive without an area draws nothing. `FPU_PERP_VAL` has no effect.
//!    (U-5238)
//!
//! ## Known unknowns
//!
//! U-5223 (precision; single-precision numbers here) and U-5238.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*.
//! 2. `refsw-offline`, an offline software renderer for scene dumps of this chip,
//!    `src/refsw_tile.cpp`. <https://github.com/skmp/refsw-offline>

use core::ops::Range;

use top_pvr2_format::bit;
use top_pvr2_format::param::CullMode;
use top_pvr2_format::region::TILE_PIXELS;

use crate::number::Real;
use crate::params::Primitive;
use crate::scene::Registers;

/// A value that changes evenly over the tile.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plane {
    /// Change per pixel to the right.
    pub dx: Real,
    /// Change per pixel down.
    pub dy: Real,
    /// Value at the corner of the tile.
    pub origin: Real,
}

impl Plane {
    /// The plane that has `values` at the three `corners`, which are not on one
    /// line.
    #[must_use]
    pub fn through(corners: [[Real; 2]; 3], values: [Real; 3]) -> Self {
        let [a, b, c] = corners;
        let (first, second) = (between(a, b), between(a, c));
        let (rise1, rise2) = (values[1] - values[0], values[2] - values[0]);
        let area = first[0] * second[1] - second[0] * first[1];
        let dx = (rise1 * second[1] - rise2 * first[1]) / area;
        let dy = (rise2 * first[0] - rise1 * second[0]) / area;
        Self {
            dx,
            dy,
            origin: values[0] - dx * a[0] - dy * a[1],
        }
    }

    #[must_use]
    pub fn at(&self, x: Real, y: Real) -> Real {
        self.dx * x + self.dy * y + self.origin
    }
}

fn between(from: [Real; 2], to: [Real; 2]) -> [Real; 2] {
    [to[0] - from[0], to[1] - from[1]]
}

/// A primitive that is ready to be drawn into one tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    /// 1/Z or 1/W.
    pub depth: Plane,
    /// Not negative inside. A triangle has a fourth one that is always 0.
    edges: [Plane; 4],
    /// Bounds in pixels, inside the tile.
    columns: [u32; 2],
    rows: [u32; 2],
    /// Where a pixel is sampled.
    sample: [Real; 2],
}

impl Setup {
    /// Prepares `primitive` for the tile whose corner is at pixel `tile`.
    /// Returns `None` when it is culled or not in the tile.
    #[must_use]
    pub fn new(primitive: &Primitive, tile: [u32; 2], registers: &Registers) -> Option<Self> {
        let corners = primitive.corners(tile);
        let [a, b, c, d] = corners;
        let (first, second) = (between(a, b), between(a, c));
        let area = first[0] * second[1] - second[0] * first[1];
        let size = area.abs();
        let mode = primitive.material.isp.cull_mode();
        let turned = if primitive.odd { -area } else { area };
        let culled = match mode {
            CullMode::None => false,
            CullMode::Small => size < registers.cull_value(),
            CullMode::Negative => size < registers.cull_value() || turned < Real::ZERO,
            CullMode::Positive => size < registers.cull_value() || turned > Real::ZERO,
        };
        // An area that is not a number fails this test too.
        let solid = size > Real::ZERO;
        if culled || !solid {
            return None;
        }
        let count = if primitive.quad { 4 } else { 3 };
        let columns = bounds(corners.map(|corner| corner[0]), count)?;
        let rows = bounds(corners.map(|corner| corner[1]), count)?;
        let sign = if area < Real::ZERO {
            -Real::ONE
        } else {
            Real::ONE
        };
        let edge = |from: [Real; 2], to: [Real; 2]| {
            let [dx, dy] = between(from, to);
            Plane {
                dx: -sign * dy,
                dy: sign * dx,
                origin: sign * (dy * from[0] - dx * from[1]),
            }
        };
        let edges = if primitive.quad {
            [edge(a, b), edge(b, c), edge(c, d), edge(d, a)]
        } else {
            [edge(a, b), edge(b, c), edge(c, a), Plane::default()]
        };
        let [v0, v1, v2, _] = primitive.vertices.map(|vertex| vertex.position[2]);
        Some(Self {
            depth: Plane::through([a, b, c], [v0, v1, v2]),
            edges,
            columns,
            rows,
            sample: registers.sample(),
        })
    }

    /// Rows of the tile that the primitive can touch.
    #[must_use]
    pub const fn rows(&self) -> Range<u32> {
        self.rows[0]..self.rows[1]
    }

    /// Columns of the tile that the primitive can touch.
    #[must_use]
    pub const fn columns(&self) -> Range<u32> {
        self.columns[0]..self.columns[1]
    }

    /// Depth at a pixel of the tile, or `None` outside the primitive.
    #[must_use]
    pub fn pixel(&self, column: u32, row: u32) -> Option<Real> {
        let (x, y) = (
            Real::from_whole(column) + self.sample[0],
            Real::from_whole(row) + self.sample[1],
        );
        self.edges
            .iter()
            .all(|edge| edge.at(x, y) >= Real::ZERO)
            .then(|| self.depth.at(x, y))
    }
}

impl Registers {
    /// `FPU_CULL_VAL` as a number.
    const fn cull_value(&self) -> Real {
        Real::from_bits(self.cull)
    }

    /// Where the depth stage samples a pixel, counted from its corner
    /// (quirk 6).
    #[must_use]
    pub fn sample(&self) -> [Real; 2] {
        self.sub_pixel.point(bit(self.half_offset, 0))
    }

    /// Where the shading stage samples a pixel, by bit 1 of `HALF_OFFSET`.
    #[must_use]
    pub fn shading_sample(&self) -> [Real; 2] {
        self.sub_pixel.point(bit(self.half_offset, 1))
    }
}

impl Primitive {
    /// X and Y of the corners, counted from pixel `tile` (quirk 7).
    #[must_use]
    pub fn corners(&self, tile: [u32; 2]) -> [[Real; 2]; 4] {
        let number = |value: Real| if value.is_nan() { Real::ZERO } else { value };
        self.vertices.map(|vertex| {
            let [x, y, _] = vertex.position;
            [
                number(x) - Real::from_whole(tile[0]),
                number(y) - Real::from_whole(tile[1]),
            ]
        })
    }
}

/// First pixel and end of the first `count` values inside a tile, with a pixel
/// to spare at the end. `None` when they all lie on one side of it.
fn bounds(values: [Real; 4], count: usize) -> Option<[u32; 2]> {
    let values = &values[..count];
    let low = values.iter().copied().fold(Real::INFINITY, Real::min);
    let high = values.iter().copied().fold(-Real::INFINITY, Real::max);
    if high < Real::ZERO || low > Real::from_whole(TILE_PIXELS) {
        return None;
    }
    let end = high.whole().saturating_add(1).min(TILE_PIXELS);
    Some([low.whole().min(TILE_PIXELS), end])
}

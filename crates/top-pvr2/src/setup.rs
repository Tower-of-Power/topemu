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
//! [`Setup::visit`] gives the same pixels as [`Setup::pixel`] at every place of
//! the tile, and reads few edges for it. Along a row an edge only rises or only
//! falls, and rounding keeps that order. So the pixels on its inner side are
//! all at one end of the row, and a [`Side`] follows the place where they
//! begin or end from one row to the next.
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

/// An edge, and the place in the row where its inner side begins or ends.
#[derive(Clone, Copy, Debug)]
struct Side {
    edge: Plane,
    /// The inner side is on the right. Otherwise it is on the left, or the edge
    /// is level and has the whole row on one side.
    right: bool,
    /// First column of the inner side, or the end of it on the left.
    place: u32,
}

impl Side {
    fn new(edge: Plane, [first, end]: [u32; 2]) -> Self {
        let right = edge.dx > Real::ZERO;
        Self {
            edge,
            right,
            place: if right { first } else { end },
        }
    }

    /// Moves to a row and returns the part of the columns from `first` to `end`
    /// that is on the inner side. `inside` tests one column of this row.
    ///
    /// A value that is not a number is outside. It appears only where an
    /// infinite part meets its opposite or a zero, and never between two pixels
    /// that are inside, so the walk below holds for it too.
    fn follow(&mut self, [first, end]: [u32; 2], inside: impl Fn(u32) -> bool) -> [u32; 2] {
        let mut place = self.place;
        // The pixel on the left of the place belongs to the other side.
        while place > first && inside(place - 1) == self.right {
            place -= 1;
        }
        if place == self.place {
            while place < end && inside(place) != self.right {
                place += 1;
            }
        }
        self.place = place;
        if self.right {
            [place, end]
        } else {
            [first, place]
        }
    }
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

    /// Calls `visit` with the column, the row and the depth of every pixel of
    /// the tile inside the primitive, row by row from the left.
    pub fn visit(&self, mut visit: impl FnMut(u32, u32, Real)) {
        let mut sides = self.edges.map(|edge| Side::new(edge, self.columns));
        let across = |column: u32| Real::from_whole(column) + self.sample[0];
        for row in self.rows() {
            let y = Real::from_whole(row) + self.sample[1];
            let [mut first, mut end] = self.columns;
            for side in &mut sides {
                let edge = side.edge;
                let [from, to] = side.follow(self.columns, |column| {
                    edge.at(across(column), y) >= Real::ZERO
                });
                first = first.max(from);
                end = end.min(to);
            }
            for column in first..end {
                visit(column, row, self.depth.at(across(column), y));
            }
        }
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

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    /// The pixels by the rule of the chip: every edge at every pixel.
    fn by_pixel(setup: &Setup) -> Vec<(u32, u32, u32)> {
        let mut found = Vec::new();
        for row in setup.rows() {
            for column in setup.columns() {
                if let Some(depth) = setup.pixel(column, row) {
                    found.push((column, row, depth.bits()));
                }
            }
        }
        found
    }

    fn by_row(setup: &Setup) -> Vec<(u32, u32, u32)> {
        let mut found = Vec::new();
        setup.visit(|column, row, depth| found.push((column, row, depth.bits())));
        found
    }

    /// Numbers from a fixed sequence, the same on every host.
    struct Sequence(u32);

    impl Sequence {
        fn draw(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(0x0019_660D).wrapping_add(0x3C6E_F35F);
            self.0 >> 8
        }

        fn pick<const N: usize>(&mut self, from: [u32; N]) -> u32 {
            from[self.draw() as usize % N]
        }
    }

    const SAMPLES: [u32; 4] = [0, 0x3F00_0000, 0x3E80_0000, 0x3F40_0000];

    fn setup(edges: [Plane; 4], depth: Plane, sample: [Real; 2]) -> Setup {
        Setup {
            depth,
            edges,
            columns: [0, TILE_PIXELS],
            rows: [0, TILE_PIXELS],
            sample,
        }
    }

    #[test]
    fn rows_of_ordinary_edges_match_every_pixel() {
        let mut numbers = Sequence(1);
        let mut covered = 0;
        for _ in 0..2_000 {
            // Edges with slopes from -32 to 32 that pass near the tile.
            let mut number = |span: u32| {
                let whole = Real::from_whole(numbers.draw() % (2 * span * 256));
                whole * Real::power_of_two(-8) - Real::from_whole(span)
            };
            let edges = core::array::from_fn(|_| Plane {
                dx: number(32),
                dy: number(32),
                origin: number(512),
            });
            let depth = Plane {
                dx: number(1),
                dy: number(1),
                origin: number(4),
            };
            let sample = [0, 1].map(|_| Real::from_bits(numbers.pick(SAMPLES)));
            let setup = setup(edges, depth, sample);
            let pixels = by_row(&setup);
            covered += pixels.len();
            assert_eq!(pixels, by_pixel(&setup), "{setup:?}");
        }
        assert!(covered > 10_000, "the edges must leave pixels to compare");
    }

    /// Signs, zeroes, the smallest and the largest numbers, infinities and
    /// values that are not numbers, in every place of an edge.
    #[test]
    fn rows_of_extreme_edges_match_every_pixel() {
        const EXTREMES: [u32; 14] = [
            0,
            0x8000_0000,
            1,
            0x8000_0001,
            0x3F80_0000,
            0xBF80_0000,
            0x41F8_0000,
            0xC1F8_0000,
            0x7F7F_FFFF,
            0xFF7F_FFFF,
            0x7E00_0000,
            0x7F80_0000,
            0xFF80_0000,
            0x7FC0_0000,
        ];
        let real = Real::from_bits;
        let depth = Plane {
            dx: Real::ONE,
            dy: Real::HALF,
            origin: Real::ONE,
        };
        for dx in EXTREMES {
            for dy in EXTREMES {
                for origin in EXTREMES {
                    let edge = Plane {
                        dx: real(dx),
                        dy: real(dy),
                        origin: real(origin),
                    };
                    for sample in [0, 0x3F00_0000] {
                        let inner = [edge, Plane::default(), Plane::default(), edge];
                        let setup = setup(inner, depth, [real(sample); 2]);
                        assert_eq!(by_row(&setup), by_pixel(&setup), "{setup:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn rows_stay_in_the_bounds_of_the_primitive() {
        let mut setup = setup(
            [Plane::default(); 4],
            Plane::default(),
            [Real::ZERO, Real::ZERO],
        );
        setup.columns = [3, 5];
        setup.rows = [7, 9];
        let places: Vec<_> = by_row(&setup).iter().map(|&(x, y, _)| (x, y)).collect();
        assert_eq!(places, [(3, 7), (4, 7), (3, 8), (4, 8)]);
        setup.columns = [32, 32];
        assert!(by_row(&setup).is_empty());
    }
}

// SPDX-License-Identifier: MPL-2.0
//! # Depth stage
//!
//! ## Overview
//!
//! The image synthesis processor finds out which primitive is visible at each
//! pixel before anything is shaded. For every pixel of a tile it keeps a depth
//! and a tag that names the primitive. The shading stage reads the tags
//! afterwards. (official \[1] §3.3, confidence high)
//!
//! [`Tile`] holds both buffers. [`Tile::begin`] starts an entry of the region
//! array, [`Tile::opaque`] draws the opaque list. The other lists are in
//! `passes.rs`.
//!
//! ## Behaviour and quirks
//!
//! 1. The depth is 1/Z or 1/W: the larger value is nearer. (official \[1]
//!    §3.7.9.1, confidence high)
//! 2. An opaque polygon uses its own compare mode. The new depth is on the left:
//!    "less" passes when the new value is less than the stored one. (official
//!    \[1] §3.7.9.1; the order from \[2], confidence high)
//! 3. The Z write disable bit keeps the stored depth, but the polygon is drawn.
//!    (official \[1] §3.7.9.1, confidence high)
//! 4. The background fills a tile before the lists: its depth is
//!    `ISP_BACKGND_D` without the low four bits, and its tag is
//!    `ISP_BACKGND_T`. The corners of the background have no effect on what it
//!    covers. (official \[1] §3.4.1, §8.4.2; the coverage from \[2], confidence
//!    medium)
//! 5. An entry that keeps the depth adds to the picture of the entry before it.
//!    Pixels that it does not touch are not shaded again. (\[2], confidence
//!    medium)
//!
//! ## Known unknowns
//!
//! U-5223: the chip may keep fewer bits of the depth. Single precision here.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*.
//! 2. `refsw-offline`, `src/refsw_lists.cpp` and `src/refsw_pixel.cpp`.
//!    <https://github.com/skmp/refsw-offline>

use top_pvr2_format::param::DepthCompare;
use top_pvr2_format::region::{ListPointer, RegionEntry, TILE_PIXELS};

use crate::number::Real;
use crate::params::{Primitive, Tag};
use crate::scene::Snapshot;
use crate::setup::Setup;

/// Pixels of a tile.
pub(crate) const PIXELS: usize = (TILE_PIXELS * TILE_PIXELS) as usize;

/// What the depth stage knows of one pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pixel {
    pub depth: Real,
    /// The primitive to shade, or `None` when the pixel is done.
    pub tag: Option<Tag>,
    /// In area 1 of the modifier volumes.
    pub inside: bool,
    /// A punch-through polygon is visible here.
    pub punched: bool,
}

/// The buffers of the tile that is drawn.
#[derive(Clone, Debug)]
pub struct Tile {
    /// Column and row of its corner on the screen, in pixels.
    pub(crate) corner: [u32; 2],
    pub(crate) pixels: [Pixel; PIXELS],
}

impl Default for Tile {
    fn default() -> Self {
        Self {
            corner: [0; 2],
            pixels: [Pixel::default(); PIXELS],
        }
    }
}

impl Tile {
    /// Starts an entry of the region array: fills the tile with the background,
    /// or keeps the depth when the entry asks for it (quirks 4 and 5).
    pub fn begin(&mut self, snapshot: &Snapshot<'_>, region: &RegionEntry) {
        let control = region.control;
        self.corner = [control.tile_x(), control.tile_y()].map(|tile| tile * TILE_PIXELS);
        if control.keep_z() {
            for pixel in &mut self.pixels {
                pixel.tag = None;
                pixel.inside = false;
            }
        } else {
            let registers = snapshot.registers;
            self.pixels.fill(Pixel {
                depth: Real::from_bits(registers.background_depth & !0xF),
                tag: Some(Tag(registers.background_tag)),
                ..Pixel::default()
            });
        }
    }

    /// Draws an opaque list.
    pub fn opaque(&mut self, snapshot: &Snapshot<'_>, list: ListPointer) {
        for object in snapshot.objects(list) {
            for primitive in snapshot.primitives(object) {
                self.opaque_primitive(snapshot, &primitive);
            }
        }
    }

    fn opaque_primitive(&mut self, snapshot: &Snapshot<'_>, primitive: &Primitive) {
        let isp = primitive.material.isp;
        let compare = isp.depth_compare();
        covered(snapshot, self.corner, primitive, |place, depth| {
            let pixel = &mut self.pixels[place];
            if passes(compare, depth, pixel.depth) {
                pixel.tag = Some(primitive.tag);
                if !isp.z_write_disable() {
                    pixel.depth = depth;
                }
            }
        });
    }

    /// The pixel at a column and row of the tile.
    ///
    /// # Panics
    ///
    /// Outside the tile.
    #[must_use]
    pub fn pixel(&self, column: u32, row: u32) -> Pixel {
        assert!(column < TILE_PIXELS);
        self.pixels[place(column, row)]
    }
}

impl Snapshot<'_> {
    /// Geometric coverage in one tile, after culling and before any tests
    /// against other polygons. Bit 0 is the leftmost sample in each row.
    #[must_use]
    pub fn coverage(&self, corner: [u32; 2], primitive: &Primitive) -> [u32; TILE_PIXELS as usize] {
        let mut rows = [0; TILE_PIXELS as usize];
        covered(self, corner, primitive, |place, _| {
            rows[place / TILE_PIXELS as usize] |= 1 << (place % TILE_PIXELS as usize);
        });
        rows
    }
}

/// Calls `visit` with the place and the depth of every pixel of the tile at
/// `corner` that `primitive` covers.
pub(crate) fn covered(
    snapshot: &Snapshot<'_>,
    corner: [u32; 2],
    primitive: &Primitive,
    mut visit: impl FnMut(usize, Real),
) {
    let Some(setup) = Setup::new(primitive, corner, &snapshot.registers) else {
        return;
    };
    for row in setup.rows() {
        for column in setup.columns() {
            if let Some(depth) = setup.pixel(column, row) {
                visit(place(column, row), depth);
            }
        }
    }
}

const fn place(column: u32, row: u32) -> usize {
    (row * TILE_PIXELS + column) as usize
}

/// Whether a pixel of depth `new` replaces one of depth `old` (quirk 2).
#[must_use]
pub fn passes(compare: DepthCompare, new: Real, old: Real) -> bool {
    match compare {
        DepthCompare::Never => false,
        DepthCompare::Less => new < old,
        DepthCompare::Equal => new == old,
        DepthCompare::LessOrEqual => new <= old,
        DepthCompare::Greater => new > old,
        DepthCompare::NotEqual => new != old,
        DepthCompare::GreaterOrEqual => new >= old,
        DepthCompare::Always => true,
    }
}

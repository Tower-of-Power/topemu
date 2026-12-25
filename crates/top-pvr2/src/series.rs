// SPDX-License-Identifier: MPL-2.0
//! # A render as a series of tile jobs
//!
//! ## Overview
//!
//! [`Series`] walks the region array and gives one tile after the other to a
//! [`Canvas`]. Drawing a tile reads the snapshot and writes the canvas, nothing
//! else, so the canvases that one call of [`Series::deal`] filled can be drawn
//! in any order and on any thread (ADR-0068 §3). [`collect`] then writes their
//! pictures to the memory, in the order of the region array.
//!
//! The caller decides how many canvases there are and may stop between two
//! calls. The result does not depend on either.
//!
//! ## Behaviour and quirks
//!
//! 1. A tile may have several entries, one after the other. The first one
//!    clears the depth and the last one writes the tile out. (official \[1]
//!    §3.7.1.3 and §3.7.7, confidence high)
//! 2. A new tile starts at an entry that clears the depth when the entry before
//!    it was written out. Any other entry goes on with the buffers of the one
//!    before, also when it names another place on the screen. (derived from
//!    quirk 1, confidence medium)
//! 3. Depth and both accumulation buffers are 0 at the start of a tile. What
//!    the chip has in them is not known. (U-5243)
//!
//! ## References
//!
//! See the crate root.

use top_pvr2_format::region::{RegionControl, RegionEntry};

use crate::frame::{into, store_tile};
use crate::isp::{PIXELS, Tile};
use crate::scene::{Regions, Registers, Snapshot};
use crate::shade::Accumulators;

/// The part of the region array that is not dealt yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Series {
    next: u32,
    left: u32,
}

impl Series {
    /// All tiles of a render.
    #[must_use]
    pub const fn new(registers: &Registers) -> Self {
        let (next, left) = Regions::start(registers);
        Self { next, left }
    }

    /// Gives the next tiles to `canvases`, one each. Returns the canvases that
    /// got one; there are none when the render is done.
    ///
    /// # Panics
    ///
    /// When the memory of the snapshot is shorter than 8 MiB.
    pub fn deal<'c>(
        &mut self,
        snapshot: &Snapshot<'_>,
        canvases: &'c mut [Canvas],
    ) -> &'c mut [Canvas] {
        let mut used = 0;
        for canvas in &mut *canvases {
            let start = *self;
            let entries = self.skip_tile(snapshot);
            if entries == 0 {
                break;
            }
            canvas.start(start, entries);
            used += 1;
        }
        &mut canvases[..used]
    }

    /// Goes to the start of the next tile (quirk 2). Returns the number of
    /// entries on the way.
    fn skip_tile(&mut self, snapshot: &Snapshot<'_>) -> u32 {
        let Some(mut entry) = self.entry(snapshot) else {
            return 0;
        };
        let mut entries = 1;
        loop {
            let mut ahead = *self;
            match ahead.entry(snapshot) {
                Some(next) if next.control.keep_z() || entry.control.no_flush() => {
                    *self = ahead;
                    entry = next;
                    entries += 1;
                }
                _ => return entries,
            }
        }
    }

    fn entry(&mut self, snapshot: &Snapshot<'_>) -> Option<RegionEntry> {
        let mut regions = Regions::resume(*snapshot, self.next, self.left);
        let entry = regions.next();
        (self.next, self.left) = regions.position();
        entry
    }
}

/// The buffers of one tile and the work that is left for it.
#[derive(Clone, Debug)]
pub struct Canvas {
    series: Series,
    /// Entries of the region array that are not drawn yet.
    entries: u32,
    tile: Tile,
    buffers: [Accumulators; PIXELS],
    /// Set while the buffers have a picture to write.
    picture: Option<RegionControl>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            series: Series { next: 0, left: 0 },
            entries: 0,
            tile: Tile::default(),
            buffers: [Accumulators::default(); PIXELS],
            picture: None,
        }
    }
}

impl Canvas {
    fn start(&mut self, series: Series, entries: u32) {
        self.series = series;
        self.entries = entries;
        self.tile = Tile::default();
        self.buffers.fill(Accumulators::default());
        self.picture = None;
    }

    /// Draws up to the next picture that has to be written, or to the end of
    /// the tile.
    ///
    /// # Panics
    ///
    /// When the memory of the snapshot is shorter than 8 MiB.
    pub fn draw(&mut self, snapshot: &Snapshot<'_>) {
        self.picture = None;
        while self.entries > 0 && self.picture.is_none() {
            self.entries -= 1;
            if let Some(region) = self.series.entry(snapshot) {
                self.entry(snapshot, &region);
                if !region.control.no_flush() {
                    self.picture = Some(region.control);
                }
            }
        }
    }

    /// The volumes of the opaque list also apply to punch-through polygons.
    /// (official \[1] §3.4.5.3, confidence high)
    fn entry(&mut self, snapshot: &Snapshot<'_>, region: &RegionEntry) {
        let [
            opaque,
            opaque_volumes,
            translucent,
            translucent_volumes,
            punch_through,
        ] = region.lists;
        let (tile, buffers) = (&mut self.tile, &mut self.buffers);
        tile.begin(snapshot, region);
        tile.opaque(snapshot, opaque);
        tile.punch_through(snapshot, punch_through);
        tile.volumes(snapshot, opaque_volumes);
        tile.shade(snapshot, buffers);
        if snapshot.pre_sorted(region) {
            tile.translucent_in_order(snapshot, translucent, buffers);
        } else {
            tile.translucent_sorted(snapshot, [translucent, translucent_volumes], buffers);
        }
    }
}

/// Writes the pictures of drawn canvases to `memory`, which has the layout of
/// [`Snapshot::memory`]. `canvases` is what [`Series::deal`] returned.
///
/// A tile that is written out more than once is rare. The rest of such a tile
/// is drawn here.
///
/// # Panics
///
/// When a memory is shorter than 8 MiB.
pub fn collect(snapshot: &Snapshot<'_>, canvases: &mut [Canvas], memory: &mut [u8]) {
    collect_with(snapshot, canvases, &mut into(memory));
}

/// Like [`collect`], for a memory that keeps track of its changes: `store`
/// gets the place of some bytes in the memory, and the bytes.
///
/// # Panics
///
/// When the memory of the snapshot is shorter than 8 MiB.
pub fn collect_with(
    snapshot: &Snapshot<'_>,
    canvases: &mut [Canvas],
    store: &mut impl FnMut(usize, &[u8]),
) {
    for canvas in canvases {
        while let Some(control) = canvas.picture.take() {
            store_tile(&snapshot.registers, control, &canvas.buffers, store);
            canvas.draw(snapshot);
        }
    }
}

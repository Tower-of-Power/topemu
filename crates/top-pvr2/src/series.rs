// SPDX-License-Identifier: MPL-2.0
//! # A render as a series of tile jobs
//!
//! ## Overview
//!
//! [`Series`] walks the region array and gives one tile after the other to a
//! [`Canvas`]. Drawing a tile reads the snapshot and writes the canvas, nothing
//! else, so the canvases that one call of [`Series::deal`] filled can be drawn
//! in any order and on any thread (ADR-0068 §3). [`Series::collect`] writes
//! their pictures in region order, preserving the Y filter between batches.
//!
//! The caller decides how many canvases there are and may stop between two
//! calls. The result does not depend on either.
//!
//! A renderer that draws tiles by other means takes the same [`Job`]s from
//! [`Series::next_job`] and gives its accumulation buffers to
//! [`Series::store_picture`] in the same order. A job that it cannot draw goes
//! to a [`Canvas`] with [`Canvas::begin`].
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

use top_pvr2_format::VramGeometry;
use top_pvr2_format::region::{RegionControl, RegionEntry};

use crate::cache::TextureCache;
use crate::frame::into;
use crate::isp::{PIXELS, Tile};
use crate::passes::Layers;
use crate::scale::Scaler;
use crate::scene::{Regions, Registers, Snapshot};
use crate::shade::Accumulators;

/// The part of the region array that is not dealt yet and the line buffers
/// of the pictures collected so far.
pub struct Series {
    remaining: Cursor,
    scaler: Scaler,
    geometry: VramGeometry,
}

#[derive(Clone, Copy, Debug, Default)]
struct Cursor {
    next: u32,
    left: u32,
}

impl Series {
    /// All tiles of a render using Dreamcast 8 MiB VRAM geometry.
    #[must_use]
    pub fn new(registers: &Registers) -> Self {
        Self::new_with(registers, VramGeometry::DREAMCAST)
    }

    /// All tiles of a render under `geometry` (`8 MiB` Dreamcast or `16 MiB`
    /// NAOMI).
    #[must_use]
    pub fn new_with(registers: &Registers, geometry: VramGeometry) -> Self {
        let (next, left) = Regions::start_with(registers, geometry);
        Self {
            remaining: Cursor { next, left },
            scaler: Scaler::default(),
            geometry,
        }
    }

    /// All tiles of a render sized to [`Snapshot::geometry`].
    #[must_use]
    pub fn for_snapshot(snapshot: &Snapshot<'_>) -> Self {
        Self::new_with(&snapshot.registers, snapshot.geometry())
    }

    /// VRAM geometry used for region walks and frame-buffer writeback.
    #[must_use]
    pub const fn geometry(&self) -> VramGeometry {
        self.geometry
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
            let Some(job) = self.next_job(snapshot) else {
                break;
            };
            canvas.begin(job);
            used += 1;
        }
        &mut canvases[..used]
    }

    /// Takes the next tile out of the region array. `None` at the end.
    ///
    /// # Panics
    ///
    /// When the memory of the snapshot is shorter than the geometry of the
    /// series.
    pub fn next_job(&mut self, snapshot: &Snapshot<'_>) -> Option<Job> {
        let cursor = self.remaining;
        let entries = self.remaining.skip_tile(snapshot);
        (entries > 0).then_some(Job { cursor, entries })
    }

    /// Writes the picture of one region array entry through `store`. The
    /// pictures must come in region order.
    ///
    /// # Panics
    ///
    /// When `buffers` is shorter than a tile.
    pub fn store_picture(
        &mut self,
        snapshot: &Snapshot<'_>,
        control: RegionControl,
        buffers: &[Accumulators],
        store: &mut impl FnMut(usize, &[u8]),
    ) {
        self.scaler
            .tile(&snapshot.registers, control, buffers, self.geometry, store);
    }

    /// Writes the lines that the Y filter still holds, once every picture of
    /// the series is stored.
    pub fn finish(&mut self, snapshot: &Snapshot<'_>, store: &mut impl FnMut(usize, &[u8])) {
        self.scaler
            .finish(&snapshot.registers, self.geometry, store);
    }

    /// Writes the pictures of the last [`Self::deal`] to `memory`, in the
    /// layout of [`Snapshot::memory`]. Call once per batch in deal order.
    ///
    /// # Panics
    ///
    /// When a memory is shorter than 8 MiB.
    pub fn collect(&mut self, snapshot: &Snapshot<'_>, canvases: &mut [Canvas], memory: &mut [u8]) {
        self.collect_with_inner(snapshot, canvases, &mut into(memory), None);
    }

    /// Like [`Self::collect`], serving any continuation tile draws through
    /// `cache`.
    ///
    /// # Panics
    ///
    /// When a memory is shorter than 8 MiB.
    pub fn collect_cached(
        &mut self,
        snapshot: &Snapshot<'_>,
        canvases: &mut [Canvas],
        memory: &mut [u8],
        cache: &mut TextureCache,
    ) {
        self.collect_with_inner(snapshot, canvases, &mut into(memory), Some(cache));
    }

    /// Like [`Self::collect`], for a memory that keeps track of its changes.
    /// A tile that writes out more than once finishes drawing here.
    ///
    /// # Panics
    ///
    /// When the memory of the snapshot is shorter than 8 MiB.
    pub fn collect_with(
        &mut self,
        snapshot: &Snapshot<'_>,
        canvases: &mut [Canvas],
        store: &mut impl FnMut(usize, &[u8]),
    ) {
        self.collect_with_inner(snapshot, canvases, store, None);
    }

    /// Like [`Self::collect_with`], serving any continuation tile draws
    /// through `cache`.
    ///
    /// # Panics
    ///
    /// When the memory of the snapshot is shorter than 8 MiB.
    pub fn collect_with_cache(
        &mut self,
        snapshot: &Snapshot<'_>,
        canvases: &mut [Canvas],
        store: &mut impl FnMut(usize, &[u8]),
        cache: &mut TextureCache,
    ) {
        self.collect_with_inner(snapshot, canvases, store, Some(cache));
    }

    fn collect_with_inner(
        &mut self,
        snapshot: &Snapshot<'_>,
        canvases: &mut [Canvas],
        store: &mut impl FnMut(usize, &[u8]),
        mut cache: Option<&mut TextureCache>,
    ) {
        for canvas in canvases {
            while let Some(control) = canvas.picture.take() {
                self.scaler.tile(
                    &snapshot.registers,
                    control,
                    &canvas.buffers,
                    self.geometry,
                    store,
                );
                canvas.draw_inner(snapshot, cache.as_deref_mut());
            }
        }
        if self.remaining.left == 0 {
            self.scaler
                .finish(&snapshot.registers, self.geometry, store);
        }
    }
}

impl Cursor {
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
                Some(_) => return entries,
                None => {
                    // Also covers the walk limit ending in a partial entry.
                    self.left = 0;
                    return entries;
                }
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

/// One tile of a [`Series`]: its entries in the region array, not drawn yet.
#[derive(Clone, Copy, Debug)]
pub struct Job {
    cursor: Cursor,
    entries: u32,
}

impl Job {
    /// The region array entries of this tile, in order.
    pub fn entries<'a>(self, snapshot: &'a Snapshot<'_>) -> impl Iterator<Item = RegionEntry> + 'a {
        let mut cursor = self.cursor;
        (0..self.entries).map_while(move |_| cursor.entry(snapshot))
    }
}

/// The buffers of one tile and the work that is left for it.
#[derive(Clone, Debug)]
pub struct Canvas {
    cursor: Cursor,
    /// Entries of the region array that are not drawn yet.
    entries: u32,
    tile: Tile,
    buffers: [Accumulators; PIXELS],
    layers: Layers,
    /// Set while the buffers have a picture to write.
    picture: Option<RegionControl>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            cursor: Cursor::default(),
            entries: 0,
            tile: Tile::default(),
            buffers: [Accumulators::default(); PIXELS],
            layers: Layers::default(),
            picture: None,
        }
    }
}

impl Canvas {
    /// Clears the buffers and takes over `job`.
    pub fn begin(&mut self, job: Job) {
        self.cursor = job.cursor;
        self.entries = job.entries;
        self.tile = Tile::default();
        self.buffers.fill(Accumulators::default());
        self.picture = None;
    }

    /// The entry whose picture is in the buffers after [`Self::draw`], with
    /// the buffers. `None` when no entry is left.
    #[must_use]
    pub fn picture(&self) -> Option<(RegionControl, &[Accumulators])> {
        self.picture.map(|control| (control, &self.buffers[..]))
    }

    /// Draws up to the next picture that has to be written, or to the end of
    /// the tile.
    ///
    /// # Panics
    ///
    /// When the memory of the snapshot is shorter than 8 MiB.
    pub fn draw(&mut self, snapshot: &Snapshot<'_>) {
        self.draw_inner(snapshot, None);
    }

    /// Like [`Self::draw`], serving decoded texture levels through `cache`.
    ///
    /// # Panics
    ///
    /// When the memory of the snapshot is shorter than 8 MiB.
    pub fn draw_cached(&mut self, snapshot: &Snapshot<'_>, cache: &mut TextureCache) {
        self.draw_inner(snapshot, Some(cache));
    }

    fn draw_inner(&mut self, snapshot: &Snapshot<'_>, mut cache: Option<&mut TextureCache>) {
        self.picture = None;
        while self.entries > 0 && self.picture.is_none() {
            self.entries -= 1;
            if let Some(region) = self.cursor.entry(snapshot) {
                self.entry(snapshot, &region, cache.as_deref_mut());
                if !region.control.no_flush() {
                    self.picture = Some(region.control);
                }
            }
        }
    }

    /// The volumes of the opaque list also apply to punch-through polygons.
    /// (official \[1] §3.4.5.3, confidence high)
    fn entry(
        &mut self,
        snapshot: &Snapshot<'_>,
        region: &RegionEntry,
        mut cache: Option<&mut TextureCache>,
    ) {
        let [
            opaque,
            opaque_volumes,
            translucent,
            translucent_volumes,
            punch_through,
        ] = region.lists;
        let (tile, buffers, layers) = (&mut self.tile, &mut self.buffers, &mut self.layers);
        tile.begin(snapshot, region);
        tile.opaque(snapshot, opaque);
        tile.punch_through_inner(snapshot, punch_through, layers, cache.as_deref_mut());
        tile.volumes(snapshot, opaque_volumes);
        tile.shade_inner(snapshot, buffers, cache.as_deref_mut());
        if snapshot.pre_sorted(region) {
            tile.translucent_in_order_inner(snapshot, translucent, buffers, cache);
        } else {
            tile.translucent_sorted_inner(
                snapshot,
                [translucent, translucent_volumes],
                buffers,
                layers,
                cache,
            );
        }
    }
}

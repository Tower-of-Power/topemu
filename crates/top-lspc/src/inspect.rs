// SPDX-License-Identifier: MPL-2.0
//! Read-only sprite-list and native pixel inspection.
//!
//! The renderer admits the first 96 vertically eligible sprites of a line and loses
//! the rest (§2.4, \[10] Hardware pp. 4 and 18, official for the count and the overflow
//! order). Counts use the whole list. A hit test shares the renderer's cutoff,
//! taps, L0 mapping, tile substitution and board fetches (§§2–4, 9.2–9.5).
//! Snapshot inspection uses current latches. Observers can also record
//! each serviced slot before the next write, sharing the same fetch rules.

extern crate alloc;

use super::{BANK, Fetch, FixSample, HEIGHT, INDEX_MASK, Lspc, Pixel, SpriteSample, WIDTH};
use alloc::vec::Vec;

/// A strip covering the requested X after clipping and admission.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpriteHit {
    pub index: usize,
    pub scb1: [u16; 2],
    /// Local SCB2, SCB3 and SCB4, including ignored bits.
    pub controls: [u16; 3],
    /// For sticky strips, the head index and its SCB2–4.
    pub chain: Option<(usize, [u16; 3])>,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub zoom: usize,
    pub lookup: usize,
    pub value: u8,
    pub mirrored: bool,
    pub slot: usize,
    pub programmed: u32,
    pub fetched: u32,
    pub row: usize,
    pub column: usize,
    pub sample: Option<SpriteSample>,
    pub pixel: Pixel,
}

/// The FIX cell and every bank marker read, in board traversal order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FixHit {
    pub cell: u16,
    pub bank: u8,
    pub markers: Vec<(usize, u16)>,
    pub sample: Option<FixSample>,
    pub pixel: Pixel,
}

/// Snapshot candidates in paint order. Disabled layers are absent. The
/// output enable gates publication only and does not erase the layer data.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HitTest {
    pub logical_y: usize,
    pub backdrop: Pixel,
    pub sprites: Vec<SpriteHit>,
    pub fix: Option<FixHit>,
}

impl HitTest {
    /// Index in backdrop, ascending sprite candidates, FIX order.
    #[must_use]
    pub fn winner(&self) -> usize {
        if self
            .fix
            .as_ref()
            .is_some_and(|fix| fix.pixel.index & 15 != 0)
        {
            return self.sprites.len() + 1;
        }
        self.sprites
            .iter()
            .rposition(|s| s.pixel.index & 15 != 0)
            .map_or(0, |i| i + 1)
    }
}

impl Lspc {
    /// Fixed-size view for the NTSC Neo Geo CD debugger.
    #[must_use]
    pub fn eligible_sprites_per_line(&self) -> [u16; HEIGHT] {
        let mut counts = [0; HEIGHT];
        self.count_eligible_sprites(&mut counts);
        counts
    }

    /// For each displayed line, how many of sprites 1 through 381 are vertically
    /// eligible, counted on the current sprite list and with no limit.
    /// The first visible line corresponds to logical Y 16 on NTSC and 0 on PAL
    /// (§9.7). A short buffer receives a prefix, a longer one a zeroed tail.
    ///
    /// A sprite with the sticky bit set inherits the vertical position and height of
    /// the sprite before it, as the renderer does, and a height of zero covers no line.
    /// The count is the whole list on one cut, not what a mid-field write left on a
    /// line that was already prepared. A count above 96 is a line on which the chip
    /// drops sprites.
    pub fn count_eligible_sprites(&self, counts: &mut [u16]) {
        counts.fill(0);
        let first_y = self.grid.first_visible_line() - self.grid.logical_y_offset();
        let lines = counts.len().min(self.grid.active_height());
        for strip in self.strips().filter(|s| s.height != 0) {
            for (line, count) in counts.iter_mut().take(lines).enumerate() {
                if strip.relative(first_y + line).is_some() {
                    *count = count.saturating_add(1);
                }
            }
        }
    }

    /// Reconstruct one native aperture pixel without consuming a line buffer or
    /// strobing a port. Returns no result outside this board's visible grid.
    #[must_use]
    pub fn hit_test<F: Fetch + ?Sized>(&self, fetch: &F, x: usize, y: usize) -> Option<HitTest> {
        if x >= WIDTH || y >= self.grid.active_height() {
            return None;
        }
        let logical_y = y + self.grid.first_visible_line() - self.grid.logical_y_offset();
        let pixel = |index| Pixel {
            index,
            bank: self.state.bank,
            shadow: self.state.shadow,
            word: self.color_word(index | if self.state.bank { BANK } else { 0 }),
        };
        let mut sprites = Vec::new();
        self.visit_sprites(fetch, logical_y, Some(x), |_, hit| sprites.push(hit));
        let fix = (!self.state.fix_disabled).then(|| {
            let (bank, markers) = self.inspect_bank(fetch, x, logical_y);
            let (cell, sample, index) = self.fix_pixel(fetch, bank, x, logical_y);
            FixHit {
                cell,
                bank,
                markers,
                sample,
                pixel: pixel(index),
            }
        });
        Some(HitTest {
            logical_y,
            backdrop: pixel(INDEX_MASK),
            sprites,
            fix,
        })
    }
}

/// One sampled FIX cell in a published row.
pub struct CellSamples {
    pub word: u16,
    pub bank: u8,
    pub markers: Vec<(usize, u16)>,
    pub samples: [Option<FixSample>; 8],
}

/// A just-serviced line slot. The selector advances only on a refill.
pub struct RenderSlot {
    pub buffer: usize,
    pub publication: Option<usize>,
    pub logical_y: usize,
    pub prepared_y: usize,
    pub cleared: bool,
}

impl Lspc {
    /// Inspect immediately after service, before any bus effects at this edge.
    #[must_use]
    pub fn rendered_slot(&self, at: u64) -> Option<RenderSlot> {
        let grid = self.grid;
        if !self.state.video_enabled || at % grid.line() != grid.line_sample() {
            return None;
        }
        let line = super::raster::line(grid, at);
        let first = grid.first_visible_line();
        if !(grid.first_render_line()..first + grid.active_height()).contains(&line) {
            return None;
        }
        Some(RenderSlot {
            buffer: usize::from(self.state.selected ^ !self.state.sprite_disabled),
            publication: line.checked_sub(first),
            logical_y: line.saturating_sub(grid.logical_y_offset()),
            prepared_y: line + 2 - grid.logical_y_offset(),
            cleared: self.state.sprite_disabled && line >= grid.first_render_line() + 2,
        })
    }

    /// The cell and all its sampled columns share one bank traversal.
    #[must_use]
    pub fn inspect_cell<F: Fetch + ?Sized>(
        &self,
        fetch: &F,
        x: usize,
        logical_y: usize,
    ) -> CellSamples {
        let (bank, markers) = self.inspect_bank(fetch, x, logical_y);
        let cell = self.vram_word(0x7000 + x / 8 * 32 + logical_y / 8);
        let samples = core::array::from_fn(|i| self.fix_pixel(fetch, bank, x + i, logical_y).1);
        CellSamples {
            word: cell,
            bank,
            markers,
            samples,
        }
    }

    fn inspect_bank<F: Fetch + ?Sized>(
        &self,
        fetch: &F,
        x: usize,
        logical_y: usize,
    ) -> (u8, Vec<(usize, u16)>) {
        let mut markers = Vec::new();
        let bank = fetch.select_bank(
            |address| {
                let word = self.vram_word(address);
                markers.push((address, word));
                word
            },
            x / 8,
            logical_y / 8,
        );
        (bank, markers)
    }

    /// Share admission, taps, substitution and physical addressing between
    /// snapshot inspection and the observer of a freshly prepared buffer.
    pub fn visit_sprites<F: Fetch + ?Sized>(
        &self,
        fetch: &F,
        logical_y: usize,
        only: Option<usize>,
        mut visit: impl FnMut(usize, SpriteHit),
    ) {
        if self.state.sprite_disabled {
            return;
        }
        let pixel = |index| Pixel {
            index,
            bank: self.state.bank,
            shadow: self.state.shadow,
            word: self.color_word(index | if self.state.bank { BANK } else { 0 }),
        };
        let controls = |i: usize| [0x8000, 0x8200, 0x8400].map(|base| self.vram_word(base + i));
        for (strip, relative) in self.admitted(logical_y) {
            let tile = self.sprite_row(fetch, strip, relative);
            for (x, tap) in strip
                .columns()
                .filter(|(x, _)| only.is_none_or(|want| *x == want))
            {
                let column = tile.column(tap);
                let sample = fetch.sprite_sample(tile.fetched, tile.row, column);
                visit(
                    x,
                    SpriteHit {
                        index: strip.index,
                        scb1: tile.scb1,
                        controls: controls(strip.index),
                        chain: (strip.index != strip.head)
                            .then(|| (strip.head, controls(strip.head))),
                        x: strip.x,
                        y: strip.y,
                        width: strip.width,
                        height: strip.height,
                        zoom: strip.zoom,
                        lookup: tile.lookup,
                        value: tile.value,
                        mirrored: tile.mirrored,
                        slot: tile.slot,
                        programmed: tile.programmed,
                        fetched: tile.fetched,
                        row: tile.row,
                        column,
                        sample,
                        pixel: pixel(tile.palette() | sample.map_or(0, |s| s.pen)),
                    },
                );
            }
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
use super::{
    ACTIVE, BANK, BoardGrid, Fetch, FixSample, INDEX_MASK, Lspc, PIXEL_BYTES, SHADOW, WIDTH,
    read_word,
};

const HORIZONTAL_TAPS: [usize; 16] = [8, 4, 12, 2, 14, 6, 10, 0, 9, 3, 15, 7, 13, 1, 11, 5];

impl Lspc {
    pub(super) fn render_slot<F: Fetch + ?Sized>(
        &mut self,
        grid: BoardGrid,
        line: usize,
        fetch: &F,
    ) {
        let first_render = grid.first_render_line();
        let first_visible = grid.first_visible_line();
        let end_visible = first_visible + grid.active_height();
        if !(first_render..end_visible).contains(&line) {
            return;
        }

        let offset = usize::from(self.state.selected) * WIDTH * 2;
        let y_offset = grid.logical_y_offset();
        if (first_visible..end_visible).contains(&line) {
            self.publish_line(line - first_visible, line - y_offset, offset, fetch);
        }

        // Refill the buffer just consumed. The other buffer holds the
        // following line. Disabling preparation holds that selector in place.
        if self.state.sprite_disabled {
            if line >= first_render + 2 {
                assert!(self.prepared.fill(offset, WIDTH * 2, 0));
            }
        } else {
            let pens = self.prepare_line(line + 2 - y_offset, fetch);
            let mut encoded = [0; WIDTH * 2];
            for (dst, pen) in encoded.chunks_exact_mut(2).zip(pens) {
                dst.copy_from_slice(&pen.to_be_bytes());
            }
            assert!(self.prepared.write(offset, &encoded));
            self.state.selected = !self.state.selected;
        }
    }

    fn publish_line<F: Fetch + ?Sized>(
        &mut self,
        y: usize,
        logical_y: usize,
        offset: usize,
        fetch: &F,
    ) {
        let bank = if self.state.bank { BANK } else { 0 };
        let shadow = if self.state.shadow { SHADOW } else { 0 };
        let banks = self.fix_banks(fetch, logical_y);
        let mut encoded = [0; WIDTH * PIXEL_BYTES];
        for (x, dst) in encoded.chunks_exact_mut(PIXEL_BYTES).enumerate() {
            let sprite = read_word(self.prepared.bytes(), offset + 2 * x);
            let fix = if self.state.fix_disabled {
                0
            } else {
                self.fix_pixel(fetch, banks[x / 8], x, logical_y).2
            };
            let index = if fix & 15 != 0 {
                bank | fix
            } else if sprite != 0 {
                sprite
            } else {
                bank | INDEX_MASK
            };
            let word = self.color_word(index);
            dst[..2].copy_from_slice(&(ACTIVE | shadow | index).to_be_bytes());
            dst[2..].copy_from_slice(&word.to_be_bytes());
        }
        assert!(self.picture.write(y * WIDTH * PIXEL_BYTES, &encoded));
    }

    /// The bank of each of the 40 map cells of the row that holds `y`, asked once
    /// per line. The chip passes its VRAM and the board's adapter decides.
    fn fix_banks<F: Fetch + ?Sized>(&self, fetch: &F, y: usize) -> [u8; WIDTH / 8] {
        if self.state.fix_disabled {
            return [0; WIDTH / 8];
        }
        let vram = |index: usize| self.vram_word(index);
        core::array::from_fn(|column| fetch.fix_bank(&vram, column, y / 8))
    }

    pub(super) fn color_word(&self, index: u16) -> u16 {
        let offset = usize::from(index & INDEX_MASK) * 2
            + usize::from(index & BANK != 0) * crate::PALETTE_BANK_BYTES;
        self.palette.word(offset)
    }

    pub(super) fn fix_pixel<F: Fetch + ?Sized>(
        &self,
        fetch: &F,
        bank: u8,
        x: usize,
        y: usize,
    ) -> (u16, Option<FixSample>, u16) {
        let cell = self.vram_word(0x7000 + x / 8 * 32 + y / 8);
        let sample = fetch.fix_sample(cell & 0x0fff, bank, y % 8, x % 8);
        let index = ((cell >> 8) & 0xf0) | sample.map_or(0, |s| s.pen);
        (cell, sample, index)
    }

    pub(super) fn strips(&self) -> impl Iterator<Item = Strip> + '_ {
        let mut strip = Strip::default();
        (1..=381).map(move |i| {
            strip.index = i;
            let control = self.vram_word(0x8200 + i);
            let shrink = self.vram_word(0x8000 + i);
            if control & 0x40 != 0 {
                strip.x = (strip.x + strip.width) & 511;
            } else {
                strip.head = i;
                strip.x = usize::from(self.vram_word(0x8400 + i) >> 7);
                strip.y = (512 - usize::from(control >> 7)) & 511;
                strip.height = usize::from(control & 63);
                strip.zoom = usize::from(shrink & 255);
            }
            strip.width = usize::from((shrink >> 8) & 15) + 1;
            strip
        })
    }

    // Admission precedes clipping, even if a whole strip is invisible (§2.4).
    pub(super) fn admitted(&self, y: usize) -> impl Iterator<Item = (Strip, usize)> + '_ {
        self.strips()
            .filter_map(move |strip| strip.relative(y).map(|row| (strip, row)))
            .take(96)
    }

    fn prepare_line<F: Fetch + ?Sized>(&self, logical_y: usize, fetch: &F) -> [u16; WIDTH] {
        let mut pens = [0; WIDTH];
        let bank = if self.state.bank { BANK } else { 0 };
        for (strip, relative) in self.admitted(logical_y) {
            if strip.x >= WIDTH && strip.x + strip.width <= 512 {
                continue;
            }
            let tile = self.sprite_row(fetch, strip, relative);
            for (x, col) in strip.columns() {
                let pen = fetch.sprite_pen(tile.fetched, tile.row, tile.column(col));
                if pen != 0 {
                    pens[x] = bank | tile.palette() | pen;
                }
            }
        }
        pens
    }

    pub(super) fn sprite_row<F: Fetch + ?Sized>(
        &self,
        fetch: &F,
        strip: Strip,
        relative: usize,
    ) -> TileRow {
        let (lookup, mirrored) = strip.lookup(relative);
        let value = fetch.lookup(strip.zoom, lookup);
        let source = usize::from(value) ^ if mirrored { 511 } else { 0 };
        let slot = source >> 4;
        let row = source & 15;
        let scb = strip.index * 64 + slot * 2;
        let attr = self.vram_word(scb + 1);
        let low = self.vram_word(scb);
        let mask = if self.state.raster.mode & 8 != 0 {
            0
        } else if attr & 8 != 0 {
            7
        } else if attr & 4 != 0 {
            3
        } else {
            0
        };
        // The tile number is 20 bits: SCB1 odd word bits 7-4 are tile bits 19-16.
        // Auto-animation replaces low bits only, and the adapter keeps whatever
        // width its board decodes.
        let programmed = u32::from(low) | (u32::from((attr >> 4) & 15) << 16);
        let fetched = (programmed & !mask) | (u32::from(self.state.raster.animation) & mask);
        let row = if attr & 2 != 0 { row ^ 15 } else { row };
        TileRow {
            lookup,
            value,
            mirrored,
            slot,
            scb1: [low, attr],
            programmed,
            fetched,
            row,
        }
    }
}

pub(super) struct TileRow {
    pub lookup: usize,
    pub value: u8,
    pub mirrored: bool,
    pub slot: usize,
    pub scb1: [u16; 2],
    pub programmed: u32,
    pub fetched: u32,
    pub row: usize,
}

impl TileRow {
    pub fn column(&self, col: usize) -> usize {
        if self.scb1[1] & 1 != 0 { col ^ 15 } else { col }
    }

    pub fn palette(&self) -> u16 {
        (self.scb1[1] >> 4) & 0x0ff0
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Strip {
    pub index: usize,
    pub head: usize,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub zoom: usize,
}

impl Strip {
    pub fn relative(self, y: usize) -> Option<usize> {
        let relative = (512 + y - self.y) & 511;
        (relative < 16 * self.height).then_some(relative)
    }

    pub fn columns(self) -> impl Iterator<Item = (usize, usize)> {
        let taps = HORIZONTAL_TAPS[..self.width]
            .iter()
            .fold(0_u16, |mask, tap| mask | (1 << tap));
        (0..16)
            .filter(move |&col| taps & (1 << col) != 0)
            .enumerate()
            .filter_map(move |(offset, col)| {
                let x = (self.x + offset) & 511;
                (x < WIDTH).then_some((x, col))
            })
    }

    fn lookup(self, relative: usize) -> (usize, bool) {
        let mut mirrored = relative >= 256;
        let mut lookup = if mirrored { 511 - relative } else { relative };
        if self.height == 33 {
            let half = self.zoom + 1;
            lookup %= 2 * half;
            if lookup >= half {
                lookup = 2 * half - 1 - lookup;
                mirrored = !mirrored;
            }
        }
        (lookup, mirrored)
    }
}

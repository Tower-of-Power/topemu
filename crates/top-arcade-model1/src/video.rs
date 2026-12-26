// SPDX-License-Identifier: MPL-2.0
//! # List storage and 315-5292 scanout
//!
//! ## Overview and register map
//! 600000/610000 list pages, 680000/02 selection and enable, 700000 map
//! and scroll RAM, 780000 characters, 900000 palette, 910000 RGB tables.
//!
//! ## Behaviour and quirks (single-source)
//! 1. List readback sets bits 4 and 5. Manual bit 3 selects bit 6, or
//!    auto mode toggles on odd frame boundaries. All five enable bits gate
//!    list access. Expose raw slots at the unresolved TGP input boundary.
//! 2. Mask bits run high first per eight pixels. Map coordinates wrap at
//!    512. The tile code overlaps the palette group. Keep category and pen
//!    until composition, including the opaque background's zero pen.
//! 3. Polygon transfer uses raw five-bit components. Only tiles see the
//!    half-bright palette bit. The final RGB store is clocked dot by dot.
//!
//! ## Known unknowns
//! U-5774 and U-5780..5783 cover page timing, geometry handoff, split
//! scroll and priority. The upper polygon plane overlays the HUD here.
//!
//! ## References
//! - docs/research/model1/README.md:446-458,530-585
//! - MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/model1_v.cpp:1353-1405,1627-1735,1769-1803,1863-1901,
//!   segaic24.cpp:37-101,233-552.

use crate::{FRAME_TICKS, LINE_TICKS, Raster, le16, le32, main_bus::memory, merge, ram};
use top_state::MemBlock;

pub const WIDTH: usize = 496;
pub const HEIGHT: usize = 384;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tile {
    pub map: u8,
    pub group: u8,
    pub pen: u8,
    pub high: bool,
}

pub(crate) struct Video {
    pub control: [u16; 2],
    pub lists: MemBlock,
    pub maps: MemBlock,
    pub chars: MemBlock,
    pub palette: MemBlock,
    pub transfer: MemBlock,
    pub frame: MemBlock,
    pub raster: Raster,
}

fn expand(value: u16) -> u8 {
    let v = value.to_le_bytes()[0] & 31;
    v << 3 | v >> 2
}

impl Video {
    pub fn new() -> Self {
        Self {
            control: [0; 2],
            lists: ram(2, 1, 0x2_0000),
            maps: ram(2, 2, 0x1_0000),
            chars: ram(2, 3, 0x8_0000),
            palette: ram(2, 4, 0x4000),
            transfer: ram(2, 5, 0xc000),
            frame: ram(2, 6, WIDTH * HEIGHT * 3),
            raster: Raster::default(),
        }
    }

    pub fn slot(&self, index: usize) -> Option<u32> {
        if self.control[1] & 31 != 31 || index >= 0x4000 {
            return None;
        }
        let base = usize::from(self.control[0] & 64 != 0) * 0x4000;
        Some(le32(self.lists.bytes(), base + index))
    }

    pub fn frame_edge(&mut self, odd: bool) {
        if odd && self.control[0] & 4 != 0 {
            self.control[0] ^= 0x40;
        }
    }

    pub fn access(&mut self, addr: usize, write: Option<(u16, u16)>) -> u16 {
        match addr {
            0x60_0000..=0x61_ffff => memory(&mut self.lists, addr & 0x1_ffff, write),
            0x68_0000 | 0x68_0002 => {
                let i = (addr >> 1) & 1;
                if let Some((v, m)) = write {
                    merge(&mut self.control[i], v, m);
                    if i == 0 && self.control[0] & 4 == 0 {
                        self.control[0] = (self.control[0] & !64) | ((self.control[0] & 8) << 3);
                    }
                }
                self.control[i] | if i == 0 { 0x30 } else { 0 }
            }
            0x70_0000..=0x70_ffff => memory(&mut self.maps, addr & 0xffff, write),
            0x78_0000..=0x7f_ffff => memory(&mut self.chars, addr & 0x7_ffff, write),
            0x90_0000..=0x90_3fff => memory(&mut self.palette, addr & 0x3fff, write),
            0x91_0000..=0x91_bfff => memory(&mut self.transfer, addr & 0xffff, write),
            _ => 0xffff,
        }
    }

    fn map(&self, word: usize) -> usize {
        usize::from(le16(self.maps.bytes(), word * 2))
    }

    fn scroll(&self, layer: usize, y: usize) -> usize {
        let reg = self.map(0x5000 + layer);
        if reg & 0x8000 == 0 {
            reg
        } else {
            self.map(0x4000 + layer * 0x200 + y)
        }
    }

    pub fn tile(&self, pair: usize, x: usize, y: usize) -> Option<Tile> {
        if pair > 1 || x >= WIDTH || y >= HEIGHT {
            return None;
        }
        let even = pair * 2;
        let vertical = self.map(0x5004 + even);
        let side = match (vertical >> 13) & 3 {
            0 => {
                let mask = self.map(0x6000 + pair * 0x800 + y * 4 + x / 128);
                mask >> (15 - ((x / 8) & 15))
            }
            1 => (y + vertical) >> 9,
            _ => x.wrapping_sub(self.scroll(even, y)) >> 9,
        };
        let layer = even + (side & 1);
        let dy = self.map(0x5004 + layer);
        if dy & 0x8000 != 0 {
            return None;
        }
        let u = x.wrapping_sub(self.scroll(layer, y)) & 511;
        let v = (y + dy) & 511;
        let entry = self.map(layer * 0x1000 + (v / 8) * 64 + u / 8);
        let row = (entry & 0x3fff) * 32 + (v & 7) * 4;
        let pattern = le16(self.chars.bytes(), row + (u & 4) / 2);
        let nibble = pattern >> (12 - (u & 3) * 4);
        Some(Tile {
            map: layer.to_le_bytes()[0],
            group: (entry >> 7).to_le_bytes()[0],
            pen: nibble.to_le_bytes()[0] & 15,
            high: entry & 0x8000 != 0,
        })
    }

    fn tile_rgb(&self, tile: Option<Tile>) -> [u8; 3] {
        let index = tile.map_or(0, |t| usize::from(t.group) * 16 + usize::from(t.pen));
        let raw = le16(self.palette.bytes(), 2 * index);
        [0, 5, 10].map(|shift| expand(raw >> shift) >> u8::from(raw & 0x8000 == 0))
    }

    fn shade(&self, (desc, light): (u16, u8), odd: bool) -> [u8; 3] {
        let raw = le16(
            self.palette.bytes(),
            (0x1000 + usize::from(desc & 0x3ff)) * 2,
        );
        let level = if desc & 0x400 != 0 {
            63
        } else {
            usize::from(light)
        };
        let mut rgb = core::array::from_fn(|i| {
            let component = usize::from((raw >> (5 * i)) & 31);
            let word = i * 0x2000 + component * 0x100 + level;
            expand(le16(self.transfer.bytes(), word * 2) >> 3)
        });
        if odd && desc & 0xc00 == 0x400 {
            rgb.rotate_left(1);
        }
        rgb
    }

    fn compose(&self, x: usize, y: usize, odd: bool) -> [u8; 3] {
        let back = self.tile(1, x, y);
        let front = self.tile(0, x, y).filter(|tile| tile.pen != 0);
        let mut rgb = self.tile_rgb(front.filter(|t| !t.high).or(back));
        if let Some(colour) = self.raster.pixel(x, y, false) {
            rgb = self.shade(colour, odd);
        }
        for tile in [back, front].into_iter().flatten() {
            if tile.high && tile.pen != 0 {
                rgb = self.tile_rgb(Some(tile));
            }
        }
        if let Some(colour) = self.raster.pixel(x, y, true) {
            rgb = self.shade(colour, odd);
        }
        rgb
    }

    pub fn dot(&mut self, tick: u64) {
        let pos = (tick - 1) % FRAME_TICKS;
        let y = usize::try_from(pos / LINE_TICKS).expect("line below 424");
        let x = usize::try_from(pos % LINE_TICKS / 5).expect("dot below 656");
        if x < WIDTH && y < HEIGHT {
            let rgb = self.compose(x, y, (tick / FRAME_TICKS) & 1 != 0);
            assert!(self.frame.write((y * WIDTH + x) * 3, &rgb));
        }
    }
}

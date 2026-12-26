// SPDX-License-Identifier: MPL-2.0
//! Capcom CPS-A and CPS-B raster pipeline.
//!
//! ## Used in
//! Standard CP System cabinets and home boards.
//!
//! ## Overview
//! One pen is selected every two crystal ticks. Three scrolling maps
//! and the latched object list address separate pages of palette SRAM.
//!
//! ## Register / port map
//! ```text
//! A+00        OBJ base                       A+02/04/06  map bases
//! A+08        line table                     A+0a        palette DMA
//! A+0c..16    three pairs of X,Y offsets     A+20        line table index
//! A+22        D15 flip, D3/D2 map gates, D0 line scroll
//! B+variable  order, enables, pen masks, page selects, ID, product
//!             order D7:6 through D13:12, back to front (0 OBJ, 1..3 maps)
//! ```
//!
//! ## Behaviour and quirks
//! 1. Column-major maps restart every 256 pixels vertically. `RowScroll`
//!    uses raster Y before vertical scroll. Single-source \[1].
//! 2. A skipped palette page consumes source space after the first copy.
//!    Single-source \[2]. The provisional intensity scale is inferred.
//! 3. Capture 256 records at blank. Stop before the first `FFxx` attribute.
//!    Standard boards scan from record zero. The first pen other than 15
//!    owns that OBJ dot. Every cell of a group has its record's priority.
//!    Columns wrap the low code nibble, rows step by 16, and flips reflect
//!    the entire group. Single-source \[3]\[4]. The row cache is derived.
//! 4. Only the map in the slot immediately behind OBJ supplies its mask.
//!    Tile D8:7 picks a register. Set bit p blocks OBJ at pen p, independent
//!    of the palette. Pen 15 supplies no colour but bit 15 can still block
//!    OBJ, exposing the earlier colour. Single-source \[5].
//! 5. The parent Final Fight uses B-04 (order 2e, masks 26/30/28/32).
//!    B-01 variants, B-11 and default B-21 use 26 and 28/2a/2c/2e.
//!    Scroll enables occupy D1..3 on B-01/04/21 and D3..5 on B-11.
//!    B-18 uses 1c, descending masks 1a..14 and enables D4, D3, D1.
//!    Single-source \[6]. All offsets are hexadecimal bytes.
//! 6. The M-series conversions reverse OBJ priority within the same active
//!    list. Find its end in ascending address order before scanning back.
//!    The reference describes direction with bit 6 of the board setting
//!    0x41, independently of the fixed page and map origins. It is not a
//!    CPU register. Single-source \[7].
//!
//! ## Known unknowns
//! - U-5600: invalid bases have no backing.
//! - U-5601: immediate palette copy and OBJ capture phase.
//! - U-5610: DAC transfer function and D1 of A+22.
//! - U-5611: expanded tile budget and hardware confirmation of OBJ priority.
//!
//! ## References
//! `TopEmu` docs/research/cps1/README.md:176-386, §§5–8, citing MAME
//! ec9abd86c6c9029f67e9cf4908ef5426b78d3eab, `src/mame/capcom/cps1_v.cpp`.
//! - \[1] cps1_v.cpp:241-298,2460-2538,3060-3079.
//! - \[2] cps1_v.cpp:315-365,2542-2557,2640-2680,2976-3042.
//! - \[3] cps1_v.cpp:2564-2568,2690-2905,3117-3124.
//! - \[4] Same revision, src/emu/drawgfx.cpp:877-888,910-937 and
//!   src/emu/drawgfxt.ipp:166-172,216-226.
//! - \[5] cps1_v.cpp:2478-2557,2577-2578,2976-3042 and
//!   src/emu/tilemap.cpp:569-583.
//! - \[6] cps1_v.cpp:485-498,1780-1788,1821-1838,1889,2015,2353-2358.
//! - \[7] cps1_v.cpp:1920-1923,1928-1929,2292-2300,2690-2719,2774-2790.

use crate::{
    Pal, Profile, Source,
    profile::{Ports, VideoWiring},
    state::ram,
};
use top_state::{MemBlock, Pod};

pub const WIDTH: usize = 384;
pub const HEIGHT: usize = 224;
const CLEAR: usize = 0xfff;

#[derive(Clone, Copy, Pod)]
pub(crate) struct Control {
    #[id(1)]
    pub a: [u16; 32],
    #[id(2)]
    pub b: [u16; 32],
}

impl Control {
    pub const RESET: Self = Self {
        a: [0; 32],
        b: [0; 32],
    };
}

pub(crate) struct Video {
    pub control: Control,
    pub gfx: MemBlock,
    pub palette: MemBlock,
    pub objects: MemBlock,
    pub frame: MemBlock,
    ports: Ports,
    pal: Pal,
    wiring: VideoWiring,
    row: Option<usize>,
    sprites: [usize; WIDTH],
}

pub(crate) fn word(bytes: &[u8], address: usize) -> u16 {
    bytes
        .get(address..address + 2)
        .map_or(0xffff, |pair| u16::from_be_bytes([pair[0], pair[1]]))
}

fn pen(rom: &[u8], group: usize, x: usize) -> usize {
    let Some(planes) = rom.get(group..group + 4) else {
        return 15;
    };
    let bit = 7 - (x & 7);
    planes
        .iter()
        .enumerate()
        .fold(0, |p, (i, byte)| p | (usize::from((byte >> bit) & 1) << i))
}

fn rgb(color: u16) -> [u8; 3] {
    let gain = 15 + 2 * (color >> 12);
    [8_u32, 4, 0].map(|shift| (((color >> shift) & 15_u16) * 17 * gain / 45).to_le_bytes()[0])
}

fn base(value: u16, alignment: usize) -> usize {
    (usize::from(value) << 8) & (0x4_0000 - alignment)
}

fn object_records(bytes: &[u8], reverse: bool) -> impl Iterator<Item = &[u8]> {
    let mut records = bytes.chunks_exact(8);
    if reverse && let Some(end) = records.clone().position(|record| record[6] == 0xff) {
        records = bytes[..end * 8].chunks_exact(8);
    }
    core::iter::from_fn(move || {
        if reverse {
            records.next_back()
        } else {
            records.next()
        }
    })
    .take_while(|record| record[6] != 0xff)
}

fn tile_index(column: usize, row: usize, size: usize) -> usize {
    let height = 256 / size;
    (row / height * 64 + column) * height + row % height
}

impl Video {
    pub fn new(profile: Profile) -> Self {
        Self {
            control: Control::RESET,
            gfx: ram(3, 0x3_0000),
            palette: ram(4, 0x2000),
            objects: ram(5, 0x800),
            frame: ram(6, WIDTH * HEIGHT * 3),
            ports: profile.layout().ports(),
            pal: profile.pal(),
            wiring: profile.video_wiring(),
            row: None,
            sprites: [CLEAR; WIDTH],
        }
    }

    pub fn invalidate(&mut self) {
        self.row = None;
    }

    pub fn writable_b(&self, port: usize) -> bool {
        port == self.ports.layer
            || port == self.ports.palette
            || self
                .ports
                .priority
                .is_some_and(|ports| ports.contains(&port))
            || self
                .ports
                .multiply
                .is_some_and(|ports| ports[..2].contains(&port))
    }

    pub fn read_b(&self, port: usize) -> u16 {
        let b = &self.control.b;
        if let Some((id, value)) = self.ports.id {
            if port == id {
                return value;
            }
        }
        if let Some([a, c, lo, hi]) = self.ports.multiply {
            let product = u32::from(b[a / 2]) * u32::from(b[c / 2]);
            let [h1, h2, l1, l2] = product.to_be_bytes();
            if port == lo {
                return u16::from_be_bytes([l1, l2]);
            }
            if port == hi {
                return u16::from_be_bytes([h1, h2]);
            }
        }
        0xffff
    }

    pub fn transfer(&mut self) {
        let mask = self.control.b[self.ports.palette / 2] & 63;
        let mut source = base(self.control.a[5], 0x400);
        for page in mask.trailing_zeros() as usize..6 {
            if mask & (1 << page) != 0 {
                if let Some(data) = self.gfx.bytes().get(source..source + 0x400) {
                    assert!(self.palette.write(page * 0x400, data));
                }
            }
            source += 0x400;
        }
    }

    pub fn latch(&mut self) {
        let page = self.wiring.fixed_obj_page.unwrap_or(self.control.a[0]);
        let start = base(page, 0x800);
        if let Some(list) = self.gfx.bytes().get(start..start + 0x800) {
            assert!(self.objects.write(0, list));
        } else {
            assert!(self.objects.fill(0, 0x800, 0xff));
        }
        self.invalidate();
    }

    fn object_row(&mut self, rom: &[u8], y: usize) {
        self.row = Some(y);
        self.sprites.fill(CLEAR);
        for record in object_records(self.objects.bytes(), self.wiring.reverse_obj_order) {
            let attr = usize::from(word(record, 6));
            let height = ((attr >> 12) + 1) * 16;
            let dy = y.wrapping_sub(usize::from(word(record, 2))) & 511;
            if dy >= height {
                continue;
            }
            let Some(start) = self.pal.address(Source::Obj, word(record, 4)) else {
                continue;
            };
            let dy = if attr & 64 == 0 { dy } else { height - 1 - dy };
            let row_code = start / 128 + (dy / 16) * 16;
            let width = (((attr >> 8) & 15) + 1) * 16;
            let left = usize::from(word(record, 0));
            for dx in 0..width {
                let x = (left + dx) & 511;
                if !(64..448).contains(&x) || self.sprites[x - 64] != CLEAR {
                    continue;
                }
                let sx = if attr & 32 == 0 { dx } else { width - 1 - dx };
                let code = (row_code & !15) | ((row_code + sx / 16) & 15);
                let group = code * 128 + (dy & 15) * 8 + (sx & 8) / 2;
                let p = pen(rom, group, sx);
                if p != 15 {
                    self.sprites[x - 64] = (attr & 31) * 16 + p;
                }
            }
        }
    }

    fn scroll(&self, rom: &[u8], layer: usize, x: usize, y: usize) -> Option<(usize, bool)> {
        let a = &self.control.a;
        let b = &self.control.b;
        let enabled = b[self.ports.layer / 2] & self.ports.enables[layer - 1] != 0;
        if !enabled || (layer != 1 && a[17] & (1 << layer) == 0) {
            return None;
        }
        let ram = self.gfx.bytes();
        let delta = if layer == 2 && a[17] & 1 != 0 {
            let index = (y + usize::from(a[16])) & 1023;
            usize::from(word(ram, base(a[4], 0x800) + index * 2))
        } else {
            0
        };
        let size = 4 << layer;
        let origin = self.wiring.scroll_origins[layer - 1];
        let sx = (x + usize::from(a[4 + 2 * layer]) + delta).wrapping_sub(origin);
        let sy = y + usize::from(a[5 + 2 * layer]);
        let column = (sx / size) & 63;
        let tile = tile_index(column, (sy / size) & 63, size);
        let address = base(a[layer], 0x4000) + tile * 4;
        let entry = ram.get(address..address + 4)?;
        let attr = usize::from(word(entry, 2));
        let source = [Source::Scroll1, Source::Scroll2, Source::Scroll3][layer - 1];
        let flip = |v: usize, flag: usize| {
            if attr & flag == 0 {
                v % size
            } else {
                size - 1 - v % size
            }
        };
        let tx = flip(sx, 32);
        let ty = flip(sy, 64);
        let group = if layer == 1 { column & 1 } else { tx / 8 };
        let tile_pen = self
            .pal
            .address(source, word(entry, 0))
            .map_or(15, |start| {
                pen(rom, start + ty * (size / 2).max(8) + group * 4, tx)
            });
        let priority = self
            .ports
            .priority
            .is_some_and(|ports| b[ports[(attr >> 7) & 3] / 2] & (1 << tile_pen) != 0);
        Some((layer * 512 + (attr & 31) * 16 + tile_pen, priority))
    }

    fn compose(&mut self, rom: &[u8], x: usize, y: usize) -> usize {
        // Reflect the sample position, including the offset within each
        // cell. This inverts the effective flip on both axes exactly once.
        let (x, y) = if self.control.a[17] & 0x8000 == 0 {
            (x, y)
        } else {
            (511 - x, 255 - y)
        };
        let mut order = self.control.b[self.ports.layer / 2] >> 6;
        let mut color = 0xbff;
        let mut block = false;
        for _ in 0..4 {
            let layer = usize::from(order & 3);
            order >>= 2;
            if layer == 0 {
                if self.row != Some(y) {
                    self.object_row(rom, y);
                }
                let sprite = self.sprites[x - 64];
                if !block && sprite != CLEAR {
                    color = sprite;
                }
                block = false;
            } else if let Some((index, priority)) = self.scroll(rom, layer, x, y) {
                block = priority;
                // The colour path ignores pen 15 independently of the OBJ mask.
                if index & 15 != 15 {
                    color = index;
                }
            } else {
                block = false;
            }
        }
        color
    }

    pub fn dot(&mut self, rom: &[u8], x: usize, y: usize) {
        let index = self.compose(rom, x, y);
        let value = word(self.palette.bytes(), index * 2);
        let at = ((y - 16) * WIDTH + x - 64) * 3;
        assert!(self.frame.write(at, &rgb(value)));
    }
}

#[cfg(test)]
mod tests;

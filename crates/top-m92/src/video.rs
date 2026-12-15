// SPDX-License-Identifier: MPL-2.0
//! Irem M92 video for the Leo board.
//!
//! # Used in
//! R-Type Leo, as wired to the live V27 cartridge.
//!
//! # Overview
//! The board driver schedules active lines. Three scrolling playfields
//! determine a colour and object priority per pixel. The object list and
//! palette resolve the indexed picture to 320×240 BGR555 at frame end.
//!
//! # Register / port map
//! ```text
//! D0000–DFFFF  Playfield maps and row offsets, little endian
//! F8000–F87FF  CPU-visible object list
//! F8800–F8FFF  Palette RAM, commit on odd addresses
//! F9000/4/8    Object extent, list mode, transfer request
//! F9800        Bit 7 blanks the display
//! 80–97 I/O    Three blocks of 8 bytes, Y at +0, X at +4
//! 98–9D I/O    Playfield map and enable, one word per layer
//! 9E–9F I/O    Raster comparison, latched on the high byte
//! ```
//!
//! # Behaviour and quirks
//! 1. Graphics use two pairs of bitplanes. Each span of eight pixels
//!    consumes one word per pair, most significant pixel bit first \[1].
//! 2. Scrolling and map selection apply independently to each layer.
//!    High-priority pens retain priority through later tile overdraw \[2].
//! 3. Earlier opaque objects block subsequent ones even if a playfield
//!    obscures them. DMA copies all descriptors at the scanline boundary
//!    and list length limits traversal separately \[2].
//!
//! # Known unknowns
//! Pixel-clock fetch phases have not been verified on hardware.
//! A wide playfield starting on the last page wraps in 64 KiB of VRAM.
//! The out-of-range behaviour of that configuration is unverified.
//!
//! # References
//! Single-source behaviour per the [board spec](../../../docs/specs/m92-board.md).
//! 1. `MicroNut99/ares_android` 594e0053, `tools/m92host/m92host.cpp:35–70`.
//! 2. `FBNeo` 75aa6e9a, `src/burn/drv/irem/d_m92.cpp` lines 1299–1309,1319–1380,1418–1440,
//!    1499–1534,1630–1641,1649–1677,1750–1768,1892–2094,2142–2176,2753–2797.

use alloc::{boxed::Box, vec};

mod graphics;
use graphics::Graphics;

const WIDTH: usize = 320;
const HEIGHT: usize = 240;
const OBJECT_BYTES: usize = 0x800;
const PRIORITY: u16 = 0x8000;
const OCCUPIED: u16 = 0x4000;
const INDEX: u16 = 0x7ff;

fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

pub(crate) struct Video {
    graphics: Graphics,
    vram: Box<[u8]>,
    staging: Box<[u8]>,
    objects: Box<[u8]>,
    palette_ram: Box<[u8]>,
    palette: Box<[u16]>,
    controls: [u8; 32],
    extent: [u8; 2],
    entries: usize,
    dma: bool,
    blank: bool,
    compare: u16,
    pixels: Box<[u16]>,
}

impl Video {
    pub(crate) fn new(psram: &[u8]) -> Self {
        let mut video = Self {
            graphics: Graphics::new(psram),
            vram: vec![0; 0x10000].into_boxed_slice(),
            staging: vec![0; OBJECT_BYTES].into_boxed_slice(),
            objects: vec![0; OBJECT_BYTES].into_boxed_slice(),
            palette_ram: vec![0; 0x800].into_boxed_slice(),
            palette: vec![0; 0x800].into_boxed_slice(),
            controls: [0; 32],
            extent: [0; 2],
            entries: 0,
            dma: false,
            blank: false,
            compare: 0,
            pixels: vec![0; WIDTH * HEIGHT].into_boxed_slice(),
        };
        video.reset();
        video
    }

    pub(crate) fn reset(&mut self) {
        self.vram.fill(0);
        self.staging.fill(0);
        self.objects.fill(0);
        self.palette_ram.fill(0);
        self.palette.fill(0);
        self.controls.fill(0);
        for layer in 0..3 {
            self.controls[24 + 2 * layer] = 0x10;
        }
        self.extent = [0; 2];
        self.entries = 0;
        self.dma = false;
        self.blank = false;
        self.compare = 0;
        self.pixels.fill(0);
    }

    pub(crate) fn read(&self, address: u32) -> u8 {
        let addr = address as usize;
        match addr {
            0xd0000..=0xdffff => self.vram[addr - 0xd0000],
            0xf8000..=0xf87ff => self.staging[addr - 0xf8000],
            0xf8800..=0xf8fff => self.palette_ram[addr - 0xf8800],
            _ => 0,
        }
    }

    pub(crate) fn write(&mut self, address: u32, value: u8) {
        let addr = address as usize;
        match addr {
            0xd0000..=0xdffff => self.vram[addr - 0xd0000] = value,
            0xf8000..=0xf87ff => self.staging[addr - 0xf8000] = value,
            0xf8800..=0xf8fff => {
                let offset = addr - 0xf8800;
                self.palette_ram[offset] = value;
                if offset & 1 != 0 {
                    self.palette[offset >> 1] = word(&self.palette_ram, offset - 1) & 0x7fff;
                }
            }
            0xf9000..=0xf9001 => self.extent[addr & 1] = value,
            0xf9004 => {
                self.entries = if value == 8 {
                    usize::from(self.extent[0].wrapping_neg())
                } else {
                    256
                };
            }
            0xf9008 => self.dma = true,
            0xf9800 => self.blank = value & 0x80 != 0,
            _ => {}
        }
    }

    pub(crate) fn output(&mut self, port: u16, value: u8) {
        if let 0x80..=0x9f = port {
            self.controls[usize::from(port) - 0x80] = value;
            if port == 0x9f {
                self.compare = word(&self.controls, 30).wrapping_sub(128);
            }
        }
    }

    pub(crate) fn raster_line(&self) -> u16 {
        self.compare
    }

    pub(crate) fn dma_pending(&self) -> bool {
        self.dma
    }

    pub(crate) fn take_dma(&mut self) -> bool {
        if core::mem::take(&mut self.dma) {
            self.objects.copy_from_slice(&self.staging);
            true
        } else {
            false
        }
    }

    pub(crate) fn picture(&self) -> &[u16] {
        &self.pixels
    }

    pub(crate) fn render_line(&mut self, y: usize) {
        let line = &mut self.pixels[y * WIDTH..][..WIDTH];
        line.fill(0);
        for layer in (0..3).rev() {
            let mode = self.controls[24 + layer * 2];
            if mode & 0x10 == 0 {
                let scroll = &self.controls[layer * 8..];
                let row = (y + 136 + usize::from(word(scroll, 0))) & 511;
                let x = if mode & 0x40 == 0 {
                    word(scroll, 4)
                } else {
                    word(&self.vram, 0xf400 + layer * 0x400 + row * 2)
                };
                let wide = mode & 4 != 0;
                let horizontal = usize::from(x) + 80 - layer * 2 + if wide { 256 } else { 0 };
                let columns = if wide { 128 } else { 64 };
                let map = usize::from(mode & 3) * 0x4000 + (row / 8) * columns * 4;
                let strip = Strip {
                    graphics: &self.graphics,
                    vram: &self.vram,
                    map,
                    mask: columns - 1,
                    local_y: row & 7,
                    opaque: layer == 2,
                };
                strip.paint(horizontal, line);
            }
        }
    }

    pub(crate) fn finish_frame(&mut self) {
        if self.blank {
            self.pixels.fill(0);
            return;
        }
        for priority in 0..8 {
            let mut slot = 0;
            while slot < self.entries {
                let entry = &self.objects[slot * 8..];
                let shape = usize::from(word(entry, 0));
                let columns = 1 << ((shape >> 11) & 3);
                if shape >> 13 == priority {
                    Object::new(entry, shape, columns).paint(&self.graphics, &mut self.pixels);
                }
                slot += columns;
            }
        }
        for pixel in &mut self.pixels {
            *pixel = self.palette[usize::from(*pixel & INDEX)];
        }
    }
}

struct Strip<'a> {
    graphics: &'a Graphics,
    vram: &'a [u8],
    map: usize,
    mask: usize,
    local_y: usize,
    opaque: bool,
}

impl Strip<'_> {
    fn paint(&self, mut x: usize, mut line: &mut [u16]) {
        while !line.is_empty() {
            let cell = (self.map + ((x / 8) & self.mask) * 4) & 0xffff;
            let code = word(self.vram, cell);
            let attr = word(self.vram, cell + 2);
            let row = self.local_y ^ if attr & 0x400 == 0 { 0 } else { 7 };
            let flip = if attr & 0x200 == 0 { 0 } else { 7 };
            let pens = self.graphics.tile(code, row);
            let start = x & 7;
            let count = (8 - start).min(line.len());
            for (i, dst) in line[..count].iter_mut().enumerate() {
                let pen = nibble(pens, (start + i) ^ flip);
                if pen != 0 || self.opaque {
                    let priority =
                        pen != 0 && (attr & 0x100 != 0 || (attr & 0x80 != 0 && pen >= 8));
                    *dst = (*dst & PRIORITY)
                        | if priority { PRIORITY } else { 0 }
                        | (attr & 0x7f) << 4
                        | pen;
                }
            }
            x += count;
            line = &mut line[count..];
        }
    }
}

fn nibble(pens: u32, col: usize) -> u16 {
    u16::from((pens >> (4 * col)).to_le_bytes()[0] & 15)
}

struct Object {
    x: usize,
    y: usize,
    code: usize,
    attr: u16,
    columns: usize,
    rows: usize,
}

impl Object {
    fn new(entry: &[u8], shape: usize, columns: usize) -> Self {
        Self {
            x: usize::from(word(entry, 6)).wrapping_sub(96) & 511,
            y: 368_usize.wrapping_sub(shape) & 511,
            code: usize::from(word(entry, 2)),
            attr: word(entry, 4),
            columns,
            rows: 1 << ((shape >> 9) & 3),
        }
    }

    fn paint(&self, graphics: &Graphics, pixels: &mut [u16]) {
        let mirror_x = if self.attr & 0x100 == 0 {
            0
        } else {
            self.columns * 16 - 1
        };
        let mirror_y = if self.attr & 0x200 == 0 {
            0
        } else {
            self.rows * 16 - 1
        };
        let palette = (self.attr & 0x7f) << 4;
        let block = OCCUPIED | if self.attr & 0x80 == 0 { PRIORITY } else { 0 };
        // Y is the bottom tile's origin plus eight. Clip in the destination
        // domain, then map visible coordinates back through both flips.
        let end = (self.y + 8).min(HEIGHT);
        let top = (self.y + 8).saturating_sub(self.rows * 16);
        for sy in top..end {
            let row = (self.rows * 16 + sy - (self.y + 8)) ^ mirror_y;
            let first = self.code + row / 16;
            let line = &mut pixels[sy * WIDTH..][..WIDTH];
            for chunk in 0..self.columns * 2 {
                let left = (self.x + chunk * 8) & 511;
                let source = (chunk * 8) ^ mirror_x;
                let pens = graphics.object(first + source / 16 * 8, row & 15, (source / 8) & 1);
                if pens == 0 {
                    continue;
                }
                for i in 0..8 {
                    let pen = nibble(pens, i ^ (mirror_x & 7));
                    if pen != 0 && ((left + i) & 511) < WIDTH {
                        let dst = &mut line[(left + i) & 511];
                        if *dst & block == 0 {
                            *dst = palette | pen;
                        }
                        *dst |= OCCUPIED;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

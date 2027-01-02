// SPDX-License-Identifier: MPL-2.0
//! System 32 background and text generator.
//!
//! ## Used in
//! Single-output 416/320 × 224 boards.
//!
//! ## Overview and register map
//! At each nominal dot, read shared 128 KiB VRAM. Offsets from 31FF00
//! are 00 mode and flips, 02 masks, 04 row modes, 06 window masks,
//! 10 scroll, 30 centres, 40 pages, 50 scales, 5C text, 5E backdrop,
//! 60 rectangles, 88 bitmap and 8E inhibit and coverage \[1].
//!
//! ## Behaviour and quirks
//! 1. BG0/1 use a truncated 20-bit reciprocal. BG2/3 may use their
//!    tables for horizontal windows instead of row scroll/select \[1].
//! 2. A 16 × 16 name shares palette and code bits. Opaque pen zero
//!    requires both permissions. Tiles visit bytes 0,2,1,3. Text
//!    starts on the high nibble and four-bit bitmap on the low \[2].
//! 3. Global flip affects the line index even on the backdrop \[1].
//!
//! ## Known unknowns
//! - U-5730 covers centre precision, windows and latch positions.
//!
//! ## References
//! Single-source, docs/research/system32/README.md:277-339.
//! - \[1] MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   src/mame/sega/segas32_v.cpp:33-69,530-555,661-736,793-902,
//!   1023-1104,1154-1240,1282-1321.
//! - \[2] Same revision, src/mame/sega/segas32.cpp:2227-2247,
//!   segas32_v.cpp:141-148,812-829,936-945,1095-1104.

mod mixer;
mod objects;
mod reach;
mod span;

use crate::state::ram;
use core::ops::Range;
use top_state::{MemBlock, Pod};

pub use reach::Reach;

pub const WIDTH: usize = 416;
pub const HEIGHT: usize = 224;
/// Registers in video RAM.
pub const REG: usize = 0x1_ff00;

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn signed(value: u16, bits: u32) -> i32 {
    (i32::from(value) << (32 - bits)) >> (32 - bits)
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Control {
    #[id(1)]
    pub mixer: [u8; 128],
    #[id(2)]
    pub ports: [u8; 8],
    #[id(3)]
    latched: [u8; 8],
    #[id(4)]
    front: bool,
    #[id(5)]
    skip: bool,
}

impl Control {
    const POWER: Self = Self {
        mixer: [0; 128],
        ports: [0; 8],
        latched: [0; 8],
        front: false,
        skip: false,
    };

    fn mix(&self, offset: usize) -> u16 {
        word(&self.mixer, offset)
    }
}

pub(super) struct Video {
    pub ram: MemBlock,
    pub list: MemBlock,
    pub palette: MemBlock,
    pub buffers: [MemBlock; 2],
    pub frame: MemBlock,
    pub control: Control,
    /// Dots of this field already in `frame`. Equals the visible part of
    /// the beam position at every public cut, so it is not saved.
    drawn: usize,
}

impl Video {
    pub fn new() -> Self {
        let mut video = Self {
            ram: ram(2, 1, 0x2_0000),
            list: ram(2, 2, 0x2_0000),
            palette: ram(2, 3, 0x8000),
            buffers: [ram(2, 4, WIDTH * HEIGHT * 3), ram(2, 5, WIDTH * HEIGHT * 3)],
            frame: ram(2, 6, WIDTH * HEIGHT * 3),
            control: Control::POWER,
            drawn: 0,
        };
        video.reset();
        video
    }

    pub fn reset(&mut self) {
        self.control = Control::POWER;
        assert!(self.ram.set(REG + 1, 0x80));
        for buffer in &mut self.buffers {
            assert!(buffer.fill(0, buffer.len(), 0xff));
        }
    }

    fn reg(&self, offset: usize) -> u16 {
        word(self.ram.bytes(), REG + offset)
    }

    pub fn width(&self) -> u16 {
        if self.reg(0) & 0x8000 != 0 { 416 } else { 320 }
    }

    /// Start of the 2 KiB with the row tables.
    fn tables(&self) -> usize {
        usize::from(self.reg(4) >> 10) * 0x800
    }

    fn table(&self, n: usize, y: usize) -> (u16, u16) {
        let base = self.tables() + (n - 2) * 512 + y * 2;
        (
            word(self.ram.bytes(), base),
            word(self.ram.bytes(), base + 1024),
        )
    }

    /// Columns of one rectangle on a line, none when the line misses it.
    fn columns(&self, index: usize, y: usize) -> Range<usize> {
        if (2..4).contains(&index) && self.reg(4) & (4 << index) != 0 {
            let (l, r) = self.table(index, y);
            if l == 0xffff || r == 0xffff {
                return 0..0;
            }
            return usize::from(l & 511)..usize::from(r & 511) + 1;
        }
        let base = 0x60 + index * 8;
        let edge = |i, mask| usize::from(self.reg(base + i) & mask);
        if (edge(2, 255)..=edge(6, 255)).contains(&y) {
            edge(0, 511)..edge(4, 511) + 1
        } else {
            0..0
        }
    }

    /// Rectangles that gate a plane and whether it shows outside them.
    fn gate(&self, n: usize) -> Option<(u16, bool)> {
        let flags = self.reg(2);
        let selected = if n == 4 {
            16
        } else {
            (self.reg(6) >> (n * 4)) & 15
        };
        (flags & (0x800 << n) != 0).then_some((selected, flags & (64 << n) != 0))
    }

    fn window(&self, n: usize, x: usize, y: usize) -> bool {
        self.gate(n).is_none_or(|(selected, outside)| {
            let inside =
                (0..5).any(|i| selected & (1 << i) != 0 && self.columns(i, y).contains(&x));
            inside != outside
        })
    }

    /// Source position with 20 fraction bits, before wrapping.
    fn zoom(&self, n: usize, axis: usize, position: usize) -> i64 {
        let scale_axis = if self.reg(0) & 0x4000 != 0 { axis } else { 0 };
        let scale = i64::from((self.reg(0x50 + 4 * n + 2 * scale_axis) & 4095).max(128));
        let centre = signed(
            self.reg(0x30 + n * 4 + axis * 2),
            if scale == 512 { 9 } else { 10 },
        );
        let at = 0x10 + 8 * n + 4 * axis;
        let origin =
            (i64::from(self.reg(at + 2)) << 20) | (i64::from(self.reg(at) & (0xff00 << axis)) << 4);
        let distance = i64::try_from(position).unwrap_or_default() - i64::from(centre);
        origin + distance * ((512 << 20) / scale)
    }

    /// Source column with 20 fraction bits, before wrapping, and source line.
    fn place(&self, n: usize, mut x: usize, mut y: usize) -> (i64, usize) {
        let mode = self.reg(0);
        if mode & (1 << n) != 0 {
            x = usize::from(self.width()) - 1 - x;
            if mode & 256 == 0 {
                y = HEIGHT - 1 - y;
            }
        }
        if n < 2 {
            let line = (self.zoom(n, 1, y) >> 20) & 511;
            return (
                self.zoom(n, 0, x),
                usize::try_from(line).unwrap_or_default(),
            );
        }
        let flags = self.reg(4) >> (n - 2);
        if flags & 16 == 0 {
            let (dx, row) = self.table(n, y);
            if flags & 1 != 0 {
                x += usize::from(dx & 1023);
            }
            if flags & 4 != 0 {
                y = usize::from(row & 511);
            }
        }
        x += 1024 + usize::from(self.reg(0x12 + n * 8)) - usize::from(self.reg(0x30 + n * 4) & 511);
        y += usize::from(self.reg(0x16 + n * 8));
        (i64::try_from(x).unwrap_or_default() << 20, y & 511)
    }

    fn scroll(&self, n: usize, x: usize, y: usize) -> (usize, usize) {
        let (at, line) = self.place(n, x, y);
        (span::column(at), line)
    }

    fn shown(&self, n: usize) -> bool {
        self.reg(2) & (1 << n) == 0
            && self.reg(0x8e) & (2 << n) == 0
            && (n < 2 || self.reg(0) & (0x400 << n) == 0)
    }

    /// Start of the 1 KiB of names in one quarter of a plane.
    fn page(&self, n: usize, quadrant: usize) -> usize {
        usize::from(self.ram.bytes()[REG + 0x40 + 4 * n + quadrant] & 127) * 1024
    }

    /// Name under a source position and the address of its tile row.
    fn cell(&self, bank: u8, n: usize, x: usize, y: usize) -> (u16, usize) {
        let quadrant = (x >> 9) + (y >> 8) * 2;
        let at = self.page(n, quadrant) + ((y >> 4) & 15) * 64 + ((x >> 4) & 31) * 2;
        let name = word(self.ram.bytes(), at);
        let code = usize::from(name & 0x1fff)
            | (usize::from(self.reg(0) & 1024) << 3)
            | (usize::from(bank & 1) << 14);
        let sy = (y & 15) ^ if name & 0x8000 == 0 { 0 } else { 15 };
        (name, code * 128 + sy * 8)
    }

    fn solid(&self, n: usize, name: u16) -> bool {
        name & 0x2000 != 0 && self.reg(0x8e) & (256 << n) != 0
    }

    fn background(&self, tiles: &[u8], bank: u8, n: usize, x: usize, y: usize) -> Option<u16> {
        if !self.shown(n) || !self.window(n, x, y) {
            return None;
        }
        let (x, y) = self.scroll(n, x, y);
        let (name, row) = self.cell(bank, n, x, y);
        let sx = (x & 15) ^ if name & 0x4000 == 0 { 0 } else { 15 };
        let index = row + (sx & 8) / 2 + [0, 2, 1, 3][(sx >> 1) & 3];
        let packed = tiles[index % tiles.len()];
        let pen = u16::from(packed >> ((1 - (sx & 1)) * 4) & 15);
        (self.solid(n, name) || pen != 0).then_some((name & 0x1ff0) | pen)
    }

    fn text_shown(&self) -> bool {
        self.reg(2) & 16 == 0 && self.reg(0x8e) & 1 == 0
    }

    /// Start of the 4 KiB of text names and of the 16 KiB of characters.
    fn text_memory(&self) -> (usize, usize) {
        let select = usize::from(self.reg(0x5c));
        ((select >> 4 & 31) * 4096, (select & 7) * 16384)
    }

    /// Text name under a dot and the address of its character row.
    fn glyph(&self, x: usize, y: usize) -> (u16, usize) {
        let (names, characters) = self.text_memory();
        let name = word(self.ram.bytes(), names + (y / 8) * 128 + (x / 8) * 2);
        (
            name,
            characters + usize::from(name & 511) * 32 + (y & 7) * 4,
        )
    }

    fn text(&self, x: usize, y: usize) -> Option<u16> {
        if !self.text_shown() {
            return None;
        }
        let (name, row) = self.glyph(x, y);
        let pen = self.ram.bytes()[row + (x & 7) / 2] >> ((1 - (x & 1)) * 4) & 15;
        (pen != 0).then_some(((name >> 9) << 4) | u16::from(pen))
    }

    fn bitmap_shown(&self) -> bool {
        (self.reg(2) | self.reg(0x8e)) & 32 == 0
    }

    fn bitmap(&self, x: usize, y: usize) -> Option<u16> {
        if !self.bitmap_shown() || !self.window(4, x, y) {
            return None;
        }
        self.bitmap_pen(x, y)
    }

    fn bitmap_pen(&self, x: usize, y: usize) -> Option<u16> {
        let x = (x + usize::from(self.reg(0x88))) & 511;
        let y = y + usize::from(self.reg(0x8a));
        let (pen, mask) = if self.reg(0) & 0x800 == 0 {
            (
                self.ram.bytes()[(y & 511) * 256 + x / 2] >> ((x & 1) * 4) & 15,
                15,
            )
        } else {
            (self.ram.bytes()[(y & 255) * 512 + x], 255)
        };
        (pen != 0).then_some((self.reg(0x8c) << 4 & 0x1fff & !mask) | u16::from(pen))
    }

    fn backdrop(&self, y: usize) -> u16 {
        let value = self.reg(0x5e);
        let line = if value & 0x8000 != 0 {
            value.wrapping_add(u16::try_from(y).unwrap_or_default()) & 511
        } else {
            0
        };
        (value & 0x1e00) | line
    }

    fn pixel(&self, tiles: &[u8], bank: u8, x: usize, y: usize) -> [u8; 3] {
        let object = self.object(x, y);
        let (x, y) = if self.reg(0) & 512 == 0 {
            (x, y)
        } else {
            (usize::from(self.width()) - 1 - x, HEIGHT - 1 - y)
        };
        let planes = core::array::from_fn(|i| match i {
            0 => self.text(x, y),
            5 => self.bitmap(x, y),
            _ => self.background(tiles, bank, i - 1, x, y),
        });
        self.compose(planes, self.backdrop(y), object)
    }

    pub fn dot(&mut self, tiles: &[u8], display: bool, bank: u8, x: usize, y: usize) {
        let rgb = if display && x < usize::from(self.width()) {
            self.pixel(tiles, bank, x, y)
        } else {
            [0; 3]
        };
        assert!(self.frame.write((y * WIDTH + x) * 3, &rgb));
    }
}

#[cfg(test)]
mod tests;

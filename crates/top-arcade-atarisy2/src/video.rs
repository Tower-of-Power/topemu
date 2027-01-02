// SPDX-License-Identifier: MPL-2.0
//! Playfield, motion objects, alphanumerics and palette, composed one line
//! at a time (lib.rs, "Video").

use alloc::{boxed::Box, vec::Vec};

use top_state::{MemBlock, Pod};

use crate::{
    HEIGHT, WIDTH,
    bus::{store, word},
    state::ram,
};

/// The bit of the vertical scroll register that makes a value wait for the
/// top of the picture.
const AT_TOP: u16 = 0x10;
const LINK: u16 = 0xff;
/// An object pixel with no object in it.
const CLEAR: u8 = 0x0f;
const CELLS: usize = 65;

/// The scroll registers and the progress of the beam.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Control {
    #[id(1)]
    x_scroll: u16,
    #[id(2)]
    y_scroll: u16,
    /// Playfield line on line 0 of the picture.
    #[id(3)]
    pub(crate) offset: u16,
    /// Lines of this field that are finished.
    #[id(4)]
    pub(crate) drawn: u16,
}

impl Control {
    const POWER_ON: Self = Self {
        x_scroll: 0,
        y_scroll: 0,
        offset: 0,
        drawn: 0,
    };

    /// `line` is where the last event before the cut left the beam.
    pub(crate) fn valid(self, line: u16) -> bool {
        let drawn = usize::from(self.drawn);
        let line = usize::from(line);
        self.offset < 512
            && if line < HEIGHT {
                drawn <= line + 1
            } else {
                drawn == HEIGHT
            }
    }
}

/// An entry of the list, decoded.
#[derive(Clone, Copy)]
struct Object {
    top: u16,
    lines: u16,
    x: u16,
    code: usize,
    flip: bool,
    /// Priority in bits 7–6, color set in 5–4.
    tags: u8,
}

/// Picture ROMs, with the leftmost pixel of a row in the lowest bits.
struct Graphics {
    tiles: Box<[u32]>,
    sprites: Box<[u64]>,
    characters: Box<[u32]>,
}

pub(crate) struct Video {
    pub control: Control,
    pub palette: MemBlock,
    pub characters: MemBlock,
    pub objects: MemBlock,
    pub playfield: MemBlock,
    /// Palette words of the picture.
    pub frame: MemBlock,
    graphics: Graphics,
    list: Vec<Object>,
    list_is_old: bool,
}

/// Four pixels from two bytes. Each nibble is one plane, the highest first.
fn pixels(high: u8, low: u8) -> u16 {
    (0..4).fold(0, |row, x| {
        let plane = |byte: u8, shift: u8| u16::from(byte >> (shift - x) & 1);
        let pen = plane(high, 7) << 3 | plane(high, 3) << 2 | plane(low, 7) << 1 | plane(low, 3);
        row | pen << (4 * x)
    })
}

fn tile_rows(rom: &[u8]) -> Box<[u32]> {
    let (high, low) = rom.split_at(rom.len() / 2);
    high.chunks_exact(2)
        .zip(low.chunks_exact(2))
        .map(|(h, l)| u32::from(pixels(h[0], l[0])) | u32::from(pixels(h[1], l[1])) << 16)
        .collect()
}

fn sprite_rows(rom: &[u8]) -> Box<[u64]> {
    let (high, low) = rom.split_at(rom.len() / 2);
    high.chunks_exact(4)
        .zip(low.chunks_exact(4))
        .map(|(h, l)| {
            (0..4).fold(0, |row, i| {
                row | u64::from(pixels(!h[i], !l[i])) << (16 * i)
            })
        })
        .collect()
}

fn character_rows(rom: &[u8]) -> Box<[u32]> {
    rom.chunks_exact(2)
        .map(|row| u32::from(pixels(0, row[0])) | u32::from(pixels(0, row[1])) << 16)
        .collect()
}

/// Follows the links from entry 0 to the first entry seen before.
fn walk(memory: &[u8], list: &mut Vec<Object>) {
    list.clear();
    let mut seen = [false; 256];
    let mut entry = 0;
    let mut before = 0_u16;
    while !seen[entry] {
        seen[entry] = true;
        let [first, second, third, fourth] = [0, 1, 2, 3].map(|i| word(memory, entry * 4 + i));
        let lines = ((second >> 11 & 7) + 1) * 16;
        let x = if second & 0x8000 != 0 {
            before.wrapping_add(16) & 0x3ff
        } else {
            third >> 6
        };
        before = x;
        list.push(Object {
            top: 0_u16.wrapping_sub(first >> 6).wrapping_sub(lines) & 0x1ff,
            lines,
            x,
            code: usize::from(first & 7) << 11 | usize::from(second & 0x7ff),
            flip: second & 0x4000 != 0,
            tags: (fourth >> 8 & 0xf0).to_le_bytes()[0],
        });
        entry = usize::from(fourth >> 3 & LINK);
    }
}

impl Video {
    pub(crate) fn new(tiles: &[u8], sprites: &[u8], characters: &[u8]) -> Self {
        Self {
            control: Control::POWER_ON,
            palette: ram(1, 2, 0x200),
            characters: ram(1, 3, 0x1800),
            objects: ram(1, 4, 0x800),
            playfield: ram(1, 5, 0x4000),
            frame: ram(1, 6, WIDTH * HEIGHT * 2),
            graphics: Graphics {
                tiles: tile_rows(tiles),
                sprites: sprite_rows(sprites),
                characters: character_rows(characters),
            },
            list: Vec::with_capacity(256),
            list_is_old: true,
        }
    }

    /// The object memory changed behind the decoded list.
    pub(crate) fn restored(&mut self) {
        self.list_is_old = true;
    }

    pub(crate) fn begin_line(&mut self, line: u16) {
        if line == 0 {
            self.control.drawn = 0;
            if self.control.y_scroll & AT_TOP != 0 {
                self.control.offset = self.control.y_scroll >> 6 & 0x1ff;
            }
        } else if usize::from(line) == HEIGHT {
            self.finish(line);
        }
    }

    /// Draws every line up to this one. A change then shows from the next.
    fn finish(&mut self, line: u16) {
        while self.control.drawn <= line && usize::from(self.control.drawn) < HEIGHT {
            self.draw(usize::from(self.control.drawn));
            self.control.drawn += 1;
        }
    }

    pub(crate) fn set_color(&mut self, line: u16, address: u16, data: u16, lanes: u16) {
        self.finish(line);
        store(&mut self.palette, usize::from(address & 0x1ff), data, lanes);
    }

    pub(crate) fn set_character(&mut self, line: u16, at: usize, data: u16, lanes: u16) {
        self.finish(line);
        store(&mut self.characters, at, data, lanes);
    }

    pub(crate) fn set_object(&mut self, line: u16, at: usize, data: u16, lanes: u16) {
        self.finish(line);
        store(&mut self.objects, at, data, lanes);
        self.list_is_old = true;
    }

    pub(crate) fn set_playfield(&mut self, line: u16, at: usize, data: u16, lanes: u16) {
        self.finish(line);
        store(&mut self.playfield, at, data, lanes);
    }

    pub(crate) fn set_x_scroll(&mut self, line: u16, data: u16, lanes: u16) {
        self.finish(line);
        let scroll = &mut self.control.x_scroll;
        *scroll = crate::bus::merge(*scroll, data, lanes);
    }

    pub(crate) fn set_y_scroll(&mut self, line: u16, data: u16, lanes: u16) {
        self.finish(line);
        let scroll = crate::bus::merge(self.control.y_scroll, data, lanes);
        self.control.y_scroll = scroll;
        if scroll & AT_TOP == 0 {
            self.control.offset = (scroll >> 6).wrapping_sub(line) & 0x1ff;
        }
    }

    fn draw(&mut self, line: usize) {
        if core::mem::take(&mut self.list_is_old) {
            walk(self.objects.bytes(), &mut self.list);
        }
        let mut pens = [0; CELLS * 8];
        let mut priorities = [0; CELLS];
        let fine = usize::from(self.control.x_scroll >> 6 & 7);
        self.draw_playfield(line, &mut pens, &mut priorities);
        let mut objects = [CLEAR; WIDTH];
        if self.draw_objects(line, &mut objects) {
            for (x, &object) in objects.iter().enumerate() {
                let at = x + fine;
                let covered = ((object >> 6) + priorities[at / 8]) & 2 != 0 && pens[at] & 8 != 0;
                if object & 0x0f != CLEAR && !covered {
                    pens[at] = object & 0x3f;
                }
            }
        }
        let pens = &mut pens[fine..fine + WIDTH];
        self.draw_characters(line, pens);
        let palette = self.palette.bytes();
        let colors: [[u8; 2]; 256] = core::array::from_fn(|i| [palette[i * 2], palette[i * 2 + 1]]);
        let written = self.frame.update(line * WIDTH * 2, WIDTH * 2, |picture| {
            for (dot, &pen) in picture.chunks_exact_mut(2).zip(pens.iter()) {
                let [low, high] = colors[usize::from(pen)];
                dot[0] = low;
                dot[1] = high;
            }
        });
        assert!(written);
    }

    fn draw_playfield(
        &self,
        line: usize,
        pens: &mut [u8; CELLS * 8],
        priorities: &mut [u8; CELLS],
    ) {
        let control = &self.control;
        let y = (line + usize::from(control.offset)) & 0x1ff;
        let left = usize::from(control.x_scroll >> 9);
        let map = &self.playfield.bytes()[y / 8 * 256..][..256];
        let banks = [control.x_scroll, control.y_scroll].map(|bank| usize::from(bank & 15) << 10);
        let mask = self.graphics.tiles.len() - 1;
        for (i, (cell, priority)) in pens.chunks_exact_mut(8).zip(priorities).enumerate() {
            let tile = word(map, (left + i) & 127);
            let code = banks[usize::from(tile >> 10 & 1)] | usize::from(tile & 0x3ff);
            let row = self.graphics.tiles[(code * 8 + y % 8) & mask].to_le_bytes();
            let set = 0x80 | (tile >> 11 & 7).to_le_bytes()[0] << 4;
            *priority = (!tile >> 14).to_le_bytes()[0];
            for (pair, byte) in cell.chunks_exact_mut(2).zip(row) {
                pair[0] = set | byte & 15;
                pair[1] = set | byte >> 4;
            }
        }
    }

    /// A later object covers an earlier one. Tells whether there is any.
    fn draw_objects(&self, line: usize, picture: &mut [u8; WIDTH]) -> bool {
        let mut any = false;
        let mask = self.graphics.sprites.len() - 1;
        for object in &self.list {
            let y = line.wrapping_sub(usize::from(object.top)) & 0x1ff;
            let hidden = (WIDTH..1009).contains(&usize::from(object.x));
            if y >= usize::from(object.lines) || hidden {
                continue;
            }
            any = true;
            let row = self.graphics.sprites[(object.code * 16 + y) & mask];
            for i in 0..16 {
                let pen = (row >> (4 * i)).to_le_bytes()[0] & 15;
                let across = if object.flip { 15 - i } else { i };
                let x = (usize::from(object.x) + across) & 0x3ff;
                if pen != CLEAR && x < WIDTH {
                    picture[x] = object.tags | pen;
                }
            }
        }
        any
    }

    fn draw_characters(&self, line: usize, pens: &mut [u8]) {
        let map = &self.characters.bytes()[line / 8 * 128..][..128];
        let mask = self.graphics.characters.len() - 1;
        for (i, cell) in pens.chunks_exact_mut(8).enumerate() {
            let character = word(map, i);
            let code = usize::from(character & 0x3ff);
            let row = self.graphics.characters[(code * 8 + line % 8) & mask];
            if row == 0 {
                continue;
            }
            let set = 64 + (character >> 13).to_le_bytes()[0] * 4;
            for (x, dot) in cell.iter_mut().enumerate() {
                let pen = (row >> (4 * x)).to_le_bytes()[0] & 3;
                if pen != 0 {
                    *dot = set + pen;
                }
            }
        }
    }
}

/// Level of each color step, for each intensity.
static LEVELS: [[u8; 16]; 16] = {
    const RESISTORS: [usize; 4] = [9, 17, 37, 78];
    let mut levels = [[0; 16]; 16];
    let mut intensity = 1;
    while intensity < 16 {
        let mut sum = 115;
        let mut bit = 0;
        while bit < 4 {
            sum += RESISTORS[bit] * (intensity >> bit & 1);
            bit += 1;
        }
        let mut code = 0;
        while code < 16 {
            let step = match code {
                0 => 0,
                1..=11 => code + 2,
                12 | 13 => 14,
                _ => 15,
            };
            levels[intensity][code] = ((step * sum) >> 4).to_le_bytes()[0];
            code += 1;
        }
        intensity += 1;
    }
    levels
};

/// Red, green and blue levels of a palette word (U-6546).
#[must_use]
#[inline]
pub fn color(word: u16) -> [u8; 3] {
    let levels = &LEVELS[usize::from(word & 15)];
    [12, 8, 4].map(|shift| levels[usize::from(word >> shift & 15)])
}

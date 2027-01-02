// SPDX-License-Identifier: MPL-2.0
//! PS6807 of the PS4 board: memory, object list and the pictures of its two
//! heads. Head 0 is the left monitor, see `board`.
//!
//! # Overview
//! Both heads show objects over one colour. There are no backgrounds, no
//! zoom and no blending. One list, one palette and one set of graphics ROMs
//! serve both. An entry of the list names the head. Single-source \[1].
//!
//! # Register map
//! ```text
//! V+0000-37FF  descriptors of 8 bytes. The list starts at 2C04
//! V+3FE8       31 and 23 turn the picture of head 0 and head 1
//! V+3FEC       12-0 page of 8 KiB of the graphics window
//! V+3FF0       7-0 attenuation of head 0
//! V+3FF4       colour behind the objects of head 0, RGBx
//! V+3FF8       7-0 attenuation of head 1
//! V+3FFC       colour behind the objects of head 1, RGBx
//! V+4000-5FFF  2,048 colours, RGBx
//! V+6000-7FFF  graphics window
//!
//! list entry   15 skip, 14 last, 13 head, 9-0 descriptor
//! descriptor   31-28 rows - 1, 25-16 Y, 15-12 columns - 1, 9-0 X
//!              31 flip Y, 30 flip X, 29-24 palette, 18-0 tile
//! ```
//! V+3FE0 and V+3FE4 are the EEPROM and the interrupt control, see `map`.
//! Single-source \[1].
//!
//! # Behaviour and quirks
//! 1. A last entry ends the list for both heads, also when it is skipped or
//!    belongs to the other head. The list cannot pass V+37FF. The two
//!    halfwords before it do nothing here (U-6513).
//! 2. Coordinates are signed. Tiles of 16 by 16 with eight bits per pixel
//!    follow each other across and then down. A flip turns the whole
//!    rectangle.
//! 3. Pen 0 is transparent. A later entry covers an earlier one.
//! 4. A palette starts every 32 colours. An index past 2,047 wraps (model,
//!    U-6514).
//! 5. The attenuation scales a colour by (127 - n) / 127, cut to a whole
//!    number, and is black from 7F on. The colour behind the objects stays
//!    (model, U-6514).
//! 6. A turned head shows its last line first and its last dot first.
//! 7. At vertical blank the chip takes the descriptors and the list.
//!    Everything else is read live, as in `video` (model, U-6504).
//! 8. A page or a tile beyond the fitted graphics ROMs reads 0.
//! 9. Both beams are at the same dot (model, U-6500).
//!
//! # Known unknowns
//! U-6504 capture, U-6505 pages, U-6513 list, U-6514 colours and U-6534 the
//! side of each head.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §4 and its source keys.

use crate::{
    bus::{load, store},
    lines::Lines,
    picture::{VideoCounters, WIDTH, pens, signed},
};
use alloc::vec::Vec;
use core::ops::Range;
use top_state::{MemBlock, MemClass, MemId};

/// Bytes of the descriptors and the list.
const OBJECTS: usize = 0x3800;
const LIST: Range<usize> = 0x2c04..OBJECTS;
const SIZES: [usize; 3] = [OBJECTS, 0x18, 0x2000];
const CONTROL: usize = 1;
const COLOURS: usize = 2;
/// Offsets in the control block, which starts at V+3FE8.
const TURN: usize = 0;
const PAGE: usize = 4;
const ATTENUATION: usize = 8;
const BEHIND: usize = 0x0c;
/// Bytes between the registers of the heads.
const HEAD: usize = 8;
const PAGE_LEN: usize = 0x2000;
const TILES: u32 = 0x7_ffff;
/// Marks a dot that an object covers.
const COVERED: u16 = 0x8000;

/// An object of one head.
#[derive(Clone, Copy)]
struct Object {
    x: i32,
    y: i32,
    /// Size in dots.
    extent: [i32; 2],
    flip: [bool; 2],
    tile: u32,
    /// First colour.
    palette: u16,
}

impl Object {
    fn read(captured: &[u8], entry: u32) -> Self {
        let at = (entry & 0x3ff) as usize * 8;
        let [place, look] = [0, 4].map(|long| load(captured, at + long, 4));
        let size = |tiles: u32| signed((tiles & 15) + 1) * 16;
        Self {
            x: signed(place),
            y: signed(place >> 16),
            extent: [size(place >> 12), size(place >> 28)],
            flip: [look >> 30 & 1 != 0, look >> 31 != 0],
            tile: look & TILES,
            palette: u16::from((look >> 24).to_le_bytes()[0] & 0x3f) * 32,
        }
    }

    /// Visible lines that it covers.
    fn lines(&self, height: usize) -> Range<usize> {
        let clip = |line: i32| usize::try_from(line).unwrap_or(0).min(height);
        clip(self.y)..clip(self.y + self.extent[1])
    }

    /// Dot of the tiles under dot `at` of the rectangle.
    fn sample(&self, axis: usize, at: i32) -> u32 {
        let at = if self.flip[axis] {
            self.extent[axis] - 1 - at
        } else {
            at
        };
        at.unsigned_abs()
    }

    /// Cover dots of a line that start at `from`. Returns how many.
    fn draw(&self, graphics: &[u8], line: i32, from: i32, dots: &mut [u16]) -> Option<u64> {
        let end = from + i32::try_from(dots.len()).unwrap_or(0);
        let (left, right) = (self.x.max(from), end.min(self.x + self.extent[0]));
        if left >= right {
            return None;
        }
        let y = self.sample(1, line - self.y);
        let first = self.tile + y / 16 * (self.extent[0].unsigned_abs() / 16);
        let mut column = u32::MAX;
        let mut row = [0; 16];
        let mut covered = 0;
        let index = |x: i32| usize::try_from(x - from).unwrap_or(0);
        for (at, dot) in (left - self.x..).zip(&mut dots[index(left)..index(right)]) {
            let x = self.sample(0, at);
            if x / 16 != column {
                column = x / 16;
                row = pens(graphics, (first + column) & TILES, true, (y % 16) as usize);
            }
            let pen = row[(x % 16) as usize];
            if pen != 0 {
                *dot = (self.palette + u16::from(pen)) & 0x7ff | COVERED;
                covered += 1;
            }
        }
        Some(covered)
    }
}

/// Objects of one head.
struct Head {
    objects: Vec<Object>,
    lines: Lines,
}

/// Scale each component of a colour by `left` / 127.
fn attenuate(rgb: u32, left: u32) -> u32 {
    [0, 8, 16]
        .into_iter()
        .map(|shift| ((rgb >> shift & 0xff) * left / 127) << shift)
        .sum()
}

pub(crate) struct Paired {
    /// Objects, control and colours.
    memory: [MemBlock; 3],
    captured: MemBlock,
    /// Rows of 640 dots, red, green and blue. Head 0 is on the left.
    frame: MemBlock,
    heads: [Head; 2],
    /// Dots of this field that are final on each head.
    drawn: usize,
    /// The objects do not match the captured memory.
    stale: bool,
    counters: VideoCounters,
}

fn locate(offset: u32) -> Option<(usize, usize)> {
    let (block, base) = match offset {
        0..=0x37ff => (0, 0),
        0x3fe8..=0x3fff => (CONTROL, 0x3fe8),
        0x4000..=0x5fff => (COLOURS, 0x4000),
        _ => return None,
    };
    Some((block, (offset - base) as usize))
}

impl Paired {
    /// `height` counts the visible lines of a head.
    pub(crate) fn new(height: usize) -> Self {
        let block = |key, len| {
            let id = MemId {
                path: [3, 0, 0, 0],
                key,
            };
            MemBlock::new(id, MemClass::Volatile, len)
        };
        let head = || Head {
            objects: Vec::new(),
            lines: Lines::new(height),
        };
        Self {
            memory: [block(1, SIZES[0]), block(2, SIZES[1]), block(3, SIZES[2])],
            captured: block(4, OBJECTS),
            frame: block(5, 2 * WIDTH * height * 3),
            heads: [head(), head()],
            drawn: 0,
            stale: true,
            counters: VideoCounters::default(),
        }
    }

    pub(crate) fn banks(&self) -> &[u8] {
        self.memory[0].bytes()
    }

    pub(crate) fn captured(&self) -> &[u8] {
        self.captured.bytes()
    }

    pub(crate) fn frame(&self) -> &[u8] {
        self.frame.bytes()
    }

    pub(crate) const fn counters(&self) -> VideoCounters {
        self.counters
    }

    pub(crate) fn blocks(&self) -> impl Iterator<Item = &MemBlock> {
        self.memory.iter().chain([&self.captured, &self.frame])
    }

    pub(crate) fn blocks_mut(&mut self) -> impl Iterator<Item = &mut MemBlock> {
        let rest = [&mut self.captured, &mut self.frame];
        self.memory.iter_mut().chain(rest)
    }

    /// `None` when nothing answers at that offset.
    pub(crate) fn read(&self, offset: u32, width: u8) -> Option<u32> {
        let (block, index) = locate(offset)?;
        Some(load(self.memory[block].bytes(), index, width))
    }

    pub(crate) fn write(&mut self, offset: u32, width: u8, value: u32) -> bool {
        locate(offset).is_some_and(|(block, index)| {
            store(&mut self.memory[block], index, width, value);
            true
        })
    }

    /// Whether a write would change dots that are still to come.
    pub(crate) fn shows(&self, offset: u32, width: u8, value: u32) -> bool {
        locate(offset).is_some_and(|(block, index)| {
            let used = match block {
                CONTROL => !(PAGE..ATTENUATION).contains(&index),
                COLOURS => true,
                _ => false,
            };
            used && load(self.memory[block].bytes(), index, width) != value
        })
    }

    pub(crate) fn window(&self, graphics: &[u8], offset: u32, width: u8) -> u32 {
        let page = load(self.memory[CONTROL].bytes(), PAGE, 4) & 0x1fff;
        load(
            graphics,
            page as usize * PAGE_LEN + (offset as usize & (PAGE_LEN - 1)),
            width,
        )
    }

    /// Draw the first `passed` dots of both heads before a change.
    pub(crate) fn flush(&mut self, graphics: &[u8], passed: usize) {
        self.counters.flushes += u64::from(self.drawn < passed);
        self.draw(graphics, passed);
    }

    /// Bring both pictures to where their first `passed` dots are from the
    /// current field. The others are from the field before.
    pub(crate) fn draw(&mut self, graphics: &[u8], passed: usize) {
        let passed = passed.min(self.frame.len() / 6);
        if self.drawn >= passed {
            return;
        }
        if self.stale {
            self.sort();
        }
        while self.drawn < passed {
            let line = self.drawn / WIDTH;
            let start = line * WIDTH;
            let end = passed.min(start + WIDTH);
            for head in 0..2 {
                self.line(graphics, head, line, self.drawn - start..end - start);
            }
            self.drawn = end;
        }
    }

    /// The memories came from a saved state, with `passed` final dots.
    pub(crate) fn resume(&mut self, passed: usize) {
        self.drawn = passed;
        self.stale = true;
    }

    /// Entry to vertical blank: the field ends and the chip takes the
    /// objects of the next one.
    pub(crate) fn capture(&mut self, graphics: &[u8]) {
        self.draw(graphics, usize::MAX);
        let taken = self.captured.write(0, self.memory[0].bytes());
        debug_assert!(taken);
        self.drawn = 0;
        self.stale = true;
    }

    /// Read the list and find the objects of each line of both heads.
    fn sort(&mut self) {
        self.stale = false;
        self.counters.lists += 1;
        let captured = self.captured.bytes();
        for head in &mut self.heads {
            head.objects.clear();
        }
        for at in LIST.step_by(2) {
            let entry = load(captured, at, 2);
            if entry & 0x8000 == 0 {
                let head = (entry >> 13 & 1) as usize;
                self.heads[head].objects.push(Object::read(captured, entry));
            }
            if entry & 0x4000 != 0 {
                break;
            }
        }
        for Head { objects, lines } in &mut self.heads {
            let height = lines.height();
            lines.sort(objects.iter().map(|object| object.lines(height)));
        }
    }

    /// Draw some dots of a line of one head.
    fn line(&mut self, graphics: &[u8], head: usize, line: usize, dots: Range<usize>) {
        let [_, control, colours] = &self.memory;
        let control = |offset| load(control.bytes(), offset, 4);
        let turned = control(TURN) >> (31 - 8 * head) & 1 != 0;
        let left = 127 - (control(ATTENUATION + HEAD * head) & 0xff).min(127);
        let behind = control(BEHIND + HEAD * head) >> 8;
        let Head { objects, lines } = &self.heads[head];

        // The line and the dots of an upright picture.
        let (row, from) = if turned {
            (lines.height() - 1 - line, WIDTH - dots.end)
        } else {
            (line, dots.start)
        };
        let mut pixels = [0; WIDTH];
        let pixels = &mut pixels[..dots.len()];
        let [y, x] = [row, from].map(|at| i32::try_from(at).unwrap_or(0));
        for &order in lines.at(row) {
            let object = &objects[usize::from(order)];
            if let Some(covered) = object.draw(graphics, y, x, pixels) {
                self.counters.spans += 1;
                self.counters.covered += covered;
            }
        }
        self.counters.walks += 1;
        if turned {
            pixels.reverse();
        }
        let colour = |pixel: u16| {
            if pixel == 0 {
                return behind;
            }
            let rgb = load(colours.bytes(), usize::from(pixel & 0x7ff) * 4, 4) >> 8;
            if left == 127 {
                rgb
            } else {
                attenuate(rgb, left)
            }
        };
        let at = (2 * line + head) * WIDTH + dots.start;
        let written = self.frame.update(at * 3, dots.len() * 3, |bytes| {
            for (rgb, &pixel) in bytes.chunks_exact_mut(3).zip(&*pixels) {
                rgb.copy_from_slice(&colour(pixel).to_be_bytes()[1..]);
            }
        });
        debug_assert!(written);
    }
}

#[cfg(test)]
#[path = "paired_tests.rs"]
mod tests;

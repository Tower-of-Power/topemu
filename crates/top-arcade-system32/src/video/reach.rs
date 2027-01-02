// SPDX-License-Identifier: MPL-2.0
//! The part of video RAM that waiting dots of the beam can read.
//!
//! Only the lines of the beam read video RAM. The object pass reads the
//! sprite list, and the sound side has no path to either. The registers at
//! the top of the RAM select the pages, the characters, the tables and the
//! rows of the bitmap. They hold still while dots wait, because a write to
//! them draws those dots first. So they tell which bytes these dots read,
//! and a write to any other byte can come before the dots are drawn. See
//! the guard in `span.rs`.

use super::{HEIGHT, REG, Video, WIDTH};
use core::ops::Range;

/// Bytes of a block. Names and characters start on such a boundary.
const BLOCK: usize = 1024;

pub struct Reach {
    /// Blocks that a plane, a table or the registers use on any line.
    blocks: u128,
    bitmap: Option<Rows>,
}

/// Where the bitmap has its lines.
struct Rows {
    /// A row has `1 << shift` bytes.
    shift: u32,
    mask: usize,
    scroll: usize,
    flip: bool,
}

impl Rows {
    /// Beam line that shows a byte, if one does.
    fn line(&self, at: usize) -> Option<usize> {
        let y = (at >> self.shift).wrapping_sub(self.scroll) & self.mask;
        let last = (HEIGHT - 1).checked_sub(y)?;
        Some(if self.flip { last } else { y })
    }
}

impl Default for Reach {
    /// Every byte, until the registers are known.
    fn default() -> Self {
        Self {
            blocks: u128::MAX,
            bitmap: None,
        }
    }
}

impl Reach {
    /// Whether dots on these beam lines can read the byte.
    pub fn holds(&self, lines: &Range<usize>, at: usize) -> bool {
        if self.blocks >> (at / BLOCK) & 1 != 0 {
            return !lines.is_empty() || at >= REG;
        }
        let line = self.bitmap.as_ref().and_then(|rows| rows.line(at));
        line.is_some_and(|line| lines.contains(&line))
    }
}

impl Video {
    /// What the present registers let the beam read.
    pub fn reach(&self) -> Reach {
        let mut blocks = 0;
        let mut mark = |start: usize, bytes: usize| {
            for block in start / BLOCK..(start + bytes) / BLOCK {
                blocks |= 1_u128 << block;
            }
        };
        mark(REG / BLOCK * BLOCK, BLOCK);
        mark(self.tables(), 2048);
        for n in (0..4).filter(|&n| self.shown(n)) {
            for quadrant in 0..4 {
                mark(self.page(n, quadrant), 1024);
            }
        }
        if self.text_shown() {
            let (names, characters) = self.text_memory();
            mark(names, 4096);
            mark(characters, 16384);
        }
        let bitmap = self.bitmap_shown().then(|| {
            let (shift, mask) = if self.reg(0) & 0x800 == 0 {
                (8, 511)
            } else {
                (9, 255)
            };
            Rows {
                shift,
                mask,
                scroll: usize::from(self.reg(0x8a)),
                flip: self.reg(0) & 512 != 0,
            }
        });
        Reach { blocks, bitmap }
    }

    /// Beam lines with dots that still wait when the beam is at `beam`.
    pub fn waiting(&self, beam: usize) -> Range<usize> {
        self.drawn / WIDTH..beam.min(WIDTH * HEIGHT).div_ceil(WIDTH)
    }
}

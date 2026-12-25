// SPDX-License-Identifier: MPL-2.0
//! Read-out of video memory for the display (crate notes 23 to 25).

use crate::{
    gpu::Display,
    vram::{HEIGHT, VideoMemory, WIDTH},
};

/// Mode bits.
const MODE_240_OR_480: u8 = 1 << 2;
const MODE_24_BIT: u8 = 1 << 4;
const MODE_INTERLACE: u8 = 1 << 5;

/// A part of a 15-bit colour at the 24-bit output (note 25). U-4526 can
/// change this rule, and nothing else knows it.
#[must_use]
pub const fn widen(part: u8) -> u8 {
    part << 3
}

impl Display {
    /// Whether a field shows every second line of a picture of 480.
    #[must_use]
    pub const fn shows_half_the_lines(&self) -> bool {
        const BOTH: u8 = MODE_240_OR_480 | MODE_INTERLACE;
        self.mode & BOTH == BOTH
    }

    /// The line of video memory that row `row` of the picture shows
    /// (note 23).
    #[must_use]
    pub const fn memory_line(&self, row: u16, odd_field: bool) -> usize {
        let row = row as usize;
        let row = if self.shows_half_the_lines() {
            row * 2 + odd_field as usize
        } else {
            row
        };
        ((self.start >> 10 & 0x1ff) as usize + row) % HEIGHT
    }

    /// The first video clock of the shown range and its number of dots, for
    /// a dot of `clocks` video clocks (note 24).
    #[must_use]
    pub const fn range(&self, clocks: u32) -> (u32, u32) {
        let first = self.horizontal & 0xfff;
        let last = self.horizontal >> 12 & 0xfff;
        (first, (last.saturating_sub(first) / clocks + 2) & !3)
    }

    /// The colours of `count` dots of a line of video memory (note 25).
    pub fn colours<'a>(
        &self,
        memory: &'a VideoMemory,
        line: usize,
        count: usize,
    ) -> impl Iterator<Item = [u8; 3]> + 'a {
        let deep = self.mode & MODE_24_BIT != 0;
        // The lowest bit of the start address is ignored.
        let first = (self.start & 0x3fe) as usize;
        let half = move |at: usize| memory.get(line * WIDTH + (first + at) % WIDTH);
        (0..count).map(move |dot| {
            if deep {
                let at = dot * 3;
                let low = half(at / 2).to_le_bytes();
                let high = half(at / 2 + 1).to_le_bytes();
                if at % 2 == 0 {
                    [low[0], low[1], high[0]]
                } else {
                    [low[1], high[0], high[1]]
                }
            } else {
                let value = half(dot);
                [value, value >> 5, value >> 10].map(|part| widen(part as u8 & 0x1f))
            }
        })
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Read-out of video memory for the display (crate notes 23 to 25).

use crate::{
    gpu::Display,
    vram::{VideoMemory, WIDTH},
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

    /// The line of `memory` that row `row` of the picture shows (note 23).
    #[must_use]
    pub const fn memory_line<const ROWS: usize>(
        &self,
        _memory: &VideoMemory<ROWS>,
        row: u16,
        odd_field: bool,
    ) -> usize {
        let row = row as usize;
        let row = if self.shows_half_the_lines() {
            row * 2 + odd_field as usize
        } else {
            row
        };
        ((self.start >> 10) as usize + row) % ROWS
    }

    /// The first video clock of the shown range and its number of dots, for
    /// a dot of `clocks` video clocks (note 24).
    #[must_use]
    pub const fn range(&self, clocks: u32) -> (u32, u32) {
        let first = self.horizontal & 0xfff;
        let last = self.horizontal >> 12 & 0xfff;
        (first, (last.saturating_sub(first) / clocks + 2) & !3)
    }

    /// Writes the colours of the dots of a line of video memory, as many as
    /// `dots` holds (note 25). `code` makes the value to store.
    ///
    /// # Panics
    /// Panics if `line` is past the end of the memory.
    pub fn colours<T, const ROWS: usize>(
        &self,
        memory: &VideoMemory<ROWS>,
        line: usize,
        dots: &mut [T],
        code: impl Fn([u8; 3]) -> T,
    ) {
        const BYTES: usize = WIDTH * 2;
        let line = &memory.block().bytes()[line * BYTES..][..BYTES];
        // The lowest bit of the start address is ignored.
        let first = (self.start & 0x3fe) as usize * 2;
        if self.mode & MODE_24_BIT != 0 {
            let byte = |at: usize| line[at % BYTES];
            for (dot, at) in dots.iter_mut().zip((first..).step_by(3)) {
                *dot = code([byte(at), byte(at + 1), byte(at + 2)]);
            }
            return;
        }
        let show = |dots: &mut [T], pixels: &[u8]| {
            for (dot, pair) in dots.iter_mut().zip(pixels.chunks_exact(2)) {
                let value = u16::from_le_bytes([pair[0], pair[1]]);
                let part = |shift: u32| widen((value >> shift) as u8 & 0x1f);
                *dot = code([part(0), part(5), part(10)]);
            }
        };
        // After the last pixel of the line comes its first one.
        let (head, tail) = dots.split_at_mut(dots.len().min((BYTES - first) / 2));
        show(head, &line[first..]);
        for dots in tail.chunks_mut(WIDTH) {
            show(dots, line);
        }
    }
}

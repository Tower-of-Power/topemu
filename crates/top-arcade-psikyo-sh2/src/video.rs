// SPDX-License-Identifier: MPL-2.0
//! Memory of the PS6406B as the CPU sees it, the copy of the object banks
//! that the chip takes at vertical blank, and when the picture is drawn.
//!
//! # Register map
//! ```text
//! V+00000-0FFFF  32 banks of 2 KiB for objects and backgrounds
//! V+40000-44FFF  colours, RGBx
//! V+50000-501FF  256 zoom words
//! V+5FFE0-5FFFF  eight control longs. Low 12 bits of the fifth select
//!                the 128 KiB page of the graphics window
//! V+60000-7FFFF  graphics window, also at 04060000
//! ```
//! Single-source \[1].
//!
//! # Behaviour and quirks
//! 1. At vertical blank the chip takes the first 16 KiB, the object
//!    descriptors and the list. Everything else is read live (U-6504).
//! 2. Control registers read back what was written. Holes read 0.
//! 3. A page beyond the fitted graphics ROMs reads 0.
//! 4. A dot shows what the memories held when the beam passed it. Dots are
//!    drawn in one go at the next vertical blank, before a write that
//!    changes something they use, or at a cut of the caller. All orders give
//!    the same picture.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §§2, 3.

use crate::{
    bus::{load, store},
    picture::{Picture, Source, VideoCounters, WIDTH},
};
use top_state::{MemBlock, MemClass, MemId};

/// Bytes of the object banks that are copied at blank.
const OBJECTS: usize = 0x4000;
const SIZES: [usize; 4] = [0x1_0000, 0x5000, 0x200, 0x20];
const PAGE: usize = 0x2_0000;
const ZOOM: usize = 2;
const CONTROL: usize = 3;
/// Control longs that no dot depends on.
const HIDDEN: core::ops::Range<usize> = 0x0c..0x18;

pub(crate) struct Video {
    /// Banks, colours, zoom and control.
    memory: [MemBlock; 4],
    captured: MemBlock,
    /// Rows of 320 dots, red, green and blue.
    frame: MemBlock,
    picture: Picture,
}

fn source<'a>(memory: &'a [MemBlock; 4], captured: &'a MemBlock, graphics: &'a [u8]) -> Source<'a> {
    let [banks, colours, zoom, control] = memory;
    Source {
        banks: banks.bytes(),
        colours: colours.bytes(),
        zoom: zoom.bytes(),
        control: control.bytes(),
        captured: captured.bytes(),
        graphics,
    }
}

fn locate(offset: u32) -> Option<(usize, usize)> {
    let (block, base) = match offset {
        0..=0xffff => (0, 0),
        0x4_0000..=0x4_4fff => (1, 0x4_0000),
        0x5_0000..=0x5_01ff => (2, 0x5_0000),
        0x5_ffe0..=0x5_ffff => (CONTROL, 0x5_ffe0),
        _ => return None,
    };
    Some((block, (offset - base) as usize))
}

impl Video {
    /// `height` counts the visible lines.
    pub(crate) fn new(height: usize) -> Self {
        let block = |key, len| {
            let id = MemId {
                path: [3, 0, 0, 0],
                key,
            };
            MemBlock::new(id, MemClass::Volatile, len)
        };
        Self {
            memory: [
                block(1, SIZES[0]),
                block(2, SIZES[1]),
                block(3, SIZES[2]),
                block(4, SIZES[3]),
            ],
            captured: block(5, OBJECTS),
            frame: block(6, WIDTH * height * 3),
            picture: Picture::new(height),
        }
    }

    pub(crate) fn banks(&self) -> &[u8] {
        self.memory[0].bytes()
    }

    pub(crate) fn captured(&self) -> &[u8] {
        self.captured.bytes()
    }

    /// `None` when nothing answers at that offset.
    pub(crate) fn read(&self, offset: u32, width: u8) -> Option<u32> {
        let (block, index) = locate(offset)?;
        Some(load(self.memory[block].bytes(), index, width))
    }

    pub(crate) fn write(&mut self, offset: u32, width: u8, value: u32) -> bool {
        locate(offset).is_some_and(|(block, index)| {
            store(&mut self.memory[block], index, width, value);
            if block == ZOOM {
                self.picture.resort();
            }
            true
        })
    }

    /// Whether a write would change dots that are still to come.
    pub(crate) fn shows(&self, offset: u32, width: u8, value: u32) -> bool {
        let Some((block, index)) = locate(offset) else {
            return false;
        };
        if load(self.memory[block].bytes(), index, width) == value {
            return false;
        }
        match block {
            0 => {
                let used = source(&self.memory, &self.captured, &[]).banks_in_use();
                used >> (index / 0x800) & 1 != 0
            }
            CONTROL => !HIDDEN.contains(&index),
            _ => true,
        }
    }

    /// Draw the first `passed` dots of the field before a change.
    pub(crate) fn flush(&mut self, graphics: &[u8], passed: usize) {
        let source = source(&self.memory, &self.captured, graphics);
        self.picture.flush(&source, passed, &mut self.frame);
    }

    /// Bring the frame to where its first `passed` dots are from the current
    /// field. The others are from the field before.
    pub(crate) fn draw(&mut self, graphics: &[u8], passed: usize) {
        let source = source(&self.memory, &self.captured, graphics);
        self.picture.draw(&source, passed, &mut self.frame);
    }

    pub(crate) fn frame(&self) -> &[u8] {
        self.frame.bytes()
    }

    /// The memories came from a saved state.
    pub(crate) fn resume(&mut self, passed: usize) {
        self.picture.resume(passed);
    }

    pub(crate) fn blocks(&self) -> impl Iterator<Item = &MemBlock> {
        self.memory.iter().chain([&self.captured, &self.frame])
    }

    pub(crate) fn blocks_mut(&mut self) -> impl Iterator<Item = &mut MemBlock> {
        let rest = [&mut self.captured, &mut self.frame];
        self.memory.iter_mut().chain(rest)
    }

    pub(crate) const fn counters(&self) -> VideoCounters {
        self.picture.counters
    }

    pub(crate) fn window(&self, graphics: &[u8], offset: u32, width: u8) -> u32 {
        let page = load(self.memory[CONTROL].bytes(), 0x10, 4) & 0xfff;
        load(
            graphics,
            page as usize * PAGE + (offset as usize & (PAGE - 1)),
            width,
        )
    }

    /// Entry to vertical blank: the field ends and the chip takes the
    /// objects of the next one.
    pub(crate) fn capture(&mut self, graphics: &[u8]) {
        self.draw(graphics, usize::MAX);
        let taken = self.captured.write(0, &self.memory[0].bytes()[..OBJECTS]);
        debug_assert!(taken);
        self.picture.restart();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_range_ends_where_its_memory_ends() {
        let mut video = Video::new(8);
        for (first, last) in [
            (0, 0xfffc),
            (0x4_0000, 0x4_4ffc),
            (0x5_0000, 0x5_01fc),
            (0x5_ffe0, 0x5_fffc),
        ] {
            for offset in [first, last] {
                assert!(video.write(offset, 4, offset + 1));
                assert_eq!(video.read(offset, 4), Some(offset + 1));
                assert_eq!(video.read(offset + 2, 2), Some((offset + 1) & 0xffff));
            }
            assert!(!video.write(last + 4, 4, 1));
        }
        assert_eq!(video.read(0x4_5000, 1), None);
    }

    #[test]
    fn the_window_follows_its_page_and_ends_with_the_roms() {
        let mut video = Video::new(8);
        let mut graphics = alloc::vec![0; 2 * PAGE];
        graphics[PAGE + 2] = 0x5a;
        assert_eq!(video.window(&graphics, 2, 1), 0);
        assert!(video.write(0x5_fff0, 4, 0xffff_f001));
        assert_eq!(video.window(&graphics, 2, 1), 0x5a);
        assert!(video.write(0x5_fff0, 4, 2));
        assert_eq!(video.window(&graphics, 2, 1), 0);
    }

    #[test]
    fn only_a_change_of_something_in_use_shows() {
        let mut video = Video::new(8);
        // Fill bank 8, layer 0 with its parameters in bank 0A and its tiles
        // in bank 0C, both halves of a double height map.
        for (offset, value) in [
            (0x5_fffc, 0x0800_9000),
            (0x5_fff8, 0x0a00_0000),
            (0x57f0, 0x0000_000c),
        ] {
            assert!(video.write(offset, 4, value));
        }
        for (bank, used) in [
            (7, false),
            (8, true),
            (9, false),
            (10, true),
            (11, false),
            (12, true),
            (13, true),
            (14, false),
        ] {
            assert_eq!(video.shows(bank * 0x800 + 4, 4, 1), used, "{bank}");
            assert!(!video.shows(bank * 0x800 + 4, 4, 0));
        }
        // Line control can name any map.
        assert!(video.write(0x5_fff8, 1, 0x8a));
        assert!(video.shows(14 * 0x800, 2, 1));
        assert!(!video.shows(7 * 0x800, 2, 1));
        assert!(video.shows(0x4_0000, 4, 1));
        assert!(video.shows(0x5_0000, 2, 1));
        assert!(!video.shows(0x5_fff0, 4, 1));
        assert!(!video.shows(0x5_1000, 4, 1));
    }
}

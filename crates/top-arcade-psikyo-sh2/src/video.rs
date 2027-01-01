// SPDX-License-Identifier: MPL-2.0
//! Memory of the PS6406B as the CPU sees it, and the copy of the object
//! banks that the chip takes at vertical blank.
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
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §§2, 3.

use crate::bus::{load, store};
use top_state::{MemBlock, MemClass, MemId};

/// Bytes of the object banks that are copied at blank.
const OBJECTS: usize = 0x4000;
const SIZES: [usize; 4] = [0x1_0000, 0x5000, 0x200, 0x20];
const PAGE: usize = 0x2_0000;
const CONTROL: usize = 3;

pub(crate) struct Video {
    /// Banks, colours, zoom and control.
    memory: [MemBlock; 4],
    captured: MemBlock,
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
    pub(crate) fn new() -> Self {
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
            true
        })
    }

    pub(crate) fn window(&self, graphics: &[u8], offset: u32, width: u8) -> u32 {
        let page = load(self.memory[CONTROL].bytes(), 0x10, 4) & 0xfff;
        load(
            graphics,
            page as usize * PAGE + (offset as usize & (PAGE - 1)),
            width,
        )
    }

    pub(crate) fn capture(&mut self) {
        let taken = self.captured.write(0, &self.memory[0].bytes()[..OBJECTS]);
        debug_assert!(taken);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_range_ends_where_its_memory_ends() {
        let mut video = Video::new();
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
        let mut video = Video::new();
        let mut graphics = alloc::vec![0; 2 * PAGE];
        graphics[PAGE + 2] = 0x5a;
        assert_eq!(video.window(&graphics, 2, 1), 0);
        assert!(video.write(0x5_fff0, 4, 0xffff_f001));
        assert_eq!(video.window(&graphics, 2, 1), 0x5a);
        assert!(video.write(0x5_fff0, 4, 2));
        assert_eq!(video.window(&graphics, 2, 1), 0);
    }
}

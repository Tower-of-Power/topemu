// SPDX-License-Identifier: MPL-2.0
//! Texture and palette fetches, including their time (crate note 28).

use crate::{
    Depth, Texture, VideoMemory, WIDTH,
    vram::{PIXELS, index},
};
use top_state::pod_struct;

const EMPTY: u32 = u32::MAX;
const ENTRIES: usize = 256;
const WORDS: usize = 4;

/// Tags are video memory indices. The palette tag includes the depth.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Cache {
    tags: [u32; ENTRIES],
    lines: [[u16; WORDS]; ENTRIES],
    palette_tag: u32,
    colours: [u16; 256],
}

pod_struct!(Cache {
    1 => tags: [u32; ENTRIES], 2 => lines: [[u16; WORDS]; ENTRIES],
    3 => palette_tag: u32, 4 => colours: [u16; 256],
});

impl Cache {
    pub(crate) const COLD: Self = Self {
        tags: [EMPTY; ENTRIES],
        lines: [[0; WORDS]; ENTRIES],
        palette_tag: EMPTY,
        colours: [0; 256],
    };

    pub(crate) fn valid(&self) -> bool {
        self.tags
            .iter()
            .all(|&tag| tag == EMPTY || ((tag as usize) < PIXELS && tag % 4 == 0))
            && (self.palette_tag == EMPTY
                || ((self.palette_tag as usize) < 2 * PIXELS && self.palette_tag % 16 == 0))
    }

    pub(crate) fn flush_lines(&mut self) {
        self.tags.fill(EMPTY);
    }

    /// Load the palette once at primitive setup. Returns half clocks spent.
    pub(crate) fn select(&mut self, memory: &VideoMemory, texture: &Texture) -> u32 {
        let (x, y) = texture.palette;
        let base = index(x, y);
        let (tag, count) = match texture.depth {
            Depth::Four => (base, 16),
            Depth::Eight => (base + PIXELS, 256),
            Depth::Direct => return 0,
        };
        if self.palette_tag == tag as u32 {
            return 0;
        }
        self.palette_tag = tag as u32;
        for (i, colour) in self.colours[..count].iter_mut().enumerate() {
            *colour = memory.get(index(x + i as u32, y));
        }
        count as u32
    }

    /// Fetch from the cache block containing this windowed coordinate.
    /// Returns the colour and the half clocks spent on a miss.
    pub(crate) fn sample(
        &mut self,
        memory: &VideoMemory,
        texture: &Texture,
        u: u8,
        v: u8,
    ) -> (u16, u32) {
        let (pixels, stride) = match texture.depth {
            Depth::Four => (4, 4),
            Depth::Eight => (2, 4),
            Depth::Direct => (1, 8),
        };
        let (x, y) = texture.page;
        let at = index(x + u32::from(u) / pixels, y + u32::from(v));
        let column = at % WIDTH / WORDS;
        let row = at / WIDTH;
        let slot = (row * stride + column % stride) % ENTRIES;
        let base = at - at % WORDS;
        let miss = self.tags[slot] != base as u32;
        if miss {
            self.tags[slot] = base as u32;
            self.lines[slot] = core::array::from_fn(|i| memory.get(base + i));
        }
        let word = self.lines[slot][at % WORDS];
        let colour = match texture.depth {
            Depth::Four => self.colours[usize::from(word >> ((u % 4) * 4) & 15)],
            Depth::Eight => self.colours[usize::from(word >> ((u % 2) * 8) & 255)],
            Depth::Direct => word,
        };
        (colour, u32::from(miss) * 4)
    }
}

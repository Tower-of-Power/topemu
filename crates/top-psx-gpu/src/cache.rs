// SPDX-License-Identifier: MPL-2.0
//! Texture and palette fetches, including their time (crate note 28).

use crate::{
    Depth, Texture, VideoMemory, WIDTH,
    pixel::{LANES, Lanes},
    vram::index,
};
use core::array::from_fn;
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

    /// Whether every tag is a place in a memory of `ROWS` lines.
    pub(crate) fn valid<const ROWS: usize>(&self) -> bool {
        let pixels = WIDTH * ROWS;
        self.tags
            .iter()
            .all(|&tag| tag == EMPTY || ((tag as usize) < pixels && tag % 4 == 0))
            && (self.palette_tag == EMPTY
                || ((self.palette_tag as usize) < 2 * pixels && self.palette_tag % 16 == 0))
    }

    pub(crate) fn flush_lines(&mut self) {
        self.tags.fill(EMPTY);
    }

    /// Load the palette once at primitive setup. Returns half clocks spent.
    pub(crate) fn select<const ROWS: usize>(
        &mut self,
        memory: &VideoMemory<ROWS>,
        texture: &Texture,
    ) -> u32 {
        let (x, y) = texture.palette;
        let base = index::<ROWS>(x, y);
        let (tag, count) = match texture.depth {
            Depth::Four => (base, 16),
            Depth::Eight => (base + WIDTH * ROWS, 256),
            Depth::Direct => return 0,
        };
        if self.palette_tag == tag as u32 {
            return 0;
        }
        self.palette_tag = tag as u32;
        for (i, colour) in self.colours[..count].iter_mut().enumerate() {
            *colour = memory.get(index::<ROWS>(x + i as u32, y));
        }
        count as u32
    }

    /// Reads the texels at the windowed coordinates that `coordinates` gives,
    /// in order, for a group of pixels at a time. Returns the half clocks spent
    /// on misses.
    pub(crate) fn read<const ROWS: usize>(
        &mut self,
        memory: &VideoMemory<ROWS>,
        texture: &Texture,
        texels: &mut [u16],
        coordinates: impl FnMut() -> [Lanes; 2],
    ) -> u32 {
        match texture.depth {
            Depth::Four => self.read_as::<2, 4, ROWS>(
                memory,
                texture,
                texels,
                coordinates,
                |colours, word, u| colours[usize::from(word >> ((u % 4) * 4) & 15)],
            ),
            Depth::Eight => self.read_as::<1, 4, ROWS>(
                memory,
                texture,
                texels,
                coordinates,
                |colours, word, u| colours[usize::from(word >> ((u % 2) * 8) & 255)],
            ),
            Depth::Direct => {
                self.read_as::<0, 8, ROWS>(memory, texture, texels, coordinates, |_, word, _| word)
            }
        }
    }

    /// The same for texels of which `1 << SHIFT` share a word of video
    /// memory, in a cache with `STRIDE` entries for a line.
    fn read_as<const SHIFT: u32, const STRIDE: usize, const ROWS: usize>(
        &mut self,
        memory: &VideoMemory<ROWS>,
        texture: &Texture,
        texels: &mut [u16],
        mut coordinates: impl FnMut() -> [Lanes; 2],
        colour: impl Fn(&[u16; 256], u16, u16) -> u16,
    ) -> u32 {
        let (x, y) = texture.page;
        let mut work = 0;
        for texels in texels.chunks_mut(LANES) {
            let [u, v] = coordinates();
            let places: [u32; LANES] = from_fn(|i| {
                index::<ROWS>(x + u32::from(u[i] >> SHIFT), y + u32::from(v[i])) as u32
            });
            let slots: [u32; LANES] = from_fn(|i| {
                let (line, column) = (places[i] / WIDTH as u32, places[i] % WIDTH as u32);
                line * STRIDE as u32 + column / WORDS as u32 % STRIDE as u32
            });
            let places = places.iter().zip(&slots).zip(&u);
            for (texel, ((&at, &slot), &u)) in texels.iter_mut().zip(places) {
                let (at, slot) = (at as usize, slot as usize % ENTRIES);
                let base = at - at % WORDS;
                if self.tags[slot] != base as u32 {
                    self.tags[slot] = base as u32;
                    self.lines[slot] = from_fn(|i| memory.get(base + i));
                    work += 4;
                }
                *texel = colour(&self.colours, self.lines[slot][at % WORDS], u);
            }
        }
        work
    }
}

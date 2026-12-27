// SPDX-License-Identifier: MPL-2.0
//! One entry of the sprite index and its pixels \[1, section 7.4] (quirk 64).
//!
//! An entry has four words: X, Y, attributes and colour. Its pattern is always
//! 16 by 16 pixels, in sprite memory like the index and the colour tables.

use core::ops::Range;

use top_state::{MemBlock, Pod};

use super::{HALF, PATTERN};

/// Pixels of a pattern.
pub(super) const PIXELS: u16 = 256;
/// Coordinates have nine bits and wrap.
pub(super) const COORDINATE: u16 = 0x1ff;

/// Attributes. The low ten bits are the number of the pattern.
const ADD_OFFSETS: u16 = 0x8000;
const SWAP: u16 = 0x4000;
const FLIP_X: u16 = 0x2000;
const FLIP_Y: u16 = 0x1000;
const HALF_Y: u16 = 0x0800;
const HALF_X: u16 = 0x0400;

/// Bits of the colour word. The low twelve are the number of the colour table.
const TABLE: u16 = 0x8000;
const TRANSLUCENT: u16 = 0x4000;
const HIDE: u16 = 0x2000;

/// The entry that the engine draws, as it was when its time began.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Entry {
    /// Place of the top left pixel, with the offsets already added.
    #[id(1)]
    x: u16,
    #[id(2)]
    y: u16,
    #[id(3)]
    attributes: u16,
    #[id(4)]
    colour: u16,
}

/// What a saved state holds in the place of an entry when there is none.
impl Default for Entry {
    fn default() -> Self {
        Self::BLANK
    }
}

impl Entry {
    const BLANK: Self = Self {
        x: 0,
        y: 0,
        attributes: 0,
        colour: 0,
    };

    /// X and Y as the engine uses them, then the two control words.
    pub(super) const fn words(self) -> [u16; 4] {
        [self.x, self.y, self.attributes, self.colour]
    }

    /// Entry `index` of sprite memory.
    pub(super) fn read(ram: &[u8], index: u16, offsets: [u16; 2]) -> Self {
        let at = usize::from(index) * 8;
        let mut entry = Self {
            x: word(ram, at) & COORDINATE,
            y: word(ram, at + 2) & COORDINATE,
            attributes: word(ram, at + 4),
            colour: word(ram, at + 6),
        };
        entry.shift([0; 2], offsets);
        entry
    }

    /// Follow a change of the offsets, if the entry uses them.
    pub(super) const fn shift(&mut self, from: [u16; 2], to: [u16; 2]) {
        if self.attributes & ADD_OFFSETS != 0 {
            self.x = self.x.wrapping_add(to[0]).wrapping_sub(from[0]) & COORDINATE;
            self.y = self.y.wrapping_add(to[1]).wrapping_sub(from[1]) & COORDINATE;
        }
    }

    /// Whether the coordinates are in their range.
    pub(super) const fn valid(self) -> bool {
        self.x <= COORDINATE && self.y <= COORDINATE
    }

    /// Draw a part of the pattern into the half at `base` of video memory.
    ///
    /// The engine takes the pixels in the order of the pattern. So where two of
    /// them fall on one place in a half-size sprite, the later opaque one stays,
    /// `consensus` \[3]\[4].
    pub(super) fn draw(self, pixels: Range<u16>, ram: &[u8], base: usize, vram: &mut MemBlock) {
        if self.colour & HIDE != 0 {
            return;
        }
        let set = |bit| self.attributes & bit != 0;
        let mirror = |bit| if set(bit) { 15 } else { 0 };
        for pixel in pixels {
            let (column, row) = (pixel & 15, pixel >> 4);
            let (across, down) = if set(SWAP) {
                (row, column)
            } else {
                (column, row)
            };
            let across = (across ^ mirror(FLIP_X)) >> u8::from(set(HALF_X));
            let down = (down ^ mirror(FLIP_Y)) >> u8::from(set(HALF_Y));
            let x = usize::from((self.x + across) & COORDINATE);
            let y = usize::from((self.y + down) & COORDINATE);
            let place = y * 512 + x * 2;
            // The lines of the clear pattern are never drawn, U-4702.
            if x >= 256 || !(PATTERN..HALF).contains(&place) {
                continue;
            }
            if let Some(colour) = self.pixel(ram, pixel) {
                let written = vram.write(base + place, &colour.to_le_bytes());
                debug_assert!(written, "a half outside video memory");
            }
        }
    }

    /// Colour of a pixel of the pattern, or nothing where it is transparent.
    fn pixel(self, ram: &[u8], pixel: u16) -> Option<u16> {
        let pixel = usize::from(pixel);
        let number = usize::from(self.attributes & 0x3ff);
        let colour = if self.colour & TABLE != 0 {
            // Four bits for each pixel, the low ones first.
            let index = ram[number * 128 + pixel / 2] >> (pixel % 2 * 4) & 15;
            let table = usize::from(self.colour & 0xfff) * 32;
            (index != 0).then(|| word(ram, table + usize::from(index) * 2))
        } else {
            // A pattern of 512 bytes, whose number is a multiple of four:
            // U-4748.
            let colour = word(ram, (number & !3) * 128 + pixel * 2);
            (colour & 0x8000 == 0).then_some(colour)
        };
        // Bit 15 of video memory comes from the entry alone.
        colour.map(|colour| colour & 0x7fff | (self.colour & TRANSLUCENT) << 1)
    }
}

/// A little-endian word of sprite memory.
fn word(ram: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([ram[at], ram[at + 1]])
}

#[cfg(test)]
mod tests;

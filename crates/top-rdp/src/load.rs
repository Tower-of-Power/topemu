// SPDX-License-Identifier: MPL-2.0
//! Texture memory: where a texel is, and the three commands that load it.
//!
//! - Texture memory is 512 words of 64 bits. Each row of a tile starts
//!   `line` words after the row before it (`doc-verified` \[2]).
//! - Odd rows are stored with the two 32-bit halves of each word exchanged,
//!   so that four neighbouring texels of two rows can be read at once.
//!   `LoadTile` counts rows. `LoadBlock` adds `dxt` to a 1.11 counter for
//!   each word, and the integer part tells the row (`doc-verified` \[2]).
//! - 32-bit texels are split: red and green in the lower 2 KiB, blue and
//!   alpha at the same place in the upper 2 KiB. YUV texels are split in the
//!   same way, chroma low and luma high (`reference` \[4]).
//! - `LoadTlut` writes each 16-bit entry four times, one 64-bit word for
//!   each entry (`doc-verified` \[2]).
//! - A load that passes the end continues at the start, and `LoadBlock` with
//!   more than 2048 texels loads nothing (`doc-verified` \[2]).
//! - Loads write whole words. The bytes of the last word of a row that are
//!   past the last texel take what follows in main memory (`reference` \[4],
//!   U-5136).
//! - A load from a 4-bit image and a palette load of more than one row stop
//!   the chip (`reference` \[4]). [`Attributes::load_stops`] tells so.
//!
//! The image command gives the texel size in main memory and the tile gives
//! the layout in texture memory. The two should agree; what happens when they
//! do not is U-5136.

use crate::command::{Image, Opcode, block_load, tile_index};
use crate::cost::load_row;
use crate::state::{Attributes, TMEM_BYTES, Tile, Tmem};

/// Size code of 32-bit texels.
const SIZE_32: u32 = 3;
/// Format code of YUV texels.
const FORMAT_YUV: u32 = 1;
/// Most texels one `LoadBlock` moves.
const BLOCK_TEXELS: u32 = 2048;
/// Words of texture memory.
const WORDS: u32 = (TMEM_BYTES / 8) as u32;

/// Main memory, as the load commands see it.
pub trait TextureSource {
    /// The eight bytes from `address` on. Any byte address is possible.
    fn read(&mut self, address: u32) -> [u8; 8];
}

impl Tile {
    /// Texels with two halves in the two halves of texture memory.
    #[must_use]
    pub const fn is_split(&self) -> bool {
        self.texel_size() == SIZE_32 || self.format() == FORMAT_YUV
    }
}

impl Tmem {
    /// Raw texel in column `s` and row `t` of a tile, with as many bits as
    /// the size of the tile says. Of a YUV texel this is the chroma half.
    #[must_use]
    pub fn texel(&self, tile: &Tile, s: u32, t: u32) -> u32 {
        let word = tile.address().wrapping_add(tile.line().wrapping_mul(t));
        let row = word % (TMEM_BYTES as u32 / 8) * 8;
        let exchange = (t & 1) << 2;
        let byte = |offset: u32, mask: u32| {
            u32::from(self.bytes[((row + offset) & mask ^ exchange) as usize])
        };
        let all = TMEM_BYTES as u32 - 1;
        match tile.texel_size() {
            0 => byte(s / 2, all) >> (4 * (!s & 1)) & 15,
            1 => byte(s, all),
            2 => byte(2 * s, all) << 8 | byte(2 * s + 1, all),
            _ => {
                let low = all / 2;
                let high = |offset| {
                    let index = (row + offset) & low ^ exchange;
                    u32::from(self.bytes[TMEM_BYTES / 2 + index as usize])
                };
                byte(2 * s, low) << 24
                    | byte(2 * s + 1, low) << 16
                    | high(2 * s) << 8
                    | high(2 * s + 1)
            }
        }
    }

    /// Stores eight bytes of a load at a word address.
    fn put(&mut self, word: u32, value: [u8; 8], odd: bool) {
        let start = 8 * (word % WORDS) as usize;
        for (index, byte) in value.into_iter().enumerate() {
            self.bytes[start + (index ^ if odd { 4 } else { 0 })] = byte;
        }
    }

    /// Stores the sixteen bytes that fill one word in each half.
    fn put_split(&mut self, word: u32, value: [u8; 16], yuv: bool, odd: bool) {
        // Bytes that go to the lower half, in order.
        let (low, high): ([usize; 8], [usize; 8]) = if yuv {
            // Chroma, luma, chroma, luma ...
            (
                core::array::from_fn(|index| 2 * index),
                core::array::from_fn(|index| 2 * index + 1),
            )
        } else {
            // Red, green, blue, alpha ...
            (
                core::array::from_fn(|index| index / 2 * 4 + index % 2),
                core::array::from_fn(|index| index / 2 * 4 + index % 2 + 2),
            )
        };
        let word = word % (WORDS / 2);
        self.put(word, low.map(|index| value[index]), odd);
        self.put(word + WORDS / 2, high.map(|index| value[index]), odd);
    }
}

/// Address in main memory of a texel of the texture image.
const fn texel_address(image: Image, s: u32, t: u32) -> u32 {
    image
        .address
        .wrapping_add((t * image.width as u32 + s) << image.size >> 1)
}

/// Loads `bytes` consecutive bytes. `odd` tells for each word counted from
/// zero whether it belongs to an odd row. Returns the number of words.
fn run(
    tmem: &mut Tmem,
    memory: &mut impl TextureSource,
    tile: &Tile,
    word: u32,
    from: u32,
    bytes: u32,
    odd: impl Fn(u32) -> bool,
) -> u32 {
    if tile.is_split() {
        for index in 0..bytes.div_ceil(16) {
            let mut value = [0; 16];
            value[..8].copy_from_slice(&memory.read(from.wrapping_add(16 * index)));
            value[8..].copy_from_slice(&memory.read(from.wrapping_add(16 * index + 8)));
            // The counter of `LoadBlock` advances for each word read.
            let yuv = tile.format() == FORMAT_YUV;
            tmem.put_split(word + index, value, yuv, odd(2 * index));
        }
    } else {
        for index in 0..bytes.div_ceil(8) {
            let value = memory.read(from.wrapping_add(8 * index));
            tmem.put(word + index, value, odd(index));
        }
    }
    bytes.div_ceil(8)
}

/// The three loads return their cost in RCP clocks without that of the
/// command word.
impl Attributes {
    /// Whether a load command stops the chip instead of loading.
    #[must_use]
    pub fn load_stops(&self, opcode: Opcode, word: u64) -> bool {
        let area = crate::command::scissor(word);
        match opcode {
            Opcode::LoadBlock | Opcode::LoadTile => self.texture_image().size == 0,
            Opcode::LoadTlut => self.texture_image().size == 0 || area.yl >> 2 > area.yh >> 2,
            _ => false,
        }
    }

    /// `LoadTile`: a rectangle of texels.
    pub fn load_tile(&self, tmem: &mut Tmem, memory: &mut impl TextureSource, word: u64) -> u32 {
        let image = self.texture_image();
        let tile = self.tiles[tile_index(word)];
        let area = crate::command::scissor(word);
        let [s, t, last_s, last_t] =
            [area.xh, area.yh, area.xl, area.yl].map(|value| u32::from(value >> 2));
        if last_s < s {
            return 0;
        }
        let bytes = ((last_s - s + 1) << image.size).div_ceil(2);
        let mut clocks = 0;
        for (row, t) in (t..=last_t).enumerate() {
            let row = row as u32;
            let start = tile.address() + tile.line() * row;
            let from = texel_address(image, s, t);
            clocks += load_row(run(tmem, memory, &tile, start, from, bytes, |_| {
                row & 1 != 0
            }));
        }
        clocks
    }

    /// `LoadBlock`: consecutive texels; `dxt` finds the rows.
    pub fn load_block(&self, tmem: &mut Tmem, memory: &mut impl TextureSource, word: u64) -> u32 {
        let image = self.texture_image();
        let tile = self.tiles[tile_index(word)];
        let block = block_load(word);
        let (s, last) = (u32::from(block.s), u32::from(block.last_s));
        if last < s || last - s >= BLOCK_TEXELS {
            return 0;
        }
        let bytes = ((last - s + 1) << image.size).div_ceil(2);
        let from = texel_address(image, s, u32::from(block.t));
        let dxt = u32::from(block.dxt);
        load_row(run(
            tmem,
            memory,
            &tile,
            tile.address(),
            from,
            bytes,
            |index| (index * dxt) >> 11 & 1 != 0,
        ))
    }

    /// `LoadTlut`: a palette of 16-bit entries.
    pub fn load_tlut(&self, tmem: &mut Tmem, memory: &mut impl TextureSource, word: u64) -> u32 {
        let image = self.texture_image();
        let tile = self.tiles[tile_index(word)];
        let area = crate::command::scissor(word);
        let (s, last) = (u32::from(area.xh >> 2), u32::from(area.xl >> 2));
        let from = texel_address(image, s, u32::from(area.yh >> 2));
        let entries = (last + 1).saturating_sub(s);
        if entries == 0 {
            return 0;
        }
        for index in 0..entries {
            let [upper, lower, ..] = memory.read(from.wrapping_add(2 * index));
            let value = core::array::from_fn(|byte| if byte % 2 == 0 { upper } else { lower });
            tmem.put(tile.address() + index, value, false);
        }
        // An entry counts as a word.
        load_row(entries)
    }
}

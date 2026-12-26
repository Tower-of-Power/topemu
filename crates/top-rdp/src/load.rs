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
//!   the chip (`reference` \[4]). [`Attributes::load_stops`] tells so. For
//!   `LoadTile` and `LoadTlut` from a 4-bit image \[7] says the same of the
//!   console; for the others nothing confirms it (U-5143).
//! - The image command gives the texel size in main memory, so how many texels
//!   the eight bytes of a read hold. The tile gives the place of a texel in
//!   texture memory. The two should agree (`doc-verified` \[2]). When they do
//!   not, reads overlap or leave gaps (`reference` \[4], U-5136).
//! - `LoadBlock` adds the line of the tile for each row that it counts. The
//!   line is 0 in normal use (`reference` \[4]).
//! - Only 32-bit RGBA and YUV tiles are split. Other 32-bit tiles store whole
//!   words (`reference` \[4]).

use crate::command::{Image, Opcode, block_load, tile_index};
use crate::cost::load_row;
use crate::state::{Attributes, TMEM_BYTES, Tile, Tmem};

/// Size code of 32-bit texels.
const SIZE_32: u32 = 3;
/// Format code of RGBA texels.
const FORMAT_RGBA: u32 = 0;
/// Format code of YUV texels.
const FORMAT_YUV: u32 = 1;
/// Most texels one `LoadBlock` moves.
const BLOCK_TEXELS: u32 = 2048;
/// Halfwords of texture memory.
const HALVES: u32 = (TMEM_BYTES / 2) as u32;

/// Main memory, as the load commands see it.
pub trait TextureSource {
    /// The eight bytes from `address` on. Any byte address is possible.
    fn read(&mut self, address: u32) -> [u8; 8];
}

impl Tile {
    /// Texels with two halves in the two halves of texture memory.
    #[must_use]
    pub const fn is_split(&self) -> bool {
        (self.texel_size() == SIZE_32 && self.format() == FORMAT_RGBA)
            || self.format() == FORMAT_YUV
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

    fn put_half(&mut self, half: u32, value: [u8; 2]) {
        let start = 2 * (half % HALVES) as usize;
        self.bytes[start..start + 2].copy_from_slice(&value);
    }

    /// Stores the eight bytes of one read at a texel of a tile, counted from
    /// the first texel of the load. The position follows the tile's size.
    fn put(&mut self, tile: &Tile, texel: u32, row: u32, value: [u8; 8]) {
        let yuv = tile.format() == FORMAT_YUV;
        let offset = match tile.texel_size() {
            _ if yuv => texel >> 1,
            0 => texel >> 2,
            1 => texel >> 1,
            _ => texel,
        };
        let base = tile
            .address()
            .wrapping_add(tile.line().wrapping_mul(row))
            .wrapping_mul(4);
        // A word has four halfwords, one for each bank. The start may be odd
        // but not in the second pair of a word.
        let first = base.wrapping_add(offset) & (HALVES - 1) & !2;
        let turn = (row & 1) << 1;
        let place = |bank: u32| {
            let next = if first & 1 != 0 && bank == 0 { 4 } else { 0 };
            (((first & !1) + bank + next) % (HALVES / 2)) ^ turn
        };
        let upper = HALVES / 2;
        let bytes = |one: usize, two: usize| [value[one], value[two]];
        if tile.is_split() {
            let (low, high) = if yuv {
                // Chroma, luma, chroma, luma ...
                ([bytes(0, 2), bytes(4, 6)], [bytes(1, 3), bytes(5, 7)])
            } else {
                // Red, green, blue, alpha ...
                ([bytes(0, 1), bytes(4, 5)], [bytes(2, 3), bytes(6, 7)])
            };
            let pair = offset & 2;
            for (bank, (low, high)) in (pair..).zip(low.into_iter().zip(high)) {
                self.put_half(place(bank), low);
                self.put_half(place(bank) + upper, high);
            }
        } else {
            for (bank, half) in (0..).zip([bytes(0, 1), bytes(2, 3), bytes(4, 5), bytes(6, 7)]) {
                self.put_half(place(bank) + (first & upper), half);
            }
        }
    }
}

/// Address in main memory of a texel of the texture image.
const fn texel_address(image: Image, s: u32, t: u32) -> u32 {
    image
        .address
        .wrapping_add((t * image.width as u32 + s) << image.size >> 1)
}

/// Loads `bytes` consecutive bytes. `row` gives the row of each word, counted
/// from zero. Returns the number of words.
fn run(
    tmem: &mut Tmem,
    memory: &mut impl TextureSource,
    tile: &Tile,
    image: Image,
    from: u32,
    bytes: u32,
    row: impl Fn(u32) -> u32,
) -> u32 {
    let words = bytes.div_ceil(8);
    for index in 0..words {
        let value = memory.read(from.wrapping_add(8 * index));
        tmem.put(tile, index * (16 >> image.size), row(index), value);
    }
    words
}

/// The three loads return their cost in RCP clocks without that of the
/// command word.
impl Attributes {
    /// Conservative main-memory byte range `(start, length)` read by a texture
    /// load command, or `None` if it wraps or cannot be bounded simply (Q3, Q5).
    #[must_use]
    pub fn load_range(&self, opcode: Opcode, word: u64) -> Option<(u32, u32)> {
        let image = self.texture_image();
        match opcode {
            Opcode::LoadTile => {
                let area = crate::command::scissor(word);
                let [s, t, last_s, last_t] =
                    [area.xh, area.yh, area.xl, area.yl].map(|value| u32::from(value >> 2));
                if last_s < s || last_t < t {
                    return Some((0, 0));
                }
                let row_bytes = ((last_s - s + 1) << image.size).div_ceil(2);
                let row_words = row_bytes.div_ceil(8);
                let from = texel_address(image, s, t);
                let last_from = texel_address(image, s, last_t);
                let end = last_from.checked_add(row_words.checked_mul(8)?)?;
                (end >= from).then_some((from, end - from))
            }
            Opcode::LoadBlock => {
                let block = block_load(word);
                let (s, last) = (u32::from(block.s), u32::from(block.last_s));
                if last < s || last - s >= BLOCK_TEXELS {
                    return Some((0, 0));
                }
                let bytes = ((last - s + 1) << image.size).div_ceil(2);
                let words = bytes.div_ceil(8);
                let from = texel_address(image, s, u32::from(block.t));
                let len = words.checked_mul(8)?;
                from.checked_add(len).map(|_| (from, len))
            }
            Opcode::LoadTlut => {
                let area = crate::command::scissor(word);
                let (s, last) = (u32::from(area.xh >> 2), u32::from(area.xl >> 2));
                let entries = (last + 1).saturating_sub(s);
                if entries == 0 {
                    return Some((0, 0));
                }
                let from = texel_address(image, s, u32::from(area.yh >> 2));
                let len = entries.checked_mul(2)?.checked_add(8)?;
                from.checked_add(len).map(|_| (from, len))
            }
            _ => Some((0, 0)),
        }
    }

    /// Whether a load command stops the chip instead of loading. This is what
    /// the reference renderer does (`reference`), not a console result: see
    /// U-5143.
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
            let from = texel_address(image, s, t);
            clocks += load_row(run(tmem, memory, &tile, image, from, bytes, |_| row));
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
        load_row(run(tmem, memory, &tile, image, from, bytes, |index| {
            (index * dxt) >> 11
        }))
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
            tmem.put(&tile, 16 * index, 0, value);
        }
        // An entry counts as a word.
        load_row(entries)
    }
}

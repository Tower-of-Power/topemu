// SPDX-License-Identifier: MPL-2.0
//! Texel formats, palettes, filters and copy mode.
//!
//! All rules are `reference` \[4] unless marked otherwise. The `load` module
//! says where a texel is stored.
//!
//! 1. A texel becomes four channels of eight bits. Missing low bits repeat
//!    the high ones. A 16-bit RGBA texel has one alpha bit, a 4-bit
//!    intensity-alpha texel three intensity bits and one alpha bit
//!    (`doc-verified` \[2]).
//! 2. Combinations without a documented meaning still give a value. RGBA of
//!    4 or 8 bits acts as intensity. Colour-indexed, intensity-alpha and
//!    intensity texels of more bits than they have a format for give their
//!    upper byte in red and blue and their lower byte in green and alpha.
//!    Formats 5 to 7 act as intensity.
//! 3. A YUV texel gives chroma minus 128 in red and green, and luma in blue
//!    and alpha. Two neighbouring texels share their chroma, so chroma
//!    filtering has its own fraction and its neighbour is two texels away.
//! 4. With palettes on, texels are read from the lower half of texture memory
//!    only, and the palette is the upper half. The index is the 4-bit texel
//!    below the tile's palette number, the 8-bit texel, or the upper byte of
//!    a 16-bit one. The tile's format does not matter, except for YUV.
//! 5. Each of the four texels of a filter reads its own copy of the palette
//!    entry. In the lower right half of the square the copies are used in
//!    reverse order. The palette holds RGBA or intensity-alpha.
//! 6. The filter reads four texels: this one, its right neighbour, its lower
//!    neighbour, and the diagonal one. It uses the three that surround the
//!    sample: a plane through this texel when the two fractions add up to
//!    less than 32, and one through the diagonal texel otherwise.
//! 7. With the "mid texel" bit, a sample exactly in the middle is the average
//!    of all four texels.
//! 8. Without the filter bit of the cycle the stage converts YUV to RGB
//!    instead, with the constants K0 to K3 (`doc-verified` \[2]).
//! 9. With "convert one" the second cycle takes the first texel instead of a
//!    new one: converted, or with the filter bit, as a base and two factors
//!    for the filter planes. Without filter samples the base alone is used.
//! 10. Copy mode reads four neighbouring texels, one for each 16-bit bank of
//!     texture memory. Two texels that need different words of one bank both
//!     get the word of the first. Texels of 16 bits fill eight bytes. Smaller
//!     ones fill the first four, and the last four bytes are the two raw
//!     halfwords that the third and fourth texel came from.
//! 11. The copy path expands 4-bit intensity-alpha texels to three intensity
//!     bits without alpha, and takes only the intensity of 8-bit ones.

use crate::combine::{Color, signed9};
use crate::command::other_modes as mode;
use crate::coord::{Axis, Texel, saturate};
use crate::state::{Attributes, TMEM_BYTES, Tile, Tmem};

const RGBA: u32 = 0;
const YUV: u32 = 1;
const INDEXED: u32 = 2;
const INTENSITY_ALPHA: u32 = 3;

/// Lower half of texture memory, as an address mask.
const LOW: u32 = TMEM_BYTES as u32 / 2 - 1;
/// All of texture memory.
const ALL: u32 = TMEM_BYTES as u32 - 1;
/// Start of the upper half.
const HIGH: u32 = TMEM_BYTES as u32 / 2;

/// Repeats a 4-bit value.
const fn repeat4(value: u32) -> i32 {
    (value << 4 | value) as i32
}

/// A 16-bit RGBA colour.
fn rgba16(word: u32) -> Color {
    let five = |shift: u32| {
        let value = word >> shift & 31;
        (value << 3 | value >> 2) as i32
    };
    [
        five(11),
        five(6),
        five(1),
        if word & 1 == 0 { 0 } else { 255 },
    ]
}

/// Bytes in the order of the two halves of a halfword, twice.
fn pairs(word: u32) -> Color {
    let (high, low) = ((word >> 8) as i32, (word & 0xff) as i32);
    [high, low, high, low]
}

impl Tmem {
    fn byte(&self, address: u32) -> u32 {
        u32::from(self.bytes[(address & ALL) as usize])
    }

    fn half(&self, address: u32) -> u32 {
        self.byte(address & !1) << 8 | self.byte(address | 1)
    }
}

/// A tile with everything that sampling needs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Sampler {
    tile: Tile,
    axes: [Axis; 2],
    format: u32,
    size: u32,
    /// Words of a row, and the first word.
    line: u32,
    address: u32,
}

/// Modes and constants of the texture stage.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Rules {
    modes: u64,
    /// K0 to K3 as the converter uses them, twice the constant plus one.
    k: [i32; 4],
    /// The first and the second cycle filter new texels (rule 6).
    filters: [bool; 2],
}

impl Rules {
    pub(crate) fn of(attributes: &Attributes) -> Self {
        let [k0, k1, k2, k3, ..] = crate::command::convert(attributes.convert);
        let modes = attributes.other_modes;
        let four = modes & mode::SAMPLE_TYPE != 0;
        Self {
            filters: [
                four && modes & mode::BI_LERP_0 != 0,
                four && modes & mode::BI_LERP_1 != 0 && modes & mode::CONVERT_ONE == 0,
            ],
            modes,
            k: [k0, k1, k2, k3].map(|value| 2 * signed9(i32::from(value)) + 1),
        }
    }

    const fn has(&self, bit: u64) -> bool {
        self.modes & bit != 0
    }

    /// Rule 8. The luma may come from another texel than the chroma.
    fn convert(&self, chroma: &Color, luma: i32) -> Color {
        let [u, v, ..] = *chroma;
        let scaled = |sum: i32| luma + ((sum + 0x80) >> 8);
        [
            scaled(self.k[0] * v),
            scaled(self.k[1] * u + self.k[2] * v),
            scaled(self.k[3] * u),
            luma,
        ]
    }
}

/// The rows of a sample. Rows count with eight bits; the neighbour of row
/// 0x3ff of a full mask is row 0.
const fn rows(t: Texel) -> [i32; 2] {
    let row = t.index & 0xff;
    [
        row,
        if t.index + t.next == 0 {
            0
        } else {
            row + t.next
        },
    ]
}

/// One of the four copies of a palette entry (rule 5).
fn palette_entry(rules: &Rules, tmem: &Tmem, index: u32, copy: u32) -> Color {
    let word = tmem.half(HIGH | (index << 2 | copy) << 1);
    if rules.has(mode::TLUT_TYPE) {
        let [i, a, ..] = pairs(word);
        [i, i, i, a]
    } else {
        rgba16(word)
    }
}

/// Position of a sample in the square of four texels, for two channels.
#[derive(Clone, Copy)]
struct Place {
    s: i32,
    t: i32,
    /// In the lower right half.
    lower: bool,
    middle: bool,
}

impl Place {
    fn new(s: i32, t: i32, mid_texel: bool) -> Self {
        Self {
            s,
            t,
            lower: s + t >= 32,
            middle: mid_texel && s == 16 && t == 16,
        }
    }

    /// The three texels of the plane: base, S neighbour and T neighbour.
    fn plane(&self, texels: &[Color; 4], channel: usize) -> [i32; 3] {
        let [here, right, below, diagonal] = texels.map(|texel| texel[channel]);
        if self.lower || self.middle {
            [diagonal, below, right]
        } else {
            [here, right, below]
        }
    }

    /// Rules 6 and 7.
    fn filter(&self, texels: &[Color; 4], channel: usize) -> i32 {
        let [base, s, t] = self.plane(texels, channel);
        if self.middle {
            let sum = ((s + t) << 6) - (base << 7) + ((!base + texels[0][channel]) << 6);
            return base + ((sum + 0xc0) >> 8);
        }
        let (fs, ft) = if self.lower {
            (32 - self.s, 32 - self.t)
        } else {
            (self.s, self.t)
        };
        base + ((fs * (s - base) + ft * (t - base) + 0x10) >> 5)
    }

    /// Rule 9: the planes with the first texel as factors and base.
    fn weighted(&self, texels: &[Color; 4], channel: usize, first: &Color) -> i32 {
        let [base, s, t] = self.plane(texels, channel);
        let mut sum = signed9(first[0]) * (s - base) + signed9(first[1]) * (t - base);
        sum += if self.middle {
            ((!base + texels[0][channel]) << 6) + 0xc0
        } else {
            0x80
        };
        signed9(first[2]) + (sum >> 8)
    }
}

impl Sampler {
    pub(crate) fn of(tile: Tile) -> Self {
        Self {
            tile,
            axes: [Axis::of(&tile, false), Axis::of(&tile, true)],
            format: tile.format(),
            size: tile.texel_size(),
            line: tile.line(),
            address: tile.address(),
        }
    }

    /// Byte address of a row, and what exchanges the halves of its words.
    fn row(&self, t: i32) -> (u32, u32) {
        let words = self.line.wrapping_mul(t as u32).wrapping_add(self.address);
        (words << 3, (t as u32 & 1) << 2)
    }

    /// Rules 1 to 3. `chroma` is the column that YUV chroma comes from, and
    /// is `s` for all other formats.
    fn texel(&self, tmem: &Tmem, chroma: i32, s: i32, t: i32) -> Color {
        let (row, exchange) = self.row(t);
        let (column, chroma) = (s as u32, chroma as u32);
        let at = |offset: u32, mask: u32| row.wrapping_add(offset) & mask ^ exchange;
        if self.format == YUV {
            let chroma_byte = at(chroma, LOW);
            if self.size < 2 {
                let value = tmem.byte(chroma_byte);
                let value = if self.size == 0 {
                    repeat4(value >> 4)
                } else {
                    value as i32
                };
                return [value - 128, value - 128, value, value];
            }
            let [u, v, ..] = pairs(tmem.half(chroma_byte));
            let luma_byte = at(column, LOW) | HIGH;
            let luma = tmem.byte(luma_byte);
            // The even texel of a 32-bit pair mixes the two lumas in alpha.
            let alpha = if self.size == 3 && column & 1 == 0 {
                luma & 0xf | tmem.byte(luma_byte | 1) & 0xf0
            } else {
                luma
            };
            return [u - 128, v - 128, luma as i32, alpha as i32];
        }
        match self.size {
            0 => {
                let value = tmem.byte(at(column >> 1, ALL)) >> (4 * (!column & 1)) & 15;
                match self.format {
                    INDEXED => [(self.tile.palette() << 4 | value) as i32; 4],
                    INTENSITY_ALPHA => {
                        let high = value & 0xe;
                        let intensity = (high << 4 | high << 1 | high >> 2) as i32;
                        let alpha = if value & 1 == 0 { 0 } else { 255 };
                        [intensity, intensity, intensity, alpha]
                    }
                    _ => [repeat4(value); 4],
                }
            }
            1 => {
                let value = tmem.byte(at(column, ALL));
                if self.format == INTENSITY_ALPHA {
                    let intensity = repeat4(value >> 4);
                    [intensity, intensity, intensity, repeat4(value & 15)]
                } else {
                    [value as i32; 4]
                }
            }
            _ if self.format == RGBA && self.size == 3 => {
                let address = at(column << 1, LOW);
                let [first, second] = [address, address | HIGH].map(|at| pairs(tmem.half(at)));
                [first[0], first[1], second[0], second[1]]
            }
            _ => {
                let word = tmem.half(at(column << 1, ALL));
                match (self.format, self.size) {
                    (RGBA, _) => rgba16(word),
                    (INTENSITY_ALPHA, 2) => {
                        let [i, a, ..] = pairs(word);
                        [i, i, i, a]
                    }
                    _ => pairs(word),
                }
            }
        }
    }

    /// Palette index of a texel (rule 4).
    fn index(&self, tmem: &Tmem, s: i32, t: i32) -> u32 {
        let (row, exchange) = self.row(t);
        let column = s as u32;
        let at = |offset: u32| row.wrapping_add(offset) & LOW ^ exchange;
        let palette = self.tile.palette() << 4;
        match (self.size, self.format) {
            (0, YUV) => palette | tmem.byte(at(column)) >> 4,
            (0, _) => palette | tmem.byte(at(column >> 1)) >> (4 * (!column & 1)) & 15,
            (1, _) | (_, YUV) => tmem.byte(at(column)),
            _ => tmem.byte(at(column << 1)),
        }
    }

    /// The texture stage of one cycle. `first` is the texel of the first
    /// cycle, given to the second one only. S and T are results of
    /// [`crate::coord::project`].
    pub(crate) fn sample(
        &self,
        rules: &Rules,
        tmem: &Tmem,
        at: [i32; 2],
        first: Option<&Color>,
    ) -> Color {
        let [s, t] = [0, 1].map(|axis| self.axes[axis].locate(saturate(at[axis])));
        if rules.filters[usize::from(first.is_some())] && self.format != YUV {
            let middle = s.fraction == 16 && t.fraction == 16;
            if !(middle && rules.has(mode::MID_TEXEL)) {
                return self.filtered(rules, tmem, s, t);
            }
        }
        self.stage(rules, tmem, [s, t], first)
    }

    /// Rule 6 for all formats but YUV. Only the texels of the plane are read.
    /// They keep the copies 0 to 2 of a palette entry in both halves of the
    /// square, for rule 5 turns the copies around together with the corners.
    fn filtered(&self, rules: &Rules, tmem: &Tmem, s: Texel, t: Texel) -> Color {
        let (mut columns, mut rows) = ([s.index, s.index + s.next], rows(t));
        let (mut across, mut down) = (s.fraction, t.fraction);
        if across + down >= 32 {
            columns.swap(0, 1);
            rows.swap(0, 1);
            (across, down) = (32 - across, 32 - down);
        }
        let corners = [
            (columns[0], rows[0]),
            (columns[1], rows[0]),
            (columns[0], rows[1]),
        ];
        let [base, right, below] = if rules.has(mode::TLUT_ENABLE) {
            let mut copy = 0;
            corners.map(|(column, row)| {
                let entry = palette_entry(rules, tmem, self.index(tmem, column, row), copy);
                copy += 1;
                entry
            })
        } else if self.format == RGBA && self.size == 2 {
            corners.map(|(column, row)| {
                let (row, exchange) = self.row(row);
                let address = row.wrapping_add((column as u32) << 1) & ALL ^ exchange;
                rgba16(tmem.half(address))
            })
        } else {
            corners.map(|(column, row)| self.texel(tmem, column, column, row))
        };
        core::array::from_fn(|channel| {
            let base = base[channel];
            let slopes = across * (right[channel] - base) + down * (below[channel] - base);
            (base + ((slopes + 0x10) >> 5)) & 0x1ff
        })
    }

    /// The texture stage with all its rules.
    fn stage(
        &self,
        rules: &Rules,
        tmem: &Tmem,
        [s, t]: [Texel; 2],
        first: Option<&Color>,
    ) -> Color {
        let filtered = rules.has(if first.is_some() {
            mode::BI_LERP_1
        } else {
            mode::BI_LERP_0
        });
        let first = first.filter(|_| rules.has(mode::CONVERT_ONE));
        let four = rules.has(mode::SAMPLE_TYPE);
        let palettes = rules.has(mode::TLUT_ENABLE);
        let out = if !four && !palettes {
            match (first, filtered) {
                (Some(first), true) => [first[2]; 4],
                (Some(first), false) => {
                    let first = first.map(signed9);
                    rules.convert(&first, first[2])
                }
                (None, _) => {
                    let texel = self.texel(tmem, s.index, s.index, t.index & 0xff);
                    if filtered {
                        texel
                    } else {
                        rules.convert(&texel, texel[2])
                    }
                }
            }
        } else {
            let mid = rules.has(mode::MID_TEXEL);
            let luma = Place::new(s.fraction, t.fraction, mid);
            let chroma = if self.format == YUV {
                let fraction = s.fraction >> 1 | (s.index & 1) << 4;
                Place::new(fraction, t.fraction, mid)
            } else {
                luma
            };
            match first {
                Some(first) if !filtered => {
                    let first = first.map(signed9);
                    rules.convert(&first, first[2])
                }
                _ => {
                    let columns = [s.index, s.next];
                    let rows = rows(t);
                    let turned = [chroma.lower, luma.lower];
                    let texels = if palettes {
                        self.palette_square(rules, tmem, columns, rows, turned)
                    } else {
                        self.square(tmem, columns, rows, turned[0] != turned[1])
                    };
                    let place = [&chroma, &chroma, &luma, &luma];
                    match first {
                        Some(first) => core::array::from_fn(|channel| {
                            place[channel].weighted(&texels, channel, first)
                        }),
                        None if filtered => {
                            core::array::from_fn(|channel| place[channel].filter(&texels, channel))
                        }
                        None => {
                            let pick = |place: &Place| &texels[if place.lower { 3 } else { 0 }];
                            rules.convert(pick(&chroma), pick(&luma)[2])
                        }
                    }
                }
            }
        };
        out.map(|channel| channel & 0x1ff)
    }

    /// The four texels of the filter: here, right, below, diagonal.
    fn square(
        &self,
        tmem: &Tmem,
        [s, next]: [i32; 2],
        rows: [i32; 2],
        halves_differ: bool,
    ) -> [Color; 4] {
        let chroma_next = if self.format == YUV { 2 * next } else { next };
        // Small YUV texels have their luma in the chroma byte.
        let mut out = core::array::from_fn(|corner| {
            let (right, below) = (corner & 1, corner >> 1);
            let columns = [s, s + if right == 0 { 0 } else { next }];
            let chroma = s + if right == 0 { 0 } else { chroma_next };
            self.texel(tmem, chroma, columns[1], rows[below])
        });
        if halves_differ && self.size < 2 {
            let luma: [Color; 4] = out;
            for (corner, texel) in out.iter_mut().enumerate() {
                (texel[2], texel[3]) = (luma[3 - corner][2], luma[3 - corner][3]);
            }
        }
        out
    }

    /// Rules 4 and 5. `turned` tells for chroma and luma whether the sample
    /// is in the lower right half.
    fn palette_square(
        &self,
        rules: &Rules,
        tmem: &Tmem,
        [s, next]: [i32; 2],
        rows: [i32; 2],
        turned: [bool; 2],
    ) -> [Color; 4] {
        let four = rules.has(mode::SAMPLE_TYPE);
        let next = if self.format == YUV { 2 * next } else { next };
        let entries: [Color; 4] = core::array::from_fn(|corner| {
            let index = if four {
                let column = s + if corner & 1 == 0 { 0 } else { next };
                self.index(tmem, column, rows[corner >> 1])
            } else {
                self.index(tmem, s, rows[0])
            };
            let copy = corner as u32 ^ if turned[0] { 3 } else { 0 };
            palette_entry(rules, tmem, index, copy)
        });
        if turned[0] == turned[1] {
            return entries;
        }
        core::array::from_fn(|corner| {
            let (chroma, luma) = (entries[corner], entries[3 - corner]);
            [chroma[0], chroma[1], luma[2], luma[3]]
        })
    }

    /// Eight bytes for copy mode (rules 10 and 11).
    pub(crate) fn copy(&self, rules: &Rules, tmem: &Tmem, at: [i32; 2]) -> [u8; 8] {
        let columns: [i32; 4] = self.axes[0].run(saturate(at[0]));
        let [t] = self.axes[1].run(saturate(at[1]));
        let (row, exchange) = self.row(t);
        // Addresses in half bytes.
        let scale = match (self.size, self.format) {
            (1, _) | (_, YUV) => 1,
            (0, _) => 0,
            _ => 2,
        };
        let offsets = columns.map(|column| (column as u32) << scale);
        let nibble =
            |offset: u32| row.wrapping_mul(2).wrapping_add(offset) & 0x1fff ^ exchange << 1;
        let direct = offsets.map(nibble);
        let mut chroma = direct;
        if self.format == YUV {
            // The second texel of a pair takes the chroma of the next pair.
            let step = offsets[1].wrapping_sub(offsets[0]) << 1;
            let second = offsets[0].wrapping_add(step);
            let fourth = second.wrapping_add(offsets[3]).wrapping_sub(offsets[0]);
            chroma[1] = nibble(second);
            chroma[3] = nibble(fourth);
        }
        // Rule 10: one word for each bank, the one asked for first.
        let read = |addresses: &[u32; 4], half: u32| {
            addresses.map(|address| {
                let bank = |address: u32| address >> 2 & 3;
                let winner = addresses
                    .iter()
                    .find(|other| bank(**other) == bank(address))
                    .map_or(address, |other| *other);
                tmem.half(winner >> 1 & LOW | half)
            })
        };
        let low = read(&chroma, 0);
        let mut size = self.size;
        let mut format = self.format;
        let words = if rules.has(mode::TLUT_ENABLE) {
            (size, format) = (2, RGBA);
            core::array::from_fn(|lane| {
                let index = self.copy_index(low[lane], chroma[lane]);
                tmem.half(HIGH | (index << 2 | lane as u32) << 1)
            })
        } else if self.tile.is_split() {
            low
        } else {
            let high = read(&direct, HIGH);
            core::array::from_fn(|lane| {
                if direct[lane] & 0x1000 == 0 {
                    low[lane]
                } else {
                    high[lane]
                }
            })
        };
        let raw = |index: usize| (words[index / 2] as u16).to_be_bytes()[index % 2];
        if size == 2 {
            return core::array::from_fn(raw);
        }
        let texel = |lane: usize| self.copy_byte(words[lane], chroma[lane], size, format);
        core::array::from_fn(|index| if index < 4 { texel(index) } else { raw(index) })
    }

    /// Palette index of a texel in a halfword.
    fn copy_index(&self, word: u32, address: u32) -> u32 {
        if self.size == 0 {
            self.tile.palette() << 4 | word >> (4 * (!address & 3)) & 15
        } else {
            word >> (8 * (!address >> 1 & 1)) & 0xff
        }
    }

    /// One byte of a texel that is not 16 bits wide.
    fn copy_byte(&self, word: u32, address: u32, size: u32, format: u32) -> u8 {
        let byte = word >> (8 * (!address >> 1 & 1)) & 0xff;
        let value = match (size, format) {
            (0, _) => {
                let value = word >> (4 * (!address & 3)) & 15;
                match format {
                    INDEXED => self.tile.palette() << 4 | value,
                    INTENSITY_ALPHA => {
                        let three = value >> 1;
                        three << 5 | three << 2 | three >> 1
                    }
                    _ => value * 0x11,
                }
            }
            (1, INTENSITY_ALPHA) => (byte >> 4) * 0x11,
            (1, _) => byte,
            _ => word >> 8,
        };
        value as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The short filter gives what the stage with all its rules gives, for
    /// all formats, sizes, wraps and palette modes.
    #[test]
    fn the_short_filter_equals_the_stage() {
        let mut seed = 0x1234_5678_9abc_def1_u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut tmem = Tmem::default();
        for byte in &mut tmem.bytes {
            *byte = (next() >> 24) as u8;
        }
        let first = [10, 20, 30, 40];
        let mut short = 0;
        for _ in 0..200_000 {
            let sampler = Sampler::of(Tile {
                descriptor: next(),
                size: next(),
            });
            let rules = Rules::of(&Attributes {
                other_modes: next() | mode::SAMPLE_TYPE,
                convert: next(),
                ..Attributes::default()
            });
            let at = [next() as i32 & 0x7_ffff, next() as i32 & 0x7_ffff];
            let places = [0, 1].map(|axis| sampler.axes[axis].locate(saturate(at[axis])));
            for first in [None, Some(&first)] {
                short += u32::from(rules.filters[usize::from(first.is_some())]);
                assert_eq!(
                    sampler.sample(&rules, &tmem, at, first),
                    sampler.stage(&rules, &tmem, places, first),
                    "{sampler:?} {rules:?} {at:?}"
                );
            }
        }
        assert!(short > 100_000, "{short}");
    }
}

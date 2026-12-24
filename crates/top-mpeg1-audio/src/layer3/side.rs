// SPDX-License-Identifier: MPL-2.0
//! Side information and scale factors.

use super::Header;
use super::codes::{FACTOR_BITS, LONG, LOW_COUNTS, SHORT};
use crate::bits::Bits;

/// The window shape of a block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Shape {
    Normal,
    Start,
    Short,
    Stop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Block {
    pub(super) shape: Shape,
    /// The two lowest sub-bands have the normal shape.
    pub(super) mixed: bool,
}

/// A scale factor band: how many lines it has, and for short blocks which window.
pub(super) struct Band {
    pub(super) width: usize,
    pub(super) window: Option<usize>,
}

impl Block {
    pub(super) const NORMAL: Self = Self {
        shape: Shape::Normal,
        mixed: false,
    };

    /// How many long bands there are, and the first short one.
    pub(super) fn split(self, rate: usize) -> (usize, usize) {
        match (self.shape, self.mixed) {
            (Shape::Short, false) => (0, 0),
            // 36 lines in both cases.
            (Shape::Short, true) => (if rate < 3 { 8 } else { 6 }, 3),
            _ => (22, 13),
        }
    }

    /// All bands from the lowest line up. Each has the scale factor of the same index.
    pub(super) fn bands(self, rate: usize) -> impl Iterator<Item = Band> {
        let (long, short) = self.split(rate);
        let long = LONG[rate][..long].iter().map(|&width| Band {
            width: width.into(),
            window: None,
        });
        let short = SHORT[rate][short..].iter().flat_map(|&width| {
            (0..3).map(move |window| Band {
                width: width.into(),
                window: Some(window),
            })
        });
        long.chain(short)
    }
}

/// What the side information says about one granule of one channel.
#[derive(Clone, Copy)]
pub(super) struct Part {
    /// Bits of its main data.
    pub(super) length: usize,
    /// Pairs in the three regions.
    pub(super) pairs: usize,
    pub(super) gain: i32,
    /// How many bits the scale factors have.
    pub(super) compress: u32,
    pub(super) block: Block,
    /// Code table of each region.
    pub(super) tables: [usize; 3],
    /// First lines of the second and the third region.
    pub(super) regions: [usize; 2],
    pub(super) window_gain: [i32; 3],
    pub(super) boost: bool,
    /// Scale factors count in whole powers of two, not in roots.
    pub(super) coarse: bool,
    /// Code table of the groups of four.
    pub(super) quad: usize,
}

pub(super) struct Side {
    /// Bytes that the main data start before the frame.
    pub(super) begin: usize,
    /// For each channel, which groups of scale factors the second granule takes from the first.
    pub(super) shared: [u32; 2],
    pub(super) parts: [[Part; 2]; 2],
}

/// A field of a few bits as a signed number.
fn small(field: u32) -> i32 {
    i32::try_from(field).unwrap_or(0)
}

impl Part {
    const EMPTY: Self = Self {
        length: 0,
        pairs: 0,
        gain: 0,
        compress: 0,
        block: Block::NORMAL,
        tables: [0; 3],
        regions: [0; 2],
        window_gain: [0; 3],
        boost: false,
        coarse: false,
        quad: 0,
    };

    fn read(bits: &mut Bits<'_>, header: Header) -> Option<Self> {
        let low = header.is_low();
        let mut part = Self {
            length: bits.take(12) as usize,
            pairs: bits.take(9) as usize,
            gain: small(bits.take(8)),
            compress: bits.take(if low { 9 } else { 4 }),
            ..Self::EMPTY
        };
        let table = |bits: &mut Bits<'_>| bits.take(5) as usize;
        if bits.take(1) == 0 {
            part.tables = [table(bits), table(bits), table(bits)];
            let first = bits.take(4) as usize + 1;
            let second = first + bits.take(3) as usize + 1;
            let line = |bands| {
                let widths = LONG[header.rate()].iter().take(bands);
                widths.map(|&width| usize::from(width)).sum()
            };
            part.regions = [line(first), line(second)];
        } else {
            part.block.shape = match bits.take(2) {
                0 => return None,
                1 => Shape::Start,
                2 => Shape::Short,
                _ => Shape::Stop,
            };
            part.block.mixed = bits.take(1) != 0;
            part.tables = [table(bits), table(bits), 0];
            part.window_gain = [0; 3].map(|_| small(bits.take(3)));
            let long = part.block.shape != Shape::Short;
            part.regions = [if low && long { 54 } else { 36 }, 576];
        }
        part.boost = !low && bits.take(1) != 0;
        part.coarse = bits.take(1) != 0;
        part.quad = bits.take(1) as usize;
        let reserved = part.tables.iter().any(|table| [4, 14].contains(table));
        (part.pairs <= 288 && !reserved).then_some(part)
    }
}

impl Side {
    pub(super) const fn bytes(header: Header) -> usize {
        match (header.is_low(), header.channels) {
            (false, 2) => 32,
            (true, 1) => 9,
            _ => 17,
        }
    }

    /// `None` when a field has a forbidden value.
    pub(super) fn read(bits: &mut Bits<'_>, header: Header) -> Option<Self> {
        let low = header.is_low();
        let single = header.channels == 1;
        let mut side = Self {
            begin: bits.take(if low { 8 } else { 9 }) as usize,
            shared: [0; 2],
            parts: [[Part::EMPTY; 2]; 2],
        };
        // Private bits.
        bits.take(match (low, single) {
            (true, true) => 1,
            (true, false) => 2,
            (false, true) => 5,
            (false, false) => 3,
        });
        if !low {
            for shared in side.shared.iter_mut().take(header.channels) {
                *shared = bits.take(4);
            }
        }
        for granule in side.parts.iter_mut().take(header.granules()) {
            for part in granule.iter_mut().take(header.channels) {
                *part = Part::read(bits, header)?;
            }
        }
        Some(side)
    }
}

/// The scale factors of one granule of one channel, by band.
#[derive(Clone, Copy)]
pub(super) struct Factors {
    pub(super) values: [u8; 39],
    /// The factor is no intensity position.
    pub(super) illegal: [bool; 39],
    /// The upper bands are boosted.
    pub(super) boost: bool,
}

impl Factors {
    pub(super) const NONE: Self = Self {
        values: [0; 39],
        illegal: [false; 39],
        boost: false,
    };

    /// Reads the factors of a granule into those of the granule before, of which `shared` ones
    /// stay.
    pub(super) fn read(
        &mut self,
        bits: &mut Bits<'_>,
        part: &Part,
        shared: u32,
        low: bool,
        intensity: bool,
    ) {
        let before = self.values;
        *self = Self {
            boost: part.boost,
            ..Self::NONE
        };
        if low {
            self.read_low(bits, part, intensity);
            return;
        }
        let [first, second] = FACTOR_BITS[part.compress as usize];
        // How many, how wide, and the bit of `shared`.
        let groups = if part.block.shape == Shape::Short {
            let lower = if part.block.mixed { 17 } else { 18 };
            [(lower, first, 0), (18, second, 0), (0, 0, 0), (0, 0, 0)]
        } else {
            [(6, first, 8), (5, first, 4), (5, second, 2), (5, second, 1)]
        };
        let mut band = 0;
        for (count, width, bit) in groups {
            for _ in 0..count {
                self.values[band] = if shared & bit != 0 {
                    before[band]
                } else {
                    bits.take(width).to_le_bytes()[0]
                };
                self.illegal[band] = self.values[band] >= 7;
                band += 1;
            }
        }
    }

    /// The scale factors of MPEG-2. The field that gives their widths is a number in mixed
    /// radix, with another meaning for the right channel of intensity stereo.
    fn read_low(&mut self, bits: &mut Bits<'_>, part: &Part, intensity: bool) {
        let code = part.compress;
        let (row, widths) = if intensity {
            match code >> 1 {
                code @ ..180 => (3, [code / 36, code / 6 % 6, code % 6, 0]),
                code @ 180..244 => {
                    let code = code - 180;
                    (4, [code / 16, code / 4 % 4, code % 4, 0])
                }
                code => (5, [(code - 244) / 3, (code - 244) % 3, 0, 0]),
            }
        } else {
            match code {
                ..400 => (0, [code / 80, code / 16 % 5, code / 4 % 4, code % 4]),
                400..500 => {
                    let code = code - 400;
                    (1, [code / 20, code / 4 % 5, code % 4, 0])
                }
                _ => (2, [(code - 500) / 3, (code - 500) % 3, 0, 0]),
            }
        };
        self.boost = row == 2;
        let column = match (part.block.shape, part.block.mixed) {
            (Shape::Short, false) => 1,
            (Shape::Short, true) => 2,
            _ => 0,
        };
        let mut band = 0;
        for (&count, width) in LOW_COUNTS[row][column].iter().zip(widths) {
            for _ in 0..count {
                let value = bits.take(width);
                self.values[band] = value.to_le_bytes()[0];
                self.illegal[band] = width > 0 && value == (1 << width) - 1;
                band += 1;
            }
        }
    }
}

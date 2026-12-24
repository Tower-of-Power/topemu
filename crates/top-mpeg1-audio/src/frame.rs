// SPDX-License-Identifier: MPL-2.0
//! From the body of a frame to sub-band samples (crate header, quirks 1–3).

use crate::bits::Bits;
use crate::header::{Header, Layer, Mode};
use crate::tables::CUBE;

pub(crate) const BANDS: usize = 32;
/// Samples of each sub-band in a layer II frame.
const SLOTS: usize = 36;

/// Sub-band samples in Q26: channel, time, sub-band.
pub(crate) type Bands = [[[i32; BANDS]; SLOTS]; 2];
pub(crate) const SILENCE: Bands = [[[0; BANDS]; SLOTS]; 2];

/// Levels by allocation value from 1 up, for the rows of the tables.
pub(crate) type Row = &'static [u32];
const WIDE: Row = &[
    3, 7, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767, 65535,
];
const MIDDLE: Row = &[
    3, 5, 7, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 65535,
];
const NARROW: Row = &[3, 5, 7, 9, 15, 31, 65535];
const TOP: Row = &[3, 5, 65535];
const LOW: Row = &[
    3, 5, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767,
];
const LOW_REST: Row = &[3, 5, 9, 15, 31, 63, 127];

/// A layer II allocation table: its rows with the sub-band where each ends.
pub(crate) type Table = &'static [(usize, Row)];
const TABLE_27: Table = &[(3, WIDE), (11, MIDDLE), (23, NARROW), (27, TOP)];
const TABLE_30: Table = &[(3, WIDE), (11, MIDDLE), (23, NARROW), (30, TOP)];
const TABLE_8: Table = &[(2, LOW), (8, LOW_REST)];
const TABLE_12: Table = &[(2, LOW), (12, LOW_REST)];

pub(crate) fn table(header: Header) -> Table {
    let per_channel = usize::from(header.kbit) / header.mode.channels();
    match (per_channel, header.sample_hz) {
        (..56, 32_000) => TABLE_12,
        (..56, _) => TABLE_8,
        (96.., 44_100 | 32_000) => TABLE_30,
        _ => TABLE_27,
    }
}

fn row(table: Table, band: usize) -> Row {
    table
        .iter()
        .find(|&&(end, _)| band < end)
        .map_or(&[], |&(_, row)| row)
}

/// The sample of code `c` with `levels` levels and scale factor index
/// `scale`, in Q26 (crate header, quirk 5).
fn sample(code: u32, levels: u32, scale: u32) -> i32 {
    let centred = 2 * i64::from(code) - i64::from(levels - 1);
    let above = centred * CUBE[(scale % 3) as usize];
    let below = i64::from(levels) << (scale / 3);
    let value = (2 * above + below).div_euclid(2 * below);
    i32::try_from(value).unwrap_or(0)
}

/// Decodes a frame body. `None` if it is damaged.
pub(crate) fn decode(header: Header, body: &[u8]) -> Option<Bands> {
    let (stored, body) = if header.protected {
        let (code, body) = body.split_first_chunk()?;
        (Some(u16::from_be_bytes(*code)), body)
    } else {
        (None, body)
    };
    let mut bits = Bits::new(body);
    let mut bands = SILENCE;
    let intact =
        |bits: &Bits<'_>| stored.is_none_or(|code| code == bits.check_code(header.checked()));
    match header.layer {
        Layer::One => layer_one(header, &mut bits, intact, &mut bands)?,
        Layer::Two => layer_two(header, &mut bits, intact, &mut bands)?,
    }
    if header.mode == Mode::Single {
        bands[1] = bands[0];
    }
    (!bits.overrun()).then_some(bands)
}

/// First sub-band whose samples the channels share, below `limit`.
fn bound(header: Header, limit: usize) -> usize {
    match header.mode {
        Mode::Joint { bound } => usize::from(bound).min(limit),
        _ => limit,
    }
}

/// Reads one field per channel and sub-band; above the bound the first
/// channel's serves both.
#[allow(clippy::needless_range_loop, reason = "several arrays share the index")]
fn allocations(
    header: Header,
    limit: usize,
    mut read: impl FnMut(usize) -> u32,
) -> [[u32; BANDS]; 2] {
    let mut levels = [[0; BANDS]; 2];
    let bound = bound(header, limit);
    for band in 0..limit {
        if band < bound {
            for channel in &mut levels[..header.mode.channels()] {
                channel[band] = read(band);
            }
        } else {
            let shared = read(band);
            levels[0][band] = shared;
            levels[1][band] = shared;
        }
    }
    levels
}

#[allow(clippy::needless_range_loop, reason = "several arrays share the index")]
fn layer_one(
    header: Header,
    bits: &mut Bits<'_>,
    intact: impl Fn(&Bits<'_>) -> bool,
    bands: &mut Bands,
) -> Option<()> {
    let channels = header.mode.channels();
    let bound = bound(header, BANDS);
    let mut forbidden = false;
    let widths = allocations(header, BANDS, |_| {
        let code = bits.take(4);
        forbidden |= code == 15;
        // One bit more than the field says; 0 is no samples.
        if code == 0 { 0 } else { code + 1 }
    });
    if forbidden || !intact(bits) {
        return None;
    }
    let mut scales = [[0; BANDS]; 2];
    for band in 0..BANDS {
        for channel in 0..channels {
            if widths[channel][band] != 0 {
                scales[channel][band] = bits.take(6);
            }
        }
    }
    for slot in 0..12 {
        for band in 0..BANDS {
            let separate = if band < bound { channels } else { 1 };
            for channel in 0..separate {
                let width = widths[channel][band];
                if width == 0 {
                    continue;
                }
                // All ones is not a sample, but nothing says that the frame
                // is wrong then; it continues the formula like scale 63.
                let code = bits.take(width);
                let targets = if band < bound {
                    channel..channel + 1
                } else {
                    0..2
                };
                for target in targets {
                    bands[target][slot][band] =
                        sample(code, (1 << width) - 1, scales[target][band]);
                }
            }
        }
    }
    Some(())
}

/// Three samples of one sub-band. `None` for a shared code out of range.
pub(crate) fn granule(bits: &mut Bits<'_>, levels: u32) -> Option<[u32; 3]> {
    let shared = match levels {
        3 => 5,
        5 => 7,
        9 => 10,
        _ => {
            // Every other count in the tables is one less than a power of two.
            let width = levels.count_ones();
            return Some([bits.take(width), bits.take(width), bits.take(width)]);
        }
    };
    let code = bits.take(shared);
    let codes = [
        code % levels,
        code / levels % levels,
        code / (levels * levels),
    ];
    (codes[2] < levels).then_some(codes)
}

#[allow(clippy::needless_range_loop, reason = "several arrays share the index")]
fn layer_two(
    header: Header,
    bits: &mut Bits<'_>,
    intact: impl Fn(&Bits<'_>) -> bool,
    bands: &mut Bands,
) -> Option<()> {
    let table = table(header);
    let limit = table.last().map_or(0, |&(end, _)| end);
    let channels = header.mode.channels();
    let bound = bound(header, limit);
    let levels = allocations(header, limit, |band| {
        let row = row(table, band);
        let code = bits.take((row.len() + 1).trailing_zeros());
        if code == 0 { 0 } else { row[code as usize - 1] }
    });
    let mut selections = [[0; BANDS]; 2];
    for band in 0..limit {
        for channel in 0..channels {
            if levels[channel][band] != 0 {
                selections[channel][band] = bits.take(2);
            }
        }
    }
    if !intact(bits) {
        return None;
    }
    // Scale factors of the three parts of the frame.
    let mut scales = [[[0; 3]; BANDS]; 2];
    for band in 0..limit {
        for channel in 0..channels {
            if levels[channel][band] == 0 {
                continue;
            }
            let mut next = || bits.take(6);
            let first = next();
            scales[channel][band] = match selections[channel][band] {
                0 => [first, next(), next()],
                1 => [first, first, next()],
                2 => [first; 3],
                _ => {
                    let rest = next();
                    [first, rest, rest]
                }
            };
        }
    }
    for part in 0..12 {
        for band in 0..limit {
            let separate = if band < bound { channels } else { 1 };
            for channel in 0..separate {
                let count = levels[channel][band];
                if count == 0 {
                    continue;
                }
                let codes = granule(bits, count)?;
                let targets = if band < bound {
                    channel..channel + 1
                } else {
                    0..2
                };
                for target in targets {
                    let scale = scales[target][band][part / 4];
                    for (offset, code) in codes.into_iter().enumerate() {
                        bands[target][3 * part + offset][band] = sample(code, count, scale);
                    }
                }
            }
        }
    }
    Some(())
}

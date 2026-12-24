// SPDX-License-Identifier: MPL-2.0
//! The arithmetic of one 8x8 block: run-length decode with
//! dequantisation, the inverse transform and the conversion to pixels
//! (crate header, notes 2 to 10). Pure functions over arrays; the caller
//! owns the queues.

use crate::END_OF_BLOCK;
use crate::tables::ZAGZIG;

/// 1.402 with 16 fraction bits. The hardware width is not known (U-4562).
const RED_CR: i64 = 91_881;
/// 1.772 with 16 fraction bits.
const BLUE_CB: i64 = 116_130;
/// 0.3437 with 16 fraction bits.
const GREEN_CB: i64 = 22_525;
/// 0.7143 with 16 fraction bits.
const GREEN_CR: i64 = 46_812;
/// One, with the fraction bits of the constants above.
const ONE: i64 = 65_536;

/// The signed 10-bit field in bits 9..0 of a stream word.
fn signed10(word: u16) -> i32 {
    i32::from((word & 0x3ff) ^ 0x200) - 0x200
}

/// Decodes one run-length block and applies the quantisation table.
///
/// `input` starts at a block boundary; padding words there are skipped.
/// Returns the coefficients in raster order and the number of words
/// used, including the word that ended the block. Returns `None` when
/// `input` ends before the block does, so the caller can wait for more.
///
/// The divisions truncate toward zero, as the reference formula reads
/// (U-4561).
#[must_use]
pub fn decode_block(input: &[u16], table: &[u8; 64]) -> Option<([i16; 64], usize)> {
    let mut used = 0;
    let mut word = END_OF_BLOCK;
    while word == END_OF_BLOCK {
        word = *input.get(used)?;
        used += 1;
    }
    let scale = i32::from(word >> 10);
    let mut out = [0i16; 64];
    let mut scan = 0usize;
    let mut value = signed10(word) * i32::from(table[0]);
    loop {
        if scale == 0 {
            value = signed10(word) * 2;
        }
        let slot = if scale == 0 {
            scan
        } else {
            usize::from(ZAGZIG[scan])
        };
        out[slot] = value.clamp(-0x400, 0x3ff) as i16;
        word = *input.get(used)?;
        used += 1;
        scan += usize::from(word >> 10) + 1;
        if scan > 63 {
            return Some((out, used));
        }
        value = (signed10(word) * i32::from(table[scan]) * scale + 4) / 8;
    }
}

/// The two-pass inverse transform of one block with the loaded scale
/// table. Only the upper 13 bits of each table entry take part.
///
/// The rounding follows the reference formula, which its authors mark as
/// approximate (U-4561).
#[must_use]
pub fn inverse_transform(block: &[i16; 64], scale: &[i16; 64]) -> [i16; 64] {
    let mut source = [0i64; 64];
    for (wide, &narrow) in source.iter_mut().zip(block) {
        *wide = i64::from(narrow);
    }
    let mut target = [0i64; 64];
    for _pass in 0..2 {
        for x in 0..8 {
            for y in 0..8 {
                let mut sum = 0i64;
                for z in 0..8 {
                    sum += source[y + z * 8] * i64::from(scale[x + z * 8] >> 3);
                }
                target[x + y * 8] = (sum + 0xfff) / 0x2000;
            }
        }
        core::mem::swap(&mut source, &mut target);
    }
    let mut out = [0i16; 64];
    for (narrow, &wide) in out.iter_mut().zip(&source) {
        *narrow = wide.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
    }
    out
}

/// Saturates a sample to a signed byte and applies the output sign rule.
fn pixel(sample: i64, signed: bool) -> u8 {
    let byte = sample.clamp(-128, 127) as u8;
    if signed { byte } else { byte ^ 0x80 }
}

/// Converts one luma block of a colour macroblock to pixels.
///
/// `quadrant` is the luma block number, 0..=3 for Y1..Y4. The result is
/// `[red, green, blue]` per pixel in raster order.
#[must_use]
pub fn colour_block(
    cr: &[i16; 64],
    cb: &[i16; 64],
    luma: &[i16; 64],
    quadrant: u8,
    signed: bool,
) -> [[u8; 3]; 64] {
    let left = usize::from(quadrant & 1) * 4;
    let top = usize::from((quadrant >> 1) & 1) * 4;
    let mut out = [[0u8; 3]; 64];
    for (index, (colours, &sample)) in out.iter_mut().zip(luma).enumerate() {
        let chroma = left + index % 8 / 2 + (top + index / 16) * 8;
        let red_part = i64::from(cr[chroma]);
        let blue_part = i64::from(cb[chroma]);
        let base = i64::from(sample);
        let red = (RED_CR * red_part) / ONE;
        let green = (-GREEN_CB * blue_part - GREEN_CR * red_part) / ONE;
        let blue = (BLUE_CB * blue_part) / ONE;
        *colours = [
            pixel(base + red, signed),
            pixel(base + green, signed),
            pixel(base + blue, signed),
        ];
    }
    out
}

/// Converts one luma block of a monochrome picture to 8-bit pixels.
#[must_use]
pub fn mono_block(luma: &[i16; 64], signed: bool) -> [u8; 64] {
    let mut out = [0u8; 64];
    for (grey, &sample) in out.iter_mut().zip(luma) {
        let nine = ((i64::from(sample) & 0x1ff) ^ 0x100) - 0x100;
        *grey = pixel(nine, signed);
    }
    out
}

/// Joins pixel bytes into words, the first byte in the lowest bits.
fn words<const N: usize>(bytes: impl Iterator<Item = u8>) -> [u32; N] {
    let mut out = [0u32; N];
    for (index, byte) in bytes.take(N * 4).enumerate() {
        out[index / 4] |= u32::from(byte) << (index % 4 * 8);
    }
    out
}

/// Packs a monochrome block at 4 bits per pixel (crate header, note 13).
#[must_use]
pub fn pack_mono4(pixels: &[u8; 64]) -> [u32; 8] {
    words(
        pixels
            .chunks_exact(2)
            .map(|pair| (pair[0] >> 4) | (pair[1] & 0xf0)),
    )
}

/// Packs a monochrome block at 8 bits per pixel (crate header, note 13).
#[must_use]
pub fn pack_mono8(pixels: &[u8; 64]) -> [u32; 16] {
    words(pixels.iter().copied())
}

/// Packs a colour block at 24 bits per pixel (crate header, note 13).
#[must_use]
pub fn pack_colour24(pixels: &[[u8; 3]; 64]) -> [u32; 48] {
    words(pixels.iter().flatten().copied())
}

/// Packs a colour block at 15 bits per pixel (crate header, note 13).
/// `bit15` is the value of the top bit of every pixel.
#[must_use]
pub fn pack_colour15(pixels: &[[u8; 3]; 64], bit15: bool) -> [u32; 32] {
    words(pixels.iter().flat_map(|&[red, green, blue]| {
        let colour = u16::from(red >> 3)
            | (u16::from(green >> 3) << 5)
            | (u16::from(blue >> 3) << 10)
            | (u16::from(bit15) << 15);
        colour.to_le_bytes()
    }))
}

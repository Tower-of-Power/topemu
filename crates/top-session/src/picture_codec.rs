// SPDX-License-Identifier: MPL-2.0
//! Lossless packing of stored pictures with four bytes per pixel.
//!
//! The stream is the chunk stream of the QOI image format, without the file
//! header and the end marker, because the caller already knows the size. It
//! needs one pass, a 64-entry table and no dependency, and it shrinks both
//! drawn and filmed pictures. Each pixel is one of:
//!
//! | first byte | meaning |
//! |---|---|
//! | `00iiiiii` | the pixel in slot `i` of the table of recent pixels |
//! | `01xxyyzz` | small step from the previous pixel, -2 to 1 a channel |
//! | `10gggggg` | larger step, -32 to 31, with a second byte for the others |
//! | `11nnnnnn` | the previous pixel, 1 to 62 times |
//! | `11111110` | three literal channels |
//! | `11111111` | four literal channels |
//!
//! All four bytes of a pixel are kept, also the one a display ignores, so
//! that a picture is restored byte for byte. There is one difference from
//! the format: the pixel before the first one is all zero, not opaque black,
//! because the spare byte of our pictures is zero.
//!
//! # References
//! - "The Quite OK Image Format", specification 1.0, 2022-01-05, qoiformat.org.

use alloc::{boxed::Box, vec, vec::Vec};

use top_host_api::{PixelCode, StateError};

type Pixel = [u8; 4];

const STEP: u8 = 0x40;
const LUMA: u8 = 0x80;
const RUN: u8 = 0xc0;
const THREE: u8 = 0xfe;
const FOUR: u8 = 0xff;
/// Longest run. The next two codes are the literals.
const LONGEST_RUN: u8 = 62;

/// Colour codes as the four-byte pixels that [`pack`] takes.
pub(crate) fn code_pixels(codes: &[PixelCode]) -> Vec<u8> {
    let mut pixels = vec![0; codes.len() * 4];
    for (pixel, code) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(codes) {
        *pixel = code.0.to_le_bytes();
    }
    pixels
}

/// The colour codes that [`code_pixels`] wrote.
pub(crate) fn pixel_codes(pixels: &[u8]) -> Vec<PixelCode> {
    let (pixels, _) = pixels.as_chunks::<4>();
    pixels
        .iter()
        .map(|&pixel| PixelCode(u32::from_le_bytes(pixel)))
        .collect()
}

fn slot(pixel: Pixel) -> u8 {
    let sum = pixel
        .iter()
        .zip([3, 5, 7, 11])
        .fold(0_u8, |sum, (&byte, weight)| {
            sum.wrapping_add(byte.wrapping_mul(weight))
        });
    sum % 64
}

/// Pack whole pixels. `None` when that saves no space, or when `raw` does not
/// hold whole pixels.
pub(crate) fn pack(raw: &[u8]) -> Option<Box<[u8]>> {
    if raw.len() % 4 != 0 {
        return None;
    }
    let mut packed = Vec::new();
    let mut seen = [[0; 4]; 64];
    let mut previous: Pixel = [0; 4];
    let mut run = 0;
    for pixel in raw.chunks_exact(4) {
        let pixel = [pixel[0], pixel[1], pixel[2], pixel[3]];
        if pixel == previous {
            run += 1;
            if run == LONGEST_RUN {
                packed.push(RUN | (run - 1));
                run = 0;
            }
            continue;
        }
        if run > 0 {
            packed.push(RUN | (run - 1));
            run = 0;
        }
        let slot = slot(pixel);
        if seen[usize::from(slot)] == pixel {
            packed.push(slot);
        } else {
            seen[usize::from(slot)] = pixel;
            push_new(&mut packed, previous, pixel);
        }
        previous = pixel;
        if packed.len() >= raw.len() {
            return None;
        }
    }
    if run > 0 {
        packed.push(RUN | (run - 1));
    }
    (packed.len() < raw.len()).then(|| packed.into_boxed_slice())
}

fn push_new(packed: &mut Vec<u8>, previous: Pixel, pixel: Pixel) {
    let [a, b, c, spare] = pixel;
    if spare != previous[3] {
        packed.extend([FOUR, a, b, c, spare]);
        return;
    }
    let [da, db, dc] = [0, 1, 2].map(|i| pixel[i].wrapping_sub(previous[i]));
    let small = [da, db, dc].map(|step| step.wrapping_add(2));
    if small.iter().all(|&step| step < 4) {
        packed.push(STEP | (small[0] << 4) | (small[1] << 2) | small[2]);
        return;
    }
    let middle = db.wrapping_add(32);
    let outer = [da, dc].map(|step| step.wrapping_sub(db).wrapping_add(8));
    if middle < 64 && outer.iter().all(|&step| step < 16) {
        packed.extend([LUMA | middle, (outer[0] << 4) | outer[1]]);
    } else {
        packed.extend([THREE, a, b, c]);
    }
}

/// Restore exactly `len` bytes.
///
/// # Errors
/// Returns [`StateError::Invalid`] for a stream that ends early, holds more
/// than `len` bytes, or when `len` is not a whole number of pixels.
pub(crate) fn unpack(mut packed: &[u8], len: usize) -> Result<Vec<u8>, StateError> {
    let mut raw = Vec::with_capacity(len);
    let mut seen = [[0; 4]; 64];
    let mut pixel: Pixel = [0; 4];
    while let Some((&code, rest)) = packed.split_first() {
        packed = rest;
        let mut count = 1;
        match code {
            FOUR => pixel = take(&mut packed)?,
            THREE => {
                let [a, b, c] = take(&mut packed)?;
                pixel = [a, b, c, pixel[3]];
            }
            RUN.. => count = usize::from(code - RUN) + 1,
            LUMA.. => {
                let [outer] = take(&mut packed)?;
                let middle = (code - LUMA).wrapping_sub(32);
                let near = middle.wrapping_sub(8);
                step(
                    &mut pixel,
                    [
                        near.wrapping_add(outer >> 4),
                        middle,
                        near.wrapping_add(outer & 15),
                    ],
                );
            }
            STEP.. => step(
                &mut pixel,
                [code >> 4, code >> 2, code].map(|bits| (bits & 3).wrapping_sub(2)),
            ),
            _ => pixel = seen[usize::from(code)],
        }
        seen[usize::from(slot(pixel))] = pixel;
        if count * 4 > len - raw.len() {
            return Err(StateError::Invalid);
        }
        for _ in 0..count {
            raw.extend_from_slice(&pixel);
        }
    }
    if raw.len() == len {
        Ok(raw)
    } else {
        Err(StateError::Invalid)
    }
}

fn step(pixel: &mut Pixel, steps: [u8; 3]) {
    for (byte, step) in pixel.iter_mut().zip(steps) {
        *byte = byte.wrapping_add(step);
    }
}

fn take<const N: usize>(packed: &mut &[u8]) -> Result<[u8; N], StateError> {
    let (bytes, rest) = packed.split_first_chunk().ok_or(StateError::Invalid)?;
    *packed = rest;
    Ok(*bytes)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    /// A fixed sequence of unrelated bytes.
    fn noise(seed: u32) -> impl Iterator<Item = u8> {
        let mut state = seed;
        core::iter::repeat_with(move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[1]
        })
    }

    #[test]
    fn known_chunks() {
        for (raw, packed) in [
            (&[0, 0, 0, 0, 0, 0, 0, 0][..], &[RUN | 1][..]),
            (&[1, 0, 255, 0], &[STEP | 0b11_10_01]),
            // Steps of 20, 25 and 18: 5 less and 7 less than the middle one.
            (&[20, 25, 18, 0], &[LUMA | 0x39, 0x31]),
            // Back to a pixel already seen, in slot 3 + 5 + 7.
            (
                &[1, 1, 1, 0, 0, 0, 0, 0, 1, 1, 1, 0],
                &[STEP | 0b11_11_11, 0, 15],
            ),
        ] {
            assert_eq!(pack(raw).as_deref(), Some(packed));
            assert_eq!(unpack(packed, raw.len()).unwrap(), raw);
        }
        assert_eq!(
            unpack(&[FOUR, 9, 8, 7, 6, THREE, 90, 80, 70], 8).unwrap(),
            [9, 8, 7, 6, 90, 80, 70, 6]
        );
    }

    #[test]
    fn restores_every_byte_of_mixed_pictures() {
        for seed in 1..200 {
            let mut source = noise(seed);
            let mut next = || source.next().unwrap();
            let mut raw = Vec::new();
            let mut pixel: Pixel = [0; 4];
            while raw.len() < 4 * 700 {
                let spread = next();
                let count = match next() % 6 {
                    // Runs, also longer than one code holds.
                    0 => usize::from(next()),
                    // Steps of every size, across the ends of the byte range.
                    1 | 2 => {
                        for byte in &mut pixel[..3] {
                            *byte = byte.wrapping_add(next() % 5).wrapping_sub(2);
                        }
                        1
                    }
                    3 => {
                        for byte in &mut pixel[..3] {
                            *byte = byte.wrapping_add(spread).wrapping_add(next() % 18);
                        }
                        1
                    }
                    // The spare byte changes too.
                    4 => {
                        pixel = [next(), next(), next(), next()];
                        1
                    }
                    _ => {
                        pixel = [spread % 3; 4];
                        1
                    }
                };
                for _ in 0..count {
                    raw.extend_from_slice(&pixel);
                }
            }
            let packed = pack(&raw).unwrap();
            assert_eq!(unpack(&packed, raw.len()).unwrap(), raw, "seed {seed}");
        }
    }

    #[test]
    fn declines_what_it_cannot_shrink() {
        assert_eq!(pack(&[]), None);
        assert_eq!(pack(&[0; 7]), None);
        assert_eq!(pack(&noise(1).take(4096).collect::<Vec<_>>()), None);
    }

    #[test]
    fn refuses_damaged_streams() {
        let raw: Vec<u8> = noise(7).take(64).chain(vec![5; 256]).collect();
        let packed = pack(&raw).unwrap();
        for end in 0..packed.len() {
            assert_eq!(unpack(&packed[..end], raw.len()), Err(StateError::Invalid));
        }
        for len in [0, 4, raw.len() - 1, raw.len() + 1, raw.len() + 4] {
            assert_eq!(unpack(&packed, len), Err(StateError::Invalid));
        }
    }
}

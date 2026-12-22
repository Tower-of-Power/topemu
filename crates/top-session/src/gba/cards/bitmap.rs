// SPDX-License-Identifier: MPL-2.0
//! Dotcode geometry and uncompressed Windows bitmap transport.

use alloc::{boxed::Box, vec, vec::Vec};

use super::{CardError, GEOMETRIES, Geometry, RAW_BLOCK};

const ALIGN: [usize; 12] = [8, 10, 12, 14, 16, 18, 21, 23, 25, 27, 29, 31];
const SYMBOLS: [u8; 16] = [
    0, 1, 2, 0x12, 4, 5, 6, 0x16, 8, 9, 10, 0x14, 12, 13, 0x11, 0x10,
];

fn address(index: usize) -> u16 {
    (1..=index).fold(0x03ff, |word, i| {
        let lowbit = 1u16 << i.trailing_zeros();
        let mut delta = 0x0769 * lowbit;
        if i % 8 == 0 {
            delta ^= 0x0769;
        }
        if i % 16 == 0 {
            delta ^= 0x0ed2;
        }
        if i % 32 == 0 {
            delta ^= 0x1da4 ^ 0x0769;
        }
        word ^ delta
    })
}

fn fixed(g: Geometry, mut dot: impl FnMut(usize, usize, bool)) {
    let first = if g.short() { 1 } else { 25 };
    for boundary in 0..=g.blocks {
        let x = boundary * 35;
        for top in [0, 35] {
            for y in 0..5 {
                for dx in 0..5 {
                    let corner = (dx == 0 || dx == 4) && (y == 0 || y == 4);
                    dot(x + dx, top + y, !corner);
                }
            }
        }
        let word = address(first + boundary);
        for y in 7..=31 {
            dot(
                x + 2,
                y,
                y == 7 || (y >= 16 && word & (0x8000 >> (y - 16)) != 0),
            );
        }
        if boundary < g.blocks {
            for y in [2, 37] {
                for dx in ALIGN {
                    dot(x + dx, y, true);
                }
            }
        }
    }
}

fn cells(block: usize) -> impl Iterator<Item = (usize, usize)> {
    (4..=35).flat_map(move |y| {
        let columns = if (7..=32).contains(&y) {
            3..=36
        } else {
            7..=32
        };
        columns.map(move |x| (block * 35 + x, y))
    })
}

fn get(dots: &[u8], stride: usize, x: usize, y: usize) -> bool {
    dots[y * stride + x / 8] & (0x80 >> (x % 8)) != 0
}

fn set(dots: &mut [u8], stride: usize, x: usize, y: usize) {
    dots[y * stride + x / 8] |= 0x80 >> (x % 8);
}

pub(super) fn render(g: Geometry, raw: &[u8]) -> Box<[u8]> {
    let stride = g.width().div_ceil(8);
    let mut dots = vec![0; stride * 40];
    fixed(g, |x, y, black| {
        if black {
            set(&mut dots, stride, x, y);
        }
    });
    for (b, block) in raw.chunks_exact(RAW_BLOCK).enumerate() {
        let bits = block
            .iter()
            .flat_map(|&byte| {
                [
                    SYMBOLS[usize::from(byte >> 4)],
                    SYMBOLS[usize::from(byte & 15)],
                ]
            })
            .flat_map(|symbol| (0..5).rev().map(move |bit| symbol & (1 << bit) != 0));
        for ((x, y), black) in cells(b).zip(bits) {
            if black {
                set(&mut dots, stride, x, y);
            }
        }
    }
    dots.into_boxed_slice()
}

fn missing_block(dots: &[u8], stride: usize, b: usize) -> bool {
    let x = b * 35;
    !ALIGN
        .iter()
        .any(|&dx| get(dots, stride, x + dx, 2) || get(dots, stride, x + dx, 37))
        && !cells(b).any(|(x, y)| get(dots, stride, x, y))
}

pub(super) fn extract(g: Geometry, dots: &[u8]) -> (Vec<u8>, Vec<bool>) {
    let stride = g.width().div_ceil(8);
    let mut raw = vec![0; g.raw_len()];
    let mut erased = vec![false; g.raw_len()];
    for b in 0..g.blocks {
        let mut cells = cells(b);
        if missing_block(dots, stride, b) {
            erased[b * RAW_BLOCK..(b + 1) * RAW_BLOCK].fill(true);
            continue;
        }
        for i in b * RAW_BLOCK..(b + 1) * RAW_BLOCK {
            for _ in 0..2 {
                let symbol = cells.by_ref().take(5).fold(0, |acc, (x, y)| {
                    acc << 1 | u8::from(get(dots, stride, x, y))
                });
                raw[i] <<= 4;
                if let Some(nibble) = SYMBOLS.iter().position(|&s| s == symbol) {
                    raw[i] |= u8::try_from(nibble).unwrap_or_default();
                } else {
                    erased[i] = true;
                }
            }
        }
    }
    (raw, erased)
}

struct Bitmap<'a> {
    pixels: &'a [u8],
    width: usize,
    height: usize,
    stride: usize,
    bottom_up: bool,
    black_bit: bool,
}

impl<'a> Bitmap<'a> {
    fn parse(bytes: &'a [u8]) -> Option<Self> {
        let word = |i| bytes.get(i..i + 2)?.try_into().ok().map(u16::from_le_bytes);
        let dword = |i| bytes.get(i..i + 4)?.try_into().ok().map(u32::from_le_bytes);
        let long = |i| bytes.get(i..i + 4)?.try_into().ok().map(i32::from_le_bytes);
        if !bytes.starts_with(b"BM")
            || dword(14)? < 40
            || word(26)? != 1
            || word(28)? != 1
            || dword(30)? != 0
            || !matches!(dword(46)?, 0 | 2)
        {
            return None;
        }
        let file_size = usize::try_from(dword(2)?).ok()?;
        let offset = usize::try_from(dword(10)?).ok()?;
        let palette = 14usize.checked_add(usize::try_from(dword(14)?).ok()?)?;
        let palette_end = palette.checked_add(8)?;
        if palette_end > offset || file_size != bytes.len() {
            return None;
        }
        let [b0, g0, r0, _, b1, g1, r1, _] =
            *bytes.get(palette..palette_end)?.first_chunk::<8>()?;
        let brightness = |b, g, r| 114 * u32::from(b) + 587 * u32::from(g) + 299 * u32::from(r);
        let first = brightness(b0, g0, r0);
        let second = brightness(b1, g1, r1);
        let width = usize::try_from(long(18)?).ok()?;
        let signed_height = long(22)?;
        let height = usize::try_from(signed_height.unsigned_abs()).ok()?;
        let stride = width.div_ceil(32).checked_mul(4)?;
        let limit = offset.checked_add(height.checked_mul(stride)?)?;
        if first == second || width == 0 || height == 0 || limit > file_size {
            return None;
        }
        Some(Self {
            pixels: &bytes[offset..limit],
            width,
            height,
            stride,
            bottom_up: signed_height > 0,
            black_bit: second < first,
        })
    }

    fn pixel(&self, x: usize, y: usize) -> bool {
        let y = if self.bottom_up {
            self.height - 1 - y
        } else {
            y
        };
        get(self.pixels, self.stride, x, y) == self.black_bit
    }

    fn raster(&self, g: Geometry, border: usize, scale: usize, reverse: bool) -> Option<Box<[u8]>> {
        let stride = g.width().div_ceil(8);
        let mut dots = vec![0; stride * 40];
        for y in 0..40 + border * 2 {
            for x in 0..g.width() + border * 2 {
                let src_x = x * scale;
                let src_y = y * scale;
                let black = self.pixel(src_x, src_y);
                if (src_y..src_y + scale)
                    .any(|sy| (src_x..src_x + scale).any(|sx| self.pixel(sx, sy) != black))
                {
                    return None;
                }
                if !black {
                    continue;
                }
                let x = x.checked_sub(border)?;
                let y = y.checked_sub(border)?;
                if x >= g.width() || y >= 40 {
                    return None;
                }
                if reverse {
                    set(&mut dots, stride, g.width() - 1 - x, 39 - y);
                } else {
                    set(&mut dots, stride, x, y);
                }
            }
        }
        let missing: Vec<_> = (0..g.blocks)
            .map(|b| missing_block(&dots, stride, b))
            .collect();
        if missing.iter().all(|&missing| missing) {
            return None;
        }
        let mut valid = true;
        fixed(g, |x, y, black| {
            let b = x / 35;
            let ignored = missing.get(b) == Some(&true) || (b == g.blocks && missing[b - 1]);
            if !ignored {
                valid &= get(&dots, stride, x, y) == black;
            }
        });
        valid.then(|| dots.into_boxed_slice())
    }
}

pub(super) fn normalize(bytes: &[u8]) -> Result<(Geometry, Box<[u8]>), CardError> {
    let bmp = Bitmap::parse(bytes).ok_or(CardError::Format)?;
    let mut result = None;
    for g in GEOMETRIES {
        for border in [0, 2] {
            let height = 40 + 2 * border;
            let scale = bmp.height / height;
            if scale == 0
                || height * scale != bmp.height
                || (g.width() + 2 * border).checked_mul(scale) != Some(bmp.width)
            {
                continue;
            }
            for reverse in [false, true] {
                if let Some(raster) = bmp.raster(g, border, scale, reverse) {
                    if result.replace((g, raster)).is_some() {
                        return Err(CardError::Ambiguous);
                    }
                }
            }
        }
    }
    result.ok_or(CardError::Geometry)
}

pub(super) fn export(dots: &[u8], raster_stride: usize) -> Vec<u8> {
    let width: u32 = if raster_stride == 80 { 639 } else { 989 };
    let stride = width.div_ceil(32) as usize * 4;
    let size = 62 + 44 * stride;
    let mut bmp = vec![0; size];
    bmp[..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&u32::try_from(size).unwrap_or_default().to_le_bytes());
    bmp[10..14].copy_from_slice(&62u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&width.to_le_bytes());
    bmp[22..26].copy_from_slice(&44u32.to_le_bytes());
    bmp[26..30].copy_from_slice(&[1, 0, 1, 0]);
    bmp[34..38].copy_from_slice(&u32::try_from(size - 62).unwrap_or_default().to_le_bytes());
    bmp[46..50].copy_from_slice(&2u32.to_le_bytes());
    bmp[54..57].fill(0xff);
    for y in 0..40 {
        for x in 0..width as usize - 4 {
            if get(dots, raster_stride, x, y) {
                set(&mut bmp[62..], stride, x + 2, 41 - y);
            }
        }
    }
    bmp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_address_vectors() {
        assert_eq!(
            [1, 2, 8, 19, 25, 32, 53].map(address),
            [0x0496, 0x0a44, 0x227a, 0x4e27, 0x6619, 0x8282, 0xd597]
        );
    }

    #[test]
    fn first_byte_modulation_and_integer_geometry() {
        let g = GEOMETRIES[0];
        let mut raw = vec![0; g.raw_len()];
        raw[0] = 0x37;
        let dots = render(g, &raw);
        assert_eq!(
            (7..17)
                .map(|x| u8::from(get(&dots, 80, x, 4)))
                .collect::<Vec<_>>(),
            [1, 0, 0, 1, 0, 1, 0, 1, 1, 0]
        );
        let bmp = export(&dots, 80);
        assert_eq!(&bmp[18..26], &[127, 2, 0, 0, 44, 0, 0, 0]);
        let (_, decoded) = normalize(&bmp).unwrap();
        assert_eq!(decoded, dots);
    }
}

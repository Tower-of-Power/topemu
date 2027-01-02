// SPDX-License-Identifier: MPL-2.0
//! The arithmetic of one 8x8 block: dequantisation, the inverse transform
//! and the conversion to packed pixels (crate header, notes 4 to 10 and
//! 13). Pure functions; the queues are in the parent module.

/// The signed 10-bit field in bits 9..0 of a stream word.
const fn signed10(word: u16) -> i32 {
    ((word & 0x3ff) ^ 0x200) as i32 - 0x200
}

/// Applies a weight in eighths to the value of a stream word (note 4). The
/// result has four fraction bits. A weight of zero doubles the value.
const fn dequantise(word: u16, weight: i32) -> i16 {
    let value = signed10(word);
    let wide = if weight == 0 {
        value * 2 * 16
    } else {
        // One half less, away from the sign.
        (((value * weight) >> 3) * 16) - value.signum() * 8
    };
    if wide < -0x4000 {
        -0x4000
    } else if wide > 0x3fff {
        0x3fff
    } else {
        wide as i16
    }
}

/// The first value of a block, which the scale does not multiply.
pub(crate) const fn first_coefficient(word: u16, entry: u8) -> i16 {
    let weight = if word >> 10 == 0 { 0 } else { entry as i32 * 8 };
    dequantise(word, weight)
}

/// Any later value of a block.
pub(crate) const fn coefficient(word: u16, entry: u8, scale: u8) -> i16 {
    dequantise(word, entry as i32 * scale as i32)
}

/// Keeps nine bits of a value, then limits it to eight.
fn narrow(value: i32) -> i8 {
    (((value & 0x1ff) ^ 0x100) - 0x100).clamp(-128, 127) as i8
}

/// Adds `values`, each times `factor`, to `sums`.
fn add_scaled(sums: &mut [i32], values: &[i16], factor: i16) {
    for (sum, &value) in sums.iter_mut().zip(values) {
        *sum += i32::from(value) * i32::from(factor);
    }
}

/// Divides a sum of the transform and rounds to the nearest.
const fn settle(sum: i32) -> i32 {
    (sum + 0x4000) >> 15
}

/// The inverse transform of one block with a scale table (note 7).
///
/// `block` holds coefficients in raster order with four fraction bits. The
/// result is in raster order too. A place of the output is a sum over one
/// column and then over one row; here each coefficient goes to all its sums
/// at once, and those of zero, which are most of them, to none.
#[must_use]
pub fn inverse_transform(block: &[i16; 64], scale: &[i16; 64]) -> [i8; 64] {
    let scale = scale.map(|factor| factor >> 3);
    let mut sums = [0i32; 64];
    for (values, factors) in block.chunks_exact(8).zip(scale.chunks_exact(8)) {
        if values.iter().any(|&value| value != 0) {
            for (sums, &factor) in sums.chunks_exact_mut(8).zip(factors) {
                add_scaled(sums, values, factor);
            }
        }
    }
    let half = sums.map(|sum| settle(sum) as i16);
    let mut out = [0i8; 64];
    for (out, values) in out.chunks_exact_mut(8).zip(half.chunks_exact(8)) {
        let mut sums = [0i32; 8];
        for (&value, factors) in values.iter().zip(scale.chunks_exact(8)) {
            if value != 0 {
                add_scaled(&mut sums, factors, value);
            }
        }
        for (out, sum) in out.iter_mut().zip(sums) {
            *out = narrow(settle(sum));
        }
    }
    out
}

/// Converts one luma block of a colour macroblock to unsigned pixels
/// (note 9). `quadrant` is the luma block number, 0..=3 for Y1..Y4.
fn colours(
    cr: &[i8; 64],
    cb: &[i8; 64],
    luma: &[i8; 64],
    quadrant: u8,
) -> impl Iterator<Item = [u8; 3]> {
    let left = usize::from(quadrant & 1) * 4;
    let top = usize::from((quadrant >> 1) & 1) * 32;
    // What each of the 4x4 chroma samples adds to its four pixels.
    let differences: [[i32; 3]; 16] = core::array::from_fn(|index| {
        let chroma = top + index / 4 * 8 + left + index % 4;
        let red = i32::from(cr[chroma]);
        let blue = i32::from(cb[chroma]);
        // The two parts of green lose their low bits before the sum.
        let green = ((-88 * blue) & !0x1f) + ((-183 * red) & !7);
        [359 * red, green, 454 * blue].map(|difference| (difference + 0x80) >> 8)
    });
    luma.iter().enumerate().map(move |(index, &sample)| {
        differences[index / 16 * 4 + index % 8 / 2]
            .map(|difference| narrow(i32::from(sample) + difference) as u8 ^ 0x80)
    })
}

/// Joins pixel bytes into words, the first byte in the lowest bits.
/// Returns the number of words.
fn join(out: &mut [u32; 48], bytes: impl Iterator<Item = u8>) -> u8 {
    let mut count = 0;
    for (index, byte) in bytes.enumerate() {
        let word = &mut out[index / 4];
        if index % 4 == 0 {
            *word = 0;
            count += 1;
        }
        *word |= u32::from(byte) << (index % 4 * 8);
    }
    count
}

/// Eight bits to `bits` with rounding, without passing the highest value.
const fn round(value: u8, bits: u32) -> u8 {
    let drop = 8 - bits;
    value.saturating_add(1 << (drop - 1)) >> drop
}

/// Packs a monochrome block at 4 bits per pixel. Returns the word count.
pub(crate) fn pack_mono4(out: &mut [u32; 48], luma: &[i8; 64], signed: bool) -> u8 {
    let flip = if signed { 0x88 } else { 0 };
    let pixel = |sample: i8| round(sample as u8 ^ 0x80, 4);
    join(
        out,
        luma.chunks_exact(2)
            .map(|pair| (pixel(pair[0]) | (pixel(pair[1]) << 4)) ^ flip),
    )
}

/// Packs a monochrome block at 8 bits per pixel. Returns the word count.
pub(crate) fn pack_mono8(out: &mut [u32; 48], luma: &[i8; 64], signed: bool) -> u8 {
    let flip = if signed { 0 } else { 0x80 };
    join(out, luma.iter().map(|&sample| sample as u8 ^ flip))
}

/// The three planes a colour block is made of.
#[derive(Clone, Copy)]
pub(crate) struct Planes<'a> {
    pub(crate) cr: &'a [i8; 64],
    pub(crate) cb: &'a [i8; 64],
    pub(crate) luma: &'a [i8; 64],
    pub(crate) quadrant: u8,
}

impl Planes<'_> {
    fn pixels(&self) -> impl Iterator<Item = [u8; 3]> {
        colours(self.cr, self.cb, self.luma, self.quadrant)
    }

    /// Packs at 24 bits per pixel. Returns the word count.
    pub(crate) fn pack24(&self, out: &mut [u32; 48], signed: bool) -> u8 {
        let flip = if signed { 0x80 } else { 0 };
        join(out, self.pixels().flatten().map(|byte| byte ^ flip))
    }

    /// Packs at 15 bits per pixel. Returns the word count.
    pub(crate) fn pack15(&self, out: &mut [u32; 48], signed: bool, bit15: bool) -> u8 {
        let flip = (u16::from(bit15) << 15) | if signed { 0x4210 } else { 0 };
        join(
            out,
            self.pixels().flat_map(|colour| {
                let [red, green, blue] = colour.map(|byte| u16::from(round(byte, 5)));
                ((red | (green << 5) | (blue << 10)) ^ flip).to_le_bytes()
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stream word: skip count or scale, and a signed value.
    const fn word(high: u16, value: i16) -> u16 {
        (high << 10) | (value as u16 & 0x3ff)
    }

    #[test]
    fn dequantisation() {
        // 100 * 2, one half less.
        assert_eq!(first_coefficient(word(4, 100), 2), 200 * 16 - 8);
        // Scale zero doubles and keeps the half.
        assert_eq!(first_coefficient(word(0, 100), 9), 200 * 16);
        // -3 * 8 / 8.
        assert_eq!(coefficient(word(0, -3), 2, 4), -3 * 16 + 8);
        // The division rounds down: -3 * 6 / 8 is -3.
        assert_eq!(coefficient(word(0, -3), 2, 3), -3 * 16 + 8);
        assert_eq!(coefficient(word(0, 0), 2, 4), 0);
        assert_eq!(coefficient(word(0, 511), 255, 63), 0x3fff);
        assert_eq!(coefficient(word(0, -512), 255, 63), -0x4000);
    }

    /// The transform against its formula, one place at a time.
    #[test]
    fn transform_is_the_sum_of_its_products() {
        let formula = |block: &[i16; 64], scale: &[i16; 64]| -> [i8; 64] {
            let factor = |k: usize, place: usize| i32::from(scale[k * 8 + place] >> 3);
            let half: [i16; 64] = core::array::from_fn(|at| {
                let sum = (0..8).map(|k| i32::from(block[k * 8 + at % 8]) * factor(k, at / 8));
                ((sum.sum::<i32>() + 0x4000) >> 15) as i16
            });
            core::array::from_fn(|at| {
                let sum = (0..8).map(|k| i32::from(half[at / 8 * 8 + k]) * factor(k, at % 8));
                narrow((sum.sum::<i32>() + 0x4000) >> 15)
            })
        };
        let mut seed = 1u32;
        let mut next = || {
            seed = seed.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
            (seed >> 16) as i16
        };
        for turn in 0..400 {
            // From one coefficient to all of them, small and at the limits.
            let filled = turn % 65;
            let block: [i16; 64] = core::array::from_fn(|at| {
                let value = next() >> (turn % 7 + 1);
                if (at * 37 + turn) % 64 < filled {
                    value
                } else {
                    0
                }
            });
            let any: [i16; 64] = core::array::from_fn(|_| next());
            for scale in [&crate::SCALE_STANDARD, &any] {
                assert_eq!(inverse_transform(&block, scale), formula(&block, scale));
            }
        }
        for edge in [-0x4000, 0x3fff] {
            for scale in [i16::MIN, i16::MAX] {
                let (block, scale) = ([edge; 64], [scale; 64]);
                assert_eq!(inverse_transform(&block, &scale), formula(&block, &scale));
            }
        }
    }

    #[test]
    fn colour_conversion() {
        let zero = [0i8; 64];
        let first = |cr: i8, cb: i8, luma: i8| {
            let (cr, cb, luma) = ([cr; 64], [cb; 64], [luma; 64]);
            colours(&cr, &cb, &luma, 0).next()
        };
        assert_eq!(first(0, 0, 16), Some([0x90; 3]));
        // Red difference 50: +70.1 red, -35.7 green.
        assert_eq!(first(50, 0, 0), Some([0x80 + 70, 0x80 - 36, 0x80]));
        // Blue difference 50: -17.2 green, +88.7 blue.
        assert_eq!(first(0, 50, 0), Some([0x80, 0x80 - 17, 0x80 + 89]));
        assert_eq!(first(0, 0, 127), Some([0xff; 3]));
        // Chroma column 4, row 0 covers the top left of the second block.
        let mut blue = zero;
        blue[4] = 50;
        let lit = |blue: &[i8; 64], quadrant| -> [bool; 64] {
            let mut lit = [false; 64];
            for (lit, pixel) in lit.iter_mut().zip(colours(&zero, blue, &zero, quadrant)) {
                *lit = pixel[2] != 0x80;
            }
            lit
        };
        let expected = |places: [usize; 4]| {
            let mut all = [false; 64];
            for place in places {
                all[place] = true;
            }
            all
        };
        assert_eq!(lit(&blue, 1), expected([0, 1, 8, 9]));
        blue = zero;
        blue[4 * 8 + 3] = 50;
        assert_eq!(lit(&blue, 2), expected([6, 7, 14, 15]));
    }

    #[test]
    fn packing() {
        let mut out = [0u32; 48];
        let mut luma = [0i8; 64];
        luma[..4].copy_from_slice(&[-128, 127, 8, 7]);
        assert_eq!(pack_mono8(&mut out, &luma, false), 16);
        assert_eq!(out[..2], [0x8788_ff00, 0x8080_8080]);
        assert_eq!(pack_mono8(&mut out, &luma, true), 16);
        assert_eq!(out[0], 0x0708_7f80);
        // Rounded to four bits: 0, 15, 9 and 8.
        assert_eq!(pack_mono4(&mut out, &luma, false), 8);
        assert_eq!(out[0], 0x8888_89f0);
        assert_eq!(pack_mono4(&mut out, &luma, true), 8);
        assert_eq!(out[0], 0x0000_0178);

        let planes = Planes {
            cr: &[50; 64],
            cb: &[0; 64],
            luma: &[0; 64],
            quadrant: 0,
        };
        // c6 5c 80 for every pixel.
        assert_eq!(planes.pack24(&mut out, false), 48);
        assert_eq!(out[..3], [0xc680_5cc6, 0x5cc6_805c, 0x805c_c680]);
        assert_eq!(planes.pack15(&mut out, false, true), 32);
        // 25, 12 and 16.
        assert_eq!(out[31], 0xc199_c199);
        assert_eq!(planes.pack15(&mut out, true, false), 32);
        assert_eq!(out[0], 0x0389_0389);
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The vendor's compressed texture formats: ATITC, also called ATC.
//!
//! Each block is 4 × 4 texels, stored row by row from the first row of the image, and all
//! values are little-endian. [`Format`] names the three variants. Images whose sides are not
//! multiples of 4 round up to whole blocks (official, \[1]).
//!
//! # Colour block, 8 bytes
//!
//! | Bits | Content |
//! |---|---|
//! | 0–14 | first colour, 5:5:5, red in the high bits |
//! | 15 | mode |
//! | 16–31 | second colour, 5:6:5, red in the high bits |
//! | 32–63 | sixteen 2-bit indices, first texel in the low bits |
//!
//! Components widen to 8 bits by repeating their high bits at the bottom. With `a` the first
//! colour and `b` the second, the palette is, per component:
//!
//! | Index | Mode 0 | Mode 1 |
//! |---|---|---|
//! | 0 | `a` | 0 |
//! | 1 | `(5a + 3b) >> 3` | `a - (b >> 2)`, not below 0 |
//! | 2 | `(3a + 5b) >> 3` | `a` |
//! | 3 | `b` | `b` |
//!
//! # Alpha block, 8 bytes, before the colour block
//!
//! - Explicit: sixteen 4-bit values, first texel in the low bits; `v` widens to `17v`.
//! - Interpolated: two 8-bit end points `a` and `b`, then sixteen 3-bit indices, first texel
//!   in the low bits. Index 0 is `a` and 1 is `b`. With `a > b`, index `i` from 2 to 7 is
//!   `((8 - i)a + (i - 1)b + 3) / 7`. Otherwise index `i` from 2 to 5 is
//!   `((6 - i)a + (i - 1)b + 2) / 5`, 6 is 0 and 7 is 255.
//!
//! # Confidence
//!
//! | Claim | Confidence |
//! |---|---|
//! | Names, enumerants, block size, image size | official, \[1] |
//! | Block layout, mode bit, order of the two halves | vendor's own decoder \[2]; \[3] and \[4] agree |
//! | Weights 5/8 and 3/8 | \[2]; \[3] uses the same for index 1. \[4] uses 2/3 and 1/3 |
//! | Clamp at 0 in mode 1 | \[2]. \[4] has no clamp |
//! | Rounding of every formula | \[2] only, a host tool. What the graphics core computes is not known (U-5431) |
//!
//! The registry text \[1] says that the details of the format are not disclosed, so nothing
//! about the content of a block is official.
//!
//! # References
//!
//! - \[1] Khronos extension registry, `AMD_compressed_ATC_texture`.
//! - \[2] AMD, Compressonator (the tool \[1] refers to), read for facts:
//!   `cmp_compressonatorlib/ati/compressonatori_tc.c:124`, `:168`, `:300`, `:350` and
//!   `cmp_compressonatorlib/atc/codec_atc.cpp:158`, `:201`, `:226`.
//! - \[3] Binomial, Basis Universal, read for facts: `transcoder/basisu_transcoder.cpp:6375`.
//! - \[4] bimg, read for facts: `src/image.cpp:2927`.

/// A texel: red, green, blue, alpha.
pub type Rgba = [u8; 4];

/// The three variants. The value of each is its enumerant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Format {
    /// `GL_ATC_RGB_AMD`: opaque.
    Rgb = 0x8C92,
    /// `GL_ATC_RGBA_EXPLICIT_ALPHA_AMD`.
    ExplicitAlpha = 0x8C93,
    /// `GL_ATC_RGBA_INTERPOLATED_ALPHA_AMD`.
    InterpolatedAlpha = 0x87EE,
}

impl Format {
    /// The variant an internal-format enumerant names.
    #[must_use]
    pub const fn from_enumerant(value: u32) -> Option<Self> {
        match value {
            0x8C92 => Some(Self::Rgb),
            0x8C93 => Some(Self::ExplicitAlpha),
            0x87EE => Some(Self::InterpolatedAlpha),
            _ => None,
        }
    }

    /// Bytes per block.
    #[must_use]
    pub const fn block_bytes(self) -> usize {
        match self {
            Self::Rgb => 8,
            Self::ExplicitAlpha | Self::InterpolatedAlpha => 16,
        }
    }

    /// Bytes of an image of `width` × `height` texels, or `None` when it does not fit.
    #[must_use]
    pub const fn image_bytes(self, width: usize, height: usize) -> Option<usize> {
        match width.div_ceil(4).checked_mul(height.div_ceil(4)) {
            Some(blocks) => blocks.checked_mul(self.block_bytes()),
            None => None,
        }
    }
}

/// Widen a 5-bit component.
const fn widen5(value: u32) -> u32 {
    let v = value & 0x1F;
    v << 3 | v >> 2
}

/// Widen a 6-bit component.
const fn widen6(value: u32) -> u32 {
    let v = value & 0x3F;
    v << 2 | v >> 4
}

/// The palette of a colour block, by index, then by component.
fn palette(colors: u32) -> [[u32; 3]; 4] {
    let a = [widen5(colors >> 10), widen5(colors >> 5), widen5(colors)];
    let b = [
        widen5(colors >> 27),
        widen6(colors >> 21),
        widen5(colors >> 16),
    ];
    let each = |f: fn(u32, u32) -> u32| core::array::from_fn(|i| f(a[i], b[i]));
    if colors & 0x8000 == 0 {
        [
            a,
            each(|a, b| (5 * a + 3 * b) >> 3),
            each(|a, b| (3 * a + 5 * b) >> 3),
            b,
        ]
    } else {
        [[0; 3], each(|a, b| a.saturating_sub(b >> 2)), a, b]
    }
}

/// The alpha values an interpolated block's 3-bit indices choose from.
fn alpha_ramp(a: u64, b: u64) -> [u64; 8] {
    core::array::from_fn(|index| {
        let i = index as u64;
        match i {
            0 => a,
            1 => b,
            _ if a > b => ((8 - i) * a + (i - 1) * b + 3) / 7,
            2..=5 => ((6 - i) * a + (i - 1) * b + 2) / 5,
            6 => 0,
            _ => 255,
        }
    })
}

/// Decode one block into sixteen texels, row by row. `None` when `block` does not have
/// exactly [`Format::block_bytes`] bytes.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "every palette, ramp and widened value is at most 255"
)]
pub fn decode_block(format: Format, block: &[u8]) -> Option<[Rgba; 16]> {
    if block.len() != format.block_bytes() {
        return None;
    }
    let color = u64::from_le_bytes(*block.last_chunk()?);
    let alpha = u64::from_le_bytes(*block.first_chunk()?);
    let palette = palette(color as u32);
    let ramp = alpha_ramp(alpha & 0xFF, alpha >> 8 & 0xFF);
    Some(core::array::from_fn(|texel| {
        let [r, g, b] = palette[(color >> (32 + 2 * texel) & 3) as usize];
        let a = match format {
            Format::Rgb => 255,
            Format::ExplicitAlpha => (alpha >> (4 * texel) & 15) * 17,
            Format::InterpolatedAlpha => ramp[(alpha >> (16 + 3 * texel) & 7) as usize],
        };
        [r as u8, g as u8, b as u8, a as u8]
    }))
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: MPL-2.0
//! `HuC6261` colour arithmetic, all integer: palette format, chroma key,
//! cellophane and the presentation matrix.

use super::{B_U, B_V, G_U, G_V, R_U, R_V, RGB_SHIFT};

/// One YUV colour. Neutral chroma is `0x80`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Yuv {
    pub y: u8,
    pub u: u8,
    pub v: u8,
}

impl Yuv {
    /// `Y = 0` with neutral chroma.
    pub const BLACK: Self = Self::new(0, 0x80, 0x80);

    #[must_use]
    pub const fn new(y: u8, u: u8, v: u8) -> Self {
        Self { y, u, v }
    }

    /// Widen a palette entry (also the `CCR` format): Y in bits 8..15, U in 4..7,
    /// V in 0..3.
    #[must_use]
    pub const fn from_palette(entry: u16) -> Self {
        let [y, uv] = entry.to_be_bytes();
        Self::new(y, uv & 0xF0, uv << 4)
    }

    /// Whether the chroma key `CKY`, `CKU`, `CKV` covers this colour. Each register
    /// holds the minimum in its low byte and the maximum in its high byte.
    pub(super) fn keyed(self, key: [u16; 3]) -> bool {
        [self.y, self.u, self.v]
            .into_iter()
            .zip(key)
            .all(|(value, range)| {
                let [min, max] = range.to_le_bytes();
                min <= value && value <= max
            })
    }

    /// Cellophane of `upper` over `lower` with their coefficient registers.
    pub(super) fn blend(upper: Self, lower: Self, upper_k: u16, lower_k: u16) -> Self {
        // Coefficients 9..15 keep the low 8 bits of each product.
        let luma = |y: u8, k: u16| u16::from(y) * (k & 0xF) / 8 % 256;
        let chroma = |c: u8, k: u16| {
            let product = (i16::from(c) - 128) * i16::from(k.to_le_bytes()[0] & 0xF) / 8;
            i16::from(i8::from_le_bytes([product.to_le_bytes()[0]]))
        };
        let clamp = |value: i16| u8::try_from(value.clamp(0, 255)).unwrap_or(0);
        let mix = |a: u8, b: u8, shift: u16| {
            clamp(chroma(a, upper_k >> shift) + chroma(b, lower_k >> shift) + 128)
        };
        let y = (luma(upper.y, upper_k >> 8) + luma(lower.y, lower_k >> 8)).min(255);
        Self::new(
            y.to_le_bytes()[0],
            mix(upper.u, lower.u, 4),
            mix(upper.v, lower.v, 0),
        )
    }

    /// Presentation RGB (U-1744).
    #[must_use]
    pub fn to_rgb(self) -> [u8; 3] {
        let u = i32::from(self.u) - 128;
        let v = i32::from(self.v) - 128;
        let channel = |from_u: i32, from_v: i32| {
            // Division, not a shift: each offset truncates toward zero.
            let offset = (from_u * u + from_v * v) / (1 << RGB_SHIFT);
            u8::try_from((i32::from(self.y) + offset).clamp(0, 255)).unwrap_or(0)
        };
        [channel(R_U, R_V), channel(G_U, G_V), channel(B_U, B_V)]
    }
}

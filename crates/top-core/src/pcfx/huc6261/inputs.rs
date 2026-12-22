// SPDX-License-Identifier: MPL-2.0
//! The pixels the `HuC6261` takes from the VDCs, the `HuC6272` and RAINBOW.

use super::Yuv;

/// One dot of a VDC's 9-bit video bus: bit 8 sprite, bits 4..7 palette bank,
/// bits 0..3 pen. Pen 0 is transparent.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct VdcPixel(u16);

impl VdcPixel {
    pub const TRANSPARENT: Self = Self(0);
    const SPRITE: u16 = 0x100;

    /// A pixel of `colour` (`bank << 4 | pen`) from the sprite or background layer.
    #[must_use]
    pub const fn new(sprite: bool, colour: u8) -> Self {
        Self(u16::from_le_bytes([colour, sprite as u8]))
    }

    /// The 9 bits of the video bus; higher bits are ignored.
    #[must_use]
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits & 0x1FF)
    }

    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    #[must_use]
    pub const fn sprite(self) -> bool {
        self.0 & Self::SPRITE != 0
    }

    /// `bank << 4 | pen`.
    #[must_use]
    pub const fn colour(self) -> u8 {
        self.0.to_le_bytes()[0]
    }

    #[must_use]
    pub const fn pen(self) -> u8 {
        self.colour() & 0x0F
    }
}

/// The `HuC6272` background a KING pixel came from.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum KingBg {
    #[default]
    Bg0,
    Bg1,
    Bg2,
    Bg3,
}

/// One KING pixel, already ordered among BG0..BG3 by the `HuC6272`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum KingPixel {
    #[default]
    Transparent,
    /// A palette index, before the `CPO2`/`CPO3` offset.
    Indexed {
        bg: KingBg,
        index: u8,
    },
    Direct {
        bg: KingBg,
        color: Yuv,
    },
}

/// One RAINBOW pixel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RainbowPixel {
    #[default]
    Transparent,
    /// A palette index before the `CPO4` offset; 0 is transparent.
    Indexed(u8),
    /// Direct YUV, subject to the chroma key.
    Direct(Yuv),
}

// A resolved layer pixel: present in bit 31, KING background in bits 24..25,
// colour in bits 0..23. Zero is transparent.
const PRESENT: u32 = 1 << 31;

pub(super) fn pack(color: Yuv, bg: KingBg) -> u32 {
    PRESENT | u32::from_be_bytes([bg as u8, color.y, color.u, color.v])
}

pub(super) fn unpack(word: u32) -> Option<(Yuv, KingBg)> {
    if word & PRESENT == 0 {
        return None;
    }
    let [high, y, u, v] = word.to_be_bytes();
    let bg = match high & 3 {
        0 => KingBg::Bg0,
        1 => KingBg::Bg1,
        2 => KingBg::Bg2,
        _ => KingBg::Bg3,
    };
    Some((Yuv::new(y, u, v), bg))
}

// SPDX-License-Identifier: MPL-2.0
//! Attribute registers, tile descriptors and texture memory.
//!
//! Attribute registers keep the command word that set them, so no field is
//! lost or reinterpreted; accessors extract what the pipeline needs.

use crate::command::{self, CycleType, Image, Opcode, Rectangle, bits};
use top_state::pod_struct;

/// Number of tile descriptors.
pub const TILES: usize = 8;

/// Size of the texture memory in bytes.
pub const TMEM_BYTES: usize = 0x1000;

/// One tile descriptor: the `SetTile` word and the `SetTileSize` word.
/// The three load commands also store their word as the size word, whose
/// layout they share (`doc-verified` \[2]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tile {
    pub descriptor: u64,
    pub size: u64,
}

impl Default for Tile {
    fn default() -> Self {
        Self::blank()
    }
}

impl Tile {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            descriptor: 0,
            size: 0,
        }
    }
}

impl Tile {
    /// Texel format (see [`Image::format`]).
    #[must_use]
    pub const fn format(&self) -> u32 {
        bits(self.descriptor, 55, 53)
    }

    /// Texel size code: 0 for 4 bits, 1 for 8, 2 for 16, 3 for 32.
    #[must_use]
    pub const fn texel_size(&self) -> u32 {
        bits(self.descriptor, 52, 51)
    }

    /// Width of one row in 64-bit words.
    #[must_use]
    pub const fn line(&self) -> u32 {
        bits(self.descriptor, 49, 41)
    }

    /// Start in texture memory, in 64-bit words.
    #[must_use]
    pub const fn address(&self) -> u32 {
        bits(self.descriptor, 40, 32)
    }

    /// Palette number for 4-bit colour-indexed texels.
    #[must_use]
    pub const fn palette(&self) -> u32 {
        bits(self.descriptor, 23, 20)
    }

    /// Clamp, mirror, mask and shift of the T axis: bits 19, 18, 17..14 and
    /// 13..10, returned as the raw 10-bit group.
    #[must_use]
    pub const fn t_wrap(&self) -> u32 {
        bits(self.descriptor, 19, 10)
    }

    /// Clamp, mirror, mask and shift of the S axis: bits 9, 8, 7..4 and
    /// 3..0, returned as the raw 10-bit group.
    #[must_use]
    pub const fn s_wrap(&self) -> u32 {
        bits(self.descriptor, 9, 0)
    }

    /// Corners in unsigned 10.2 texel coordinates: `xh`, `yh` hold the low
    /// S and T, `xl`, `yl` the high S and T, as the size word stores them.
    #[must_use]
    pub const fn corners(&self) -> Rectangle {
        Rectangle {
            xh: bits(self.size, 55, 44) as u16,
            yh: bits(self.size, 43, 32) as u16,
            xl: bits(self.size, 23, 12) as u16,
            yl: bits(self.size, 11, 0) as u16,
        }
    }
}

/// Texture memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tmem {
    pub bytes: [u8; TMEM_BYTES],
}

impl Default for Tmem {
    fn default() -> Self {
        Self {
            bytes: [0; TMEM_BYTES],
        }
    }
}

/// Attribute registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attributes {
    pub other_modes: u64,
    pub combine: u64,
    pub scissor: u64,
    pub prim_depth: u64,
    pub key_gb: u64,
    pub key_r: u64,
    pub convert: u64,
    pub prim_color: u64,
    pub color_image: u64,
    pub mask_image: u64,
    pub texture_image: u64,
    pub fill_color: u32,
    pub fog_color: u32,
    pub blend_color: u32,
    pub env_color: u32,
    pub tiles: [Tile; TILES],
}

impl Default for Attributes {
    fn default() -> Self {
        Self::blank()
    }
}

impl Attributes {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            other_modes: 0,
            combine: 0,
            scissor: 0,
            prim_depth: 0,
            key_gb: 0,
            key_r: 0,
            convert: 0,
            prim_color: 0,
            color_image: 0,
            mask_image: 0,
            texture_image: 0,
            fill_color: 0,
            fog_color: 0,
            blend_color: 0,
            env_color: 0,
            tiles: [Tile::blank(); TILES],
        }
    }
}

impl Attributes {
    /// Latches an attribute command. Returns `false` when the command also
    /// does something else (drawing, loading and sync commands).
    pub fn apply(&mut self, opcode: Opcode, word: u64) -> bool {
        match opcode {
            Opcode::SetOtherModes => self.other_modes = word,
            Opcode::SetCombine => self.combine = word,
            Opcode::SetScissor => self.scissor = word,
            Opcode::SetPrimDepth => self.prim_depth = word,
            Opcode::SetKeyGb => self.key_gb = word,
            Opcode::SetKeyR => self.key_r = word,
            Opcode::SetConvert => self.convert = word,
            Opcode::SetPrimColor => self.prim_color = word,
            Opcode::SetColorImage => self.color_image = word,
            Opcode::SetMaskImage => self.mask_image = word,
            Opcode::SetTextureImage => self.texture_image = word,
            Opcode::SetFillColor => self.fill_color = word as u32,
            Opcode::SetFogColor => self.fog_color = word as u32,
            Opcode::SetBlendColor => self.blend_color = word as u32,
            Opcode::SetEnvColor => self.env_color = word as u32,
            Opcode::SetTile => self.tiles[command::tile_index(word)].descriptor = word,
            Opcode::SetTileSize => self.tiles[command::tile_index(word)].size = word,
            Opcode::LoadTlut | Opcode::LoadBlock | Opcode::LoadTile => {
                self.tiles[command::tile_index(word)].size = word;
                return false;
            }
            _ => return false,
        }
        true
    }

    /// The pipeline the mode word selects.
    #[must_use]
    pub const fn cycle_type(&self) -> CycleType {
        CycleType::of(self.other_modes)
    }

    /// The scissor rectangle.
    #[must_use]
    pub const fn scissor(&self) -> Rectangle {
        command::scissor(self.scissor)
    }

    /// The frame buffer the pipeline writes.
    #[must_use]
    pub const fn color_image(&self) -> Image {
        command::image(self.color_image)
    }

    /// The image the load commands read.
    #[must_use]
    pub const fn texture_image(&self) -> Image {
        command::image(self.texture_image)
    }

    /// Address of the depth buffer in main memory.
    #[must_use]
    pub const fn mask_image_address(&self) -> u32 {
        bits(self.mask_image, 23, 0)
    }
}

pod_struct!(Tile { 1 => descriptor: u64, 2 => size: u64 });
pod_struct!(Tmem { 1 => bytes: [u8; TMEM_BYTES] });
pod_struct!(Attributes {
    1 => other_modes: u64, 2 => combine: u64, 3 => scissor: u64, 4 => prim_depth: u64,
    5 => key_gb: u64, 6 => key_r: u64, 7 => convert: u64, 8 => prim_color: u64,
    9 => color_image: u64, 10 => mask_image: u64, 11 => texture_image: u64,
    12 => fill_color: u32, 13 => fog_color: u32, 14 => blend_color: u32, 15 => env_color: u32,
    16 => tiles: [Tile; TILES],
});

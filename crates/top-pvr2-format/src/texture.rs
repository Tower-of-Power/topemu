// SPDX-License-Identifier: MPL-2.0
//! # Texture memory and texture formats
//!
//! ## Overview
//!
//! Holly has 8 MiB of texture memory in two 4 MiB banks on Sega Dreamcast
//! (and Atomiswave), and 16 MiB in two 8 MiB pages of two 4 MiB banks per
//! CLX2 on Sega NAOMI and NAOMI 2. It holds textures, the tile accelerator's
//! object lists and parameters, the region array and the frame buffers.
//! Textures are addressed through the 64-bit view by the texture control word
//! of `param.rs`. (Dreamcast: official \[1] §2.4 and §3.6, confidence high;
//! NAOMI 16 MiB population and page/bank layout: single-source \[5], U-5841)
//!
//! ## Formats
//!
//! | Code | Format | Texel |
//! |---|---|---|
//! | 0 | ARGB 1555 | 16 bits |
//! | 1 | RGB 565 | 16 bits |
//! | 2 | ARGB 4444 | 16 bits |
//! | 3 | YUV 4:2:2 | 16 bits; two texels share U and V |
//! | 4 | bump map | 16 bits: S angle in bits 15:8, R angle in bits 7:0 |
//! | 5 | 4-bit palette | index into a 16-entry palette bank |
//! | 6 | 8-bit palette | index into a 256-entry palette bank |
//! | 7 | reserved | read as code 0 |
//!
//! ## Behaviour and quirks
//!
//! 1. A twiddled texture stores texel `(x, y)` at the index formed by
//!    interleaving the coordinate bits, Y in the even bit positions and X in
//!    the odd ones: the first four texels are `(0,0)`, `(0,1)`, `(1,0)`,
//!    `(1,1)`. For a non-square texture only the low bits common to both
//!    sides interleave; the remaining high bits of the longer side go above
//!    them. (official \[1] §3.6, homebrew \[2], confidence high)
//! 2. Palette textures are always twiddled: bits 26:21 (4-bit) or 26:25
//!    (8-bit) of the texture control word carry the palette bank selector and
//!    overlap the scan-order and stride bits. (official \[1] §3.7.9.3,
//!    confidence high)
//! 3. A VQ texture starts with a code book of 256 entries, 64 bits (8 bytes)
//!    per entry, 2048 bytes in all: four 16-bit texels in a 2 by 2 twiddled
//!    block, eight 8-bit texels, or sixteen 4-bit texels. The index image
//!    follows: one byte per code-book entry in twiddled order. Small VQ
//!    textures have no separate hardware flag; software points the base address
//!    before the indices (wrapping across the 8 MiB VRAM window) or leaves
//!    unused code-book entries unreferenced. (official \[1] §3.6.2.2,
//!    §3.7.9.3, confidence high)
//! 4. A YUV 4:2:2 texel pair is two 16-bit words: the first has Y0 in bits
//!    15:8 and U in bits 7:0, the second has Y1 in bits 15:8 and V in bits
//!    7:0. (official \[1] §3.6.1.2, confidence high)
//! 5. A stride texture is in raster order, ignores the mip-map and VQ bits,
//!    cannot be paletted, and takes its line stride from `TEXT_CONTROL` bits
//!    4:0 in units of 32 texels (0 to 992). (official \[1] §3.6.2.1, §3.6.4,
//!    §8.4.2, confidence high)
//! 6. A mip-mapped texture stores its levels from 1 by 1 upward and must be
//!    square (sized by `u_size`) and twiddled. [`level_start`] and
//!    [`MIP_LEVEL_STARTS`] give the first texel slot of each level (slot 3 for
//!    1 by 1, `4 + (s * s - 4) / 3` for side `s >= 2`); [`level_byte_offset`]
//!    and [`vq_level_byte_offset`] convert that rule to the byte-offset table
//!    of §3.6.2.4. A code book comes before the levels and does not count.
//!    (official \[1] §3.6.2.4, §3.6.4, confidence high, U-5222 resolved)
//! 7. The palette RAM has 1024 entries. A 4-bit texture selects entry
//!    `selector * 16 + texel` with a 6-bit selector; an 8-bit texture selects
//!    `selector * 256 + texel` with a 2-bit selector. (official \[1] §3.7.9.3,
//!    confidence high)
//! 8. Format code 7 is reserved and regarded as ARGB 1555. (official \[1]
//!    §3.7.9.3, confidence high, U-5222 resolved)
//! 9. The 1 by 1 level of a YUV texture is stored as RGB 565. (official \[1]
//!    §3.6.2.4, confidence high, U-5222 resolved)
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, 2 September 1999: §2.4 "Texture memory",
//!    §3.6 "Textures" (§3.6.1.2, §3.6.2.1, §3.6.2.2, §3.6.2.4, §3.6.4),
//!    §3.7.9.3 "Texture Control Word", and §8.4.2 (`TEXT_CONTROL`).
//! 2. `KallistiOS`, the homebrew system library, texture loader
//!    (`kernel/arch/dreamcast/hardware/pvr/pvr_texture.c`) and texture format
//!    codes (`include/dc/pvr/pvr_header.h`).
//!    <https://github.com/KallistiOS/KallistiOS>
//! 3. Marcus Comstedt, *Dreamcast Programming*, "`PowerVR`", section on the
//!    two views of texture memory. <https://mc.pp.se/dc/pvr.html>
//! 4. `docs/unknowns/U-5222-dc-texture-mipmap-offsets-and-reserved-format.md`
//!    and `docs/research/dc/pvr2-rounding-and-sorting.md` (§4.3).
//! 5. `docs/research/naomi/README.md` §§1, 3, `docs/research/naomi/plan.md`
//!    §2.2, and `docs/unknowns/U-5841-naomi-vram-banks.md` (16 MiB CLX2 VRAM
//!    geometry, citing MAME `src/mame/sega/naomi.cpp:1313–1320,1532–1537` and
//!    Flycast `core/hw/pvr/pvr_mem.h:21–34`).

pub use crate::geometry::{NAOMI_SIZE, PAGE_SIZE, VramGeometry};

/// Physical address of the 64-bit view of texture memory.
pub const VIEW64_BASE: u32 = 0x0400_0000;
/// Physical address of the 32-bit view of texture memory.
pub const VIEW32_BASE: u32 = 0x0500_0000;
/// Size of texture memory in bytes.
pub const SIZE: u32 = 0x0080_0000;
/// Size of one SDRAM bank in bytes.
pub const BANK_SIZE: u32 = 0x0040_0000;
/// Size in bytes of one code-book entry (64 bits) of a VQ texture.
pub const VQ_ENTRY_BYTES: u32 = 8;
/// Number of code-book entries of a VQ texture.
pub const VQ_CODEBOOK_ENTRIES: u32 = 256;
/// Size in bytes of the code book at the start of a VQ texture.
pub const VQ_CODEBOOK_BYTES: u32 = VQ_CODEBOOK_ENTRIES * VQ_ENTRY_BYTES;
/// Log base 2 of the largest texture side (1024 texels).
pub const MAX_MIP_LOG2: u32 = 10;
/// Number of mip-map levels in a full 1024×1024 chain (1×1 through 1024×1024).
pub const MAX_MIP_LEVELS: u32 = MAX_MIP_LOG2 + 1;
/// First texel slot of each mip-map level, indexed by `log2(side)` from `0`
/// (1×1) to `10` (1024×1024) (quirk 6, U-5222).
pub const MIP_LEVEL_STARTS: [u32; 11] = [
    level_start(0),
    level_start(1),
    level_start(2),
    level_start(3),
    level_start(4),
    level_start(5),
    level_start(6),
    level_start(7),
    level_start(8),
    level_start(9),
    level_start(10),
];

/// Texel format, texture control word bits 29:27.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Argb1555,
    Rgb565,
    Argb4444,
    Yuv422,
    BumpMap,
    Palette4,
    Palette8,
    /// Code 7 (quirk 8).
    Reserved,
}

impl PixelFormat {
    /// Decodes the three-bit format code.
    #[must_use]
    pub const fn from_bits(value: u32) -> Self {
        match value & 7 {
            0 => Self::Argb1555,
            1 => Self::Rgb565,
            2 => Self::Argb4444,
            3 => Self::Yuv422,
            4 => Self::BumpMap,
            5 => Self::Palette4,
            6 => Self::Palette8,
            _ => Self::Reserved,
        }
    }

    /// Bits per texel of an uncompressed texture.
    #[must_use]
    pub const fn bits_per_texel(self) -> u32 {
        match self {
            Self::Argb1555
            | Self::Rgb565
            | Self::Argb4444
            | Self::Yuv422
            | Self::BumpMap
            | Self::Reserved => 16,
            Self::Palette4 => 4,
            Self::Palette8 => 8,
        }
    }

    /// True for the two palette formats.
    #[must_use]
    pub const fn is_palette(self) -> bool {
        matches!(self, Self::Palette4 | Self::Palette8)
    }

    /// Number of texels packed into one 64-bit VQ code-book entry (quirk 3).
    #[must_use]
    pub const fn vq_texels_per_entry(self) -> u32 {
        (VQ_ENTRY_BYTES * 8) / self.bits_per_texel()
    }
}

/// Converts a byte offset in the 64-bit view of texture memory to the byte
/// offset of the same cell in the 32-bit view using the Dreamcast 8 MiB
/// geometry (see the crate header, quirk 1).
#[must_use]
pub const fn view64_to_view32(offset: u32) -> u32 {
    VramGeometry::DREAMCAST.view64_to_view32(offset)
}

/// Converts a byte offset in the 64-bit view of texture memory to the byte
/// offset of the same cell in the 32-bit view for `geometry` (U-5841).
#[must_use]
pub const fn view64_to_view32_with(offset: u32, geometry: VramGeometry) -> u32 {
    geometry.view64_to_view32(offset)
}

/// Converts a byte offset in the 32-bit view to the 64-bit view using the
/// Dreamcast 8 MiB geometry; the inverse of [`view64_to_view32`].
#[must_use]
pub const fn view32_to_view64(offset: u32) -> u32 {
    VramGeometry::DREAMCAST.view32_to_view64(offset)
}

/// Converts a byte offset in the 32-bit view to the 64-bit view for
/// `geometry`; the inverse of [`view64_to_view32_with`] (U-5841).
#[must_use]
pub const fn view32_to_view64_with(offset: u32, geometry: VramGeometry) -> u32 {
    geometry.view32_to_view64(offset)
}

/// Spreads the low 10 bits of `value` to the even bit positions.
const fn spread(value: u32) -> u32 {
    // Each step moves the upper half of every group up by half of its size.
    let eights = (value | value << 8) & 0x0003_00FF;
    let fours = (eights | eights << 4) & 0x0003_0F0F;
    let pairs = (fours | fours << 2) & 0x0003_3333;
    (pairs | pairs << 1) & 0x0005_5555
}

/// Texel index of `(x, y)` in a twiddled texture whose sides are
/// `1 << log2_width` and `1 << log2_height` texels (quirk 1). Coordinates
/// are taken modulo the sides; sides go up to 1024.
#[must_use]
pub const fn twiddled_index(x: u32, y: u32, log2_width: u32, log2_height: u32) -> u32 {
    let x = x & ((1 << log2_width) - 1);
    let y = y & ((1 << log2_height) - 1);
    let common = if log2_width < log2_height {
        log2_width
    } else {
        log2_height
    };
    let low_mask = (1 << common) - 1;
    let low = spread(y & low_mask) | (spread(x & low_mask) << 1);
    // Exactly one of the two terms is non-zero for a non-square texture.
    let high = (x >> common) | (y >> common);
    low | (high << (2 * common))
}

/// First texel of the mip-map level whose side is `1 << log2_side` texels,
/// counted from the start of the levels (quirk 6). Sides go up to 1024.
#[must_use]
pub const fn level_start(log2_side: u32) -> u32 {
    if log2_side == 0 {
        return 3;
    }
    // One 4 for the padding and the 1 by 1 level, then all smaller levels.
    4 + ((1 << (2 * log2_side)) - 4) / 3
}

/// Byte offset from the start of an uncompressed mip-map chain to the byte
/// containing the first texel of the level whose side is `1 << log2_side`
/// (quirk 6, U-5222).
///
/// For 4-bit palette textures at `log2_side == 0` (1×1), texel slot 3 lies in
/// the high nibble of byte 1.
#[must_use]
pub const fn level_byte_offset(log2_side: u32, format: PixelFormat) -> u32 {
    level_start(log2_side) * format.bits_per_texel() / 8
}

/// Byte offset from the start of the VQ index stream (immediately after the
/// 2048-byte code book) to the index byte containing the first texel of the
/// mip-map level whose side is `1 << log2_side` (quirk 6, U-5222).
#[must_use]
pub const fn vq_level_byte_offset(log2_side: u32, format: PixelFormat) -> u32 {
    level_start(log2_side) / format.vq_texels_per_entry()
}

/// Byte offset of VQ code-book entry `code` (masked to 8 bits) relative to the
/// texture base address (quirk 3).
#[must_use]
pub const fn vq_codebook_offset(code: u32) -> u32 {
    VQ_ENTRY_BYTES * (code & (VQ_CODEBOOK_ENTRIES - 1))
}

/// Index-byte offset (from the texture base address, past the 2048-byte code
/// book) and texel slot inside the 64-bit code-book entry for a linear
/// twiddled `texel_index` (quirk 3).
#[must_use]
pub const fn vq_index_location(texel_index: u32, format: PixelFormat) -> (u32, u32) {
    let texels = format.vq_texels_per_entry();
    (
        VQ_CODEBOOK_BYTES + texel_index / texels,
        texel_index % texels,
    )
}

/// Palette RAM index of a 4-bit palette texel (quirk 7).
#[must_use]
pub const fn palette4_index(selector: u32, texel: u32) -> u32 {
    ((selector & 0x3F) << 4) | (texel & 0x0F)
}

/// Palette RAM index of an 8-bit palette texel (quirk 7).
#[must_use]
pub const fn palette8_index(selector: u32, texel: u32) -> u32 {
    ((selector & 3) << 8) | (texel & 0xFF)
}

/// Width in texels of a stride texture for a `TEXT_CONTROL` register value (or
/// its bits 4:0) (quirk 5).
#[must_use]
pub const fn stride_width(stride: u32) -> u32 {
    (stride & 0x1F) * 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreading_moves_each_bit_to_its_even_place() {
        for value in 0..0x1000 {
            let expected = (0..10).fold(0, |out, n| out | ((value >> n) & 1) << (2 * n));
            assert_eq!(spread(value), expected, "{value:#X}");
        }
        assert_eq!(spread(u32::MAX), 0x0005_5555);
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free read-only viewers for tiles, tilemaps, sprites and palette.

use crate::{
    color::{PRESENTATION_RGB8_LUT_V1, brightness_scale_channel},
    memory::PpuRam,
    ppu::PpuCore,
};

/// Tile bit depth supported by the tile viewer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileBpp {
    Bpp2,
    Bpp4,
    Bpp8,
}

/// Decoded BG tilemap entry from VRAM.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TilemapEntry {
    pub tile: u16,
    pub palette: u8,
    pub priority: bool,
    pub hflip: bool,
    pub vflip: bool,
}

/// Read-only snapshot of one BG layer's configuration.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent BG control flags.
pub struct BgLayerView {
    pub map_base_word: u16,
    pub char_base_word: u16,
    pub wide: bool,
    pub tall: bool,
    pub large_tiles: bool,
    pub hofs: u16,
    pub vofs: u16,
    pub main_enabled: bool,
    pub sub_enabled: bool,
}

/// Read-only decoded OAM entry paired with its live `OBSEL` size.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent OAM attribute bits.
pub struct SpriteEntryView {
    pub index: u8,
    pub x: i16,
    pub y: u8,
    pub tile: u8,
    pub second_table: bool,
    pub palette: u8,
    pub priority: u8,
    pub hflip: bool,
    pub vflip: bool,
    pub large: bool,
    pub width: u8,
    pub height: u8,
}

/// Read-only snapshot of the evaluated OBJ list and overflow flags for the current line.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EvaluatedSpritesView {
    pub count: u8,
    pub entries: [u8; 32],
    pub range_overflow: bool,
    pub time_overflow: bool,
    pub fetched_tiles: u8,
}

/// Decode one 8×8 2bpp tile (8 words) from VRAM into color indices (`0..=3`).
///
/// # Panics
/// Never panics by construction; row and column indices are bounded to `0..8`
/// and VRAM word addresses are masked to `0..0x8000`.
#[must_use]
pub fn decode_tile_2bpp(vram: &[u8], word_base: u16, tile: u16) -> [[u8; 8]; 8] {
    let mut out = [[0u8; 8]; 8];
    let base_word = word_base.wrapping_add(tile.wrapping_mul(8)) & 0x7fff;
    for row in 0..8_u16 {
        let word = read_vram_slice_word(vram, base_word.wrapping_add(row) & 0x7fff);
        let [p0, p1] = word.to_le_bytes();
        let row_out = &mut out[usize::from(row)];
        for col in 0..8_u8 {
            let bit = 7 - col;
            row_out[usize::from(col)] = ((p0 >> bit) & 1) | (((p1 >> bit) & 1) << 1);
        }
    }
    out
}

/// Decode one 8×8 4bpp tile (16 words) from VRAM into color indices (`0..=15`).
///
/// # Panics
/// Never panics by construction; row and column indices are bounded to `0..8`
/// and VRAM word addresses are masked to `0..0x8000`.
#[must_use]
pub fn decode_tile_4bpp(vram: &[u8], word_base: u16, tile: u16) -> [[u8; 8]; 8] {
    let mut out = [[0u8; 8]; 8];
    let base_word = word_base.wrapping_add(tile.wrapping_mul(16)) & 0x7fff;
    for row in 0..8_u16 {
        let w01 = read_vram_slice_word(vram, base_word.wrapping_add(row) & 0x7fff);
        let w23 = read_vram_slice_word(vram, base_word.wrapping_add(8 + row) & 0x7fff);
        let [p0, p1] = w01.to_le_bytes();
        let [p2, p3] = w23.to_le_bytes();
        let row_out = &mut out[usize::from(row)];
        for col in 0..8_u8 {
            let bit = 7 - col;
            row_out[usize::from(col)] = ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3);
        }
    }
    out
}

/// Decode one 8×8 8bpp tile (32 words) from VRAM into color indices (`0..=255`).
///
/// # Panics
/// Never panics by construction; row and column indices are bounded to `0..8`
/// and VRAM word addresses are masked to `0..0x8000`.
#[must_use]
pub fn decode_tile_8bpp(vram: &[u8], word_base: u16, tile: u16) -> [[u8; 8]; 8] {
    let mut out = [[0u8; 8]; 8];
    let base_word = word_base.wrapping_add(tile.wrapping_mul(32)) & 0x7fff;
    for row in 0..8_u16 {
        let w01 = read_vram_slice_word(vram, base_word.wrapping_add(row) & 0x7fff);
        let w23 = read_vram_slice_word(vram, base_word.wrapping_add(8 + row) & 0x7fff);
        let w45 = read_vram_slice_word(vram, base_word.wrapping_add(16 + row) & 0x7fff);
        let w67 = read_vram_slice_word(vram, base_word.wrapping_add(24 + row) & 0x7fff);
        let [p0, p1] = w01.to_le_bytes();
        let [p2, p3] = w23.to_le_bytes();
        let [p4, p5] = w45.to_le_bytes();
        let [p6, p7] = w67.to_le_bytes();
        let row_out = &mut out[usize::from(row)];
        for col in 0..8_u8 {
            let bit = 7 - col;
            row_out[usize::from(col)] = ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3)
                | (((p4 >> bit) & 1) << 4)
                | (((p5 >> bit) & 1) << 5)
                | (((p6 >> bit) & 1) << 6)
                | (((p7 >> bit) & 1) << 7);
        }
    }
    out
}

/// Decode one 8×8 Mode 7 tile (`tile` in `0..=255`, 64 words high-byte indexed).
///
/// # Panics
/// Never panics by construction; row and column indices are bounded to `0..8`.
#[must_use]
pub fn decode_mode7_tile(vram: &[u8], tile: u8) -> [[u8; 8]; 8] {
    let mut out = [[0u8; 8]; 8];
    let base_word = u16::from(tile) * 64;
    for row in 0..8_u16 {
        let row_out = &mut out[usize::from(row)];
        for col in 0..8_u16 {
            let word = read_vram_slice_word(vram, base_word + row * 8 + col);
            row_out[usize::from(col)] = word.to_le_bytes()[1];
        }
    }
    out
}

/// Read all 256 CGRAM entries as canonical 15-bit BGR555 words without side effects.
///
/// # Panics
/// Never panics by construction; all indices are bounded to `0..256`.
#[must_use]
pub fn palette_bgr555(cgram: &[u8]) -> [u16; 256] {
    let mut out = [0u16; 256];
    for (idx, dst) in out.iter_mut().enumerate() {
        let lo = cgram.get(idx * 2).copied().unwrap_or(0);
        let hi = cgram.get(idx * 2 + 1).copied().unwrap_or(0);
        *dst = u16::from_le_bytes([lo, hi & 0x7f]);
    }
    out
}

/// Convert all 256 CGRAM entries to host 8-bit RGB using the versioned integer
/// presentation LUT at `brightness` (`0..=15`).
///
/// # Panics
/// Never panics by construction; brightness is masked to `0..16` and every
/// channel is masked to `0..32`.
#[must_use]
pub fn palette_rgb8(cgram: &[u8], brightness: u8) -> [[u8; 3]; 256] {
    let bgr = palette_bgr555(cgram);
    let bright = usize::from(brightness & 0x0f);
    let lut = &PRESENTATION_RGB8_LUT_V1[bright];
    let mut out = [[0u8; 3]; 256];
    for (dst, &word) in out.iter_mut().zip(&bgr) {
        let r = usize::from(word & 0x1f);
        let g = usize::from((word >> 5) & 0x1f);
        let b = usize::from((word >> 10) & 0x1f);
        *dst = [lut[r], lut[g], lut[b]];
    }
    out
}

/// Helper verifying scaled 5-bit BGR channels for a CGRAM entry at `brightness`.
#[must_use]
pub fn palette_scaled_5bit(cgram: &[u8], index: u8, brightness: u8) -> (u8, u8, u8) {
    let base = usize::from(index) * 2;
    let lo = cgram.get(base).copied().unwrap_or(0);
    let hi = cgram.get(base + 1).copied().unwrap_or(0);
    let word = u16::from_le_bytes([lo, hi & 0x7f]);
    let r = (word & 0x1f).to_le_bytes()[0];
    let g = ((word >> 5) & 0x1f).to_le_bytes()[0];
    let b = ((word >> 10) & 0x1f).to_le_bytes()[0];
    (
        brightness_scale_channel(r, brightness),
        brightness_scale_channel(g, brightness),
        brightness_scale_channel(b, brightness),
    )
}

impl PpuCore {
    /// Side-effect-free view of BG layer `bg` (`0..4`).
    ///
    /// # Panics
    /// Never panics by construction; returns `None` when `bg >= 4`.
    #[must_use]
    pub fn bg_layer(&self, bg: usize) -> Option<BgLayerView> {
        if bg >= 4 {
            return None;
        }
        let sc = self.bg_sc[bg];
        let mask = 1u8 << bg;
        Some(BgLayerView {
            map_base_word: (u16::from(sc & 0xfc) << 8) & 0x7fff,
            char_base_word: self.bg_char_base(bg),
            wide: sc & 1 != 0,
            tall: sc & 2 != 0,
            large_tiles: self.bg_large_tile(bg),
            hofs: self.bg_hofs[bg],
            vofs: self.bg_vofs[bg],
            main_enabled: self.tm & mask != 0,
            sub_enabled: self.ts & mask != 0,
        })
    }

    /// Side-effect-free read of tilemap entry `(tile_x, tile_y)` for BG `bg` (`0..4`).
    #[must_use]
    pub fn tilemap_entry(
        &self,
        ram: &PpuRam,
        bg: usize,
        tile_x: u8,
        tile_y: u8,
    ) -> Option<TilemapEntry> {
        let layer = self.bg_layer(bg)?;
        let max_x = if layer.wide { 64 } else { 32 };
        let max_y = if layer.tall { 64 } else { 32 };
        if tile_x >= max_x || tile_y >= max_y {
            return None;
        }
        let mx = u16::from(tile_x);
        let my = u16::from(tile_y);
        let sx = mx >> 5;
        let sy = my >> 5;
        let screen_offset = (sx + if layer.wide { sy * 2 } else { sy }) * 0x0400;
        let entry_offset = ((my & 31) << 5) | (mx & 31);
        let addr = layer
            .map_base_word
            .wrapping_add(screen_offset)
            .wrapping_add(entry_offset)
            & 0x7fff;
        let word = ram.read_vram_word(addr);
        Some(TilemapEntry {
            tile: word & 0x03ff,
            palette: ((word >> 10) & 7).to_le_bytes()[0],
            priority: word & 0x2000 != 0,
            hflip: word & 0x4000 != 0,
            vflip: word & 0x8000 != 0,
        })
    }

    /// Side-effect-free read of OAM entry `index` (`0..128`).
    #[must_use]
    pub fn sprite_entry(&self, ram: &PpuRam, index: u8) -> Option<SpriteEntryView> {
        if index >= 128 {
            return None;
        }
        let (x, y, width, height) = self.read_oam_geometry(ram, index);
        let low = usize::from(index) * 4;
        let tile = ram.read_oam_byte(low + 2);
        let attr = ram.read_oam_byte(low + 3);
        let hi_byte = ram.read_oam_byte(0x200 + usize::from(index >> 2));
        let shift = (index & 3) * 2;
        let large = (hi_byte >> (shift + 1)) & 1 != 0;
        Some(SpriteEntryView {
            index,
            x,
            y,
            tile,
            second_table: attr & 1 != 0,
            palette: (attr >> 1) & 7,
            priority: (attr >> 4) & 3,
            hflip: attr & 0x40 != 0,
            vflip: attr & 0x80 != 0,
            large,
            width,
            height,
        })
    }

    /// Side-effect-free snapshot of the evaluated OBJ line list and overflow flags.
    #[must_use]
    pub const fn evaluated_sprites(&self) -> EvaluatedSpritesView {
        EvaluatedSpritesView {
            count: self.obj_selected_count,
            entries: self.obj_selected,
            range_overflow: self.obj_range_overflow,
            time_overflow: self.obj_time_overflow,
            fetched_tiles: self.obj_fetch_count,
        }
    }
}

fn read_vram_slice_word(vram: &[u8], word_addr: u16) -> u16 {
    let base = usize::from(word_addr & 0x7fff) * 2;
    let lo = vram.get(base).copied().unwrap_or(0);
    let hi = vram.get(base + 1).copied().unwrap_or(0);
    u16::from_le_bytes([lo, hi])
}

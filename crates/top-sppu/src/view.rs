// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free read-only viewers for tiles, tilemaps, sprites and palette.

use crate::{
    color::{
        PRESENTATION_RGB8_LUT_V1, SNES_PRESENT_WIDTH, brightness_scale_channel, direct_color_bgr555,
    },
    memory::PpuRam,
    ppu::{MosaicBgSample, ObjPixel, PpuCore},
    raster::Raster,
    render::{ScreenHit, WinnerKind},
};

/// Tile bit depth supported by the tile viewer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileBpp {
    Bpp2,
    Bpp4,
    Bpp8,
}

/// Effective tile data format for a BG layer in the active `BGMODE` (`0..=7`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BgTileFormat {
    #[default]
    Unused,
    Bpp2,
    Bpp4,
    Bpp8,
    Mode7,
    Mode7ExtBg,
}

/// Pixel and tile dimensions of one BG tilemap in the active `BGMODE`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TilemapGeometry {
    pub tiles_x: u16,
    pub tiles_y: u16,
    pub tile_width: u8,
    pub tile_height: u8,
    pub pixel_width: u16,
    pub pixel_height: u16,
    pub format: BgTileFormat,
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

/// Side-effect-free snapshot of Mode 7 affine transform registers (`$211A–$2120`, `$210D–$210E`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent Mode 7 control flags.
pub struct Mode7View {
    pub m7a: i16,
    pub m7b: i16,
    pub m7c: i16,
    pub m7d: i16,
    pub m7x: i16,
    pub m7y: i16,
    pub hofs: i16,
    pub vofs: i16,
    pub hofs_latched: i16,
    pub vofs_latched: i16,
    pub m7sel: u8,
    pub hflip: bool,
    pub vflip: bool,
    /// `M7SEL[7:6]`: `0`/`1` = wrap/repeat, `2` = transparent outside, `3` = fill with tile 0.
    pub screen_over: u8,
    pub extbg: bool,
    /// Current signed 24-bit `M7A * (M7B >> 8)` product exposed at `$2134–$2136`.
    pub product: i32,
}

/// Window mask logic when both Window 1 and Window 2 are enabled (`WBGLOG` / `WOBJLOG`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WindowLogic {
    #[default]
    Or,
    And,
    Xor,
    Xnor,
}

impl WindowLogic {
    /// Decode a 2-bit `WBGLOG`/`WOBJLOG` logic code.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        match bits & 0x03 {
            0 => Self::Or,
            1 => Self::And,
            2 => Self::Xor,
            _ => Self::Xnor,
        }
    }
}

/// Per-target window configuration (`BG1..BG4`, `OBJ`, or Color Math).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware window mask flags.
pub struct WindowTargetView {
    pub w1_enable: bool,
    pub w1_invert: bool,
    pub w2_enable: bool,
    pub w2_invert: bool,
    pub logic: WindowLogic,
    pub main_mask: bool,
    pub sub_mask: bool,
}

/// Side-effect-free snapshot of Window 1/2 bounds, mask logic, and color math (`$2123–$2132`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent color-math control flags.
pub struct WindowView {
    pub wh0: u8,
    pub wh1: u8,
    pub wh2: u8,
    pub wh3: u8,
    pub w_sel: [u8; 3],
    pub w_log: [u8; 2],
    pub tmw: u8,
    pub tsw: u8,
    pub bg: [WindowTargetView; 4],
    pub obj: WindowTargetView,
    pub color: WindowTargetView,
    pub cgwsel: u8,
    pub cgadsub: u8,
    pub clip_to_black: u8,
    pub prevent_math: u8,
    pub add_subscreen: bool,
    pub direct_color: bool,
    pub subtract: bool,
    pub half_color: bool,
    pub math_layers: u8,
    pub fixed_color_r: u8,
    pub fixed_color_g: u8,
    pub fixed_color_b: u8,
}

/// Side-effect-free summary of core S-PPU registers and raster beam counters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent PPU mode and display flags.
pub struct PpuStateView {
    pub inidisp: u8,
    pub force_blank: bool,
    pub brightness: u8,
    pub obsel: u8,
    pub obj_size_select: u8,
    pub obj_name_base_word: u16,
    pub obj_name_gap_word: u16,
    pub oam_reload: u16,
    pub oam_addr: u16,
    pub oam_priority_rotation: bool,
    pub bgmode: u8,
    pub mode: u8,
    pub bg3_priority: bool,
    pub mosaic: u8,
    pub vmain: u8,
    pub vram_addr: u16,
    pub cgadd: u8,
    pub tm: u8,
    pub ts: u8,
    pub setini: u8,
    pub overscan: bool,
    pub interlace: bool,
    pub obj_interlace: bool,
    pub pseudo_hires: bool,
    pub extbg: bool,
    pub v: u16,
    pub h: u16,
    pub field: bool,
    pub frame: u64,
    pub display_end: u16,
}

/// Presentation-only SNES PPU layer visibility mask (`BG1..BG4` + `OBJ` on
/// main and sub screens).
///
/// Applied strictly in the presentation/debug path. Never stored in [`PpuCore`]
/// or savestates, and never alters canonical `VID2` pixel codes or digests.
/// When [`Self::ALL`] is active, callers take the zero-overhead unmodified fast path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LayerMask {
    /// Bit 0..=3 = `BG1..BG4`, bit 4 = `OBJ` on the main screen (`TM` mask).
    pub main: u8,
    /// Bit 0..=3 = `BG1..BG4`, bit 4 = `OBJ` on the sub screen (`TS` mask).
    pub sub: u8,
}

impl LayerMask {
    pub const BG1: u8 = 1 << 0;
    pub const BG2: u8 = 1 << 1;
    pub const BG3: u8 = 1 << 2;
    pub const BG4: u8 = 1 << 3;
    pub const OBJ: u8 = 1 << 4;
    pub const SCREEN_ALL: u8 = 0x1f;

    /// All main and sub layers enabled (zero-overhead fast path).
    pub const ALL: Self = Self {
        main: Self::SCREEN_ALL,
        sub: Self::SCREEN_ALL,
    };

    /// All main and sub layers hidden (backdrop / fixed color only).
    pub const NONE: Self = Self { main: 0, sub: 0 };

    /// True when every main and sub layer is enabled.
    #[must_use]
    pub const fn is_all(self) -> bool {
        (self.main & Self::SCREEN_ALL) == Self::SCREEN_ALL
            && (self.sub & Self::SCREEN_ALL) == Self::SCREEN_ALL
    }

    /// Mask unused high bits to the canonical 5-bit `TM`/`TS` layout.
    #[must_use]
    pub const fn normalized(self) -> Self {
        Self {
            main: self.main & Self::SCREEN_ALL,
            sub: self.sub & Self::SCREEN_ALL,
        }
    }

    /// True when `layer_bit` is enabled on the main screen.
    #[must_use]
    pub const fn main_visible(self, layer_bit: u8) -> bool {
        self.main & layer_bit != 0
    }

    /// True when `layer_bit` is enabled on the sub screen.
    #[must_use]
    pub const fn sub_visible(self, layer_bit: u8) -> bool {
        self.sub & layer_bit != 0
    }

    /// Return a copy with `layer_bit` set on main and sub screens.
    #[must_use]
    pub const fn with_layer(self, layer_bit: u8, main: bool, sub: bool) -> Self {
        let bit = layer_bit & Self::SCREEN_ALL;
        let next_main = if main {
            (self.main & Self::SCREEN_ALL) | bit
        } else {
            (self.main & Self::SCREEN_ALL) & !bit
        };
        let next_sub = if sub {
            (self.sub & Self::SCREEN_ALL) | bit
        } else {
            (self.sub & Self::SCREEN_ALL) & !bit
        };
        Self {
            main: next_main,
            sub: next_sub,
        }
    }
}

impl Default for LayerMask {
    fn default() -> Self {
        Self::ALL
    }
}

/// Resolve the active tile format for `bg` (`0..4`) in `mode` (`0..=7`).
#[must_use]
pub const fn bg_tile_format(mode: u8, bg: usize, extbg: bool) -> BgTileFormat {
    match (mode & 0x07, bg) {
        (0, 0..=3) | (1, 2) | (4 | 5, 1) => BgTileFormat::Bpp2,
        (1 | 2, 0..=1) | (3, 1) | (5 | 6, 0) => BgTileFormat::Bpp4,
        (3 | 4, 0) => BgTileFormat::Bpp8,
        (7, 0) => BgTileFormat::Mode7,
        (7, 1) if extbg => BgTileFormat::Mode7ExtBg,
        _ => BgTileFormat::Unused,
    }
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

/// Decode one pixel `(col, row)` (`0..8`) from an 8×8 2bpp, 4bpp, or 8bpp tile.
#[must_use]
pub fn decode_tile_pixel(
    vram: &[u8],
    word_base: u16,
    tile: u16,
    bpp: TileBpp,
    col: u8,
    row: u8,
) -> u8 {
    let bit = 7 - (col & 7);
    let r = u16::from(row & 7);
    match bpp {
        TileBpp::Bpp2 => {
            let base = word_base.wrapping_add(tile.wrapping_mul(8)) & 0x7fff;
            let [p0, p1] = read_vram_slice_word(vram, base.wrapping_add(r) & 0x7fff).to_le_bytes();
            ((p0 >> bit) & 1) | (((p1 >> bit) & 1) << 1)
        }
        TileBpp::Bpp4 => {
            let base = word_base.wrapping_add(tile.wrapping_mul(16)) & 0x7fff;
            let [p0, p1] = read_vram_slice_word(vram, base.wrapping_add(r) & 0x7fff).to_le_bytes();
            let [p2, p3] =
                read_vram_slice_word(vram, base.wrapping_add(8 + r) & 0x7fff).to_le_bytes();
            ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3)
        }
        TileBpp::Bpp8 => {
            let base = word_base.wrapping_add(tile.wrapping_mul(32)) & 0x7fff;
            let [p0, p1] = read_vram_slice_word(vram, base.wrapping_add(r) & 0x7fff).to_le_bytes();
            let [p2, p3] =
                read_vram_slice_word(vram, base.wrapping_add(8 + r) & 0x7fff).to_le_bytes();
            let [p4, p5] =
                read_vram_slice_word(vram, base.wrapping_add(16 + r) & 0x7fff).to_le_bytes();
            let [p6, p7] =
                read_vram_slice_word(vram, base.wrapping_add(24 + r) & 0x7fff).to_le_bytes();
            ((p0 >> bit) & 1)
                | (((p1 >> bit) & 1) << 1)
                | (((p2 >> bit) & 1) << 2)
                | (((p3 >> bit) & 1) << 3)
                | (((p4 >> bit) & 1) << 4)
                | (((p5 >> bit) & 1) << 5)
                | (((p6 >> bit) & 1) << 6)
                | (((p7 >> bit) & 1) << 7)
        }
    }
}

/// Decode one pixel `(px, py)` inside a tiled BG entry of size `tile_w × tile_h`
/// (`8×8`, `16×8`, or `16×16`), applying `hflip`/`vflip` and `+1`/`+16` subtile offsets.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn decode_tile_entry_pixel(
    vram: &[u8],
    char_base_word: u16,
    entry: TilemapEntry,
    bpp: TileBpp,
    tile_w: u8,
    tile_h: u8,
    px: u8,
    py: u8,
) -> u8 {
    let tx = if tile_w == 16 {
        let sub = (px >> 3) & 1;
        if entry.hflip { sub ^ 1 } else { sub }
    } else {
        0
    };
    let ty = if tile_h == 16 {
        let sub = (py >> 3) & 1;
        if entry.vflip { sub ^ 1 } else { sub }
    } else {
        0
    };
    let col = if entry.hflip { 7 - (px & 7) } else { px & 7 };
    let row = if entry.vflip { 7 - (py & 7) } else { py & 7 };
    let tile = (entry.tile + u16::from(tx) + u16::from(ty) * 16) & 0x03ff;
    decode_tile_pixel(vram, char_base_word, tile, bpp, col, row)
}

/// Resolve a BG pixel's color index into a 15-bit BGR555 word (or `None` when
/// transparent). Handles Mode 0 per-BG 32-color banks, 2bpp/4bpp/8bpp CGRAM
/// lookups, 8bpp/Mode 7 direct color, and Mode 7 EXTBG.
#[must_use]
pub fn bg_pixel_bgr555(
    cgram: &[u8],
    mode: u8,
    bg: usize,
    direct_color: bool,
    palette: u8,
    color: u8,
) -> Option<u16> {
    let format = bg_tile_format(mode, bg, mode == 7 && bg == 1);
    match format {
        BgTileFormat::Unused => None,
        BgTileFormat::Mode7ExtBg => {
            let idx = color & 0x7f;
            (idx != 0).then(|| read_cgram_slice_word(cgram, idx))
        }
        BgTileFormat::Mode7 => {
            if color == 0 {
                None
            } else if direct_color {
                Some(direct_color_bgr555(color, 0))
            } else {
                Some(read_cgram_slice_word(cgram, color))
            }
        }
        BgTileFormat::Bpp8 => {
            if color == 0 {
                None
            } else if direct_color {
                Some(direct_color_bgr555(color, palette & 7))
            } else {
                Some(read_cgram_slice_word(cgram, color))
            }
        }
        BgTileFormat::Bpp4 => {
            if color == 0 {
                None
            } else {
                let idx = (palette & 7) * 16 + (color & 0x0f);
                Some(read_cgram_slice_word(cgram, idx))
            }
        }
        BgTileFormat::Bpp2 => {
            if color == 0 {
                None
            } else {
                let bg_bank = if mode.trailing_zeros() >= 3 {
                    u8::try_from(bg & 3).unwrap_or(0) * 32
                } else {
                    0
                };
                let idx = bg_bank + (palette & 7) * 4 + (color & 0x03);
                Some(read_cgram_slice_word(cgram, idx))
            }
        }
    }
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
    let word = read_cgram_slice_word(cgram, index);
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

    /// Side-effect-free tilemap geometry for BG `bg` (`0..4`) in the active `BGMODE`.
    #[must_use]
    pub fn tilemap_geometry(&self, raster: Raster, bg: usize) -> Option<TilemapGeometry> {
        let layer = self.bg_layer(bg)?;
        let mode = self.bg_mode();
        let format = bg_tile_format(mode, bg, raster.extbg());
        if mode == 7 {
            let (tiles_x, tiles_y, tile_w, tile_h) = match format {
                BgTileFormat::Mode7 | BgTileFormat::Mode7ExtBg => (128, 128, 8, 8),
                _ => (0, 0, 8, 8),
            };
            return Some(TilemapGeometry {
                tiles_x,
                tiles_y,
                tile_width: tile_w,
                tile_height: tile_h,
                pixel_width: tiles_x * u16::from(tile_w),
                pixel_height: tiles_y * u16::from(tile_h),
                format,
            });
        }
        let tiles_x: u16 = if layer.wide { 64 } else { 32 };
        let tiles_y: u16 = if layer.tall { 64 } else { 32 };
        let tile_width: u8 = if matches!(mode, 5 | 6) || layer.large_tiles {
            16
        } else {
            8
        };
        let tile_height: u8 = if layer.large_tiles { 16 } else { 8 };
        Some(TilemapGeometry {
            tiles_x,
            tiles_y,
            tile_width,
            tile_height,
            pixel_width: tiles_x * u16::from(tile_width),
            pixel_height: tiles_y * u16::from(tile_height),
            format,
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

    /// Side-effect-free read of Mode 7 128×128 tilemap entry `(tile_x, tile_y)`.
    #[must_use]
    pub fn mode7_tilemap_entry(&self, ram: &PpuRam, tile_x: u8, tile_y: u8) -> Option<u8> {
        if tile_x >= 128 || tile_y >= 128 {
            return None;
        }
        let addr = (u16::from(tile_y) << 7) | u16::from(tile_x);
        Some(ram.read_vram_word(addr).to_le_bytes()[0])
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

    /// Side-effect-free snapshot of the Mode 7 matrix, center, scroll, and `M7SEL` state.
    #[must_use]
    pub fn mode7_view(&self, raster: Raster) -> Mode7View {
        Mode7View {
            m7a: self.m7a,
            m7b: self.m7b,
            m7c: self.m7c,
            m7d: self.m7d,
            m7x: self.m7x,
            m7y: self.m7y,
            hofs: self.m7_hofs,
            vofs: self.m7_vofs,
            hofs_latched: self.m7_hofs_latched,
            vofs_latched: self.m7_vofs_latched,
            m7sel: self.m7sel,
            hflip: self.m7sel & 0x01 != 0,
            vflip: self.m7sel & 0x02 != 0,
            screen_over: (self.m7sel >> 6) & 0x03,
            extbg: raster.extbg(),
            product: self.m7_product(),
        }
    }

    /// Side-effect-free snapshot of Window 1/2 bounds, per-target mask logic, and color math.
    #[must_use]
    pub fn window_view(&self) -> WindowView {
        let target = |idx: usize| -> WindowTargetView {
            let byte = self.w_sel[idx / 2];
            let nibble = if idx & 1 == 0 { byte & 0x0f } else { byte >> 4 };
            let logic_bits = if idx < 4 {
                (self.w_log[0] >> (idx * 2)) & 0x03
            } else {
                (self.w_log[1] >> ((idx - 4) * 2)) & 0x03
            };
            let mask_bit = if idx < 5 { 1u8 << idx } else { 0 };
            WindowTargetView {
                w1_invert: nibble & 0x01 != 0,
                w1_enable: nibble & 0x02 != 0,
                w2_invert: nibble & 0x04 != 0,
                w2_enable: nibble & 0x08 != 0,
                logic: WindowLogic::from_bits(logic_bits),
                main_mask: mask_bit != 0 && (self.tmw & mask_bit != 0),
                sub_mask: mask_bit != 0 && (self.tsw & mask_bit != 0),
            }
        };
        WindowView {
            wh0: self.wh[0],
            wh1: self.wh[1],
            wh2: self.wh[2],
            wh3: self.wh[3],
            w_sel: self.w_sel,
            w_log: self.w_log,
            tmw: self.tmw,
            tsw: self.tsw,
            bg: [target(0), target(1), target(2), target(3)],
            obj: target(4),
            color: target(5),
            cgwsel: self.cgwsel,
            cgadsub: self.cgadsub,
            clip_to_black: (self.cgwsel >> 6) & 0x03,
            prevent_math: (self.cgwsel >> 4) & 0x03,
            add_subscreen: self.cgwsel & 0x02 != 0,
            direct_color: self.cgwsel & 0x01 != 0,
            subtract: self.cgadsub & 0x80 != 0,
            half_color: self.cgadsub & 0x40 != 0,
            math_layers: self.cgadsub & 0x3f,
            fixed_color_r: self.coldata_r,
            fixed_color_g: self.coldata_g,
            fixed_color_b: self.coldata_b,
        }
    }

    /// Side-effect-free evaluation of window target `target` (`0..=3` = BG1..BG4,
    /// `4` = OBJ, `5` = Color Math) at screen column `x`.
    #[must_use]
    pub fn window_eval(&self, target: usize, x: u8) -> bool {
        target < 6 && self.window_active(target, x)
    }

    /// Side-effect-free summary of core S-PPU registers and raster counters.
    #[must_use]
    pub const fn state_view(&self, raster: Raster) -> PpuStateView {
        let obj_base = (u16::from_le_bytes([self.obsel & 0x07, 0]) << 13) & 0x7fff;
        let obj_gap = (u16::from_le_bytes([(self.obsel >> 3) & 0x03, 0]) + 1) << 12;
        PpuStateView {
            inidisp: self.inidisp,
            force_blank: self.force_blank(),
            brightness: self.brightness(),
            obsel: self.obsel,
            obj_size_select: (self.obsel >> 5) & 0x07,
            obj_name_base_word: obj_base,
            obj_name_gap_word: obj_gap,
            oam_reload: self.oam_reload,
            oam_addr: self.oam_addr,
            oam_priority_rotation: self.oam_priority_rotation,
            bgmode: self.bgmode,
            mode: self.bg_mode(),
            bg3_priority: self.bgmode & 0x08 != 0,
            mosaic: self.mosaic,
            vmain: self.vmain,
            vram_addr: self.vram_addr,
            cgadd: self.cgadd,
            tm: self.tm,
            ts: self.ts,
            setini: raster.setini,
            overscan: raster.overscan(),
            interlace: raster.interlace,
            obj_interlace: raster.obj_interlace(),
            pseudo_hires: raster.pseudo_hires(),
            extbg: raster.extbg(),
            v: raster.v,
            h: raster.dot(),
            field: raster.field,
            frame: raster.frame,
            display_end: raster.display_end,
        }
    }
}

/// Side-effect-free presentation-only scanline compositor applying `mask` to
/// main (`TM`) and sub (`TS`) layer visibility without modifying [`PpuCore`],
/// [`PpuRam`], savestates, or canonical `VID2` output.
///
/// `line_y` is the 1-based visible scanline (`1..=239`). Output is written to
/// `out_row` as 512 integer RGB8 samples (duplicating low-res dots and emitting
/// sub/main half-dots for hires/pseudo-hires modes).
///
/// # Panics
/// Never panics by construction; all screen and table indices are bounded.
pub fn render_presentation_line_rgb8(
    core: &PpuCore,
    raster: Raster,
    ram: &PpuRam,
    line_y: u16,
    mask: LayerMask,
    out_row: &mut [[u8; 3]; SNES_PRESENT_WIDTH],
) {
    if core.force_blank() || line_y == 0 || line_y > 239 {
        out_row.fill([0, 0, 0]);
        return;
    }

    let eff_mask = mask.normalized();
    let main_en = core.tm & eff_mask.main;
    let sub_en = core.ts & eff_mask.sub;
    let mode = core.bg_mode();
    let extbg = mode == 7 && raster.extbg();
    let hires_bg = matches!(mode, 5 | 6);
    let is_hires_out = raster.is_hires_output(mode);
    let bright = usize::from(core.brightness());
    let lut = &PRESENTATION_RGB8_LUT_V1[bright];

    let obj_line = if (main_en | sub_en) & LayerMask::OBJ != 0 {
        eval_presentation_obj_line(core, raster, ram, line_y)
    } else {
        [0u16; 256]
    };

    let mosaic_size = u16::from(core.mosaic >> 4) + 1;
    let mosaic_y = 1 + ((line_y - 1) / mosaic_size) * mosaic_size;
    let mut mosaic_bg = [MosaicBgSample::TRANSPARENT; 4];
    let mut prev_main_bgr = 0u16;
    let mut prev_main_eligible = false;
    let mut prev_sub_covered = false;

    for x in 0..=255_u8 {
        let (raw_sub, raw_main) =
            sample_presentation_bgs(core, raster, ram, x, line_y, mosaic_y, mode, extbg);
        if u16::from(x) % mosaic_size == 0 {
            mosaic_bg = raw_sub;
        }
        let (sub_bgs, main_bgs) =
            apply_mosaic_bgs(core.mosaic, hires_bg, mosaic_bg, raw_sub, raw_main);
        let obj_raw = ObjPixel(obj_line[usize::from(x)]);
        let main_hit = resolve_presentation_screen(
            core, ram, x, mode, extbg, main_en, core.tmw, main_bgs, obj_raw, true,
        );
        let main_eligible = core.layer_math_eligible(main_hit.kind);
        let sub_hit = resolve_presentation_screen(
            core, ram, x, mode, extbg, sub_en, core.tsw, sub_bgs, obj_raw, false,
        );
        let sub_covered = !matches!(sub_hit.kind, WinnerKind::Backdrop);
        let half = usize::from(x) * 2;
        if is_hires_out {
            let sub_out = core.apply_color_math(
                sub_hit.bgr555,
                prev_main_bgr,
                prev_main_eligible,
                prev_sub_covered,
                x,
            );
            let main_out = core.apply_color_math(
                main_hit.bgr555,
                sub_hit.bgr555,
                main_eligible,
                sub_covered,
                x,
            );
            out_row[half] = bgr555_lut_rgb8(sub_out, lut);
            out_row[half + 1] = bgr555_lut_rgb8(main_out, lut);
        } else {
            let main_out = core.apply_color_math(
                main_hit.bgr555,
                sub_hit.bgr555,
                main_eligible,
                sub_covered,
                x,
            );
            let rgb = bgr555_lut_rgb8(main_out, lut);
            out_row[half] = rgb;
            out_row[half + 1] = rgb;
        }
        prev_main_bgr = main_hit.bgr555;
        prev_main_eligible = main_eligible;
        prev_sub_covered = sub_covered;
    }
}

fn apply_mosaic_bgs(
    mosaic: u8,
    hires_bg: bool,
    mosaic_bg: [MosaicBgSample; 4],
    raw_sub: [MosaicBgSample; 4],
    raw_main: [MosaicBgSample; 4],
) -> ([MosaicBgSample; 4], [MosaicBgSample; 4]) {
    let mut sub_bgs = [MosaicBgSample::TRANSPARENT; 4];
    let mut main_bgs = [MosaicBgSample::TRANSPARENT; 4];
    for bg in 0..4 {
        if mosaic & (1 << bg) != 0 {
            sub_bgs[bg] = mosaic_bg[bg];
            main_bgs[bg] = mosaic_bg[bg];
        } else {
            sub_bgs[bg] = raw_sub[bg];
            main_bgs[bg] = if hires_bg { raw_main[bg] } else { raw_sub[bg] };
        }
    }
    (sub_bgs, main_bgs)
}

fn select_presentation_obj_entries(
    core: &PpuCore,
    raster: Raster,
    ram: &PpuRam,
    eval_y: u8,
) -> ([u8; 32], usize) {
    let start = if core.oam_priority_rotation {
        (core.oam_addr >> 2).to_le_bytes()[0] & 0x7f
    } else {
        0
    };
    let mut selected = [0u8; 32];
    let mut count = 0usize;
    for k in 0..128_u8 {
        let entry = start.wrapping_add(k) & 0x7f;
        let (x, y, width, height) = core.read_oam_geometry(ram, entry);
        let eval_h = if raster.obj_interlace() {
            height >> 1
        } else {
            height
        };
        let dy = eval_y.wrapping_sub(y);
        let x_in_range = x == -256 || x + i16::from(width) > 0;
        if dy < eval_h && x_in_range {
            if count < 32 {
                selected[count] = entry;
                count += 1;
            } else {
                break;
            }
        }
    }
    (selected, count)
}

fn eval_presentation_obj_line(
    core: &PpuCore,
    raster: Raster,
    ram: &PpuRam,
    line_y: u16,
) -> [u16; 256] {
    let mut line = [0u16; 256];
    let eval_y = (line_y - 1).to_le_bytes()[0];
    let (selected, selected_count) = select_presentation_obj_entries(core, raster, ram, eval_y);

    let vram_base = u16::from(core.obsel & 0x07) << 13;
    let second_gap = (u16::from((core.obsel >> 3) & 0x03) + 1) << 12;
    let mut fetched_tiles = 0u8;

    for &entry in selected[..selected_count].iter().rev() {
        let (x, y, width, _height) = core.read_oam_geometry(ram, entry);
        let base_oam = usize::from(entry) * 4;
        let tile_num = ram.read_oam_byte(base_oam + 2);
        let attr = ram.read_oam_byte(base_oam + 3);
        let second_table = attr & 0x01 != 0;
        let palette = (attr >> 1) & 0x07;
        let priority = (attr >> 4) & 0x03;
        let hflip = attr & 0x40 != 0;
        let vflip = attr & 0x80 != 0;

        let mut row = eval_y.wrapping_sub(y);
        if raster.obj_interlace() {
            row = row.wrapping_mul(2).wrapping_add(u8::from(raster.field));
        }
        if vflip {
            row ^= width - 1;
        }
        let tile_row = row / 8;
        let fine_y = u16::from(row & 7);
        let cols = width / 8;
        let gap = if second_table { second_gap } else { 0 };

        for col in 0..cols {
            let tile_x = x + i16::from(col) * 8;
            if !(tile_x == -256 || (tile_x + 8 > 0 && tile_x < 256)) {
                continue;
            }
            if fetched_tiles >= 34 {
                return line;
            }
            fetched_tiles += 1;
            let tile_col = if hflip { (cols - 1) - col } else { col };
            let tx = ((tile_num & 0x0f) + tile_col) & 0x0f;
            let ty = (((tile_num >> 4) & 0x0f) + tile_row) & 0x0f;
            let tile = u16::from((ty << 4) | tx);
            let vram_addr = vram_base
                .wrapping_add(gap)
                .wrapping_add(tile * 16)
                .wrapping_add(fine_y)
                & 0x7fff;
            let [p0, p1] = ram.read_vram_word(vram_addr).to_le_bytes();
            let [p2, p3] = ram
                .read_vram_word(vram_addr.wrapping_add(8) & 0x7fff)
                .to_le_bytes();
            for px in 0..8_u8 {
                let screen_x = tile_x + i16::from(px);
                if !(0..256).contains(&screen_x) {
                    continue;
                }
                let bit = if hflip { px } else { 7 - px };
                let color = ((p0 >> bit) & 1)
                    | (((p1 >> bit) & 1) << 1)
                    | (((p2 >> bit) & 1) << 2)
                    | (((p3 >> bit) & 1) << 3);
                if color != 0 {
                    line[usize::from(screen_x.to_le_bytes()[0])] =
                        ObjPixel::new(color, palette, priority).0;
                }
            }
        }
    }
    line
}

#[allow(clippy::too_many_arguments)]
fn sample_presentation_bgs(
    core: &PpuCore,
    raster: Raster,
    ram: &PpuRam,
    x: u8,
    line_y: u16,
    mosaic_y: u16,
    mode: u8,
    extbg: bool,
) -> ([MosaicBgSample; 4], [MosaicBgSample; 4]) {
    let mut sub_bgs = [MosaicBgSample::TRANSPARENT; 4];
    let mut main_bgs = [MosaicBgSample::TRANSPARENT; 4];

    if mode == 7 {
        sample_presentation_mode7(core, ram, x, line_y, mosaic_y, extbg, &mut sub_bgs);
        return (sub_bgs, main_bgs);
    }

    let hires = matches!(mode, 5 | 6);
    for bg in 0..4 {
        let bpp = match bg_tile_format(mode, bg, extbg) {
            BgTileFormat::Bpp2 => TileBpp::Bpp2,
            BgTileFormat::Bpp4 => TileBpp::Bpp4,
            BgTileFormat::Bpp8 => TileBpp::Bpp8,
            _ => continue,
        };
        let eff_y = if core.mosaic & (1 << bg) != 0 {
            mosaic_y
        } else {
            line_y
        };
        if hires {
            sub_bgs[bg] = sample_presentation_tiled_bg(
                core, raster, ram, bg, mode, bpp, x, eff_y, true, false,
            );
            main_bgs[bg] = sample_presentation_tiled_bg(
                core, raster, ram, bg, mode, bpp, x, eff_y, true, true,
            );
        } else {
            sub_bgs[bg] = sample_presentation_tiled_bg(
                core, raster, ram, bg, mode, bpp, x, eff_y, false, false,
            );
        }
    }
    (sub_bgs, main_bgs)
}

fn sample_presentation_mode7(
    core: &PpuCore,
    ram: &PpuRam,
    x: u8,
    line_y: u16,
    mosaic_y: u16,
    extbg: bool,
    sub_bgs: &mut [MosaicBgSample; 4],
) {
    let y1 = if core.mosaic & 1 != 0 {
        mosaic_y
    } else {
        line_y
    };
    let byte1 = core.sample_mode7_byte(ram, x, y1);
    if byte1 != 0 {
        sub_bgs[0] = MosaicBgSample {
            opaque: true,
            priority_hi: false,
            direct_color: core.cgwsel & 0x01 != 0,
            index: byte1,
            palette: 0,
        };
    }
    if extbg {
        let y2 = if core.mosaic & 2 != 0 {
            mosaic_y
        } else {
            line_y
        };
        let byte2 = if y2 == y1 {
            byte1
        } else {
            core.sample_mode7_byte(ram, x, y2)
        };
        let color = byte2 & 0x7f;
        if color != 0 {
            sub_bgs[1] = MosaicBgSample {
                opaque: true,
                priority_hi: byte2 & 0x80 != 0,
                direct_color: false,
                index: color,
                palette: 0,
            };
        }
    }
}

fn resolve_presentation_opt(
    core: &PpuCore,
    ram: &PpuRam,
    mode: u8,
    bg: usize,
    group: u8,
) -> (u16, u16) {
    if !matches!(mode, 2 | 4 | 6) || bg >= 2 || group == 0 {
        return (0, 0);
    }
    let opt_group = group - 1;
    if mode == 4 {
        let word = core.fetch_opt_word(ram, opt_group, 0);
        if word & 0x8000 != 0 {
            (0, word)
        } else {
            (word, 0)
        }
    } else {
        (
            core.fetch_opt_word(ram, opt_group, 0),
            core.fetch_opt_word(ram, opt_group, 8),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn sample_presentation_tiled_bg(
    core: &PpuCore,
    raster: Raster,
    ram: &PpuRam,
    bg: usize,
    mode: u8,
    bpp: TileBpp,
    x: u8,
    line_y: u16,
    hires: bool,
    odd_sample: bool,
) -> MosaicBgSample {
    let Some(layer) = core.bg_layer(bg) else {
        return MosaicBgSample::TRANSPARENT;
    };
    let fine_h = layer.hofs & 7;
    let sx = u16::from(x).wrapping_add(fine_h);
    let group = (sx >> 3).to_le_bytes()[0];
    let (opt_horiz, opt_vert) = resolve_presentation_opt(core, ram, mode, bg, group);
    let bg_opt_bit: u16 = match bg {
        0 => 0x2000,
        1 => 0x4000,
        _ => 0,
    };
    let use_opt_h = opt_horiz & bg_opt_bit != 0;
    let use_opt_v = opt_vert & bg_opt_bit != 0;

    let eff_x = if use_opt_h && mode == 6 {
        ((u16::from(group) * 16).wrapping_add(opt_horiz & 0x03f8)) >> 1
    } else if use_opt_h {
        (u16::from(group) * 8).wrapping_add(opt_horiz & 0x03f8)
    } else {
        (u16::from(group) * 8).wrapping_add(layer.hofs & 0x03f8)
    };
    let v_scroll = if use_opt_v {
        opt_vert & 0x03ff
    } else {
        layer.vofs
    };
    let base_y = if hires && raster.screen_interlace() {
        line_y.wrapping_mul(2).wrapping_add(u16::from(raster.field))
    } else {
        line_y
    };
    let eff_y = base_y.wrapping_add(v_scroll) & 0x03ff;

    let large = layer.large_tiles;
    let x_shift: u16 = if !hires && large { 4 } else { 3 };
    let y_shift: u16 = if large { 4 } else { 3 };
    let map_w: u16 = if layer.wide { 64 } else { 32 };
    let map_h: u16 = if layer.tall { 64 } else { 32 };
    let tile_x = ((eff_x >> x_shift) & (map_w - 1)).to_le_bytes()[0];
    let tile_y = ((eff_y >> y_shift) & (map_h - 1)).to_le_bytes()[0];
    let Some(entry) = core.tilemap_entry(ram, bg, tile_x, tile_y) else {
        return MosaicBgSample::TRANSPARENT;
    };
    let tile_w: u8 = if hires || large { 16 } else { 8 };
    let tile_h: u8 = if large { 16 } else { 8 };
    let px = if hires {
        ((((sx >> 2) & 1) << 3) | (((sx & 3) * 2) + u16::from(odd_sample))).to_le_bytes()[0]
    } else if large {
        ((((eff_x >> 3) & 1) << 3) | (sx & 7)).to_le_bytes()[0]
    } else {
        (sx & 7).to_le_bytes()[0]
    };
    let py = (eff_y & u16::from(tile_h - 1)).to_le_bytes()[0];
    let color = decode_tile_entry_pixel(
        ram.vram(),
        layer.char_base_word,
        entry,
        bpp,
        tile_w,
        tile_h,
        px,
        py,
    );
    if color == 0 {
        return MosaicBgSample::TRANSPARENT;
    }
    match bpp {
        TileBpp::Bpp8 => MosaicBgSample {
            opaque: true,
            priority_hi: entry.priority,
            direct_color: core.cgwsel & 0x01 != 0,
            index: color,
            palette: entry.palette,
        },
        TileBpp::Bpp4 => MosaicBgSample {
            opaque: true,
            priority_hi: entry.priority,
            direct_color: false,
            index: entry.palette * 16 + color,
            palette: entry.palette,
        },
        TileBpp::Bpp2 => {
            let bg_u8 = u8::try_from(bg & 3).unwrap_or(0);
            let cgram_idx = if mode == 0 {
                bg_u8 * 32 + entry.palette * 4 + color
            } else {
                entry.palette * 4 + color
            };
            MosaicBgSample {
                opaque: true,
                priority_hi: entry.priority,
                direct_color: false,
                index: cgram_idx,
                palette: entry.palette,
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_presentation_screen(
    core: &PpuCore,
    ram: &PpuRam,
    x: u8,
    mode: u8,
    extbg: bool,
    enable_mask: u8,
    window_mask: u8,
    bgs: [MosaicBgSample; 4],
    obj_raw: ObjPixel,
    is_main: bool,
) -> ScreenHit {
    let mut active_bgs = [MosaicBgSample::TRANSPARENT; 4];
    for (bg, dst) in active_bgs.iter_mut().enumerate() {
        let bit = 1u8 << bg;
        if enable_mask & bit != 0
            && !((window_mask & bit != 0) && core.window_active(bg, x))
            && bgs[bg].opaque
        {
            *dst = bgs[bg];
        }
    }
    let obj = if enable_mask & 0x10 != 0 && !((window_mask & 0x10 != 0) && core.window_active(4, x))
    {
        obj_raw
    } else {
        ObjPixel(0)
    };
    if let Some(hit) = core.resolve_priority(ram, mode, extbg, active_bgs, obj) {
        return hit;
    }
    if is_main {
        ScreenHit {
            bgr555: ram.read_cgram_word(0),
            kind: WinnerKind::Backdrop,
        }
    } else {
        ScreenHit {
            bgr555: core.fixed_color_bgr555(),
            kind: WinnerKind::Backdrop,
        }
    }
}

fn bgr555_lut_rgb8(word: u16, lut: &[u8; 32]) -> [u8; 3] {
    let r = usize::from(word & 0x1f);
    let g = usize::from((word >> 5) & 0x1f);
    let b = usize::from((word >> 10) & 0x1f);
    [lut[r], lut[g], lut[b]]
}

fn read_vram_slice_word(vram: &[u8], word_addr: u16) -> u16 {
    let base = usize::from(word_addr & 0x7fff) * 2;
    let lo = vram.get(base).copied().unwrap_or(0);
    let hi = vram.get(base + 1).copied().unwrap_or(0);
    u16::from_le_bytes([lo, hi])
}

fn read_cgram_slice_word(cgram: &[u8], index: u8) -> u16 {
    let base = usize::from(index) * 2;
    let lo = cgram.get(base).copied().unwrap_or(0);
    let hi = cgram.get(base + 1).copied().unwrap_or(0);
    u16::from_le_bytes([lo, hi & 0x7f])
}

/// Live shared scroll latches and the state of the video memory write ports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PpuPortLatches {
    pub bg_hofs: [u16; 4],
    pub bg_vofs: [u16; 4],
    pub bg_shared: u8,
    pub bg_horizontal: u8,
    pub mode7_select: u8,
    pub mode7: [i16; 8],
    pub mode7_shared: u8,
    pub cgram_address: u8,
    pub cgram_high_next: bool,
    pub cgram_latch: u8,
    pub oam_reload: u16,
    pub oam_address: u16,
    pub oam_latch: u8,
    pub oam_priority_rotation: bool,
    pub vram_address: u16,
    pub vram_control: u8,
    pub vram_read_buffer: u16,
}

impl PpuCore {
    /// Inspect live latches without strobes or pointer increments.
    #[must_use]
    pub const fn port_latches(&self) -> PpuPortLatches {
        PpuPortLatches {
            bg_hofs: self.bg_hofs,
            bg_vofs: self.bg_vofs,
            bg_shared: self.bg_scroll_latch,
            bg_horizontal: self.bg_hscroll_latch,
            mode7_select: self.m7sel,
            mode7: [
                self.m7a,
                self.m7b,
                self.m7c,
                self.m7d,
                self.m7x,
                self.m7y,
                self.m7_hofs,
                self.m7_vofs,
            ],
            mode7_shared: self.m7_latch,
            cgram_address: self.cgadd,
            cgram_high_next: self.cg_high,
            cgram_latch: self.cg_latch,
            oam_reload: self.oam_reload,
            oam_address: self.oam_addr,
            oam_latch: self.oam_latch,
            oam_priority_rotation: self.oam_priority_rotation,
            vram_address: self.vram_addr,
            vram_control: self.vmain,
            vram_read_buffer: self.vram_read_buf,
        }
    }
}

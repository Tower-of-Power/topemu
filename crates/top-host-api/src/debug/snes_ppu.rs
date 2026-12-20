// SPDX-License-Identifier: MPL-2.0
//! Read-only SNES PPU viewer snapshots, presentation-only layer mask, and image buffers (`#959`).

use alloc::{boxed::Box, vec::Vec};

/// Effective tile data format for a BG layer in the active `BGMODE` (`0..=7`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SnesPpuBgFormat {
    #[default]
    Unused,
    Bpp2,
    Bpp4,
    Bpp8,
    Mode7,
    Mode7ExtBg,
}

/// Selectable tile decoding format for the Tiles / VRAM viewer and export helpers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SnesPpuTileFormat {
    Bpp2,
    #[default]
    Bpp4,
    Bpp8,
    Mode7,
}

/// Presentation-only SNES PPU layer visibility mask (`BG1..BG4` + `OBJ` on main
/// and sub screens).
///
/// Applied strictly in the presentation/debug path. Never alters emulation state,
/// savestates, or canonical `VID2` digests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnesPpuLayerMask {
    /// Bit `0..=3` = `BG1..BG4`, bit `4` = `OBJ` on the main screen (`TM`).
    pub main: u8,
    /// Bit `0..=3` = `BG1..BG4`, bit `4` = `OBJ` on the sub screen (`TS`).
    pub sub: u8,
}

impl SnesPpuLayerMask {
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

    /// All main and sub layers hidden.
    pub const NONE: Self = Self { main: 0, sub: 0 };

    /// True when every main and sub layer is visible.
    #[must_use]
    pub const fn is_all(self) -> bool {
        (self.main & Self::SCREEN_ALL) == Self::SCREEN_ALL
            && (self.sub & Self::SCREEN_ALL) == Self::SCREEN_ALL
    }

    /// Mask unused high bits to the 5-bit `TM`/`TS` layout.
    #[must_use]
    pub const fn normalized(self) -> Self {
        Self {
            main: self.main & Self::SCREEN_ALL,
            sub: self.sub & Self::SCREEN_ALL,
        }
    }

    /// True when `layer_bit` is visible on the main screen.
    #[must_use]
    pub const fn main_visible(self, layer_bit: u8) -> bool {
        self.main & layer_bit != 0
    }

    /// True when `layer_bit` is visible on the sub screen.
    #[must_use]
    pub const fn sub_visible(self, layer_bit: u8) -> bool {
        self.sub & layer_bit != 0
    }

    /// Return a copy with `layer_bit` updated on main and sub screens.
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

impl Default for SnesPpuLayerMask {
    fn default() -> Self {
        Self::ALL
    }
}

/// Core S-PPU registers and raster counters sampled together at the cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware mode and display flags.
pub struct SnesPpuRegisters {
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

/// Per-BG tilemap configuration and derived geometry.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent BG control flags.
pub struct SnesPpuBgLayer {
    pub map_base_word: u16,
    pub char_base_word: u16,
    pub wide: bool,
    pub tall: bool,
    pub large_tiles: bool,
    pub hofs: u16,
    pub vofs: u16,
    pub main_enabled: bool,
    pub sub_enabled: bool,
    pub format: SnesPpuBgFormat,
    pub tiles_x: u16,
    pub tiles_y: u16,
    pub tile_width: u8,
    pub tile_height: u8,
}

impl SnesPpuBgLayer {
    /// Full tilemap pixel width (`tiles_x * tile_width`).
    #[must_use]
    pub const fn pixel_width(self) -> u16 {
        self.tiles_x * u16::from_le_bytes([self.tile_width, 0])
    }

    /// Full tilemap pixel height (`tiles_y * tile_height`).
    #[must_use]
    pub const fn pixel_height(self) -> u16 {
        self.tiles_y * u16::from_le_bytes([self.tile_height, 0])
    }
}

/// One decoded OAM sprite entry (`0..128`) paired with its live `OBSEL` size
/// and whether it is in the current scanline's evaluated list.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent OAM attribute flags.
pub struct SnesPpuSprite {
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
    pub selected_on_line: bool,
}

/// Evaluated OBJ line state (`32`-sprite / `34`-tile limits and `STAT77` overflow flags).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SnesPpuOamEval {
    pub count: u8,
    pub entries: [u8; 32],
    pub range_over: bool,
    pub time_over: bool,
    pub fetched_tiles: u8,
}

/// Mode 7 affine matrix, center, scroll, and `M7SEL` snapshot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent Mode 7 flags.
pub struct SnesPpuMode7 {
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
    /// `M7SEL[7:6]`: `0`/`1` = wrap/repeat, `2` = transparent outside, `3` = tile 0 fill.
    pub screen_over: u8,
    pub extbg: bool,
    /// Signed 24-bit `M7A * (M7B >> 8)` product exposed at `$2134–$2136`.
    pub product: i32,
}

/// Two-window combination logic (`WBGLOG` / `WOBJLOG`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SnesPpuWindowLogic {
    #[default]
    Or,
    And,
    Xor,
    Xnor,
}

impl SnesPpuWindowLogic {
    /// Human-readable label for debugger inspectors.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Or => "OR",
            Self::And => "AND",
            Self::Xor => "XOR",
            Self::Xnor => "XNOR",
        }
    }
}

/// Per-target window enable/invert, combination logic, and main/sub mask enables.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent window flags.
pub struct SnesPpuWindowTarget {
    pub w1_enable: bool,
    pub w1_invert: bool,
    pub w2_enable: bool,
    pub w2_invert: bool,
    pub logic: SnesPpuWindowLogic,
    pub main_mask: bool,
    pub sub_mask: bool,
}

/// Window 1/2 bounds, per-target mask rules, `CGWSEL`/`CGADSUB`, and fixed color.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent color-math flags.
pub struct SnesPpuWindows {
    pub wh0: u8,
    pub wh1: u8,
    pub wh2: u8,
    pub wh3: u8,
    pub w_sel: [u8; 3],
    pub w_log: [u8; 2],
    pub tmw: u8,
    pub tsw: u8,
    pub bg: [SnesPpuWindowTarget; 4],
    pub obj: SnesPpuWindowTarget,
    pub color: SnesPpuWindowTarget,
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

impl SnesPpuWindows {
    /// Evaluate whether Window 1 covers screen column `x`.
    #[must_use]
    pub const fn in_window1(&self, x: u8) -> bool {
        x >= self.wh0 && x <= self.wh1
    }

    /// Evaluate whether Window 2 covers screen column `x`.
    #[must_use]
    pub const fn in_window2(&self, x: u8) -> bool {
        x >= self.wh2 && x <= self.wh3
    }

    /// Evaluate the combined window predicate for `target` (`0..=3` = BG1..BG4,
    /// `4` = OBJ, `5` = Color Math) at column `x`.
    #[must_use]
    pub const fn eval_target(&self, target: usize, x: u8) -> bool {
        let cfg = match target {
            0 => self.bg[0],
            1 => self.bg[1],
            2 => self.bg[2],
            3 => self.bg[3],
            4 => self.obj,
            5 => self.color,
            _ => return false,
        };
        let w1 = self.in_window1(x) ^ cfg.w1_invert;
        let w2 = self.in_window2(x) ^ cfg.w2_invert;
        match (cfg.w1_enable, cfg.w2_enable) {
            (false, false) => false,
            (true, false) => w1,
            (false, true) => w2,
            (true, true) => match cfg.logic {
                SnesPpuWindowLogic::Or => w1 || w2,
                SnesPpuWindowLogic::And => w1 && w2,
                SnesPpuWindowLogic::Xor => w1 ^ w2,
                SnesPpuWindowLogic::Xnor => !(w1 ^ w2),
            },
        }
    }
}

/// Complete read-only SNES PPU snapshot at the debugger cut.
///
/// No read is subject to CPU bus access gates or mutates PPU latches.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnesPpuView {
    pub registers: SnesPpuRegisters,
    pub bg: [SnesPpuBgLayer; 4],
    pub mode7: SnesPpuMode7,
    pub windows: SnesPpuWindows,
    pub oam_eval: SnesPpuOamEval,
    pub sprites: Box<[SnesPpuSprite; 128]>,
    /// Physical 64 KiB VRAM (`32,768` little-endian 16-bit words).
    pub vram: Box<[u8]>,
    /// Physical 512-byte CGRAM (`256` little-endian 15-bit BGR555 words).
    pub cgram: Box<[u8]>,
    /// Physical 544-byte OAM (`512` B low table + `32` B high table).
    pub oam: Box<[u8]>,
    /// Active presentation-only layer visibility mask.
    pub layer_mask: SnesPpuLayerMask,
}

impl SnesPpuView {
    /// Read one 16-bit little-endian word from VRAM at 15-bit `word_addr`.
    #[must_use]
    pub fn vram_word(&self, word_addr: u16) -> u16 {
        let base = usize::from(word_addr & 0x7fff) * 2;
        let lo = self.vram.get(base).copied().unwrap_or(0);
        let hi = self.vram.get(base + 1).copied().unwrap_or(0);
        u16::from_le_bytes([lo, hi])
    }

    /// Read one canonical 15-bit BGR555 word from CGRAM entry `index`.
    #[must_use]
    pub fn cgram_bgr555(&self, index: u8) -> u16 {
        let base = usize::from(index) * 2;
        let lo = self.cgram.get(base).copied().unwrap_or(0);
        let hi = self.cgram.get(base + 1).copied().unwrap_or(0);
        u16::from_le_bytes([lo, hi & 0x7f])
    }
}

/// Row-major unmultiplied RGBA8888 image produced by SNES PPU viewer export helpers.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SnesPpuRgbaImage {
    pub width: u32,
    pub height: u32,
    /// Tightly packed row-major RGBA8888 bytes (`width * height * 4`).
    pub rgba: Vec<u8>,
}

impl SnesPpuRgbaImage {
    /// Read the RGBA8 pixel at `(x, y)` if within bounds.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let w = usize::try_from(self.width).ok()?;
        let xi = usize::try_from(x).ok()?;
        let yi = usize::try_from(y).ok()?;
        let base = yi.checked_mul(w)?.checked_add(xi)?.checked_mul(4)?;
        let slice = self.rgba.get(base..base + 4)?;
        Some([slice[0], slice[1], slice[2], slice[3]])
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Peek-only NES PPU viewers: nametables, CHR pattern tables, OAM/sprites, and
//! palette RAM (`ADR-0029` §§5.1, 8, 9; `S-NES-PPU` §§5–8).
//!
//! # Overview
//!
//! Every viewer consumes an immutable [`NesPpuSnapshot`] (or [`NesDebugView`])
//! plus an optional [`NesPalette`] from `#683` and produces owned, decoded
//! debugger views without mutating the machine or clocking any bus latch or
//! mapper filter:
//!
//! 1. **Nametable viewer ([`NesNametableView`]):** 4 logical nametables
//!    (`$2000`, `$2400`, `$2800`, `$2C00`), active mirroring and physical CIRAM
//!    page indices, fine/coarse scroll-window overlay (`v`/`t`/`x`/`w`), raw
//!    64-byte attribute tables, decoded `16×15` attribute-quadrant grids, and
//!    on-demand `256×240` / `512×480` RGB888 decoding. \[1]
//! 2. **CHR viewer ([`NesChrView`]):** 2bpp planar tile decoding by mapped
//!    pattern table, mapped 1 KiB slot, or physical 1 KiB / 4 KiB bank with
//!    selectable BG/sprite/grayscale/custom palette. \[1]
//! 3. **OAM / sprite viewer ([`NesOamView`]):** all 64 primary OAM entries in
//!    both 8×8 and 8×16 modes with decoded flipped pixels, plus per-scanline
//!    visible sprite counts and `> 8` overflow markers across all 240 visible
//!    scanlines. \[1]
//! 4. **Palette viewer ([`NesPaletteView`]):** all 32 palette RAM entries
//!    (`$3F00–$3F1F`, hardware mirrors `$3F10/$14/$18/$1C` resolved), universal
//!    backdrop, 4 BG palettes, 4 sprite palettes, and `#683` canonical RGB888
//!    preview with `PPUMASK.0` grayscale and normalized `PPUMASK[7:5]`
//!    emphasis metadata. \[1]\[2]
//!
//! # References
//!
//! 1. `crates/top-core/src/nes/ppu_view.rs:1-360`,
//!    `crates/top-ppu/src/regs.rs:17-82`,
//!    `crates/top-ppu/src/sprites.rs:154-290`.
//! 2. `crates/top-session/src/nes_video/palette.rs:1-305`.

use alloc::{boxed::Box, vec, vec::Vec};
use top_core::nes::{
    Mirroring, NesChrBankMap, NesChrBankSelect, NesDebugView, NesPpuSnapshot, PpuRevision,
};

use crate::nes_video::NesPalette;

/// Full 4-nametable canvas width in pixels (`2 × 256`).
pub const NES_NAMETABLE_CANVAS_WIDTH: u16 = 512;
/// Full 4-nametable canvas height in pixels (`2 × 240`).
pub const NES_NAMETABLE_CANVAS_HEIGHT: u16 = 480;
/// Active visible screen width in pixels.
pub const NES_VIEWPORT_WIDTH: u16 = 256;
/// Active visible screen height in pixels.
pub const NES_VIEWPORT_HEIGHT: u16 = 240;

/// Fixed 4-shade diagnostic palette used when [`NesChrPaletteSelect::Grayscale`] is chosen.
const DIAGNOSTIC_GRAYSCALE: [u8; 4] = [0x0f, 0x00, 0x10, 0x30];

/// Grayscale and emphasis preview metadata for [`NesPaletteView`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesPaletteMetadata {
    /// Active PPU silicon revision (`Rp2c02g`, `Rp2c07`, or `Ua6538`).
    pub revision: PpuRevision,
    /// Raw `PPUMASK` (`$2001`) latch byte.
    pub mask: u8,
    /// Normalized logical 3-bit `(R, G, B)` emphasis (`bit 0 = R`, `bit 1 = G`, `bit 2 = B`).
    pub emphasis_rgb: u8,
    /// `true` when `PPUMASK.0` grayscale masking (`& $30`) is enabled.
    pub grayscale: bool,
    /// `true` on `RP2C07` / `UA6538` where `PPUMASK` bits 5 and 6 swap Red and Green.
    pub swaps_rg_emphasis: bool,
}

impl NesPaletteMetadata {
    /// Whether Red emphasis is logically active.
    #[must_use]
    pub const fn emphasize_red(self) -> bool {
        (self.emphasis_rgb & 0x01) != 0
    }

    /// Whether Green emphasis is logically active.
    #[must_use]
    pub const fn emphasize_green(self) -> bool {
        (self.emphasis_rgb & 0x02) != 0
    }

    /// Whether Blue emphasis is logically active.
    #[must_use]
    pub const fn emphasize_blue(self) -> bool {
        (self.emphasis_rgb & 0x04) != 0
    }
}

/// One decoded entry in NES palette RAM (`$3F00–$3F1F`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesPaletteEntry {
    /// PPU palette address (`$3F00..=$3F1F`).
    pub address: u16,
    /// Canonical backing palette RAM index (`0..=31`, resolving `$3F10/$14/$18/$1C`).
    pub canonical_index: u8,
    /// Raw 6-bit NES colour code stored in palette RAM (`0..=63`).
    pub raw_color: u8,
    /// Effective 6-bit NES colour code after `PPUMASK.0` grayscale masking (`& $30`).
    pub effective_color: u8,
    /// Unemphasized, non-grayscale RGB888 triplet from the `#683` presentation palette.
    pub base_rgb888: [u8; 3],
    /// Live preview RGB888 triplet with grayscale and normalized emphasis applied.
    pub preview_rgb888: [u8; 3],
}

/// Decoded palette viewer over all 32 palette RAM entries (`$3F00–$3F1F`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesPaletteView {
    /// All 32 palette entries `$3F00–$3F1F`.
    pub entries: [NesPaletteEntry; 32],
    /// Universal backdrop entry (`$3F00`, mirrored at `$3F10`).
    pub backdrop: NesPaletteEntry,
    /// Four background palettes (`$3F00–$3F0F`).
    pub bg_palettes: [[NesPaletteEntry; 4]; 4],
    /// Four sprite palettes (`$3F10–$3F1F`).
    pub sprite_palettes: [[NesPaletteEntry; 4]; 4],
    /// Grayscale and regional emphasis preview metadata.
    pub metadata: NesPaletteMetadata,
}

/// Decoded fine and coarse scroll coordinates extracted from `v` or `t` plus `fine_x`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesScrollCoords {
    /// Raw 15-bit `v` or `t` register value.
    pub raw: u16,
    /// Coarse horizontal tile index (`0..=31`, bits `4:0`).
    pub coarse_x: u8,
    /// Coarse vertical tile index (`0..=31`, bits `9:5`; rows `30..=31` index attributes).
    pub coarse_y: u8,
    /// Base nametable index (`0..=3`, bits `11:10`).
    pub nametable: u8,
    /// Fine horizontal pixel offset (`0..=7`).
    pub fine_x: u8,
    /// Fine vertical pixel offset (`0..=7`, bits `14:12`).
    pub fine_y: u8,
    /// Horizontal viewport origin on the `512×480` 4-nametable canvas (`0..512`).
    pub scroll_x: u16,
    /// Vertical viewport origin on the `512×480` 4-nametable canvas (`0..480`).
    pub scroll_y: u16,
}

impl NesScrollCoords {
    /// Decode `raw` (`v` or `t`) together with 3-bit `fine_x`.
    #[must_use]
    pub fn decode(raw: u16, fine_x: u8) -> Self {
        let masked = raw & 0x7fff;
        let coarse_x = u8::try_from(masked & 0x001f).unwrap_or(0);
        let coarse_y = u8::try_from((masked >> 5) & 0x001f).unwrap_or(0);
        let nametable = u8::try_from((masked >> 10) & 0x0003).unwrap_or(0);
        let fine_y = u8::try_from((masked >> 12) & 0x0007).unwrap_or(0);
        let fx = fine_x & 0x07;
        let nt_x = u16::from(nametable & 1);
        let nt_y = u16::from((nametable >> 1) & 1);
        let scroll_x = nt_x * NES_VIEWPORT_WIDTH + u16::from(coarse_x) * 8 + u16::from(fx);
        let raw_y = nt_y * NES_VIEWPORT_HEIGHT + u16::from(coarse_y) * 8 + u16::from(fine_y);
        let scroll_y = raw_y % NES_NAMETABLE_CANVAS_HEIGHT;
        Self {
            raw: masked,
            coarse_x,
            coarse_y,
            nametable,
            fine_x: fx,
            fine_y,
            scroll_x,
            scroll_y,
        }
    }

    /// `true` when `coarse_y` is `30` or `31` (negative/attribute-row scroll).
    #[must_use]
    pub const fn coarse_y_in_attributes(self) -> bool {
        self.coarse_y >= 30
    }

    /// Split the `256×240` viewport starting at `(scroll_x, scroll_y)` modulo
    /// `(512, 480)` into 1, 2, or 4 non-wrapping rectangles on the 4-nametable canvas.
    #[must_use]
    pub const fn viewport_rects(self) -> ([NesViewportRect; 4], usize) {
        let empty = NesViewportRect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
        let x0 = self.scroll_x % NES_NAMETABLE_CANVAS_WIDTH;
        let y0 = self.scroll_y % NES_NAMETABLE_CANVAS_HEIGHT;

        let (x_spans, x_count) = if x0 + NES_VIEWPORT_WIDTH <= NES_NAMETABLE_CANVAS_WIDTH {
            ([(x0, NES_VIEWPORT_WIDTH), (0, 0)], 1usize)
        } else {
            let first = NES_NAMETABLE_CANVAS_WIDTH - x0;
            ([(x0, first), (0, NES_VIEWPORT_WIDTH - first)], 2usize)
        };

        let (y_spans, y_count) = if y0 + NES_VIEWPORT_HEIGHT <= NES_NAMETABLE_CANVAS_HEIGHT {
            ([(y0, NES_VIEWPORT_HEIGHT), (0, 0)], 1usize)
        } else {
            let first = NES_NAMETABLE_CANVAS_HEIGHT - y0;
            ([(y0, first), (0, NES_VIEWPORT_HEIGHT - first)], 2usize)
        };

        let mut rects = [empty; 4];
        let mut out = 0usize;
        let mut yi = 0usize;
        while yi < y_count {
            let mut xi = 0usize;
            while xi < x_count {
                rects[out] = NesViewportRect {
                    x: x_spans[xi].0,
                    y: y_spans[yi].0,
                    width: x_spans[xi].1,
                    height: y_spans[yi].1,
                };
                out += 1;
                xi += 1;
            }
            yi += 1;
        }
        (rects, out)
    }
}

/// One non-wrapping rectangle of the scroll viewport on the `512×480` nametable canvas.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesViewportRect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// Scroll-window overlay decoded from `v`, `t`, `x`, and `w`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesScrollOverlay {
    /// Active VRAM / mid-frame scroll position (`v` + `fine_x`).
    pub active_v: NesScrollCoords,
    /// Temporary VRAM / frame scroll origin (`t` + `fine_x`).
    pub origin_t: NesScrollCoords,
    /// Shared `$2005`/`$2006` write toggle (`w`).
    pub write_toggle: bool,
}

impl NesScrollOverlay {
    /// Non-wrapping `256×240` viewport rectangles derived from `active_v`.
    #[must_use]
    pub const fn active_viewport_rects(&self) -> ([NesViewportRect; 4], usize) {
        self.active_v.viewport_rects()
    }

    /// Non-wrapping `256×240` viewport rectangles derived from `origin_t`.
    #[must_use]
    pub const fn origin_viewport_rects(&self) -> ([NesViewportRect; 4], usize) {
        self.origin_t.viewport_rects()
    }
}

/// One logical 1 KiB nametable (`$2000`, `$2400`, `$2800`, or `$2C00`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesNametablePlane {
    /// Logical nametable index (`0..=3`).
    pub index: u8,
    /// PPU base address (`$2000`, `$2400`, `$2800`, or `$2C00`).
    pub base_addr: u16,
    /// Backing physical 1 KiB CIRAM / board-RAM page (`0..=3`).
    pub physical_page: u8,
    /// Raw `32×30` tile indices (`960` bytes).
    pub tiles: Box<[u8; 960]>,
    /// Raw `8×8` attribute-table bytes (`64` bytes, `$xxC0–$xxFF`).
    pub attributes: [u8; 64],
    /// Decoded `16×15` attribute-quadrant palette grid (`240` entries, each `0..=3`).
    pub attribute_grid: [u8; 240],
}

impl NesNametablePlane {
    /// Tile index at tile column `col` (`0..32`) and tile row `row` (`0..30`).
    #[must_use]
    pub fn tile_at(&self, col: u8, row: u8) -> Option<u8> {
        if col >= 32 || row >= 30 {
            return None;
        }
        Some(self.tiles[usize::from(row) * 32 + usize::from(col)])
    }

    /// Background palette index (`0..=3`) for tile `(col, row)` (`col < 32`, `row < 30`).
    #[must_use]
    pub fn palette_at_tile(&self, col: u8, row: u8) -> Option<u8> {
        if col >= 32 || row >= 30 {
            return None;
        }
        self.attribute_cell(col >> 1, row >> 1)
    }

    /// Background palette index (`0..=3`) for `16×16`-pixel attribute cell `(ax, ay)`
    /// (`ax < 16`, `ay < 15`).
    #[must_use]
    pub fn attribute_cell(&self, ax: u8, ay: u8) -> Option<u8> {
        if ax >= 16 || ay >= 15 {
            return None;
        }
        Some(self.attribute_grid[usize::from(ay) * 16 + usize::from(ax)])
    }
}

/// Decoded 4-nametable viewer with active mirroring, scroll overlay, and attribute grids.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesNametableView {
    /// Active cartridge mirroring mode.
    pub mirroring: Mirroring,
    /// Backing physical 1 KiB page (`0..=3`) for each logical nametable `0..=3`.
    pub physical_pages: [u8; 4],
    /// Background pattern table base address (`$0000` or `$1000`).
    pub bg_pattern_base: u16,
    /// Decoded fine and coarse scroll-window overlay (`v`, `t`, `x`, `w`).
    pub scroll: NesScrollOverlay,
    /// All four logical nametables (`$2000`, `$2400`, `$2800`, `$2C00`).
    pub tables: [NesNametablePlane; 4],
    /// Resolved palette view used to colour decoded nametable pixels.
    pub palette: NesPaletteView,
    /// Currently mapped 4 KiB background pattern table bytes.
    pub bg_patterns: Box<[u8; 4096]>,
}

impl NesNametableView {
    /// Decode one `8×8` tile at `(col, row)` of logical nametable `nt` (`0..4`)
    /// into row-major 2-bit pixel indices (`0..=3`).
    #[must_use]
    pub fn decode_tile_indices(&self, nt: u8, col: u8, row: u8) -> Option<[u8; 64]> {
        let plane = self.tables.get(usize::from(nt))?;
        let tile_id = plane.tile_at(col, row)?;
        let base = usize::from(tile_id) * 16;
        Some(decode_tile_2bpp(&self.bg_patterns[base..base + 16]))
    }

    /// Decode one logical nametable `nt` (`0..4`) into `256×240` effective
    /// 6-bit NES colour indices (after `PPUMASK.0` grayscale masking).
    #[must_use]
    pub fn decode_nametable_color6(&self, nt: u8) -> Option<Vec<u8>> {
        let plane = self.tables.get(usize::from(nt))?;
        let mut out = vec![0u8; usize::from(NES_VIEWPORT_WIDTH) * usize::from(NES_VIEWPORT_HEIGHT)];
        for row in 0..30u8 {
            for col in 0..32u8 {
                let tile_id = plane.tiles[usize::from(row) * 32 + usize::from(col)];
                let pal_idx = usize::from(
                    plane.attribute_grid[usize::from(row >> 1) * 16 + usize::from(col >> 1)],
                );
                let base = usize::from(tile_id) * 16;
                let pixels = decode_tile_2bpp(&self.bg_patterns[base..base + 16]);
                for py in 0..8usize {
                    let dst_y = usize::from(row) * 8 + py;
                    let dst_row = dst_y * usize::from(NES_VIEWPORT_WIDTH) + usize::from(col) * 8;
                    for px in 0..8usize {
                        let ci = usize::from(pixels[py * 8 + px]);
                        let entry = if ci == 0 {
                            self.palette.backdrop
                        } else {
                            self.palette.bg_palettes[pal_idx][ci]
                        };
                        out[dst_row + px] = entry.effective_color;
                    }
                }
            }
        }
        Some(out)
    }

    /// Decode one logical nametable `nt` (`0..4`) into `256×240` `#683` preview RGB888 pixels.
    #[must_use]
    pub fn decode_nametable_rgb888(&self, nt: u8) -> Option<Vec<[u8; 3]>> {
        let plane = self.tables.get(usize::from(nt))?;
        let mut out =
            vec![[0u8; 3]; usize::from(NES_VIEWPORT_WIDTH) * usize::from(NES_VIEWPORT_HEIGHT)];
        for row in 0..30u8 {
            for col in 0..32u8 {
                let tile_id = plane.tiles[usize::from(row) * 32 + usize::from(col)];
                let pal_idx = usize::from(
                    plane.attribute_grid[usize::from(row >> 1) * 16 + usize::from(col >> 1)],
                );
                let base = usize::from(tile_id) * 16;
                let pixels = decode_tile_2bpp(&self.bg_patterns[base..base + 16]);
                for py in 0..8usize {
                    let dst_y = usize::from(row) * 8 + py;
                    let dst_row = dst_y * usize::from(NES_VIEWPORT_WIDTH) + usize::from(col) * 8;
                    for px in 0..8usize {
                        let ci = usize::from(pixels[py * 8 + px]);
                        let entry = if ci == 0 {
                            self.palette.backdrop
                        } else {
                            self.palette.bg_palettes[pal_idx][ci]
                        };
                        out[dst_row + px] = entry.preview_rgb888;
                    }
                }
            }
        }
        Some(out)
    }

    /// Decode all 4 logical nametables into the full `512×480` RGB888 canvas.
    #[must_use]
    pub fn decode_full_rgb888(&self) -> Vec<[u8; 3]> {
        let width = usize::from(NES_NAMETABLE_CANVAS_WIDTH);
        let height = usize::from(NES_NAMETABLE_CANVAS_HEIGHT);
        let nt_w = usize::from(NES_VIEWPORT_WIDTH);
        let nt_h = usize::from(NES_VIEWPORT_HEIGHT);
        let mut canvas = vec![[0u8; 3]; width * height];
        for nt in 0..4u8 {
            let Some(plane_rgb) = self.decode_nametable_rgb888(nt) else {
                continue;
            };
            let ox = usize::from(nt & 1) * nt_w;
            let oy = usize::from((nt >> 1) & 1) * nt_h;
            for y in 0..nt_h {
                let src = &plane_rgb[y * nt_w..(y + 1) * nt_w];
                let dst_start = (oy + y) * width + ox;
                canvas[dst_start..dst_start + nt_w].copy_from_slice(src);
            }
        }
        canvas
    }
}

/// Palette selector for decoding CHR pattern tables.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum NesChrPaletteSelect {
    /// Live background palette `0..=3` (index 0 uses universal backdrop `$3F00`).
    Background(u8),
    /// Live sprite palette `0..=3` (index 0 uses universal backdrop `$3F00`).
    Sprite(u8),
    /// Fixed 4-shade diagnostic grayscale palette (`$0F`, `$00`, `$10`, `$30`).
    Grayscale,
    /// Caller-supplied 6-bit NES colour indices (masked to `0..=63`).
    Custom([u8; 4]),
}

/// Decoded CHR pattern-table viewer for a selected mapped window or physical bank.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesChrView {
    /// Active cartridge CHR banking layout and 1 KiB slot map.
    pub bank_map: NesChrBankMap,
    /// Bank or mapped pattern-table window requested.
    pub selection: NesChrBankSelect,
    /// Palette selector applied to the decoded tiles.
    pub palette_select: NesChrPaletteSelect,
    /// Effective 6-bit NES colour indices for 2bpp pixel values `0..=3`.
    pub palette_colors: [u8; 4],
    /// Canonical `#683` RGB888 colours for 2bpp pixel values `0..=3`.
    pub palette_rgb888: [[u8; 3]; 4],
    /// Number of decoded 8×8 tiles (`256` for 4 KiB, `64` for 1 KiB).
    pub tile_count: u16,
    /// Sheet width in pixels (`128` = 16 tiles across).
    pub width: u16,
    /// Sheet height in pixels (`128` for 256 tiles, `32` for 64 tiles).
    pub height: u16,
    /// Raw 2bpp planar pattern bytes (`4096` or `1024` bytes).
    pub raw_bytes: Vec<u8>,
    /// Row-major `width × height` 2-bit pixel indices (`0..=3`).
    pub indices_2bpp: Vec<u8>,
    /// Row-major `width × height` RGB888 pixels.
    pub pixels_rgb888: Vec<[u8; 3]>,
}

impl NesChrView {
    /// Extract the row-major `8×8` 2-bit pixel indices (`0..=3`) for `tile`.
    #[must_use]
    pub fn tile_indices(&self, tile: u16) -> Option<[u8; 64]> {
        if tile >= self.tile_count {
            return None;
        }
        let start = usize::from(tile) * 16;
        let bytes = self.raw_bytes.get(start..start + 16)?;
        Some(decode_tile_2bpp(bytes))
    }
}

/// One decoded primary OAM sprite entry (`0..=63`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesOamSprite {
    /// Primary OAM index (`0..=63`).
    pub index: u8,
    /// Raw OAM byte 0 (`Y` minus 1).
    pub y: u8,
    /// First displayed screen scanline (`y + 1`, visible when `< 240`).
    pub screen_y: u16,
    /// Left screen X coordinate (`0..=255`).
    pub x: u8,
    /// Raw OAM byte 1 (tile index; bit 0 selects bank in 8×16 mode).
    pub tile: u8,
    /// Raw OAM byte 2 masked with `$E3` (bits 4:2 unimplemented).
    pub attributes: u8,
    /// Sprite height in scanlines (`8` or `16`).
    pub height: u8,
    /// Resolved PPU pattern address of the sprite's top 8×8 tile (`$0000–$1FF0`).
    pub pattern_addr: u16,
    /// Decoded row-major 2-bit pixels (`0..=3`, flips applied). First `64` bytes
    /// are used in 8×8 mode; all `128` bytes are used in 8×16 mode.
    pub pixels_2bpp: [u8; 128],
}

impl NesOamSprite {
    /// Sprite palette selector (`0..=3`, mapping to `$3F10 + palette * 4`).
    #[must_use]
    pub const fn palette(&self) -> u8 {
        self.attributes & 0x03
    }

    /// `true` when `attributes.5` places the sprite behind opaque background pixels.
    #[must_use]
    pub const fn behind_background(&self) -> bool {
        (self.attributes & 0x20) != 0
    }

    /// `true` when horizontal flip (`attributes.6`) is active.
    #[must_use]
    pub const fn flip_h(&self) -> bool {
        (self.attributes & 0x40) != 0
    }

    /// `true` when vertical flip (`attributes.7`) is active.
    #[must_use]
    pub const fn flip_v(&self) -> bool {
        (self.attributes & 0x80) != 0
    }

    /// `true` when at least one row of the sprite lies on visible scanlines `1..240`.
    #[must_use]
    pub const fn visible(&self) -> bool {
        self.screen_y < NES_VIEWPORT_HEIGHT
    }

    /// Active pixel count (`64` in 8×8 mode, `128` in 8×16 mode).
    #[must_use]
    pub const fn pixel_count(&self) -> usize {
        if self.height == 16 { 128 } else { 64 }
    }

    /// Decoded 2-bit pixel (`0..=3`) at local coordinates `(px, py)`.
    #[must_use]
    pub fn pixel_2bpp(&self, px: u8, py: u8) -> Option<u8> {
        if px >= 8 || py >= self.height {
            return None;
        }
        Some(self.pixels_2bpp[usize::from(py) * 8 + usize::from(px)])
    }

    /// Decode the sprite's pixels into `#683` preview RGB888 (`None` = transparent pixel `0`).
    #[must_use]
    pub fn pixels_rgb888(&self, palette: &NesPaletteView) -> Vec<Option<[u8; 3]>> {
        let pal = &palette.sprite_palettes[usize::from(self.palette())];
        self.pixels_2bpp[..self.pixel_count()]
            .iter()
            .map(|&ci| {
                if ci == 0 {
                    None
                } else {
                    Some(pal[usize::from(ci)].preview_rgb888)
                }
            })
            .collect()
    }
}

/// Per-scanline sprite occupancy and hardware `> 8` overflow summary (`0..240`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesScanlineSpriteSummary {
    /// Visible screen scanline (`0..240`).
    pub scanline: u8,
    /// Total primary OAM sprites intersecting this scanline (`0..=64`).
    pub count: u8,
    /// Number of sprites dropped past the hardware 8-sprite-per-line limit.
    pub dropped: u8,
    /// `true` when `count > 8`.
    pub overflow: bool,
    /// OAM indices (`0..=63`) of up to the first 8 sprites rendered on this scanline.
    pub rendered_indices: [Option<u8>; 8],
}

/// Complete OAM / sprite viewer with per-scanline sprite counts and overflow markers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesOamView {
    /// All 64 decoded primary OAM sprites.
    pub sprites: Box<[NesOamSprite; 64]>,
    /// Per-scanline sprite counts and overflow markers for visible lines `0..240`.
    pub scanlines: Box<[NesScanlineSpriteSummary; 240]>,
    /// Raw 32-byte secondary OAM snapshot.
    pub secondary_oam: [u8; 32],
    /// Current `OAMADDR` (`$2003`) latch.
    pub oam_addr: u8,
    /// Active sprites latched into secondary OAM for the current scanline (`0..=8`).
    pub active_sprite_count: u8,
    /// Sprite height (`8` or `16`).
    pub sprite_height: u8,
    /// Peak sprite count across all 240 visible scanlines.
    pub max_sprites_per_scanline: u8,
    /// Number of visible scanlines with `count > 8`.
    pub overflow_scanline_count: u16,
    /// Current hardware `PPUSTATUS.6` sprite-zero hit flag.
    pub sprite0_hit_flag: bool,
    /// Current hardware `PPUSTATUS.5` sprite overflow flag.
    pub sprite_overflow_flag: bool,
    /// Resolved palette view for colouring decoded sprites.
    pub palette: NesPaletteView,
}

impl NesOamView {
    /// `true` when at least one visible scanline has more than 8 OAM sprites.
    #[must_use]
    pub const fn any_overflow(&self) -> bool {
        self.overflow_scanline_count > 0
    }

    /// Return the sorted list of visible scanlines (`0..240`) with `> 8` sprites.
    #[must_use]
    pub fn overflow_scanlines(&self) -> Vec<u8> {
        self.scanlines
            .iter()
            .filter(|line| line.overflow)
            .map(|line| line.scanline)
            .collect()
    }
}

/// Combined peek-only snapshot across all four NES PPU viewers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NesPpuView {
    pub nametable: NesNametableView,
    pub chr_table_0: NesChrView,
    pub chr_table_1: NesChrView,
    pub oam: NesOamView,
    pub palette: NesPaletteView,
}

/// Build the peek-only palette viewer from `snapshot` using `palette` (or the
/// `#683` canonical default palette matching `snapshot.revision`).
#[must_use]
pub fn build_palette_view(
    snapshot: &NesPpuSnapshot,
    palette: Option<&NesPalette>,
) -> NesPaletteView {
    let default_palette = NesPalette::default_for_revision(snapshot.revision);
    let active_palette = palette.unwrap_or(&default_palette);
    let grayscale = snapshot.grayscale();
    let emphasis_rgb = snapshot.emphasis_rgb();

    let entries: [NesPaletteEntry; 32] = core::array::from_fn(|index| {
        let canonical = canonical_palette_index(index);
        let raw_color = snapshot.palette[canonical] & 0x3f;
        let effective_color = if grayscale {
            raw_color & 0x30
        } else {
            raw_color
        };
        NesPaletteEntry {
            address: 0x3f00 + u16::try_from(index).unwrap_or(0),
            canonical_index: u8::try_from(canonical).unwrap_or(0),
            raw_color,
            effective_color,
            base_rgb888: active_palette.lookup(raw_color, 0),
            preview_rgb888: active_palette.lookup(effective_color, emphasis_rgb),
        }
    });

    let bg_palettes =
        core::array::from_fn(|pal| core::array::from_fn(|slot| entries[pal * 4 + slot]));
    let sprite_palettes =
        core::array::from_fn(|pal| core::array::from_fn(|slot| entries[16 + pal * 4 + slot]));

    NesPaletteView {
        entries,
        backdrop: entries[0],
        bg_palettes,
        sprite_palettes,
        metadata: NesPaletteMetadata {
            revision: snapshot.revision,
            mask: snapshot.mask,
            emphasis_rgb,
            grayscale,
            swaps_rg_emphasis: snapshot.revision.swaps_rg_emphasis(),
        },
    }
}

/// Build the peek-only 4-nametable viewer from `snapshot`.
#[must_use]
pub fn build_nametable_view(
    snapshot: &NesPpuSnapshot,
    palette: Option<&NesPalette>,
) -> NesNametableView {
    let palette_view = build_palette_view(snapshot, palette);
    let physical_pages = snapshot.physical_nametable_pages();
    let bg_pattern_base = snapshot.bg_pattern_base();
    let bg_start = usize::from(bg_pattern_base);
    let mut bg_patterns = Box::new([0u8; 4096]);
    bg_patterns.copy_from_slice(&snapshot.pattern_tables[bg_start..bg_start + 4096]);

    let tables = core::array::from_fn(|nt| {
        let base = nt * 1024;
        let mut tiles = Box::new([0u8; 960]);
        tiles.copy_from_slice(&snapshot.nametables[base..base + 960]);
        let mut attributes = [0u8; 64];
        attributes.copy_from_slice(&snapshot.nametables[base + 960..base + 1024]);
        let attribute_grid = decode_attribute_grid(&attributes);
        NesNametablePlane {
            index: u8::try_from(nt).unwrap_or(0),
            base_addr: 0x2000 + u16::try_from(base).unwrap_or(0),
            physical_page: physical_pages[nt],
            tiles,
            attributes,
            attribute_grid,
        }
    });

    let scroll = NesScrollOverlay {
        active_v: NesScrollCoords::decode(snapshot.v, snapshot.fine_x),
        origin_t: NesScrollCoords::decode(snapshot.t, snapshot.fine_x),
        write_toggle: snapshot.write_toggle(),
    };

    NesNametableView {
        mirroring: snapshot.mirroring,
        physical_pages,
        bg_pattern_base,
        scroll,
        tables,
        palette: palette_view,
        bg_patterns,
    }
}

/// Build a peek-only CHR viewer for `selection` and `palette_select`.
///
/// Returns `None` if `selection` is out of range or requests an unmapped
/// physical CHR-ROM bank on a multi-bank cartridge, or if `palette_select`
/// specifies a BG/sprite palette index `>= 4`.
#[must_use]
pub fn build_chr_view(
    view: NesDebugView<'_>,
    selection: NesChrBankSelect,
    palette_select: NesChrPaletteSelect,
    palette: Option<&NesPalette>,
) -> Option<NesChrView> {
    let raw_bytes = view.peek_chr_bank(selection)?;
    let snapshot = view.ppu_snapshot();
    build_chr_view_from_bytes(&snapshot, raw_bytes, selection, palette_select, palette)
}

/// Build a CHR viewer directly from an existing [`NesPpuSnapshot`] and raw bank bytes.
#[must_use]
pub(crate) fn build_chr_view_from_bytes(
    snapshot: &NesPpuSnapshot,
    raw_bytes: Vec<u8>,
    selection: NesChrBankSelect,
    palette_select: NesChrPaletteSelect,
    palette: Option<&NesPalette>,
) -> Option<NesChrView> {
    if raw_bytes.is_empty() || (raw_bytes.len() & 15) != 0 {
        return None;
    }
    let palette_view = build_palette_view(snapshot, palette);
    let default_palette = NesPalette::default_for_revision(snapshot.revision);
    let active_palette = palette.unwrap_or(&default_palette);
    let (palette_colors, palette_rgb888) =
        resolve_chr_palette(palette_select, &palette_view, active_palette)?;

    let tile_count = u16::try_from(raw_bytes.len() / 16).ok()?;
    let tiles_per_row: u16 = 16;
    let tile_rows = tile_count.div_ceil(tiles_per_row);
    let width = tiles_per_row * 8;
    let height = tile_rows * 8;
    let total_pixels = usize::from(width) * usize::from(height);
    let mut indices_2bpp = vec![0u8; total_pixels];
    let mut pixels_rgb888 = vec![[0u8; 3]; total_pixels];

    for tile in 0..usize::from(tile_count) {
        let tile_pixels = decode_tile_2bpp(&raw_bytes[tile * 16..tile * 16 + 16]);
        let tile_col = tile % usize::from(tiles_per_row);
        let tile_row = tile / usize::from(tiles_per_row);
        for py in 0..8usize {
            let dst_row = (tile_row * 8 + py) * usize::from(width) + tile_col * 8;
            for px in 0..8usize {
                let ci = tile_pixels[py * 8 + px];
                indices_2bpp[dst_row + px] = ci;
                pixels_rgb888[dst_row + px] = palette_rgb888[usize::from(ci)];
            }
        }
    }

    Some(NesChrView {
        bank_map: snapshot.chr_map,
        selection,
        palette_select,
        palette_colors,
        palette_rgb888,
        tile_count,
        width,
        height,
        raw_bytes,
        indices_2bpp,
        pixels_rgb888,
    })
}

/// Build the peek-only OAM / sprite viewer (all 64 sprites + per-scanline
/// counts and `> 8` overflow markers) from `snapshot`.
#[must_use]
pub fn build_oam_view(snapshot: &NesPpuSnapshot, palette: Option<&NesPalette>) -> NesOamView {
    let palette_view = build_palette_view(snapshot, palette);
    let tall = snapshot.sprite_8x16();
    let height: u8 = if tall { 16 } else { 8 };
    let sprite_base = snapshot.sprite_pattern_base();

    let mut sprites = Box::new(
        [NesOamSprite {
            index: 0,
            y: 0,
            screen_y: 0,
            x: 0,
            tile: 0,
            attributes: 0,
            height,
            pattern_addr: 0,
            pixels_2bpp: [0; 128],
        }; 64],
    );

    let mut scanlines = Box::new(
        [NesScanlineSpriteSummary {
            scanline: 0,
            count: 0,
            dropped: 0,
            overflow: false,
            rendered_indices: [None; 8],
        }; 240],
    );
    for (idx, line) in scanlines.iter_mut().enumerate() {
        line.scanline = u8::try_from(idx).unwrap_or(0);
    }

    for (idx, sprite) in sprites.iter_mut().enumerate() {
        let base = idx * 4;
        let y = snapshot.oam[base];
        let tile = snapshot.oam[base + 1];
        let attributes = snapshot.oam[base + 2] & 0xe3;
        let x = snapshot.oam[base + 3];
        let screen_y = u16::from(y) + 1;
        let flip_h = (attributes & 0x40) != 0;
        let flip_v = (attributes & 0x80) != 0;

        let (pattern_addr, pixels_2bpp) = decode_sprite_pixels(
            &snapshot.pattern_tables,
            sprite_base,
            tile,
            tall,
            flip_h,
            flip_v,
        );

        let oam_index = u8::try_from(idx).unwrap_or(0);
        *sprite = NesOamSprite {
            index: oam_index,
            y,
            screen_y,
            x,
            tile,
            attributes,
            height,
            pattern_addr,
            pixels_2bpp,
        };

        // Sprites are evaluated on scanline `y` and displayed starting on `y + 1`
        // (never on scanline 0, and never past scanline 239).
        record_sprite_scanlines(&mut scanlines, oam_index, screen_y, height);
    }

    let (max_sprites_per_scanline, overflow_scanline_count) = finalize_scanlines(&mut scanlines);

    NesOamView {
        sprites,
        scanlines,
        secondary_oam: snapshot.secondary_oam,
        oam_addr: snapshot.oam_addr,
        active_sprite_count: snapshot.active_sprite_count,
        sprite_height: height,
        max_sprites_per_scanline,
        overflow_scanline_count,
        sprite0_hit_flag: snapshot.sprite0_hit(),
        sprite_overflow_flag: snapshot.sprite_overflow(),
        palette: palette_view,
    }
}

/// Build the combined peek-only view of all four PPU viewers from one snapshot.
#[must_use]
pub fn build_ppu_view(snapshot: &NesPpuSnapshot, palette: Option<&NesPalette>) -> NesPpuView {
    let palette_view = build_palette_view(snapshot, palette);
    let nametable = build_nametable_view(snapshot, palette);
    let oam = build_oam_view(snapshot, palette);
    let chr_table_0 = build_chr_view_from_bytes(
        snapshot,
        snapshot.pattern_tables[..4096].to_vec(),
        NesChrBankSelect::MappedPatternTable(0),
        NesChrPaletteSelect::Background(0),
        palette,
    )
    .unwrap_or_else(|| empty_chr_view(snapshot, NesChrBankSelect::MappedPatternTable(0)));
    let chr_table_1 = build_chr_view_from_bytes(
        snapshot,
        snapshot.pattern_tables[4096..8192].to_vec(),
        NesChrBankSelect::MappedPatternTable(1),
        NesChrPaletteSelect::Sprite(0),
        palette,
    )
    .unwrap_or_else(|| empty_chr_view(snapshot, NesChrBankSelect::MappedPatternTable(1)));
    NesPpuView {
        nametable,
        chr_table_0,
        chr_table_1,
        oam,
        palette: palette_view,
    }
}

fn record_sprite_scanlines(
    scanlines: &mut [NesScanlineSpriteSummary; 240],
    oam_index: u8,
    screen_y: u16,
    height: u8,
) {
    if screen_y >= NES_VIEWPORT_HEIGHT {
        return;
    }
    let start = usize::from(screen_y);
    let end = (start + usize::from(height)).min(usize::from(NES_VIEWPORT_HEIGHT));
    for line in &mut scanlines[start..end] {
        if line.count < 8 {
            line.rendered_indices[usize::from(line.count)] = Some(oam_index);
        }
        line.count = line.count.saturating_add(1);
    }
}

fn finalize_scanlines(scanlines: &mut [NesScanlineSpriteSummary; 240]) -> (u8, u16) {
    let mut peak = 0u8;
    let mut overflow_lines = 0u16;
    for line in scanlines {
        if line.count > 8 {
            line.overflow = true;
            line.dropped = line.count - 8;
            overflow_lines += 1;
        }
        if line.count > peak {
            peak = line.count;
        }
    }
    (peak, overflow_lines)
}

fn empty_chr_view(snapshot: &NesPpuSnapshot, selection: NesChrBankSelect) -> NesChrView {
    NesChrView {
        bank_map: snapshot.chr_map,
        selection,
        palette_select: NesChrPaletteSelect::Grayscale,
        palette_colors: DIAGNOSTIC_GRAYSCALE,
        palette_rgb888: [[0; 3]; 4],
        tile_count: 0,
        width: 0,
        height: 0,
        raw_bytes: Vec::new(),
        indices_2bpp: Vec::new(),
        pixels_rgb888: Vec::new(),
    }
}

const fn canonical_palette_index(index: usize) -> usize {
    let idx = index & 0x1f;
    match idx {
        0x10 | 0x14 | 0x18 | 0x1c => idx - 0x10,
        _ => idx,
    }
}

fn resolve_chr_palette(
    select: NesChrPaletteSelect,
    palette_view: &NesPaletteView,
    active_palette: &NesPalette,
) -> Option<([u8; 4], [[u8; 3]; 4])> {
    match select {
        NesChrPaletteSelect::Background(idx) if idx < 4 => {
            let group = &palette_view.bg_palettes[usize::from(idx)];
            let colors = [
                palette_view.backdrop.effective_color,
                group[1].effective_color,
                group[2].effective_color,
                group[3].effective_color,
            ];
            let rgb = [
                palette_view.backdrop.preview_rgb888,
                group[1].preview_rgb888,
                group[2].preview_rgb888,
                group[3].preview_rgb888,
            ];
            Some((colors, rgb))
        }
        NesChrPaletteSelect::Sprite(idx) if idx < 4 => {
            let group = &palette_view.sprite_palettes[usize::from(idx)];
            let colors = [
                palette_view.backdrop.effective_color,
                group[1].effective_color,
                group[2].effective_color,
                group[3].effective_color,
            ];
            let rgb = [
                palette_view.backdrop.preview_rgb888,
                group[1].preview_rgb888,
                group[2].preview_rgb888,
                group[3].preview_rgb888,
            ];
            Some((colors, rgb))
        }
        NesChrPaletteSelect::Grayscale => {
            let rgb = DIAGNOSTIC_GRAYSCALE.map(|color| active_palette.lookup(color, 0));
            Some((DIAGNOSTIC_GRAYSCALE, rgb))
        }
        NesChrPaletteSelect::Custom(raw) => {
            let colors = raw.map(|color| color & 0x3f);
            let emphasis = palette_view.metadata.emphasis_rgb;
            let rgb = colors.map(|color| active_palette.lookup(color, emphasis));
            Some((colors, rgb))
        }
        NesChrPaletteSelect::Background(_) | NesChrPaletteSelect::Sprite(_) => None,
    }
}

fn decode_attribute_grid(attributes: &[u8; 64]) -> [u8; 240] {
    let mut grid = [0u8; 240];
    for ay in 0..15usize {
        for ax in 0..16usize {
            let byte = attributes[(ay >> 1) * 8 + (ax >> 1)];
            let shift = ((ay & 1) << 2) | ((ax & 1) << 1);
            grid[ay * 16 + ax] = (byte >> shift) & 0x03;
        }
    }
    grid
}

/// Decode one 16-byte NES 2bpp planar tile into 64 row-major pixel indices (`0..=3`).
#[must_use]
pub fn decode_tile_2bpp(tile: &[u8]) -> [u8; 64] {
    let mut pixels = [0u8; 64];
    if tile.len() < 16 {
        return pixels;
    }
    for row in 0..8usize {
        let lo = tile[row];
        let hi = tile[row + 8];
        for col in 0..8usize {
            let bit = 7 - col;
            pixels[row * 8 + col] = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
        }
    }
    pixels
}

fn decode_sprite_pixels(
    pattern_tables: &[u8; 8192],
    sprite_base: u16,
    tile: u8,
    tall: bool,
    flip_h: bool,
    flip_v: bool,
) -> (u16, [u8; 128]) {
    let mut out = [0u8; 128];
    let (top_addr, height) = if tall {
        let bank = u16::from(tile & 0x01) << 12;
        let top_tile = tile & 0xfe;
        (bank | (u16::from(top_tile) << 4), 16usize)
    } else {
        (sprite_base | (u16::from(tile) << 4), 8usize)
    };

    for row in 0..height {
        let src_row = if flip_v { (height - 1) - row } else { row };
        let tile_offset = if src_row >= 8 { 16usize } else { 0usize };
        let fine_y = src_row & 7;
        let base = usize::from(top_addr) + tile_offset;
        let lo = pattern_tables[base + fine_y];
        let hi = pattern_tables[base + 8 + fine_y];
        for col in 0..8usize {
            let src_col = if flip_h { 7 - col } else { col };
            let bit = 7 - src_col;
            out[row * 8 + col] = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
        }
    }

    (top_addr, out)
}

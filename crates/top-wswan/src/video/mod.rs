// SPDX-License-Identifier: MPL-2.0
//! Video generator: register file, cell and sprite formats, tile decode,
//! palette rules and windows. `line` composes a line and `beam` has the clock
//! at which each register and each byte of RAM counts. Citation numbers refer
//! to the crate header.

pub mod beam;
pub mod line;
pub mod regs;
pub mod sprite;
pub mod tile;

pub use beam::Beam;
pub use line::{LINE_DOTS, compose_layers, dot_colour, grey};
pub use regs::{DisplayControl, IconLatch, LcdControl, LcdIcons, Registers};
pub use sprite::{LineSprites, SPRITES_PER_LINE, SpriteEntry, select_line};
pub use tile::{TileFormat, decode_tile, packed4_row, planar2_row, planar4_row};

use crate::system::SystemControl2;

/// Cells per screen row and column.
pub const SCREEN_CELLS: u16 = 32;
/// Bytes of one screen map.
pub const SCREEN_BYTES: u16 = 0x800;
/// Bytes of the sprite table.
pub const SPRITE_TABLE_BYTES: u16 = 0x200;
/// First address of the colour palette RAM.
pub const PALETTE_RAM: u16 = 0xFE00;

/// The four video modes selected by port `0x60` (crate header quirk 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, top_state::Pod)]
#[repr(u8)]
pub enum VideoMode {
    /// Shade table and palette ports, 2-bit tiles.
    Mono = 0,
    /// Palette RAM, 2-bit tiles.
    Colour2 = 1,
    /// Palette RAM, 4-bit planar tiles.
    Colour4Planar = 2,
    /// Palette RAM, 4-bit packed tiles.
    Colour4Packed = 3,
}

impl VideoMode {
    /// Decodes port `0x60`. Bit 6 needs bit 7 and bit 5 needs both \[1]\[4].
    #[must_use]
    pub const fn from_control(control: SystemControl2) -> Self {
        if control.packed() {
            Self::Colour4Packed
        } else if control.four_bit() {
            Self::Colour4Planar
        } else if control.colour() {
            Self::Colour2
        } else {
            Self::Mono
        }
    }

    /// Tile data format of the mode.
    #[must_use]
    pub const fn tile_format(self) -> TileFormat {
        match self {
            Self::Mono | Self::Colour2 => TileFormat::Planar2,
            Self::Colour4Planar => TileFormat::Planar4,
            Self::Colour4Packed => TileFormat::Packed4,
        }
    }

    /// The mode reads colours from the palette RAM.
    #[must_use]
    pub const fn is_colour(self) -> bool {
        !matches!(self, Self::Mono)
    }
}

/// One 16-bit screen cell \[12]. `single-source (WSdev)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenCell(pub u16);

impl ScreenCell {
    /// Tile number: bits 8..0, plus the bank bit 13 as bit 9 in colour modes.
    #[must_use]
    pub const fn tile(self, colour: bool) -> u16 {
        let low = self.0 & 0x01FF;
        if colour && self.0 & 0x2000 != 0 {
            low | 0x0200
        } else {
            low
        }
    }
    /// Palette 0..15, bits 12..9.
    #[must_use]
    pub const fn palette(self) -> u8 {
        ((self.0 >> 9) & 0x0F) as u8
    }
    /// Bit 14.
    #[must_use]
    pub const fn horizontal_flip(self) -> bool {
        self.0 & 0x4000 != 0
    }
    /// Bit 15.
    #[must_use]
    pub const fn vertical_flip(self) -> bool {
        self.0 & 0x8000 != 0
    }
}

/// Address of a cell: `base + (y << 6) + (x << 1)` with 5-bit cell
/// coordinates \[12].
#[must_use]
pub const fn cell_address(base: u16, cell_x: u8, cell_y: u8) -> u16 {
    base.wrapping_add(((cell_y as u16 & 0x1F) << 6) | ((cell_x as u16 & 0x1F) << 1))
}

/// Shade-table index (0..7) of a colour in a monochrome palette word: four
/// 3-bit fields at bits 2..0, 6..4, 10..8 and 14..12 \[7].
#[must_use]
pub const fn mono_palette_entry(palette_word: u16, colour: u8) -> u8 {
    ((palette_word >> ((colour as u32 & 3) * 4)) & 0x07) as u8
}

/// Mask applied to a write of a monochrome palette word: bit 3 of every
/// nibble does not exist, and in palettes 4..7 and 12..15 the field of
/// colour 0 always reads zero \[7]. `single-source (WSdev)`.
#[must_use]
pub const fn mono_palette_write_mask(palette: u8) -> u16 {
    if palette & 0x04 == 0 { 0x7777 } else { 0x7770 }
}

/// Panel shade (0 lightest .. 15 darkest) of a shade-table entry. The four
/// bytes of ports `0x1C-0x1F` hold two entries each, the even entry in the
/// low nibble \[7]. `single-source (WSdev)`, read from the page's diagram.
#[must_use]
pub const fn shade(table: [u8; 4], entry: u8) -> u8 {
    let byte = table[(entry as usize >> 1) & 3];
    if entry & 1 == 0 {
        byte & 0x0F
    } else {
        byte >> 4
    }
}

/// Address of a colour in the palette RAM: `0xFE00 + palette * 32 + index *
/// 2`. The word is `0x0RGB` with 4 bits per channel \[11].
#[must_use]
pub const fn colour_palette_address(palette: u8, index: u8) -> u16 {
    PALETTE_RAM + (((palette as u16) & 0x0F) << 5) + (((index as u16) & 0x0F) << 1)
}

/// Whether a pixel is transparent (crate header quirk 8): colour 0 of
/// palettes 4..7 and 12..15 with 2-bit tiles, colour 0 of every palette with
/// 4-bit tiles \[11].
#[must_use]
pub const fn is_transparent(mode: VideoMode, palette: u8, index: u8) -> bool {
    if index != 0 {
        return false;
    }
    match mode {
        VideoMode::Mono | VideoMode::Colour2 => palette & 0x04 != 0,
        VideoMode::Colour4Planar | VideoMode::Colour4Packed => true,
    }
}

/// A window rectangle with inclusive edges \[7]\[19].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub left: u8,
    pub top: u8,
    pub right: u8,
    pub bottom: u8,
}

impl Window {
    /// From the four ports in order left, top, right, bottom.
    #[must_use]
    pub const fn from_ports(ports: [u8; 4]) -> Self {
        Self {
            left: ports[0],
            top: ports[1],
            right: ports[2],
            bottom: ports[3],
        }
    }

    /// The dot is inside the rectangle. A rectangle whose right edge is left
    /// of its left edge (or bottom above top) contains nothing here; the
    /// pages do not describe that case.
    #[must_use]
    pub fn contains(self, x: u8, y: u8) -> bool {
        (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
    }
}

/// Whether screen 2 shows at a dot: with the window off always, otherwise
/// inside the rectangle, or outside it when the outside bit is set \[19].
#[must_use]
pub fn screen2_visible(control: DisplayControl, window: Window, x: u8, y: u8) -> bool {
    if !control.screen2_window() {
        return true;
    }
    window.contains(x, y) != control.screen2_window_outside()
}

/// Whether a sprite shows at a dot: with the sprite window off always,
/// otherwise its window bit picks inside (0) or outside (1) \[12]\[19].
#[must_use]
pub fn sprite_visible(
    control: DisplayControl,
    window: Window,
    sprite: SpriteEntry,
    x: u8,
    y: u8,
) -> bool {
    if !control.sprite_window() {
        return true;
    }
    window.contains(x, y) != sprite.outside_window()
}

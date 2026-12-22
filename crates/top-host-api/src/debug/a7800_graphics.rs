// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 graphics viewers shared by debugger clients (`#763`).
//!
//! Everything here is presentation read from a cut. Hiding changes only the
//! debugger's copy of the picture.

use alloc::vec::Vec;

/// Display formats of the MARIA header: write mode (WM) with read mode (RM).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum A7800GraphicsFormat {
    #[default]
    A160,
    B160,
    A320,
    B320,
    C320,
    D320,
}

impl A7800GraphicsFormat {
    /// Every format, in the order viewers list them.
    pub const ALL: [Self; 6] = [
        Self::A160,
        Self::B160,
        Self::A320,
        Self::B320,
        Self::C320,
        Self::D320,
    ];

    /// The mode name used by the software guide.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::A160 => "160A",
            Self::B160 => "160B",
            Self::A320 => "320A",
            Self::B320 => "320B",
            Self::C320 => "320C",
            Self::D320 => "320D",
        }
    }

    /// Whether a byte makes two 4-bit cells (WM set).
    #[must_use]
    pub const fn wide(self) -> bool {
        matches!(self, Self::B160 | Self::B320 | Self::C320)
    }

    /// The `CTRL` RM field.
    #[must_use]
    pub const fn read_mode(self) -> u8 {
        match self {
            Self::A160 | Self::B160 => 0,
            Self::B320 | Self::D320 => 2,
            Self::A320 | Self::C320 => 3,
        }
    }
}

/// What the graphics viewer decodes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A7800SheetRequest {
    /// First graphics byte of the sheet, or the character base address.
    pub address: u16,
    pub format: A7800GraphicsFormat,
    /// Indirect (character) layout: 256 characters from `address`'s page.
    pub characters: bool,
    /// Bytes per object, 1 to 32. Characters use 1 or 2.
    pub width: u8,
    /// Zone height in lines, 1 to 16.
    pub rows: u8,
    /// Header palette, 0 to 7.
    pub palette: u8,
}

impl Default for A7800SheetRequest {
    fn default() -> Self {
        Self {
            address: 0x8000,
            format: A7800GraphicsFormat::A160,
            characters: false,
            width: 1,
            rows: 8,
            palette: 0,
        }
    }
}

/// Debugger-only view selection. None of it reaches the machine.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct A7800GraphicsRequest {
    /// Display list header addresses to leave out.
    pub hidden_objects: Vec<u16>,
    /// Display list list entry addresses to leave out.
    pub hidden_zones: Vec<u16>,
    /// Bit `n` leaves out every object with header palette `n`.
    pub hidden_palettes: u8,
    pub sheet: A7800SheetRequest,
}

/// An outline in picture coordinates: 320 dots by the visible lines.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A7800Outline {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    /// The header address of an object, or the DLL entry of a zone.
    pub key: u16,
}

/// One display list header seen in the captured field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A7800Object {
    pub header: u16,
    /// DLL entry of the zone that first showed it, when captured.
    pub zone: Option<u16>,
    pub palette: u8,
    pub position: u8,
    pub indirect: bool,
    /// Widest run of cells it wrote on one line.
    pub cells: u16,
}

/// A rectangle of XRGB8888 pixels.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct A7800Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct A7800GraphicsView {
    /// Whether the field capture is subscribed. The frame and its lists need it.
    pub capturing: bool,
    /// Records the capture had no room for.
    pub dropped: usize,
    /// MARIA picture of the captured dots, 320 wide. Empty before any dot.
    pub frame: A7800Image,
    /// Some captured lines showed TIA video instead.
    pub tia_video: bool,
    pub objects: Vec<A7800Object>,
    /// DLL entry addresses of the captured zones, top to bottom.
    pub zones: Vec<u16>,
    pub object_outlines: Vec<A7800Outline>,
    pub zone_outlines: Vec<A7800Outline>,
    /// Live colour registers by palette index: 0 is BACKGRND, and entry
    /// `4 * palette + colour` for colours 1 to 3. Unused entries are zero.
    pub colours: [u8; 32],
    /// The same entries as XRGB8888.
    pub rgb: Vec<u32>,
    /// Both line buffers in physical bank order, 160 cells each.
    pub line_ram: Vec<u8>,
    /// Each cell of `line_ram` resolved through the live RM and colours.
    pub line_rgb: Vec<u32>,
    pub display_bank: u8,
    pub sheet: A7800Image,
}

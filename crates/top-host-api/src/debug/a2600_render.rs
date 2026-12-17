// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 debug render: the options and the frame a probe hands to a view.
//!
//! The render is an observation layer. It paints a parallel frame in which every
//! colour clock wears the fixed colour of the object that won it, and it never
//! alters the canonical picture, the digests or the machine. A session that
//! shows it has left integrity mode (informed presentation).

use alloc::vec::Vec;

/// A source of the TIA picture, in the order of the layer toggles.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum A2600RenderObject {
    Player0,
    Player1,
    Missile0,
    Missile1,
    Ball,
    Playfield,
    Background,
}

impl A2600RenderObject {
    pub const ALL: [Self; 7] = [
        Self::Player0,
        Self::Player1,
        Self::Missile0,
        Self::Missile1,
        Self::Ball,
        Self::Playfield,
        Self::Background,
    ];

    /// The short name the TIA registers use.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Player0 => "P0",
            Self::Player1 => "P1",
            Self::Missile0 => "M0",
            Self::Missile1 => "M1",
            Self::Ball => "BL",
            Self::Playfield => "PF",
            Self::Background => "BK",
        }
    }

    /// The fixed colour of the object, as red, green and blue.
    #[must_use]
    pub const fn colour(self) -> [u8; 3] {
        match self {
            Self::Player0 => [230, 70, 70],
            Self::Player1 => [70, 130, 240],
            Self::Missile0 => [240, 150, 40],
            Self::Missile1 => [60, 205, 215],
            Self::Ball => [90, 200, 95],
            Self::Playfield => [175, 110, 225],
            Self::Background => [28, 28, 34],
        }
    }
}

/// Colour of horizontal blank (colour clocks 0 to 67, or 0 to 75 with the HMOVE bar).
pub const A2600_RENDER_HBLANK: [u8; 3] = [70, 70, 78];
/// Colour of the extended blank that HMOVE leaves at colour clocks 68 to 75.
pub const A2600_RENDER_HMOVE_BAR: [u8; 3] = [250, 220, 60];
/// Colour of a clock the program blanked with VBLANK.
pub const A2600_RENDER_VBLANK: [u8; 3] = [20, 38, 66];

/// What the debug render shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A2600RenderOptions {
    /// The render is on. A probe in integrity mode refuses to turn it on.
    pub enabled: bool,
    /// Show every colour clock of every line (228 wide) instead of the picture window.
    pub raw: bool,
    /// Per-object layer toggles, indexed by [`A2600RenderObject`]. A hidden object
    /// leaves the colour clocks it won to the next object in priority order.
    pub visible: [bool; 7],
}

impl A2600RenderOptions {
    pub const OFF: Self = Self {
        enabled: false,
        raw: false,
        visible: [true; 7],
    };

    /// Whether `object` is drawn.
    #[must_use]
    pub const fn shows(&self, object: A2600RenderObject) -> bool {
        self.visible[object as usize]
    }
}

impl Default for A2600RenderOptions {
    fn default() -> Self {
        Self::OFF
    }
}

/// One debug frame: the last completed field, laid out on the raster grid.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A2600RenderFrame {
    pub width: u32,
    pub height: u32,
    /// The raster line of row 0. Always 0 in the raw view.
    pub first_raster: u16,
    /// The rows of the canonical picture window, as `(first, count)` in rows of
    /// this frame. Everything outside it is dimmed in the raw view.
    pub window: (u16, u16),
    /// `0x00RRGGBB`, row-major.
    pub pixels: Vec<u32>,
}

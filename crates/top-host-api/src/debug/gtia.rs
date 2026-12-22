// SPDX-License-Identifier: MPL-2.0
//! GTIA inspector and debug render data, shared by every machine with the chip.

use alloc::vec::Vec;

/// One colour register and its swatch.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GtiaColour {
    pub value: u8,
    /// `0x00RRGGBB` under the session's palette.
    pub rgb: u32,
}

/// Registers and collision latches at the current cut.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GtiaView {
    /// `COLPM0..3`, `COLPF0..3`, `COLBK`.
    pub colours: [GtiaColour; 9],
    pub player_x: [u8; 4],
    pub missile_x: [u8; 4],
    /// Widths in colour clocks per bit: 1, 2 or 4.
    pub player_width: [u8; 4],
    pub missile_width: [u8; 4],
    pub player_graphics: [u8; 4],
    pub missile_graphics: u8,
    pub prior: u8,
    pub vdelay: u8,
    pub gractl: u8,
    /// Rows are M0..M3; bit n is `PFn`.
    pub missile_playfield: [u8; 4],
    /// Rows are P0..P3; bit n is `PFn`.
    pub player_playfield: [u8; 4],
    /// Rows are M0..M3; bit n is player n.
    pub missile_player: [u8; 4],
    /// Rows are P0..P3; bit n is player n.
    pub player_player: [u8; 4],
    pub triggers: u8,
    pub console_latch: u8,
    pub console_lines: u8,
}

pub const GTIA_LAYERS: usize = 14;

/// Fixed render colours, in the order of `top_gtia::Layer`.
pub const GTIA_RENDER_COLOURS: [[u8; 3]; GTIA_LAYERS] = [
    [40, 40, 40],
    [31, 119, 180],
    [44, 160, 44],
    [23, 190, 207],
    [140, 86, 75],
    [214, 39, 40],
    [255, 127, 14],
    [227, 119, 194],
    [148, 103, 189],
    [255, 152, 150],
    [255, 221, 87],
    [247, 182, 210],
    [197, 176, 213],
    [127, 127, 127],
];
/// Blanked colour clocks.
pub const GTIA_RENDER_BLANK: [u8; 3] = [0, 0, 0];
/// A priority conflict, which the chip draws black.
pub const GTIA_RENDER_CONFLICT: [u8; 3] = [255, 255, 255];

/// The debug render: a parallel frame that never changes the picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GtiaRenderOptions {
    pub enabled: bool,
    /// Every colour clock of every line instead of the picture window.
    pub raw: bool,
    /// Per-layer toggles. A hidden layer gives way to the next one.
    pub visible: [bool; GTIA_LAYERS],
}

impl GtiaRenderOptions {
    pub const OFF: Self = Self {
        enabled: false,
        raw: false,
        visible: [true; GTIA_LAYERS],
    };
}

impl Default for GtiaRenderOptions {
    fn default() -> Self {
        Self::OFF
    }
}

/// The last completed field, or the open one before the first completes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GtiaRenderFrame {
    pub width: u32,
    pub height: u32,
    /// `0x00RRGGBB`, row-major.
    pub pixels: Vec<u32>,
}

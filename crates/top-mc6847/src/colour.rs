// SPDX-License-Identifier: MPL-2.0
//! Native MC6847 luminance/chrominance output codes.
//!
//! The VDG outputs discrete luminance (`Y`) and colour-difference (`phi_A`,
//! `phi_B`) levels rather than RGB pixels (\[1] pp. 9, 11, 14, 20–22). This
//! module preserves those native codes and keeps blanking distinct from active
//! black so TV decoding, colour artefacts and cropping stay outside the chip
//! (TV Boy Q5, plan D9).

/// Native output code emitted by the MC6847 for one dot.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum Colour {
    /// Horizontal or vertical blanking interval (distinct from [`Self::Black`]).
    Blanking = 0,
    /// Active black (RG background, SG unlit block, alphanumeric/SG border).
    Black = 1,
    /// Green (`CSS = 0` pair 0, `SG4` 0, `RG` `CSS = 0` ink, text `CSS = 0` ink, graphics `CSS = 0` border).
    Green = 2,
    /// Yellow (`CSS = 0` pair 1, `SG4` 1).
    Yellow = 3,
    /// Blue (`CSS = 0` pair 2, `SG4` 2).
    Blue = 4,
    /// Red (`CSS = 0` pair 3, `SG4` 3).
    Red = 5,
    /// Buff / warm off-white (`CSS = 1` pair 0, `SG4` 4, `RG` `CSS = 1` ink, graphics `CSS = 1` border).
    Buff = 6,
    /// Cyan (`CSS = 1` pair 1, `SG4` 5).
    Cyan = 7,
    /// Magenta (`CSS = 1` pair 2, `SG4` 6).
    Magenta = 8,
    /// Orange (`CSS = 1` pair 3, `SG4` 7, text `CSS = 1` ink).
    Orange = 9,
    /// Dark green (alphanumeric `CSS = 0` normal background / inverted ink).
    DarkGreen = 10,
    /// Dark orange (alphanumeric `CSS = 1` normal background / inverted ink).
    DarkOrange = 11,
}

/// The eight standard MC6847 palette colours in `C2..C0` / (`CSS`, pair) order
/// (\[1] pp. 11, 20–22).
pub const PALETTE_8: [Colour; 8] = [
    Colour::Green,
    Colour::Yellow,
    Colour::Blue,
    Colour::Red,
    Colour::Buff,
    Colour::Cyan,
    Colour::Magenta,
    Colour::Orange,
];

impl Colour {
    /// Returns `true` when this dot lies in horizontal or vertical blanking.
    #[must_use]
    pub const fn is_blanking(self) -> bool {
        matches!(self, Self::Blanking)
    }

    /// Selects one of the 4 colour-graphics colours from a 2-bit pair (`0..=3`)
    /// and `CSS` (\[1] pp. 21–22).
    #[must_use]
    pub const fn color_graphics(pair: u8, css: bool) -> Self {
        let base = if css { 4 } else { 0 };
        PALETTE_8[base | ((pair & 0x03) as usize)]
    }

    /// Selects a resolution-graphics dot colour from a 1-bit pixel and `CSS`
    /// (\[1] pp. 21–22).
    #[must_use]
    pub const fn resolution_graphics(lit: bool, css: bool) -> Self {
        if lit {
            if css { Self::Buff } else { Self::Green }
        } else {
            Self::Black
        }
    }

    /// Selects an alphanumeric dot colour from the glyph bit, `CSS` and `INV`
    /// (\[1] p. 20).
    #[must_use]
    pub const fn alphanumeric(lit: bool, css: bool, inv: bool) -> Self {
        let bright = lit ^ inv;
        match (css, bright) {
            (false, true) => Self::Green,
            (false, false) => Self::DarkGreen,
            (true, true) => Self::Orange,
            (true, false) => Self::DarkOrange,
        }
    }

    /// Selects a Semigraphics 4 dot colour from `C2..C0` (`0..=7`) and the
    /// sub-block luminance bit (\[1] p. 20).
    #[must_use]
    pub const fn semigraphics_4(colour_bits: u8, lit: bool) -> Self {
        if lit {
            PALETTE_8[(colour_bits & 0x07) as usize]
        } else {
            Self::Black
        }
    }

    /// Selects a Semigraphics 6 dot colour from `DD7..DD6` (`0..=3`), `CSS`
    /// and the sub-block luminance bit (\[1] p. 20).
    #[must_use]
    pub const fn semigraphics_6(colour_bits: u8, css: bool, lit: bool) -> Self {
        if lit {
            Self::color_graphics(colour_bits, css)
        } else {
            Self::Black
        }
    }

    /// Returns the border colour for the current `A/G` and `CSS` pins
    /// (\[1] Table 1, pp. 20–22).
    #[must_use]
    pub const fn border(ag: bool, css: bool) -> Self {
        if ag {
            if css { Self::Buff } else { Self::Green }
        } else {
            Self::Black
        }
    }
}

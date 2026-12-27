// SPDX-License-Identifier: MPL-2.0
//! Character generator hook and per-dot pixel decoding for all 12 MC6847 modes.
//!
//! No copyrighted Motorola font ROM is bundled here. Callers supply internal
//! 5 × 7 glyphs via [`CharacterRom`] (for example [`CharacterRows`],
//! [`FnCharacterRom`], or [`BlankCharacterRom`]).

use crate::{Colour, Mode, ModePins};

/// Number of characters in the internal MC6847 character generator (`DD5..DD0`).
pub const INTERNAL_GLYPH_COUNT: usize = 64;

/// Width in dots of each internal character glyph (\[1] Fig. 19).
pub const INTERNAL_GLYPH_WIDTH: u8 = 5;

/// Height in scanlines of each internal character glyph (\[1] Fig. 19).
pub const INTERNAL_GLYPH_HEIGHT: usize = 7;

const INTERNAL_GLYPH_HEIGHT_U8: u8 = 7;
const _: () = assert!(INTERNAL_GLYPH_HEIGHT == INTERNAL_GLYPH_HEIGHT_U8 as usize);

/// Width in dots of an alphanumeric / semigraphics character cell (\[1] Fig. 19).
pub const CELL_WIDTH_DOTS: u8 = 8;

/// Height in scanlines of an alphanumeric / semigraphics character cell (\[1] Fig. 19).
pub const CELL_HEIGHT_LINES: u8 = 12;

/// Blank scanlines above the 5 × 7 internal glyph inside an 8 × 12 cell (\[1] Fig. 19).
pub const INTERNAL_GLYPH_TOP_OFFSET: u8 = 3;

/// Blank dot columns left of the 5 × 7 internal glyph inside an 8 × 12 cell (\[1] Fig. 19).
pub const INTERNAL_GLYPH_LEFT_OFFSET: u8 = 2;

/// Supplies the 5 × 7 pixel rows for the MC6847 internal character generator
/// (`A/G = 0`, `A/S = 0`, `INT/EXT = 0`).
pub trait CharacterRom {
    /// Returns the 5-bit pixel row for character `code` (`0..64`) at glyph row
    /// `row` (`0..7`). Bit 4 is the leftmost glyph dot and bit 0 is the
    /// rightmost; bits 7..5 are ignored.
    fn glyph_row(&self, code: u8, row: u8) -> u8;
}

/// Blank internal character generator returning all-zero rows.
///
/// Useful when no user-supplied character mask is installed or when testing
/// non-text modes without bundling any font ROM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlankCharacterRom;

impl CharacterRom for BlankCharacterRom {
    fn glyph_row(&self, _code: u8, _row: u8) -> u8 {
        0
    }
}

/// Explicit 64 × 7 table of 5-bit glyph rows for the internal character ROM.
///
/// Each entry `rows[code][row]` holds 5 dots in bits `4..=0` (bit 4 leftmost).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CharacterRows {
    rows: [[u8; INTERNAL_GLYPH_HEIGHT]; INTERNAL_GLYPH_COUNT],
}

impl CharacterRows {
    /// Creates a character table from 64 glyphs of 7 rows each (low 5 bits kept).
    #[must_use]
    pub const fn new(mut rows: [[u8; INTERNAL_GLYPH_HEIGHT]; INTERNAL_GLYPH_COUNT]) -> Self {
        let mut c = 0;
        while c < INTERNAL_GLYPH_COUNT {
            let mut r = 0;
            while r < INTERNAL_GLYPH_HEIGHT {
                rows[c][r] &= 0x1F;
                r += 1;
            }
            c += 1;
        }
        Self { rows }
    }

    /// Creates an all-blank character table.
    #[must_use]
    pub const fn blank() -> Self {
        Self {
            rows: [[0; INTERNAL_GLYPH_HEIGHT]; INTERNAL_GLYPH_COUNT],
        }
    }

    /// Replaces the 7 rows of one character (`code & 0x3F`).
    pub fn set_glyph(&mut self, code: u8, mut glyph: [u8; INTERNAL_GLYPH_HEIGHT]) {
        for row in &mut glyph {
            *row &= 0x1F;
        }
        self.rows[usize::from(code & 0x3F)] = glyph;
    }

    /// Returns the 7 rows of one character (`code & 0x3F`).
    #[must_use]
    pub fn glyph(&self, code: u8) -> [u8; INTERNAL_GLYPH_HEIGHT] {
        self.rows[usize::from(code & 0x3F)]
    }
}

impl CharacterRom for CharacterRows {
    fn glyph_row(&self, code: u8, row: u8) -> u8 {
        let row_idx = usize::from(row);
        if row_idx < INTERNAL_GLYPH_HEIGHT {
            self.rows[usize::from(code & 0x3F)][row_idx]
        } else {
            0
        }
    }
}

/// Closure-backed [`CharacterRom`] adapter.
#[derive(Clone, Copy, Debug)]
pub struct FnCharacterRom<F>(pub F);

impl<F> CharacterRom for FnCharacterRom<F>
where
    F: Fn(u8, u8) -> u8,
{
    fn glyph_row(&self, code: u8, row: u8) -> u8 {
        (self.0)(code & 0x3F, row) & 0x1F
    }
}

/// Decodes one active-display dot from a latched display byte and mode pins.
///
/// - `element_dot` is `0..8` for 4-clock/byte modes or `0..16` for 8-clock/byte modes.
/// - `row_in_cell` is `0..12` for alphanumeric and semigraphics modes (unused in graphics modes).
#[must_use]
pub fn decode_dot(
    data: u8,
    pins: ModePins,
    element_dot: u8,
    row_in_cell: u8,
    rom: &impl CharacterRom,
) -> Colour {
    let css = pins.css();
    match pins.mode() {
        Mode::AlphanumericInternal => {
            let col = element_dot & 0x07;
            let in_glyph_row = (INTERNAL_GLYPH_TOP_OFFSET
                ..INTERNAL_GLYPH_TOP_OFFSET + INTERNAL_GLYPH_HEIGHT_U8)
                .contains(&row_in_cell);
            let in_glyph_col = (INTERNAL_GLYPH_LEFT_OFFSET
                ..INTERNAL_GLYPH_LEFT_OFFSET + INTERNAL_GLYPH_WIDTH)
                .contains(&col);
            let lit = if in_glyph_row && in_glyph_col {
                let glyph_row = row_in_cell - INTERNAL_GLYPH_TOP_OFFSET;
                let glyph_col = col - INTERNAL_GLYPH_LEFT_OFFSET;
                let bits = rom.glyph_row(data & 0x3F, glyph_row);
                (bits >> (4 - glyph_col)) & 1 != 0
            } else {
                false
            };
            Colour::alphanumeric(lit, css, pins.inv())
        }
        Mode::AlphanumericExternal => {
            let col = element_dot & 0x07;
            let lit = (data >> (7 - col)) & 1 != 0;
            Colour::alphanumeric(lit, css, pins.inv())
        }
        Mode::Semigraphics4 => {
            let col = element_dot & 0x07;
            let sub_row = u8::from(row_in_cell >= 6);
            let sub_col = u8::from(col >= 4);
            let bit_index = 3 - (sub_row * 2 + sub_col);
            let lit = (data >> bit_index) & 1 != 0;
            Colour::semigraphics_4((data >> 4) & 0x07, lit)
        }
        Mode::Semigraphics6 => {
            let col = element_dot & 0x07;
            let sub_row = (row_in_cell / 4).min(2);
            let sub_col = u8::from(col >= 4);
            let bit_index = 5 - (sub_row * 2 + sub_col);
            let lit = (data >> bit_index) & 1 != 0;
            Colour::semigraphics_6((data >> 6) & 0x03, css, lit)
        }
        Mode::Cg1 => {
            let pixel = (element_dot >> 2) & 0x03;
            let pair = (data >> (6 - pixel * 2)) & 0x03;
            Colour::color_graphics(pair, css)
        }
        Mode::Cg2 | Mode::Cg3 | Mode::Cg6 => {
            let pixel = (element_dot >> 1) & 0x03;
            let pair = (data >> (6 - pixel * 2)) & 0x03;
            Colour::color_graphics(pair, css)
        }
        Mode::Rg1 | Mode::Rg2 | Mode::Rg3 => {
            let pixel = (element_dot >> 1) & 0x07;
            let lit = (data >> (7 - pixel)) & 1 != 0;
            Colour::resolution_graphics(lit, css)
        }
        Mode::Rg6 => {
            let pixel = element_dot & 0x07;
            let lit = (data >> (7 - pixel)) & 1 != 0;
            Colour::resolution_graphics(lit, css)
        }
    }
}

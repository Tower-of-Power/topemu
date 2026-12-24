// SPDX-License-Identifier: MPL-2.0
//! Place of a kanji in the font ROM \[1, section 7.5] (quirk 62): the latches
//! behind the registers `CFF94h` to `CFF97h`, which `CFF9Ch` to `CFF9Eh` read
//! back (quirk 74).
//!
//! A program writes a JIS code and reads the 16 rows of the character, two
//! bytes each. [`crate::memory::Memory`] owns the ROM and the registers.

use top_state::{Pod, StateError};

/// Characters in the font ROM, 32 bytes each.
const CHARACTERS: u32 = 0x2000;
/// The first one of the kanji, behind the other characters of the code.
const KANJI: u32 = 0x400;

/// The character and the row that the font port shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Glyph {
    /// High byte of the JIS code, seven bits.
    #[id(1)]
    high: u8,
    /// Low byte of the JIS code.
    #[id(2)]
    low: u8,
    #[id(3)]
    row: u8,
}

impl Glyph {
    /// At power-on.
    pub const POWER_ON: Self = Self {
        high: 0,
        low: 0,
        row: 0,
    };

    pub(crate) const fn set_high(&mut self, value: u8) {
        self.high = value & 0x7f;
    }

    /// The low byte also goes back to the first row.
    pub(crate) const fn set_low(&mut self, value: u8) {
        self.low = value;
        self.row = 0;
    }

    /// Both bytes of the code, the high one first.
    pub(crate) const fn code(self) -> [u8; 2] {
        [self.high, self.low]
    }

    pub(crate) const fn row(self) -> u8 {
        self.row
    }

    pub(crate) const fn set_row(&mut self, value: u8) {
        self.row = value & 0x0f;
    }

    /// Go to the next row. The first one follows the last.
    pub(crate) const fn step(&mut self) {
        self.row = (self.row + 1) & 0x0f;
    }

    /// Place in the font ROM of the left byte of the row.
    #[must_use]
    pub const fn place(self) -> usize {
        let (high, low) = (self.high as u32, self.low as u32);
        // A code has 94 characters for each high byte, in three columns of 32.
        // Codes outside the table wrap in the ROM, and so does the last column
        // of the kanji, U-4746.
        let column = (low >> 5).wrapping_sub(1);
        let character = if high < 0x28 {
            // Eight high bytes in each block. The ROM has the last two columns
            // in the opposite order.
            let block = match column {
                1 => 2,
                2 => 1,
                other => other,
            };
            block.wrapping_mul(0x100) | (high & 7) << 5
        } else {
            let block = (high >> 4)
                .wrapping_sub(3)
                .wrapping_mul(3)
                .wrapping_add(column);
            KANJI.wrapping_add(block.wrapping_mul(0x200)) + ((high & 0x0f) << 5)
        };
        let character = (character | low & 0x1f) % CHARACTERS;
        character as usize * 32 + self.row as usize * 2
    }

    /// Check a loaded state.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub const fn validate(self) -> Result<(), StateError> {
        if self.high < 0x80 && self.row < 0x10 {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn place(code: u16) -> usize {
        let [high, low] = code.to_be_bytes();
        let mut glyph = Glyph::POWER_ON;
        glyph.set_high(high);
        glyph.set_low(low);
        glyph.place()
    }

    #[test]
    fn each_code_has_its_own_character() {
        let mut taken = vec![false; CHARACTERS as usize];
        let others = 0x21..=0x27;
        for high in others.chain(0x30..=0x74_u16) {
            for low in 0x21..=0x7e {
                if high >= 0x70 && low >= 0x60 {
                    continue;
                }
                let place = place(high << 8 | low);
                assert_eq!(place % 32, 0);
                assert_eq!(place / 32 < KANJI as usize, high < 0x30);
                assert!(!core::mem::replace(&mut taken[place / 32], true));
            }
        }
    }

    /// The last column has no place behind the others. U-4746.
    #[test]
    fn the_last_column_wraps_to_the_start_of_the_rom() {
        for (code, character) in [(0x7061, 0x001), (0x717e, 0x03e), (0x737e, 0x07e)] {
            assert_eq!(place(code), character * 32, "{code:04x}");
        }
    }

    #[test]
    fn the_columns_of_the_rom() {
        for (code, character) in [
            (0x2121, 0x021),
            (0x233f, 0x07f),
            (0x2441, 0x281),
            (0x2761, 0x1e1),
            (0x3021, 0x401),
            (0x3040, 0x600),
            (0x3f7e, 0x9fe),
            (0x4021, 0xa01),
            (0x7426, 0x1c86),
        ] {
            assert_eq!(place(code), character * 32, "{code:04x}");
        }
    }

    /// As in \[3], U-4746.
    #[test]
    fn codes_outside_the_font() {
        for (code, character) in [
            (0x7060, 0x0000),
            (0x2821, 0x1f01),
            (0x2f7e, 0x03fe),
            (0x2101, 0x1f21),
            (0x2180, 0x0320),
            (0x3001, 0x0201),
            (0x3080, 0x0a00),
            (0x30ff, 0x101f),
        ] {
            assert_eq!(place(code), character * 32, "{code:04x}");
        }
    }

    #[test]
    fn every_state_is_inside_the_rom() {
        for high in 0..0x80 {
            for low in 0..=0xff {
                let glyph = Glyph { high, low, row: 15 };
                assert_eq!(glyph.validate(), Ok(()));
                assert!(glyph.place() + 1 < crate::firmware::Part::Font.size());
            }
        }
        let good = Glyph::POWER_ON;
        assert!(Glyph { high: 0x80, ..good }.validate().is_err());
        assert!(Glyph { row: 0x10, ..good }.validate().is_err());
    }
}

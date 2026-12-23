// SPDX-License-Identifier: MPL-2.0
//! Sprite table entries and the per-line selection (crate header quirks 6
//! and 7, \[12], `single-source (WSdev)`).

/// Sprites drawn on one line at most.
pub const SPRITES_PER_LINE: usize = 32;
/// Entries in the sprite table.
pub const SPRITE_COUNT: usize = 128;

/// One 4-byte sprite entry: a little-endian attribute word, then Y, then X.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpriteEntry {
    pub attributes: u16,
    pub y: u8,
    pub x: u8,
}

impl SpriteEntry {
    /// From the four bytes as stored.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 4]) -> Self {
        Self {
            attributes: u16::from_le_bytes([bytes[0], bytes[1]]),
            y: bytes[2],
            x: bytes[3],
        }
    }
    /// Tile 0..511, bits 8..0. Sprites always use the first tile bank.
    #[must_use]
    pub const fn tile(self) -> u16 {
        self.attributes & 0x01FF
    }
    /// Palette 8..15: bits 11..9 select within the upper eight.
    #[must_use]
    pub const fn palette(self) -> u8 {
        8 + ((self.attributes >> 9) & 0x07) as u8
    }
    /// Bit 12: with the sprite window on, the sprite shows outside it.
    #[must_use]
    pub const fn outside_window(self) -> bool {
        self.attributes & 0x1000 != 0
    }
    /// Bit 13: the sprite is in front of screen 2.
    #[must_use]
    pub const fn priority(self) -> bool {
        self.attributes & 0x2000 != 0
    }
    /// Bit 14.
    #[must_use]
    pub const fn horizontal_flip(self) -> bool {
        self.attributes & 0x4000 != 0
    }
    /// Bit 15.
    #[must_use]
    pub const fn vertical_flip(self) -> bool {
        self.attributes & 0x8000 != 0
    }
    /// Row of the sprite that falls on `line`, if any. Sprites are 8 dots
    /// tall and Y wraps at 256 (`inferred`: the size is not stated on the
    /// sprite page and follows the 8-dot tile).
    #[must_use]
    pub const fn row_on(self, line: u8) -> Option<u8> {
        let row = line.wrapping_sub(self.y);
        if row < 8 { Some(row) } else { None }
    }
}

/// The sprites chosen for one line, in table order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineSprites {
    /// Table indexes of the chosen sprites; only the first `len` are valid.
    pub indexes: [u8; SPRITES_PER_LINE],
    pub len: u8,
}

/// Chooses the sprites of a line from the latched table copy: the first 32
/// entries in table order, starting at `first` for `count` entries, whose
/// rows meet the line. X and the windows play no part. The chosen sprites are
/// drawn last to first, so earlier entries end on top.
///
/// Not documented and recorded in U-4363: the result of a count of zero
/// (nothing is chosen here), whether `first + count` wraps past entry 127
/// (it wraps here), and when the two registers are sampled.
#[must_use]
pub fn select_line(table: &[u8; 512], first: u8, count: u8, line: u8) -> LineSprites {
    let mut chosen = LineSprites {
        indexes: [0; SPRITES_PER_LINE],
        len: 0,
    };
    for step in 0..usize::from(count).min(SPRITE_COUNT) {
        let index = (usize::from(first & 0x7F) + step) % SPRITE_COUNT;
        let at = index * 4;
        let entry =
            SpriteEntry::from_bytes([table[at], table[at + 1], table[at + 2], table[at + 3]]);
        if entry.row_on(line).is_some() {
            chosen.indexes[usize::from(chosen.len)] = index as u8;
            chosen.len += 1;
            if usize::from(chosen.len) == SPRITES_PER_LINE {
                break;
            }
        }
    }
    chosen
}

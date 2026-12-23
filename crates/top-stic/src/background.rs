// SPDX-License-Identifier: MPL-2.0
//! Background word formats of the two modes (lib.rs word map).

/// Where a card's picture comes from.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Source {
    Grom,
    Gram,
}

/// How a card's background colour is chosen.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Backdrop {
    /// The current colour-stack entry, after advancing when `advance` is set.
    Stack { advance: bool },
    /// A colour given by the word itself.
    Colour(u8),
}

/// One decoded background word.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Cell {
    /// An 8 × 8 picture in two colours.
    Card {
        source: Source,
        /// Card number within its source.
        index: u8,
        /// Foreground colour, 0..=15.
        foreground: u8,
        backdrop: Backdrop,
    },
    /// Four 4 × 4 blocks: top left, top right, bottom left, bottom right.
    /// Colour 7 shows the current stack colour (lib.rs note 5).
    Squares([u8; 4]),
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the value is masked to at most eight bits"
)]
const fn field(word: u16, shift: u32, mask: u16) -> u8 {
    ((word >> shift) & mask & 0x00ff) as u8
}

/// Decodes a word in Colour Stack mode.
#[must_use]
pub const fn colour_stack(word: u16) -> Cell {
    let gram = word & 0x0800 != 0;
    let bit12 = word & 0x1000 != 0;
    let advance = word & 0x2000 != 0;
    if gram {
        Cell::Card {
            source: Source::Gram,
            index: field(word, 3, 0x3f),
            foreground: field(word, 0, 7) | if bit12 { 8 } else { 0 },
            backdrop: Backdrop::Stack { advance },
        }
    } else if bit12 {
        Cell::Squares([
            field(word, 0, 7),
            field(word, 3, 7),
            field(word, 6, 7),
            field(word, 9, 3) | if advance { 4 } else { 0 },
        ])
    } else {
        Cell::Card {
            source: Source::Grom,
            index: field(word, 3, 0xff),
            foreground: field(word, 0, 7),
            backdrop: Backdrop::Stack { advance },
        }
    }
}

/// Decodes a word in Foreground/Background mode. The background colour
/// takes bit 3 from word bit 12, bit 2 from bit 13 and bits 1:0 from bits
/// 10:9 (U-4311).
#[must_use]
pub const fn foreground_background(word: u16) -> Cell {
    let source = if word & 0x0800 != 0 {
        Source::Gram
    } else {
        Source::Grom
    };
    let colour = field(word, 9, 3)
        | if word & 0x2000 != 0 { 4 } else { 0 }
        | if word & 0x1000 != 0 { 8 } else { 0 };
    Cell::Card {
        source,
        index: field(word, 3, 0x3f),
        foreground: field(word, 0, 7),
        backdrop: Backdrop::Colour(colour),
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Decoding of the command word (crate header, register map and note 1).

/// Output format of a decode command, status bits 26..25.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Depth {
    /// Monochrome, 4 bits per pixel.
    Mono4,
    /// Monochrome, 8 bits per pixel.
    Mono8,
    /// Colour, 24 bits per pixel.
    Colour24,
    /// Colour, 15 bits per pixel plus the fixed top bit.
    Colour15,
}

impl Depth {
    /// The depth a two-bit field selects.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        match bits & 3 {
            0 => Self::Mono4,
            1 => Self::Mono8,
            2 => Self::Colour24,
            _ => Self::Colour15,
        }
    }

    /// True for the two formats built from colour macroblocks.
    #[must_use]
    pub const fn is_colour(self) -> bool {
        matches!(self, Self::Colour24 | Self::Colour15)
    }
}

/// A decoded command word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    /// Number 1: decode `words` 32-bit words of compressed data.
    Decode {
        /// Output format.
        depth: Depth,
        /// Signed output.
        signed: bool,
        /// Value of bit 15 of each 15-bit pixel.
        bit15: bool,
        /// Number of parameter words that follow.
        words: u16,
    },
    /// Number 2: load the luma table, and the chroma table if `colour`.
    SetQuant {
        /// Both tables follow.
        colour: bool,
    },
    /// Number 3: load the scale table.
    SetScale,
    /// Numbers 0 and 4..7: no function. `low` is copied to the status.
    None {
        /// Bits 15..0 of the command word.
        low: u16,
    },
}

impl Command {
    /// Decodes a command word.
    #[must_use]
    pub const fn decode(word: u32) -> Self {
        match word >> 29 {
            1 => Self::Decode {
                depth: Depth::from_bits(word >> 27),
                signed: word & (1 << 26) != 0,
                bit15: word & (1 << 25) != 0,
                words: word as u16,
            },
            2 => Self::SetQuant {
                colour: word & 1 != 0,
            },
            3 => Self::SetScale,
            _ => Self::None { low: word as u16 },
        }
    }

    /// The four bits every command copies to status bits 26..23.
    #[must_use]
    pub const fn options(word: u32) -> u8 {
        ((word >> 25) & 0xf) as u8
    }
}

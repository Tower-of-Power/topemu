// SPDX-License-Identifier: MPL-2.0
//! Capcom game board for ZN-1 and ZN-2, as the main processor sees it.
//!
//! # Used in
//! - COH-1000C, COH-1002C and COH-3002C motherboards, from Battle Arena
//!   Toshinden 2 to Strider 2.
//!
//! # Overview
//! The board carries up to nine mask ROMs with game data, one 512 KiB ROM
//! with the program of the country, and a sound section with its own
//! processor. It sits on two windows of the expansion bus. Game data does not
//! fit in its window, so that the upper half shows one of sixteen pages.
//!
//! # Register / port map
//! Physical addresses. Single-source \[1].
//!
//! ```text
//! 1F000000..1F3FFFFF R   first 4 MiB of game data, always
//! 1F400000..1F7FFFFF R   4 MiB page n, game data from (n + 1) * 4 MiB
//! 1FB00000           W8  page n in D3..0, 0 after reset
//! 1FB40010..1FB40013 R   kicks of player 1 in D2..0, active low
//! 1FB40020..1FB40023 R   kicks of player 2 in D2..0, active low
//! 1FB60000           W8  command for the sound processor
//! 1FB80000..1FBFFFFF R   country program
//! ```
//!
//! # Behaviour and quirks
//! 1. Each byte lane is decoded on its own. A wide write to `1FB00000` or
//!    `1FB60000` changes the register with its lowest lane only, and a write
//!    to the next byte changes nothing. Single-source \[1].
//! 2. A page change acts on the next access. Code that runs from the paged
//!    window is replaced under the processor, except for what its cache holds
//!    (model).
//! 3. The bank register keeps four bits whatever the sockets hold. A page
//!    without a ROM reads as ones (`choice`, U-6005).
//! 4. Any other address in the two windows is left to the motherboard: this
//!    module gives no value for it (U-6005).
//! 5. The comparison connects buttons 4 to 6 both here and to the ports of
//!    players 3 and 4 on the motherboard. This module only has the connector
//!    of the game board. Single-source \[2].
//!
//! # Known unknowns
//! U-6005 covers empty sockets and addresses that nothing decodes. U-6002
//! covers the sound command latch.
//!
//! # References
//! - \[1] `docs/research/psx-arcade/README.md` §5, "Capcom ZN-1 and ZN-2":
//!   MAME 7713cf7196a5f412c206117ce2c0d01320e5379f,
//!   `src/mame/sony/zn.cpp:604–651`.
//! - \[2] Same revision, `src/mame/sony/zn.cpp:3127–3151`.

use top_state::pod_struct;

/// Length of the program of the country.
pub const COUNTRY_LEN: usize = 0x8_0000;
/// Length of a page, and of the part of the game data that never moves.
pub const PAGE_LEN: usize = 0x40_0000;
/// Pages that the bank register can select.
pub const PAGES: u8 = 16;
/// Game data that the fixed part and all pages can show.
pub const LARGEST_DATA: usize = PAGE_LEN * (PAGES as usize + 1);

const WINDOW: u32 = 0x1f00_0000;
const WINDOW_END: u32 = 0x1f7f_ffff;
const PAGED: u32 = 0x40_0000;
const BANK: u32 = 0x1fb0_0000;
const KICKS_1: u32 = 0x1fb4_0010;
const KICKS_2: u32 = 0x1fb4_0020;
const COMMAND: u32 = 0x1fb6_0000;
const COUNTRY: u32 = 0x1fb8_0000;
const COUNTRY_END: u32 = 0x1fbf_ffff;

/// A ROM set that does not fit the sockets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SocketError {
    /// The country program is not 512 KiB.
    Country,
    /// The game data is empty, larger than the pages reach or not a whole
    /// number of words.
    Data,
}

/// The ROMs on the board, assembled in the byte order of the processor.
#[derive(Clone, Copy, Debug)]
pub struct Sockets<'a> {
    country: &'a [u8],
    data: &'a [u8],
}

impl<'a> Sockets<'a> {
    /// Puts the ROMs in their sockets.
    ///
    /// # Errors
    /// Rejects lengths that the address decoder cannot show.
    pub const fn new(country: &'a [u8], data: &'a [u8]) -> Result<Self, SocketError> {
        if country.len() != COUNTRY_LEN {
            return Err(SocketError::Country);
        }
        if data.is_empty() || data.len() > LARGEST_DATA || data.len() & 3 != 0 {
            return Err(SocketError::Data);
        }
        Ok(Self { country, data })
    }
}

/// What the address decoder selects for a read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Select {
    /// This byte of the game data.
    Data(usize),
    /// This byte of the country program.
    Country(usize),
    /// This byte lane of the extra buttons of player 0 or 1.
    Kicks { player: usize, lane: u8 },
}

/// Extra buttons of both players, in D2..0. A set bit is a pressed button.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Kicks(pub [u8; 2]);

impl Kicks {
    /// Contacts of one player.
    pub const MASK: u8 = 7;
}

/// The address decoder of the board and its bank register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GameBoard {
    page: u8,
}

pod_struct!(GameBoard {
    1 => page: u8 => 0..16,
});

impl Default for GameBoard {
    fn default() -> Self {
        Self::new()
    }
}

impl GameBoard {
    /// The board after a reset, with page 0.
    #[must_use]
    pub const fn new() -> Self {
        Self { page: 0 }
    }

    /// The page in the upper half of the data window.
    #[must_use]
    pub const fn page(&self) -> u8 {
        self.page
    }

    /// Decodes a physical address for a read. `None` is an address that the
    /// board leaves alone (quirk 4).
    #[must_use]
    pub const fn select(&self, physical: u32) -> Option<Select> {
        Some(match physical {
            WINDOW..=WINDOW_END => {
                let offset = physical - WINDOW;
                // The fixed part is followed by page 0, so that page n moves
                // the upper half by n pages.
                let moved = if offset < PAGED {
                    0
                } else {
                    self.page as usize * PAGE_LEN
                };
                Select::Data(offset as usize + moved)
            }
            COUNTRY..=COUNTRY_END => Select::Country((physical - COUNTRY) as usize),
            _ => {
                let player = match physical & !3 {
                    KICKS_1 => 0,
                    KICKS_2 => 1,
                    _ => return None,
                };
                Select::Kicks {
                    player,
                    lane: physical.to_le_bytes()[0] & 3,
                }
            }
        })
    }

    /// Reads one byte lane. Reads change nothing on this board.
    #[must_use]
    pub fn read(&self, sockets: &Sockets<'_>, kicks: Kicks, physical: u32) -> Option<u8> {
        Some(match self.select(physical)? {
            Select::Data(at) => sockets.data.get(at).copied().unwrap_or(0xff),
            Select::Country(at) => sockets.country.get(at).copied().unwrap_or(0xff),
            Select::Kicks { player, lane: 0 } => !(kicks.0[player] & Kicks::MASK),
            Select::Kicks { .. } => 0xff,
        })
    }

    /// Reads the word that contains this address, for instruction fetches and
    /// transfers. Same values as four calls of [`GameBoard::read`].
    #[must_use]
    pub fn read_word(&self, sockets: &Sockets<'_>, kicks: Kicks, physical: u32) -> Option<u32> {
        let first = physical & !3;
        let (rom, at) = match self.select(first)? {
            Select::Data(at) => (sockets.data, at),
            Select::Country(at) => (sockets.country, at),
            Select::Kicks { player, .. } => {
                return Some(!u32::from(kicks.0[player] & Kicks::MASK));
            }
        };
        let word = rom.get(at..).and_then(<[u8]>::first_chunk);
        Some(word.map_or(u32::MAX, |bytes| u32::from_le_bytes(*bytes)))
    }

    /// Writes one byte lane. Gives the byte back when it is a command for the
    /// sound processor: the latch belongs to the sound section.
    pub const fn write(&mut self, physical: u32, value: u8) -> Option<u8> {
        match physical {
            BANK => {
                self.page = value % PAGES;
                None
            }
            COMMAND => Some(value),
            _ => None,
        }
    }
}

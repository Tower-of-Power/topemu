// SPDX-License-Identifier: MPL-2.0
//! Cartridge boards: where a program fetch or a data read lands in the
//! dump, and which writes reach a bank latch. Note numbers refer to the
//! crate header.

use crate::{CARTRIDGE_BASE, ports::p1};

/// Bytes of a bank on a board that ignores A10.
pub const BANK_2K: usize = 0x800;
/// Bytes of a bank on a board that decodes A10.
pub const BANK_3K: usize = 0xc00;
/// Bytes of a bank on that board in a dump that keeps the unused KiB.
pub const BANK_4K: usize = 0x1000;

/// Bytes of a latched board that carries a 4 KiB and an 8 KiB part.
const TWO_PARTS_LEN: usize = 0x3000;
/// Banks of its 4 KiB part, which answers for the first two banks and also for
/// the next two.
const FIRST_PART_BANKS: usize = 2;

/// Cartridge boards without a processor of their own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Board {
    /// A10 ignored: 2 KiB per bank, 1, 2 or 4 banks (2, 4 or 8 KiB).
    Standard,
    /// A10 decoded: 3 KiB per bank, 1, 2 or 4 banks (3, 6 or 12 KiB).
    DecodesA10,
    /// The same board, dumped with the unused first KiB of each 4 KiB
    /// (4, 8 or 16 KiB). The length does not tell it apart from other
    /// boards, so only the game database chooses it.
    DecodesA10Padded,
    /// 4 KiB without banks: the program sees the last 3 KiB and can read
    /// all of it as data (note 9). It has the length of a standard board
    /// with two banks, so only the game database chooses it.
    DataReadable,
    /// 2 KiB banks chosen by a latch (note 10): 8, 12 or 16 KiB.
    Latched,
}

impl Board {
    /// Chooses a board for a dump of unknown identity from its length.
    /// Dumps identified by the game database carry their board there
    /// (plan decision D8). 12 KiB is also the length of an A10-decoding
    /// board with four banks; the latched board is the more common one.
    #[must_use]
    pub const fn from_len(len: usize) -> Option<Self> {
        match len {
            0x0800 | 0x1000 | 0x2000 => Some(Self::Standard),
            0x0c00 | 0x1800 => Some(Self::DecodesA10),
            TWO_PARTS_LEN | 0x4000 => Some(Self::Latched),
            _ => None,
        }
    }

    /// Whether a dump of `len` bytes can belong to this board.
    #[must_use]
    pub const fn accepts(self, len: usize) -> bool {
        match self {
            Self::Standard => matches!(len, 0x0800 | 0x1000 | 0x2000),
            Self::DecodesA10 => matches!(len, 0x0c00 | 0x1800 | 0x3000),
            Self::DecodesA10Padded => matches!(len, 0x1000 | 0x2000 | 0x4000),
            Self::DataReadable => len == 0x1000,
            Self::Latched => matches!(len, 0x2000 | TWO_PARTS_LEN | 0x4000),
        }
    }

    /// Offset inside a bank of a program address, or `None` below the
    /// cartridge area (note 6).
    #[must_use]
    pub const fn bank_offset(self, address: u16) -> Option<usize> {
        let address = address & 0x0fff;
        if address < CARTRIDGE_BASE {
            return None;
        }
        Some(match self {
            // A0-A9 address the bank and processor A11 is its bit 10.
            Self::Standard | Self::Latched => {
                ((address & 0x03ff) | ((address & 0x0800) >> 1)) as usize
            }
            Self::DecodesA10 => (address - CARTRIDGE_BASE) as usize,
            Self::DecodesA10Padded | Self::DataReadable => address as usize,
        })
    }

    /// Bytes of a dump that one bank takes.
    #[must_use]
    pub const fn bank_len(self) -> usize {
        match self {
            Self::Standard | Self::Latched => BANK_2K,
            Self::DecodesA10 => BANK_3K,
            Self::DecodesA10Padded | Self::DataReadable => BANK_4K,
        }
    }

    /// The bank of a dump of `len` bytes that the program sees, given the
    /// port 1 latch and the board's own bank latch. Bank 0 for a length the
    /// board does not accept.
    ///
    /// A dump with fewer banks than the select bits can name ignores the
    /// upper ones (note 6).
    #[must_use]
    pub const fn bank(self, len: usize, port1: u8, latch: u8) -> usize {
        if !self.accepts(len) {
            return 0;
        }
        let banks = len / self.bank_len();
        match self {
            Self::Standard | Self::DecodesA10 | Self::DecodesA10Padded => {
                (port1 & p1::BANK_MASK) as usize % banks
            }
            Self::DataReadable => 0,
            Self::Latched => {
                // Port 1 b0 high turns the latch outputs off and the
                // lines float high (note 10).
                let applied = if port1 & p1::BANK0 == 0 { latch } else { 0xff };
                let bank = applied as usize;
                if len != TWO_PARTS_LEN {
                    bank % banks
                } else if bank % 8 < FIRST_PART_BANKS {
                    bank % 8
                } else {
                    bank % 8 - FIRST_PART_BANKS
                }
            }
        }
    }

    /// Offset of a program address in a dump while the program sees a bank.
    /// `None` below the cartridge area.
    #[must_use]
    pub const fn offset_in(self, bank: usize, address: u16) -> Option<usize> {
        match self.bank_offset(address) {
            Some(in_bank) => Some(bank * self.bank_len() + in_bank),
            None => None,
        }
    }

    /// Offset of a program fetch in a dump whose length the board accepts,
    /// given the port 1 latch and the board's own bank latch. `None` below
    /// the cartridge area or for another length.
    #[must_use]
    pub const fn offset(self, len: usize, port1: u8, latch: u8, address: u16) -> Option<usize> {
        if !self.accepts(len) {
            return None;
        }
        self.offset_in(self.bank(len, port1, latch), address)
    }

    /// Offset in the dump of an external data read, or `None` if the board
    /// does not drive the bus (note 9). `port2` is the port 2 latch.
    #[must_use]
    pub const fn data_offset(self, port1: u8, port2: u8, address: u8) -> Option<usize> {
        match self {
            Self::DataReadable if port1 & p1::BANK1 != 0 => {
                Some(((port2 as usize & 0x0f) << 8) | address as usize)
            }
            _ => None,
        }
    }

    /// Whether an external data write loads the board's bank latch
    /// (note 10).
    #[must_use]
    pub const fn loads_latch(self, port1: u8, address: u8) -> bool {
        matches!(self, Self::Latched) && port1 & (p1::RAM_N | p1::COPY) == 0 && address & 0x80 != 0
    }
}

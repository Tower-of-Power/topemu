// SPDX-License-Identifier: MPL-2.0
//! Cartridge boards without a latch: where a program fetch lands in the
//! dump. Note numbers refer to the crate header.
//!
//! Boards with a latch or with data-readable ROM are plan ticket CART2.

use crate::{CARTRIDGE_BASE, ports::p1};

/// Bytes of a bank on a board that ignores A10.
pub const BANK_2K: usize = 0x800;
/// Bytes of a bank on a board that decodes A10.
pub const BANK_3K: usize = 0xc00;

/// Bytes of a bank on that board in a dump that keeps the unused KiB.
pub const BANK_4K: usize = 0x1000;

/// Cartridge boards of milestone M1.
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
}

impl Board {
    /// Chooses a board for a dump of unknown identity from its length.
    /// Dumps identified by the game database carry their board there
    /// (plan decision D8).
    #[must_use]
    pub const fn from_len(len: usize) -> Option<Self> {
        match len {
            0x0800 | 0x1000 | 0x2000 => Some(Self::Standard),
            0x0c00 | 0x1800 | 0x3000 => Some(Self::DecodesA10),
            _ => None,
        }
    }

    /// Bytes per bank.
    #[must_use]
    pub const fn bank_len(self) -> usize {
        match self {
            Self::Standard => BANK_2K,
            Self::DecodesA10 => BANK_3K,
            Self::DecodesA10Padded => BANK_4K,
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
            Self::Standard => ((address & 0x03ff) | ((address & 0x0800) >> 1)) as usize,
            Self::DecodesA10 => (address - CARTRIDGE_BASE) as usize,
            Self::DecodesA10Padded => address as usize,
        })
    }

    /// Offset in a dump of `len` bytes of a program fetch, given the
    /// port 1 latch. Bank n is at `n × bank length` (note 6); a dump with fewer than four banks ignores the upper
    /// select bits.
    #[must_use]
    pub const fn offset(self, len: usize, port1: u8, address: u16) -> Option<usize> {
        let bank_len = self.bank_len();
        let banks = len / bank_len;
        if banks == 0 {
            return None;
        }
        let Some(in_bank) = self.bank_offset(address) else {
            return None;
        };
        let bank = (port1 & p1::BANK_MASK) as usize % banks;
        Some(bank * bank_len + in_bank)
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Palette word storage shared by every board (spec sections 4 and 9.8).
//!
//! Two banks of 4,096 words (8 KiB each) hold the colour words in big-endian
//! byte order. The storage takes a bank-qualified byte offset, a value and the
//! byte lanes to replace. It does not choose a lane: how a byte write picks
//! its lane, and which bank a strobe selects, stay with the board.

use crate::PALETTE_BANK_BYTES;
use top_state::{MemBlock, MemClass, MemId};

/// The byte lanes of a palette word that a write replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lanes {
    high: bool,
    low: bool,
}

impl Lanes {
    /// Neither lane: the write changes nothing.
    pub const NONE: Self = Self {
        high: false,
        low: false,
    };
    /// The most significant byte of the word, at the even byte address.
    pub const HIGH: Self = Self {
        high: true,
        low: false,
    };
    /// The least significant byte of the word, at the odd byte address.
    pub const LOW: Self = Self {
        high: false,
        low: true,
    };
    /// The whole word.
    pub const BOTH: Self = Self {
        high: true,
        low: true,
    };
}

/// Both palette banks. The block identity matches the one the CD chunk has
/// always carried (`LSPC`, key 2), so existing files load unchanged.
pub struct PaletteRam {
    block: MemBlock,
}

impl PaletteRam {
    pub(crate) fn new(path: [u8; 4]) -> Self {
        Self {
            block: MemBlock::new(
                MemId { path, key: 2 },
                MemClass::Volatile,
                2 * PALETTE_BANK_BYTES,
            ),
        }
    }

    /// Both banks, bank 0 first, one word after another in big-endian order.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.block.bytes()
    }

    /// The word at the bank-qualified byte offset. The offset is masked to the
    /// 16 KiB store and to a word boundary.
    #[must_use]
    pub fn word(&self, offset: usize) -> u16 {
        let at = offset & (2 * PALETTE_BANK_BYTES - 2);
        u16::from_be_bytes([self.block.bytes()[at], self.block.bytes()[at + 1]])
    }

    /// Replace the selected lanes of the word at a bank-qualified byte offset.
    /// The offset is masked to the 16 KiB store and to a word boundary, so the
    /// store mirrors above 16 KiB. `value` supplies the whole word, and only
    /// the selected lanes of it are stored.
    ///
    /// # Panics
    /// If the internal palette layout violates its fixed geometry.
    pub fn write(&mut self, offset: usize, value: u16, lanes: Lanes) {
        let word = (offset & (2 * PALETTE_BANK_BYTES - 2)) >> 1;
        assert!(self.block.set_lane(word, value, lanes.high, lanes.low));
    }

    pub(crate) const fn block(&self) -> &MemBlock {
        &self.block
    }

    pub(crate) const fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.block
    }
}

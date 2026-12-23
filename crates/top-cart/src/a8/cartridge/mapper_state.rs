// SPDX-License-Identifier: MPL-2.0
//! Canonical latch encoding for the tier 1 ROM boards.

use top_state::StateError;

use super::{Board, Cartridge, XegsDecode};
use crate::a8::{Claims, Scheme, Slot};

pub(in crate::a8) const OFF: u8 = 0x80;

impl Cartridge {
    /// Capture the local board's latch. Downstream units have their own latch.
    #[must_use]
    pub fn mapper_latch(&self) -> u8 {
        match self.board {
            Board::Fixed { .. } => 0,
            Board::Xegs { lower, enabled, .. } => {
                let bank = lower.map_or(OFF, bank_byte);
                if enabled { bank } else { bank | OFF }
            }
            Board::Mega { bank } | Board::Upper { bank, .. } => bank.map_or(OFF, bank_byte),
            Board::OneShot { enabled, .. } => {
                if enabled {
                    0
                } else {
                    OFF
                }
            }
            Board::Oss(oss) => oss.latch(),
            Board::Sparta(ref sdx) => sdx.latch(),
        }
    }

    /// Restore the local latch without issuing a bus strobe or resetting a child.
    ///
    /// # Errors
    /// Returns an error if the value cannot occur on this board.
    pub fn restore_mapper_latch(&mut self, latch: u8) -> Result<(), StateError> {
        self.board.restore_latch(self.scheme, latch)
    }
}

impl Scheme {
    /// Derive the aperture claims from a saved latch with an empty downstream slot.
    ///
    /// # Errors
    /// Returns an error if the value cannot occur on this board.
    pub fn mapper_claims(self, latch: u8) -> Result<Claims, StateError> {
        let mut board = Board::power_on(self, Slot::Empty);
        board.restore_latch(self, latch)?;
        Ok(board.claims())
    }
}

fn bank_byte(bank: usize) -> u8 {
    bank.to_le_bytes()[0]
}

impl Board {
    fn restore_latch(&mut self, scheme: Scheme, latch: u8) -> Result<(), StateError> {
        let banks = scheme.geometry().banks;
        let bank = usize::from(latch);
        match self {
            Self::Fixed { .. } if latch == 0 => {}
            Self::Xegs {
                lower,
                enabled,
                decode,
            } => {
                let selected = match *decode {
                    XegsDecode::Switchable if usize::from(latch & !OFF) < banks => {
                        Some(usize::from(latch & !OFF))
                    }
                    XegsDecode::Alternate if latch == OFF => None,
                    _ if bank < banks => Some(bank),
                    _ => return Err(StateError::InvalidScalar),
                };
                *lower = selected;
                *enabled = !matches!(decode, XegsDecode::Switchable) || latch & OFF == 0;
            }
            Self::Mega { bank: selected } | Self::Upper { bank: selected, .. }
                if bank < banks || latch == OFF =>
            {
                *selected = (latch != OFF).then_some(bank);
            }
            Self::OneShot { enabled, .. } if matches!(latch, 0 | OFF) => *enabled = latch == 0,
            Self::Oss(oss) => oss.restore_latch(latch)?,
            Self::Sparta(sdx) => sdx.restore_latch(latch)?,
            _ => return Err(StateError::InvalidScalar),
        }
        Ok(())
    }
}

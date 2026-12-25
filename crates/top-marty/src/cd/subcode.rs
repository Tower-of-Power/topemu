// SPDX-License-Identifier: MPL-2.0
//! Subcode of a play, ports `04CCh` and `04CDh` (quirk 73).
//!
//! A frame has 98 symbols. The first two are for the drive; each of the other
//! 96 goes to the register as it begins. No event is needed: a read counts the
//! symbols since the last one.

use top_disc::subchannel::SYMBOLS;
use top_state::{Pod, StateError};

use crate::clock::CD_SECTOR;

/// Status bit: a symbol waits.
const READY: u8 = 0x01;
/// Status bit: another one came before software took the last.
const OVERRUN: u8 = 0x02;
/// Symbols at the start of a frame that are not data.
const SYNCS: u64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Subcode {
    /// Symbols of the frame that plays.
    #[id(1)]
    symbols: [u8; SYMBOLS],
    /// How many of them software has seen or passed over.
    #[id(2)]
    pub(super) taken: u8,
    /// The last symbol before this frame.
    #[id(3)]
    last: u8,
    /// Symbols before this frame that wait: none, one, or more.
    #[id(4)]
    pub(super) waiting: u8,
}

impl Subcode {
    pub(super) const POWER_ON: Self = Self {
        symbols: [0; SYMBOLS],
        taken: 0,
        last: 0,
        waiting: 0,
    };

    /// Symbols of the frame that came, this long after its start. None if no
    /// frame plays.
    fn came(time: Option<u64>) -> u8 {
        let Some(time) = time else {
            return 0;
        };
        let begun = time * (SYMBOLS as u64 + SYNCS) / CD_SECTOR + 1;
        begun.saturating_sub(SYNCS).min(SYMBOLS as u64) as u8
    }

    /// Symbols that wait: none, one, or more.
    fn waits(&self, came: u8) -> u8 {
        self.waiting
            .saturating_add(came.saturating_sub(self.taken))
            .min(2)
    }

    /// Value of port `04CCh`.
    pub(super) fn status(&self, time: Option<u64>) -> u8 {
        match self.waits(Self::came(time)) {
            0 => 0,
            1 => READY,
            _ => READY | OVERRUN,
        }
    }

    /// Value of port `04CDh`.
    pub(super) fn symbol(&self, time: Option<u64>) -> u8 {
        let newest = Self::came(time).checked_sub(1);
        newest.map_or(self.last, |index| self.symbols[usize::from(index)])
    }

    /// Software read port `04CDh`.
    pub(super) fn take(&mut self, time: Option<u64>) {
        self.taken = Self::came(time);
        self.waiting = 0;
    }

    /// The frame ends, or stops, this long after its start.
    pub(super) fn end(&mut self, time: u64) {
        self.waiting = self.waits(Self::came(Some(time)));
        self.last = self.symbol(Some(time));
        self.symbols = [0; SYMBOLS];
        self.taken = 0;
    }

    pub(super) const fn begin(&mut self, symbols: [u8; SYMBOLS]) {
        self.symbols = symbols;
    }

    pub(super) fn validate(&self, time: Option<u64>) -> Result<(), StateError> {
        if self.waiting <= 2 && self.taken <= Self::came(time) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

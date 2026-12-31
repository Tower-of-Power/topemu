// SPDX-License-Identifier: MPL-2.0
//! The multi-play cable between linked cartridges (S-NG-MVS quirks 23 and 24,
//! I-NG-LINK2 #1065).
//!
//! # Used in
//!
//! Riding Hero (NGH 006) and League Bowling (NGH 019), with the microcontroller
//! of [`crate::comm`] at each end.
//!
//! # Overview
//!
//! An ordinary stereo lead chains the cartridges. [`LinkCable`] is the wire they
//! share: its electrical model, its limits, its state and the check of a stored
//! state. It knows nothing about who drives it. The bench of ADR-0040 reaches it
//! through an adapter in `top_runtime::bench`.
//!
//! # Register / port map
//!
//! None. An end carries one level each way: one is high or released, zero low.
//!
//! # Behaviour and quirks
//!
//! 1. **One bus.** Both jacks of every cartridge are on the same RS-485 pair, so
//!    each end hears every other one. `single-source (wiki)`. \[1]
//! 2. **Own bytes.** A cartridge hears itself on its own side of the jack
//!    ([`crate::comm`] quirk 1). The cable reports to an end only what the others
//!    drive.
//! 3. **Length of the chain.** Two to four MVS cabinets, or two AES consoles.
//!    `single-source (MAME)`, S-NG-MVS quirk 23. \[2]
//!
//! # Approximations
//!
//! - The wire is low while any end drives it low. Real drivers that disagree fight
//!   over the pair.
//! - A level crosses in one E cycle, a sixteenth of a bit. The real delay is far
//!   shorter. ADR-0040 C4 wants at least one tick, and a longer one lets the bench
//!   run each machine further at a time.
//!
//! # Known unknowns
//!
//! - `U-2427`: the outcome of a collision.
//!
//! # References
//!
//! 1. `NeoGeo` Development Wiki, `HD6301V1` (revision of 2019-03-02) and
//!    `Multiplayer`: the bus and the jacks.
//! 2. S-NG-MVS ([`crate::mvs`]) quirks 23 and 24 and their references.

use core::num::NonZeroU64;

use top_state::StateError;

use crate::{
    comm::{MASTER_PER_CYCLE, MEMBERS},
    profile::Board,
};

/// E cycles between two cuts of the linked machines, 8.2 ms: shorter than a field.
const SLICE_CYCLES: u64 = 8_192;

/// Ticks of `count` E cycles: 1 µs each on an MVS, 0.993 µs on an AES.
const fn cycles(board: Board, count: u64) -> NonZeroU64 {
    NonZeroU64::new(board.grid().master() * MASTER_PER_CYCLE * count).unwrap()
}

const _: () = {
    assert!(cycles(Board::Mvs, SLICE_CYCLES).get() < Board::Mvs.grid().field());
    assert!(cycles(Board::Aes, SLICE_CYCLES).get() < Board::Aes.grid().field());
};

/// One wire between the cartridges of two or more machines of one kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkCable {
    board: Board,
    ends: usize,
    /// The ends that drive low.
    low: u8,
}

impl LinkCable {
    pub const KIND: [u8; 8] = *b"neo-link";
    /// Raise it with every change of behaviour, delay or slice.
    pub const REVISION: u32 = 1;

    /// A released wire with `ends` plugs. [`Self::joins`] tells whether that
    /// number works.
    #[must_use]
    pub const fn new(board: Board, ends: usize) -> Self {
        Self {
            board,
            ends,
            low: 0,
        }
    }

    #[must_use]
    pub const fn board(&self) -> Board {
        self.board
    }

    /// Ticks from a drive to its arrival.
    #[must_use]
    pub const fn latency(&self) -> NonZeroU64 {
        cycles(self.board, 1)
    }

    /// Ticks between two cuts of the machines on the cable.
    #[must_use]
    pub const fn slice(&self) -> NonZeroU64 {
        cycles(self.board, SLICE_CYCLES)
    }

    /// Whether the cable has this many ends and works with them (quirk 3).
    #[must_use]
    pub fn joins(&self, machines: usize) -> bool {
        let most = match self.board {
            Board::Aes => 2,
            Board::Mvs => MEMBERS,
        };
        machines == self.ends && (2..=most).contains(&machines)
    }

    /// Whether an end finds the others high.
    const fn others_high(&self, end: u8) -> bool {
        self.low & !(1 << end) == 0
    }

    /// Take the levels that ends drive at one instant, and report each end whose
    /// input changes, in order.
    pub fn settle(&mut self, driven: &[(u8, u64)], mut arrive: impl FnMut(u8, u64)) {
        let before = *self;
        for &(end, level) in driven {
            self.low &= !(1 << end);
            if level == 0 {
                self.low |= 1 << end;
            }
        }
        for end in (0_u8..).take(self.ends) {
            let high = self.others_high(end);
            if high != before.others_high(end) {
                arrive(end, u64::from(high));
            }
        }
    }

    /// The complete state.
    #[must_use]
    pub const fn save(&self) -> [u8; 1] {
        [self.low]
    }

    /// Load a state of [`Self::save`].
    ///
    /// # Errors
    /// Refuses another length and a level on an end that the cable does not have,
    /// and then changes nothing.
    pub fn restore(&mut self, state: &[u8]) -> Result<(), StateError> {
        match state {
            &[low] if usize::from(low) < 1 << self.ends => {
                self.low = low;
                Ok(())
            }
            _ => Err(StateError::InvalidScalar),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};

    fn settle(cable: &mut LinkCable, driven: &[(u8, u64)]) -> Vec<(u8, u64)> {
        let mut out = Vec::new();
        cable.settle(driven, |end, level| out.push((end, level)));
        out
    }

    /// Contract: `single-source (wiki)`, quirks 1 and 2.
    #[test]
    fn an_end_hears_every_other_end_and_not_itself_single_source_wiki() {
        let mut cable = LinkCable::new(Board::Mvs, 4);
        assert_eq!(settle(&mut cable, &[(2, 0)]), [(0, 0), (1, 0), (3, 0)]);
        assert_eq!(settle(&mut cable, &[(0, 0)]), [(2, 0)]);
        assert_eq!(settle(&mut cable, &[(2, 1)]), [(0, 1)]);
        // Two changes at one instant are one step of the wire.
        assert_eq!(settle(&mut cable, &[(0, 1), (3, 0)]), [(0, 0), (3, 1)]);
        assert!(settle(&mut cable, &[(3, 0)]).is_empty());
    }

    #[test]
    fn a_stored_wire_comes_back_and_a_bad_one_changes_nothing() {
        let mut cable = LinkCable::new(Board::Mvs, 3);
        settle(&mut cable, &[(0, 0), (2, 0)]);
        let state = cable.save();
        let mut other = LinkCable::new(Board::Mvs, 3);
        other.restore(&state).unwrap();
        assert_eq!(other, cable);
        for bad in [vec![], vec![8], vec![0, 0]] {
            assert_eq!(other.restore(&bad), Err(StateError::InvalidScalar));
            assert_eq!(other, cable);
        }
    }

    /// Contract: `single-source (MAME)`, quirk 3.
    #[test]
    fn a_chain_is_four_cabinets_or_two_consoles_single_source_mame() {
        for (board, most) in [(Board::Mvs, 4), (Board::Aes, 2)] {
            for ends in 0..6 {
                let cable = LinkCable::new(board, ends);
                assert_eq!(cable.joins(ends), (2..=most).contains(&ends));
                assert!(!cable.joins(ends + 1));
            }
        }
    }
}

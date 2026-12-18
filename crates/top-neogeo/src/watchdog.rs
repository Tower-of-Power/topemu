// SPDX-License-Identifier: MPL-2.0
//! The watchdog (S-NG-SYS quirk 14).
//!
//! An odd-byte write to `$300001` of any value restarts a counter that expires
//! 3,244,030 master clocks later (adopted on both boards, U-2407). Expiry is a
//! soft reset: both CPUs, the sound chip and the LSPC restart, the vectors
//! return to the BIOS and level 3 is not raised again. Work RAM and battery RAM
//! keep their contents. At a tie an expiry wins over a coincident kick
//! (ADR-0021 tie table).

use top_state::pod_struct;
use top_time::NeoGeoTimebase;

/// The expiry deadline in ticks of the board grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Watchdog {
    due: u64,
}

pod_struct!(Watchdog { 1 => due: u64 });

impl Watchdog {
    /// Armed from tick `at`: the first expiry is one whole period later.
    #[must_use]
    pub const fn new(grid: NeoGeoTimebase, at: u64) -> Self {
        Self {
            due: at.saturating_add(grid.watchdog()),
        }
    }

    /// The tick of the next expiry.
    #[must_use]
    pub const fn due(self) -> u64 {
        self.due
    }

    /// A kick restarts the counter at `at`.
    pub fn kick(&mut self, grid: NeoGeoTimebase, at: u64) {
        self.due = at.saturating_add(grid.watchdog());
    }

    /// Whether the counter expires at this tick.
    #[must_use]
    pub const fn expires(self, at: u64) -> bool {
        self.due == at
    }

    /// A consistent continuation expires at or after the cut and lies within one period.
    #[must_use]
    pub const fn valid_at(self, grid: NeoGeoTimebase, cut: u64) -> bool {
        self.due >= cut && self.due - cut <= grid.watchdog()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_period_is_the_adr_table_value_on_both_grids() {
        assert_eq!(Watchdog::new(NeoGeoTimebase::MVS, 0).due(), 207_617_920);
        assert_eq!(Watchdog::new(NeoGeoTimebase::AES, 0).due(), 51_904_480_000);
    }

    #[test]
    fn a_kick_postpones_the_expiry_by_a_whole_period() {
        let grid = NeoGeoTimebase::MVS;
        let mut dog = Watchdog::new(grid, 0);
        dog.kick(grid, 1_000);
        assert_eq!(dog.due(), 1_000 + 207_617_920);
        assert!(dog.expires(1_000 + 207_617_920));
        assert!(!dog.expires(207_617_920));
    }

    #[test]
    fn validity_bounds_the_deadline_to_one_period_after_the_cut() {
        let grid = NeoGeoTimebase::MVS;
        let dog = Watchdog::new(grid, 0);
        assert!(dog.valid_at(grid, 0));
        assert!(dog.valid_at(grid, dog.due()));
        assert!(!dog.valid_at(grid, dog.due() + 1));
        assert!(Watchdog { due: 5 }.valid_at(grid, 0));
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Clocks of the devices against the ticks of the machine.

/// A clock whose edges are not on the grid: `clocks` edges in `ticks` ticks,
/// counted from tick zero, so that no remainder has to be saved. An edge belongs
/// to the first tick at or after it.
pub(crate) struct Clock {
    pub(crate) ticks: u64,
    pub(crate) clocks: u64,
}

impl Clock {
    /// Edges after tick zero, up to and including those of `tick`.
    pub(crate) const fn edges(&self, tick: u64) -> u64 {
        tick / self.ticks * self.clocks + tick % self.ticks * self.clocks / self.ticks
    }

    /// The tick of an edge.
    pub(crate) const fn tick(&self, edge: u64) -> u64 {
        let whole = (edge / self.clocks).saturating_mul(self.ticks);
        whole.saturating_add((edge % self.clocks * self.ticks).div_ceil(self.clocks))
    }

    /// Edges after `from`, up to and including those of `to`.
    pub(crate) fn between(&self, from: u64, to: u64) -> u32 {
        // The parts stop at every event, and no device counts this far to
        // its next one. Without an event the number does not matter.
        u32::try_from(self.edges(to) - self.edges(from)).unwrap_or(u32::MAX)
    }
}

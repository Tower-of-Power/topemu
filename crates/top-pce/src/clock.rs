// SPDX-License-Identifier: MPL-2.0
//! Bound of the reference ticks that a machine of this family can reach.

use core::num::NonZeroU64;

use top_time::PceTimebase as Grid;

/// One master clock in reference ticks.
pub const MASTER: NonZeroU64 = NonZeroU64::new(Grid::MASTER).unwrap();

/// Whether the next master clock, field and PCM edges after `tick` still fit.
pub fn live_cut(tick: u64) -> bool {
    tick < Grid::HORIZON
        && Grid::align(tick, MASTER, 0).is_some()
        && Grid::align(tick, NonZeroU64::new(Grid::FIELD).unwrap(), 0).is_some()
        && Grid::align(tick.max(Grid::PCM), NonZeroU64::new(Grid::PCM).unwrap(), 0).is_some()
}

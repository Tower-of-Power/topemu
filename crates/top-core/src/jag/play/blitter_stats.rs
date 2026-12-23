// SPDX-License-Identifier: MPL-2.0
//! Host-side measurements of the exact slot schedule entered from Play.

use top_tom::blitter::BurstRefusal;

/// Counters for commands that could not complete inline in Play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlitterFallbackStats {
    pub collision_stop: BlitterFallbackCount,
    pub zero_outer_count: BlitterFallbackCount,
    pub iteration_limit: BlitterFallbackCount,
    pub bus_target: BlitterFallbackCount,
}

/// Cost attributed to a command's first refusal, even if a later attempt
/// reports a different reason. Counters saturate at `u64::MAX`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlitterFallbackCount {
    /// Commands whose inline execution was refused during this collection.
    pub commands: u64,
    /// System clocks charged to retired exact slots. Each local tick costs
    /// one. Bus transfers contribute grant through release, including split
    /// beats. Inline prefixes, arbitration wait and collision pauses are excluded.
    pub system_ticks: u64,
}

impl BlitterFallbackStats {
    fn row(&mut self, reason: BurstRefusal) -> Option<&mut BlitterFallbackCount> {
        match reason {
            BurstRefusal::CollisionStop => Some(&mut self.collision_stop),
            BurstRefusal::ZeroOuterCount => Some(&mut self.zero_outer_count),
            BurstRefusal::IterationLimit => Some(&mut self.iteration_limit),
            BurstRefusal::BusTarget { .. } => Some(&mut self.bus_target),
            BurstRefusal::NotRunning => None,
        }
    }
}

#[derive(Default)]
pub(in crate::jag) struct BlitterStats {
    pub totals: BlitterFallbackStats,
    pub cause: Option<BurstRefusal>,
}

impl BlitterStats {
    pub fn refused(&mut self, reason: BurstRefusal) {
        if self.cause.is_none()
            && let Some(row) = self.totals.row(reason)
        {
            row.commands = row.commands.saturating_add(1);
            self.cause = Some(reason);
        }
    }

    pub fn charge(&mut self, ticks: u64) {
        if let Some(reason) = self.cause
            && let Some(row) = self.totals.row(reason)
        {
            row.system_ticks = row.system_ticks.saturating_add(ticks);
        }
    }
}

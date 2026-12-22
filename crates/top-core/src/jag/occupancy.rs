// SPDX-License-Identifier: MPL-2.0
//! Per-master main-bus occupancy, collected from the arbiter's cycle events.
//!
//! Run with `Inspect::trace(BusOccupancy::default(), TableKind::Exact)`. Plain
//! Play uses a disabled observer, so the event sites compile out and nothing is
//! counted or stored. The counters are diagnostics and are not machine state.
//!
//! A transfer occupies the bus from its grant until the arbiter releases it,
//! including every beat of a multi-beat transfer. Its wait is the time from
//! request to grant. Both are in reference ticks of the Jaguar grid. A refresh
//! grant is counted against the refresh master.

use top_bus::{Apply, Event, Flow, Observer, ProbeEvent};

use crate::Rewind;

/// Master names, indexed like [`BusOccupancy::masters`].
pub const BUS_MASTERS: [&str; 6] = [
    "68000",
    "GPU",
    "DSP",
    "Object Processor",
    "Blitter",
    "Refresh",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MasterOccupancy {
    pub transfers: u64,
    /// Ticks the bus was held for this master.
    pub busy: u64,
    /// Ticks between request and grant.
    pub wait: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BusOccupancy {
    pub masters: [MasterOccupancy; BUS_MASTERS.len()],
}

impl Observer for BusOccupancy {
    const ENABLED: bool = true;
    type Reason = core::convert::Infallible;

    fn event(&mut self, master: u8, event: &Event) {
        if let Event::Cycle {
            request,
            grant,
            end,
            ..
        } = *event
            && let Some(row) = self.masters.get_mut(usize::from(master))
        {
            row.transfers += 1;
            row.busy += end.saturating_sub(grant);
            row.wait += grant.saturating_sub(request);
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }
}

impl Rewind for BusOccupancy {
    type Mark = Self;

    fn mark(&mut self) -> Self {
        *self
    }

    fn rewind(&mut self, to: &Self) {
        *self = *to;
    }
}

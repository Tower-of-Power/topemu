// SPDX-License-Identifier: MPL-2.0
use std::{convert::Infallible, fmt::Debug, num::NonZeroU64};

use top_state::xxh64;
use top_systems::{
    Apply, Composition, Event, Flow, Inspect, Observer, ProbeEvent, Reservation, Rewind,
    RunOutcome, System, TableKind, Time,
};

pub(super) const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
pub(super) const KINDS: [TableKind; 3] = [TableKind::Fast, TableKind::Exact, TableKind::Audit];

#[derive(Default)]
struct Trace {
    digest: u64,
    instruction_sources: u8,
}

impl Trace {
    fn record(&mut self, value: impl Debug) {
        self.digest = xxh64(self.digest, format!("{value:?}").as_bytes());
    }
}

impl Observer for Trace {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        self.record(("event", master, event));
    }

    fn apply(&mut self, resource: u16, event: &Apply) {
        self.record(("apply", resource, event));
    }

    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        self.record(("reserve", resource, reservation));
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Insn { master, .. } = *event {
            self.instruction_sources |= 1 << master;
        }
        self.record(("probe", event, resumed));
        Flow::Continue
    }
}

impl Rewind for Trace {
    type Mark = (u64, u8);

    fn mark(&mut self) -> Self::Mark {
        (self.digest, self.instruction_sources)
    }

    fn rewind(&mut self, &(digest, sources): &Self::Mark) {
        self.digest = digest;
        self.instruction_sources = sources;
    }
}

pub(super) fn run<C: Composition>(
    system: &mut System<C>,
    kind: TableKind,
    expected_sources: u8,
) -> u64 {
    let mut trace = Inspect::trace(Trace::default(), kind);
    let at = Time::md(8_000);
    assert_eq!(
        system.run_until(&mut trace, at, &mut system.slot()),
        RunOutcome::Reached(at)
    );
    assert_eq!(trace.obs.instruction_sources, expected_sources);
    trace.obs.digest
}

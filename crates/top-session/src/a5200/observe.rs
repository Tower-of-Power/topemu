// SPDX-License-Identifier: MPL-2.0
//! Common Inspect observer for the Atari 5200 session (ADR-0036 §8).

use alloc::{vec, vec::Vec};
use top_core::{Apply, CycleKind, Event, Flow, Observer, ProbeEvent};
use top_core::{Rewind, RuleMatch};

/// One observer owns the rewindable journal for all session inspection.
#[derive(Default)]
pub struct A5200SharedObserver {
    pub(super) journal: Vec<ProbeEvent>,
    pub(super) collect: bool,
    pub(super) stop_address: Option<u16>,
}

impl Rewind for A5200SharedObserver {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.journal.len()
    }

    fn rewind(&mut self, to: &usize) {
        self.journal.truncate(*to);
    }
}

impl Observer for A5200SharedObserver {
    type Reason = Vec<RuleMatch<(u32, top_host_api::AccessKind)>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        // An opcode can emit an instruction probe as well as both bus probes.
        if self.collect && self.journal.len() < 3 * 114 * 263 {
            self.journal.push(*event);
        }
        if !resumed
            && let ProbeEvent::Before { addr, kind, .. } = *event
            && self
                .stop_address
                .is_some_and(|stop| u32::from(stop) == addr)
        {
            let access = match kind {
                CycleKind::Fetch => top_host_api::AccessKind::Execute,
                CycleKind::Write => top_host_api::AccessKind::Write,
                _ => top_host_api::AccessKind::Read,
            };
            return Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (addr, access),
            }]);
        }
        Flow::Continue
    }
}

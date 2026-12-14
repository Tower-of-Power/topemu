// SPDX-License-Identifier: MPL-2.0
//! The write-only observer for MD logical CPU RAM writes.
//! The CPU supplies the original payload and PC even across an intervening cut.

use crate::{MdDebugReason, Mux};
use alloc::vec::Vec;
use core::ops::RangeInclusive;
use top_core::{
    Apply, CycleKind, Event, Flow, MasterSlot, Observer, ProbeEvent, Rewind, RuleMatch,
};

pub struct WriteRule {
    pub id: u64,
    pub master: MasterSlot,
    pub addresses: RangeInclusive<u64>,
    pub lanes: u8,
    pub value: Option<u64>,
}

pub struct WriteObserver<'a> {
    pub base: &'a mut Mux,
    pub rules: &'a [WriteRule],
}

impl Observer for WriteObserver<'_> {
    type Reason = Vec<RuleMatch<MdDebugReason>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;
    const STACK_BOUNDARIES: bool = true;
    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, bank: u16) {
        self.base.md_stack(master, event, bank);
    }
    const BUS_PROBES: u8 = top_core::bus_probes::WRITE | top_core::bus_probes::RMW_WRITE;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        let ProbeEvent::After {
            master,
            addr,
            size,
            kind: CycleKind::Write | CycleKind::RmwWrite,
            data,
            ..
        } = *event
        else {
            return self.base.probe(event, resumed);
        };
        // Bit 1 is the upper (even) byte, bit 0 the lower (odd) byte.
        // Match a word once even when both bytes are watched.
        let lanes = if master == MasterSlot::Z80 as u8 {
            1
        } else if size as u8 == 2 {
            3
        } else {
            2 >> (addr & 1)
        };
        let first = u64::from(addr);
        let mut matches = Vec::new();
        for rule in self.rules {
            if rule.master as u8 != master || rule.value.is_some_and(|v| v != u64::from(data)) {
                continue;
            }
            let selected = lanes & rule.lanes;
            let hit = if lanes == 3 {
                (selected & 2 != 0 && rule.addresses.contains(&first))
                    || (selected & 1 != 0 && rule.addresses.contains(&(first + 1)))
            } else {
                selected != 0 && rule.addresses.contains(&first)
            };
            if hit {
                matches.push(RuleMatch {
                    rule_id: rule.id,
                    reason: MdDebugReason::Write { lanes },
                });
            }
        }
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

impl Rewind for WriteObserver<'_> {
    type Mark = <Mux as Rewind>::Mark;
    fn mark(&mut self) -> Self::Mark {
        self.base.mark()
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.base.rewind(mark);
    }
}

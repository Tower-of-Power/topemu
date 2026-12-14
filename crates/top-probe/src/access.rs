// SPDX-License-Identifier: MPL-2.0
//! MD logical CPU accesses. The CPU supplies the bus outcome and originating PC
//! even across an intervening cut.

use crate::{MdDebugReason, Mux, writes::WriteRule};
use alloc::vec::Vec;
use core::ops::RangeInclusive;
use top_core::{
    Apply, CycleKind, CycleStatus, Event, Flow, MasterSlot, Observer, ProbeEvent, Rewind,
    RuleMatch, bus_probes,
};

pub struct BusRule {
    pub memory: WriteRule,
    pub status: Option<CycleStatus>,
}

pub struct ExecuteRule {
    pub id: u64,
    pub master: MasterSlot,
    pub addresses: RangeInclusive<u64>,
}

#[derive(Default)]
pub struct AccessRules {
    pub reads: Vec<BusRule>,
    pub port_writes: Vec<BusRule>,
    pub executes: Vec<ExecuteRule>,
}

impl AccessRules {
    #[must_use]
    pub fn armed(&self) -> bool {
        !self.reads.is_empty() || !self.port_writes.is_empty() || !self.executes.is_empty()
    }
}

pub struct AccessObserver<'a> {
    pub writes: &'a [WriteRule],
    pub base: &'a mut Mux,
    pub rules: &'a AccessRules,
}

impl Observer for AccessObserver<'_> {
    type Reason = Vec<RuleMatch<MdDebugReason>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;
    const STACK_BOUNDARIES: bool = true;
    const BUS_PROBES: u8 = bus_probes::WRITE | bus_probes::RMW_WRITE | bus_probes::READ;

    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, bank: u16) {
        self.base.md_stack(master, event, bank);
    }

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if !self.rules.executes.is_empty()
            && let ProbeEvent::Insn { master, pc, .. } = *event
        {
            let flow = self.base.probe(event, resumed);
            let mut matches = match flow {
                Flow::Continue => Vec::new(),
                Flow::Stop(matches) => matches,
            };
            let address = u64::from(pc & 0x00ff_ffff);
            matches.extend(self.rules.executes.iter().filter_map(|rule| {
                (rule.master as u8 == master && rule.addresses.contains(&address)).then_some(
                    RuleMatch {
                        rule_id: rule.id,
                        reason: MdDebugReason::Access { lanes: 0 },
                    },
                )
            }));
            return stop_if_matched(matches);
        }

        let ProbeEvent::AfterWithStatus {
            master,
            addr,
            size,
            kind,
            data,
            status,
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
        let matches_rule = |rule: &WriteRule| {
            if rule.master as u8 != master || rule.value.is_some_and(|v| v != u64::from(data)) {
                return false;
            }
            let selected = lanes & rule.lanes;
            if lanes == 3 {
                (selected & 2 != 0 && rule.addresses.contains(&first))
                    || (selected & 1 != 0 && rule.addresses.contains(&(first + 1)))
            } else {
                selected != 0 && rule.addresses.contains(&first)
            }
        };
        let report = |rule: &WriteRule| RuleMatch {
            rule_id: rule.id,
            reason: MdDebugReason::Access { lanes },
        };
        if matches!(kind, CycleKind::Write | CycleKind::RmwWrite) {
            for rule in self.writes {
                if matches_rule(rule) {
                    matches.push(report(rule));
                }
            }
        }
        let rules = match kind {
            CycleKind::Write | CycleKind::RmwWrite => &self.rules.port_writes,
            CycleKind::Read | CycleKind::RmwRead => &self.rules.reads,
            _ => return stop_if_matched(matches),
        };
        for rule in rules {
            if rule.status.is_none_or(|expected| expected == status) && matches_rule(&rule.memory) {
                matches.push(report(&rule.memory));
            }
        }
        stop_if_matched(matches)
    }
}

fn stop_if_matched(matches: Vec<RuleMatch<MdDebugReason>>) -> Flow<Vec<RuleMatch<MdDebugReason>>> {
    if matches.is_empty() {
        Flow::Continue
    } else {
        Flow::Stop(matches)
    }
}

impl Rewind for AccessObserver<'_> {
    type Mark = <Mux as Rewind>::Mark;
    fn mark(&mut self) -> Self::Mark {
        self.base.mark()
    }
    fn rewind(&mut self, mark: &Self::Mark) {
        self.base.rewind(mark);
    }
}

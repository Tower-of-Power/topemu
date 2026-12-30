// SPDX-License-Identifier: MPL-2.0
//! SSP1601 stops share the MD and Mega CD rule IDs and resume history.
//! Match outside the MD collector stack. Its trace, writers and CDL only
//! understand byte-addressed 68000 and Z80 instructions.

use alloc::{collections::BTreeMap, vec::Vec};
use top_core::{Flow, ProbeEvent, RuleMatch, SSP1601_MASTER, StopRequest, StopSite};
use top_host_api::{
    DebugError, DebugStop, ListingLine, Location, MD_SSP1601, MdSvp, Register, Rule, RuleId,
    RuleSelector, StepUnit, StopDetail,
};

pub(crate) const STEP: StepUnit = StepUnit::Instruction {
    master: MD_SSP1601.source,
};

pub(crate) fn validate(rule: &Rule) -> Result<(), DebugError> {
    match rule.selector {
        RuleSelector::Instruction { pc } if pc <= 0xffff => Ok(()),
        RuleSelector::Instruction { .. } => Err(DebugError::InvalidTarget),
        _ => Err(DebugError::Unsupported),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Rules<'a> {
    pub rules: &'a BTreeMap<RuleId, Rule>,
    pub step: Option<(RuleId, StepUnit)>,
}

impl Rules<'_> {
    pub fn armed(self) -> bool {
        self.step.is_some_and(|(_, unit)| unit == STEP)
            || self
                .rules
                .values()
                .any(|rule| rule.source == MD_SSP1601.source)
    }

    pub fn probe<R>(
        self,
        event: &ProbeEvent,
        reason: impl Fn(StopDetail) -> R,
    ) -> Option<Flow<Vec<RuleMatch<R>>>> {
        let hits: Vec<_> = match *event {
            ProbeEvent::Accept {
                master: SSP1601_MASTER,
                ..
            } => return Some(Flow::Continue),
            ProbeEvent::Insn {
                master: SSP1601_MASTER,
                pc,
                ..
            } => self
                .rules
                .iter()
                .filter(|(_, rule)| {
                    rule.source == MD_SSP1601.source
                        && rule.selector == RuleSelector::Instruction { pc }
                })
                .map(|(&rule_id, _)| RuleMatch {
                    rule_id,
                    reason: reason(StopDetail::Instruction { pc }),
                })
                .collect(),
            ProbeEvent::InsnEnd {
                master: SSP1601_MASTER,
                ..
            }
            | ProbeEvent::HandlerEntry {
                master: SSP1601_MASTER,
                ..
            } => self
                .step
                .filter(|(_, unit)| *unit == STEP)
                .map(|(rule_id, unit)| RuleMatch {
                    rule_id,
                    reason: reason(StopDetail::Step(unit)),
                })
                .into_iter()
                .collect(),
            _ => return None,
        };
        Some(if hits.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(hits)
        })
    }
}

pub(crate) fn stop<R>(hit: &StopRequest<R>, view: &MdSvp<'_>) -> DebugStop {
    let detail = match hit.site {
        StopSite::Probe(ProbeEvent::Insn { pc, .. }) => StopDetail::Instruction { pc },
        StopSite::HandlerEntry {
            pc, accepted_at, ..
        } => StopDetail::HandlerEntry { pc, accepted_at },
        _ => StopDetail::Step(STEP),
    };
    DebugStop {
        source: MD_SSP1601.source,
        at: hit.at,
        occurrence: hit.occurrence,
        rule_id: hit.rule_id,
        pending: hit.pending,
        detail,
        location: Some(location(view)),
        activity: None,
    }
}

pub(crate) fn location(view: &MdSvp<'_>) -> Location {
    let pc = view.registers.pc;
    let line = lines(view, pc, 1).next();
    Location {
        pc: u32::from(pc),
        complete: line.is_some(),
        bytes: line.map_or_else(Vec::new, |line| line.bytes),
        label: None,
    }
}

fn lines<'a>(view: &'a MdSvp<'_>, pc: u16, count: usize) -> impl Iterator<Item = ListingLine> + 'a {
    top_probe::listing::ssp1601::listing(pc, count, |at| view.program_word(at)).map(|row| {
        ListingLine {
            pc: u32::from(row.pc),
            bytes: core::iter::once(row.opcode)
                .chain(row.extension)
                .flat_map(u16::to_be_bytes)
                .collect(),
            text: row.instruction,
            label: None,
            target: None,
        }
    })
}

pub(crate) fn listing(
    view: &MdSvp<'_>,
    pc: u32,
    rows: usize,
) -> Result<Vec<ListingLine>, DebugError> {
    let pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
    Ok(lines(view, pc, rows).collect())
}

pub(crate) fn registers(view: &MdSvp<'_>) -> Vec<Register> {
    let r = view.registers;
    [
        ("PC", u64::from(r.pc), 16),
        ("X", u64::from(r.x), 16),
        ("Y", u64::from(r.y), 16),
        ("A", u64::from(r.a), 32),
        ("P", u64::from(r.p), 32),
        ("ST", u64::from(r.st), 16),
    ]
    .into_iter()
    .map(|(name, value, bits)| Register { name, value, bits })
    .collect()
}

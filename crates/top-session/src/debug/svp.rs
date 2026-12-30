// SPDX-License-Identifier: MPL-2.0
//! Word-addressed SSP1601 stops, trace and physical mappings for MD and Mode 1.
//! Probe matches stay outside the byte-addressed CPU collector stack.

use super::trace::TraceBuffer;
use alloc::{collections::BTreeMap, vec::Vec};
use top_core::{
    Flow, ProbeEvent, RuleMatch, SSP1601_MASTER, StopRequest, StopSite, Time,
    observe::{
        MdOrigin,
        svp::{self, Access, Word},
    },
};
use top_host_api::{
    DebugError, DebugStop, ListingLine, Location, MD_SSP1601, MdSvp, Register, Rule, RuleId,
    RuleSelector, StepUnit, StopDetail, TraceEntry,
    evidence::{
        ContextDictionary, ContinuitySegment, EvidencePlane, EvidenceView, InstructionMapping,
        OccurrenceId, PhysicalSpan, ProducerDescriptor, ProducerId, ProducerKind, StoreDescriptor,
    },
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
        location: location(view).ok(),
        activity: None,
    }
}

pub(crate) fn location(view: &MdSvp<'_>) -> Result<Location, DebugError> {
    let pc = view
        .registers
        .instruction_pc
        .ok_or(DebugError::Unavailable)?;
    let line = lines(view, pc, 1).next();
    Ok(Location {
        pc: u32::from(pc),
        complete: line.is_some(),
        bytes: line.map_or_else(Vec::new, |line| line.bytes),
        label: None,
    })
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

pub(crate) fn supported(
    mask: top_host_api::TraceCpuMask,
    attached: bool,
) -> top_host_api::TraceCpuMask {
    if attached {
        mask | top_host_api::MD_SSP1601_TRACE
    } else {
        mask
    }
}

pub(crate) fn decode(entry: &TraceEntry) -> Option<alloc::string::String> {
    if entry.source != MD_SSP1601.source {
        return None;
    }
    top_probe::listing::ssp1601::decode(u16::try_from(entry.pc).ok()?, entry.instruction_bytes())
        .map(|row| row.instruction)
}

pub(crate) const DSP: ProducerDescriptor = ProducerDescriptor {
    id: ProducerId(7),
    name: MD_SSP1601.name,
    kind: ProducerKind::Cpu { isa: "ssp1601" },
    source: Some(MD_SSP1601.source),
    space: MD_SSP1601.space,
    unit: core::num::NonZeroU8::new(2).unwrap(),
};

/// Append only until the run is retained. An extension can arrive in a
/// different pass from its start. Never fill it from memory at the cut.
#[derive(Default)]
pub(crate) struct Trace(Vec<(u64, Action)>);

enum Action {
    Start(u16),
    Fetch(Word),
    Edit,
}

impl Trace {
    pub fn observe(&mut self, origin: MdOrigin) {
        match origin {
            MdOrigin::SvpStart { at, pc } => self.0.push((at, Action::Start(pc))),
            MdOrigin::SvpWord { at, word } => match word.access {
                Access::Opcode | Access::Extension => self.0.push((at, Action::Fetch(word))),
                Access::Write if word.store == Some(svp::IRAM) => self.0.push((at, Action::Edit)),
                _ => {}
            },
            _ => {}
        }
    }

    pub fn mark(&self) -> usize {
        self.0.len()
    }
    pub fn rewind(&mut self, len: usize) {
        self.0.truncate(len);
    }

    pub fn merge<'a>(
        &'a mut self,
        mappings: &'a mut Mappings,
        epoch: u64,
        cart_bytes: u64,
    ) -> impl FnMut(&mut TraceBuffer, Option<u64>) + 'a {
        let mut events = self.0.drain(..).peekable();
        move |ring, before| {
            while events
                .peek()
                .is_some_and(|(at, _)| before.is_none_or(|end| *at < end))
            {
                let (at, action) = events.next().expect("peeked event");
                match action {
                    Action::Start(pc) => {
                        mappings.open = Some(ring.next_seq());
                        ring.record_md(
                            None,
                            TraceEntry {
                                seq: 0,
                                cut: Time::md(at),
                                source: MD_SSP1601.source,
                                pc: u32::from(pc),
                                bank: None,
                                context: None,
                                bytes: [0; top_host_api::MAX_TRACE_BYTES],
                                len: 0,
                                registers: None,
                                snes: None,
                            },
                        );
                    }
                    Action::Edit => mappings.iram += 1,
                    Action::Fetch(word) => {
                        // A late extension can only update its own retained
                        // start. A tiny mixed-CPU ring may have evicted it.
                        let Some((entry, lane, contexts)) =
                            mappings.open.and_then(|seq| ring.md_entry_mut(seq))
                        else {
                            continue;
                        };
                        let pos = if word.access == Access::Opcode { 0 } else { 2 };
                        if usize::from(entry.len) != pos
                            || (entry.pc + u32::from(entry.len / 2)) & 0xffff != word.address
                        {
                            continue;
                        }
                        entry.bytes[pos..pos + 2].copy_from_slice(&word.data.to_be_bytes());
                        entry.len += 2;
                        if pos == 0 {
                            *lane = word.store.map(|store| {
                                (
                                    top_core::observe::MdCartByte::Storage(store, word.offset),
                                    None,
                                )
                            });
                            entry.context = mappings.context(contexts, epoch, word, cart_bytes);
                        }
                    }
                }
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Mappings {
    iram: u64,
    pub(super) open: Option<u64>,
}

impl Mappings {
    fn context(
        &self,
        contexts: &mut ContextDictionary,
        epoch: u64,
        word: Word,
        cart_bytes: u64,
    ) -> Option<top_host_api::evidence::ContextId> {
        let store = word.store?;
        let (first, start, end, ordinal) = match store {
            svp::IROM => (0xfc00, 0, 2048, 1),
            svp::IRAM => (0, 0, 2048, 2 + self.iram),
            svp::PROGRAM if word.address < 0xfc00 => {
                (0x400, 0x800, (cart_bytes & !1).min(0x1f800), 0)
            }
            // Above the normal cart window bootstrap constants interrupt the overlay.
            svp::PROGRAM => (
                u64::from(word.address),
                u64::from(word.offset),
                u64::from(word.offset) + 2,
                0,
            ),
            _ => return None,
        };
        let stores = [StoreDescriptor {
            id: store,
            name: "Program",
            byte_len: end,
        }];
        let planes = [EvidencePlane {
            producer: DSP.id,
            store,
        }];
        let dict = EvidenceView::new(&[DSP], &stores, &planes, &[], 0).ok()?;
        let scope = dict
            .location_scope(
                DSP.id,
                first,
                PhysicalSpan { store, start, end },
                OccurrenceId {
                    segment: ContinuitySegment(epoch),
                    ordinal,
                },
            )
            .ok()?;
        contexts
            .project_mapping(
                word.address,
                InstructionMapping {
                    scope,
                    slot: None,
                    bank: None,
                },
            )
            .context
    }
}

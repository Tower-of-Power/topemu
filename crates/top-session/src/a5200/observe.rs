// SPDX-License-Identifier: MPL-2.0
//! The Atari 5200 Inspect multiplexer (ADR-0036 §8).
//!
//! Later tools add their collectors in separate session modules. Subscribe to
//! typed board events in `a5200_event` and to SALLY phases in `a5200_probe`.
//! Add each collector's speculative mark to `A5200Mark`. Replay discards
//! discovery records before rebuilding the retained prefix. The corresponding
//! workspace pages are registered in `top_ui::debugger::tools::panels`.
//! A tool without an enabled collector should leave the session on Play.
//!
//! Each follow-up has its own module under `top-session/src/a5200/` and,
//! when it introduces a page, a matching module under
//! `top-ui/src/debugger/tools/a5200/`.
//!
//! | Issue | Module | Existing inputs |
//! | --- | --- | --- |
//! | #540 | `display_list` | Display list, LMS, character and player/missile reads |
//! | #543 | `dma` | Slot owners, positioned transfers and interrupt entry |
//! | #546 | `gtia` | GTIA register writes and player/missile reads |
//! | #549 | `pokey` | POKEY register writes and IRQ entry |
//! | #552 | `memory` | SALLY probes, transfers and mapper switches |
//! | #556 | `symbols` | SALLY instruction probes and current cartridge mapping (see its header) |
//! | #558 | `faults` | SALLY probes, transfers, register writes and mapper switches |
//!
//! DLI and VBI provenance follows the observed NMI edge through SALLY's
//! vector decision. An NMI latched before observation can still stop on
//! the generic NMI selector.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    vec::Vec,
};
use top_core::a5200::chips::Mixer;
use top_core::a5200::debug_bus::{Context, Detail, Event as BoardEvent, Interrupt, Position};
use top_core::{Apply, Event, Flow, Observer, ProbeEvent, Rewind, RuleMatch, Time};
use top_host_api::{
    AccessPhase, AccessSpace, RuleHit, RuleHitCategory, RuleId, RuleStatus, StopDetail,
};
use top_probe::{a5200::A5200Symbols, expression::Unavailable};

use super::debug::{BUS, SALLY};
use super::gtia::Render;
use super::pokey::{Monitor, MonitorMark};
use super::rules::{self, ArmedRule, PendingStep};

const MAX_PROBES: usize = 4 * 114 * 263;
const MAX_EVENTS: usize = 8 * 114 * 263;
const MAX_HITS: usize = 128;

/// The only observer used by the session's observed scheduler.
#[derive(Default)]
pub struct A5200SharedObserver {
    pub(super) journal: Vec<ProbeEvent>,
    pub(super) events: Vec<BoardEvent>,
    pub(super) collect: bool,
    pub(super) faults: Option<Box<super::faults::Capture>>,
    pub(super) video: Option<super::dma::Capture>,
    pub(super) stop_address: Option<u16>,
    pub(super) rules: BTreeMap<RuleId, ArmedRule>,
    pub(super) step: Option<PendingStep>,
    /// The table a source step reads lines from.
    pub(super) symbols: Arc<A5200Symbols>,
    pub(super) statuses: BTreeMap<RuleId, RuleStatus>,
    pub(super) hits: VecDeque<RuleHit>,
    pub(super) nmi: Option<Interrupt>,
    pub(super) accepted_nmi: Option<Interrupt>,
    pub(super) render: Option<Render>,
    pub(super) monitor: Option<Monitor>,
    pub(super) memory: super::memory::Observation,
}

pub struct A5200Mark {
    render: usize,
    monitor: Option<MonitorMark>,
    probes: usize,
    faults: Option<Box<super::faults::Capture>>,
    video: Option<super::dma::Mark>,
    events: usize,
    nmi: Option<Interrupt>,
    accepted_nmi: Option<Interrupt>,
    memory: super::memory::Mark,
    statuses: BTreeMap<RuleId, RuleStatus>,
    hits: VecDeque<RuleHit>,
}

impl A5200SharedObserver {
    pub(super) fn clear_field(&mut self) {
        self.events.clear();
        self.journal.clear();
        if let Some(render) = &mut self.render {
            render.clear_field();
        }
        if let Some(monitor) = &mut self.monitor {
            monitor.clear_field();
        }
        if let Some(video) = &mut self.video {
            video.events.clear();
        }
    }

    pub(super) fn clear_history(&mut self) {
        self.clear_field();
        self.step = None;
        if let Some(faults) = &mut self.faults {
            faults.invalidate();
        }
        if let Some(video) = &mut self.video {
            video.reset_pc();
        }
        self.invalidate_pins();
        if let Some(render) = &mut self.render {
            render.clear_history();
        }
        if let Some(monitor) = &mut self.monitor {
            monitor.clear_history();
        }
    }

    pub(super) fn seed_audio(&mut self, canonical: Mixer) {
        if let Some(monitor) = &mut self.monitor {
            monitor.seed(canonical);
        }
    }

    pub(super) fn finish_audio(&mut self, cut: u64) {
        if let Some(monitor) = &mut self.monitor {
            monitor.finish(cut);
        }
    }

    pub(super) fn invalidate_pins(&mut self) {
        self.nmi = None;
        self.accepted_nmi = None;
    }

    pub(super) fn enabled(&self) -> bool {
        self.collect
            || self.render.is_some()
            || self.monitor.is_some()
            || self.faults.is_some()
            || self.memory.enabled()
            || self.video.is_some()
            || self.stopping()
            || self.rules.iter().any(|(id, rule)| {
                rule.action() == top_host_api::RuleAction::Mark
                    && !self.statuses.get(id).is_some_and(|status| status.disabled)
            })
    }

    pub(super) fn stopping(&self) -> bool {
        self.stop_address.is_some()
            || self
                .step
                .is_some_and(|step| !matches!(step.goal, rules::Goal::Timing(_)))
            || self.rules.iter().any(|(id, rule)| {
                rule.action() == top_host_api::RuleAction::Stop
                    && !self.statuses.get(id).is_some_and(|status| status.disabled)
            })
    }

    pub(super) fn interrupt_source(&self, source: Interrupt) -> Interrupt {
        match source {
            Interrupt::Nmi => self.accepted_nmi.unwrap_or(Interrupt::Nmi),
            other => other,
        }
    }

    fn keep_probe(&mut self, event: &ProbeEvent) {
        if let Some(video) = &mut self.video {
            video.probe(event);
        }
        if self.collect && self.journal.len() < MAX_PROBES {
            self.journal.push(*event);
        }
    }
}

impl Rewind for A5200SharedObserver {
    type Mark = A5200Mark;

    fn mark(&mut self) -> A5200Mark {
        A5200Mark {
            render: self.render.as_ref().map_or(0, Render::mark),
            monitor: self.monitor.as_ref().map(Monitor::mark),
            probes: self.journal.len(),
            faults: self.faults.clone(),
            video: self.video.as_ref().map(super::dma::Capture::mark),
            events: self.events.len(),
            nmi: self.nmi,
            accepted_nmi: self.accepted_nmi,
            memory: self.memory.mark(),
            statuses: self.statuses.clone(),
            hits: self.hits.clone(),
        }
    }

    fn rewind(&mut self, mark: &A5200Mark) {
        self.journal.truncate(mark.probes);
        self.faults.clone_from(&mark.faults);
        self.events.truncate(mark.events);
        if let (Some(video), Some(mark)) = (&mut self.video, mark.video) {
            video.rewind(mark);
        }
        self.nmi = mark.nmi;
        self.accepted_nmi = mark.accepted_nmi;
        self.memory.rewind(&mark.memory);
        self.statuses.clone_from(&mark.statuses);
        self.hits.clone_from(&mark.hits);
        if let Some(render) = &mut self.render {
            render.rewind(mark.render);
        }
        if let (Some(monitor), Some(mark)) = (&mut self.monitor, mark.monitor) {
            monitor.rewind(mark);
        }
    }
}

impl Observer for A5200SharedObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn a5200_colour_clock(&mut self, line: u16, x: u8, signals: u32) {
        if let Some(render) = &mut self.render {
            render.record(line, x, signals);
        }
    }

    fn a5200_audio(&mut self, at: Time, stems: [u8; 4], speaker: bool) {
        if let Some(monitor) = &mut self.monitor {
            monitor.edge(at.edge, stems, speaker);
        }
    }

    fn a5200_event(&mut self, mut event: BoardEvent) {
        match event.detail {
            Detail::NmiEdge {
                source,
                already_pending: false,
            } => self.nmi = Some(source),
            Detail::NmiAccepted => self.accepted_nmi = self.nmi.take(),
            Detail::InterruptEntry {
                source: Interrupt::Nmi,
                pc,
            } => {
                let source = self.accepted_nmi.take().unwrap_or(Interrupt::Nmi);
                event.detail = Detail::InterruptEntry { source, pc };
            }
            Detail::Reset => self.invalidate_pins(),
            _ => {}
        }
        if self.memory.enabled() {
            self.memory.event(event);
        }
        if let Some(video) = &mut self.video {
            video.record(event);
        }
        if let Some(faults) = &mut self.faults {
            faults.event(event);
        }
        if self.collect && self.events.len() < MAX_EVENTS {
            self.events.push(event);
        }
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        self.keep_probe(event);
        Flow::Continue
    }

    fn a5200_timing(&mut self, position: Position, clock: u16, at: Time) -> Flow<Self::Reason> {
        let Some(step) = self.step.filter(|step| at.edge > step.start.edge) else {
            return Flow::Continue;
        };
        let matches = match step.goal {
            rules::Goal::Line => clock == 0,
            rules::Goal::Beam { line, clock: want } => position.scanline == line && clock == want,
            _ => false,
        };
        if matches {
            Flow::Stop(alloc::vec![RuleMatch {
                rule_id: step.id,
                reason: StopDetail::Step(step.unit)
            }])
        } else {
            Flow::Continue
        }
    }

    fn a5200_probe<P: Fn(u16) -> u8>(
        &mut self,
        event: &ProbeEvent,
        ctx: &Context<P>,
        _: bool,
        waived: &[u64],
    ) -> Flow<Self::Reason> {
        self.keep_probe(event);
        if self.memory.enabled() {
            self.memory.probe(event, ctx);
        }
        let interrupt = ctx.interrupt.map(|kind| self.interrupt_source(kind));
        if let Some(faults) = &mut self.faults {
            faults.probe(event, ctx, interrupt);
        }
        let Some(sample) = rules::Sample::new(event, interrupt, ctx.window) else {
            return Flow::Continue;
        };
        let mut stops = Vec::new();
        if self
            .stop_address
            .is_some_and(|address| Some(address) == sample.address)
            && sample.phase == AccessPhase::Pre
            && let Some(kind) = sample.access
            && !waived.contains(&1)
        {
            stops.push(RuleMatch {
                rule_id: 1,
                reason: StopDetail::Access {
                    space: AccessSpace::Architectural(BUS),
                    address: u64::from(sample.address.unwrap_or_default()),
                    kind,
                    lanes: 1,
                    phase: AccessPhase::Pre,
                    value: None,
                    status: None,
                },
            });
        }
        if let Some(step) = self.step
            && !waived.contains(&step.id)
            && step.matches(&sample, ctx, &self.symbols)
        {
            stops.push(RuleMatch {
                rule_id: step.id,
                reason: StopDetail::Step(step.unit),
            });
        }
        for (&id, rule) in &self.rules {
            if waived.contains(&id) {
                continue;
            }
            let Some(detail) = rule.matches(&sample) else {
                continue;
            };
            let status = self.statuses.entry(id).or_default();
            if status.disabled {
                continue;
            }
            let action = match rule.evaluate(&sample, ctx) {
                Ok(false) => continue,
                Ok(true) => {
                    status.matches = status.matches.saturating_add(1);
                    if !rule.acts_on(status.matches) {
                        continue;
                    }
                    match rule.action() {
                        top_host_api::RuleAction::Stop => RuleHitCategory::Stop,
                        top_host_api::RuleAction::Mark => RuleHitCategory::Mark,
                    }
                }
                Err(error) => {
                    status.unavailable = status.unavailable.saturating_add(1);
                    RuleHitCategory::Unavailable {
                        offset: error.offset,
                        reason: match error.reason {
                            Unavailable::DivisionByZero => "division by zero",
                            Unavailable::ByteBudget => "peek byte budget",
                            _ => "operand unavailable",
                        },
                    }
                }
            };
            let hit = RuleHit {
                rule_id: id,
                source: u16::try_from(SALLY.0).unwrap_or_default(),
                at: Time::md(sample.at),
                occurrence: 0,
                category: action,
            };
            Self::record(status, &mut self.hits, hit, rule.once());
            if action == RuleHitCategory::Stop {
                stops.push(RuleMatch {
                    rule_id: id,
                    reason: detail,
                });
            }
        }
        if stops.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(stops)
        }
    }
}

impl A5200SharedObserver {
    fn record(status: &mut RuleStatus, hits: &mut VecDeque<RuleHit>, hit: RuleHit, once: bool) {
        if matches!(hit.category, RuleHitCategory::Stop | RuleHitCategory::Mark) {
            status.actions = status.actions.saturating_add(1);
            status.disabled = once;
        } else {
            // A condition that cannot be evaluated switches its rule off.
            status.disabled = true;
        }
        status.last = Some(hit);
        if hits.len() == MAX_HITS {
            hits.pop_front();
        }
        hits.push_back(hit);
    }

    // Frontier probes are evaluated on a disposable cut. Commit their stop
    // action here, and let the one-use receipt suppress it on the next run.
    pub(super) fn commit_pending(&mut self, id: RuleId, at: Time, occurrence: u64) {
        if let Some(rule) = self.rules.get(&id) {
            let status = self.statuses.entry(id).or_default();
            status.matches = status.matches.saturating_add(1);
            Self::record(
                status,
                &mut self.hits,
                RuleHit {
                    rule_id: id,
                    source: 0,
                    at,
                    occurrence,
                    category: RuleHitCategory::Stop,
                },
                rule.once(),
            );
        }
    }
}

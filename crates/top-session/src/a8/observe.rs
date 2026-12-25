// SPDX-License-Identifier: MPL-2.0
//! Native SALLY probes and retained output at an exclusive stop.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    vec::Vec,
};
use top_core::{
    Apply, Event, Flow, Inspect, Observer, ProbeEvent, Rewind, RuleMatch, TableKind,
    a8::A8Ext,
    a5200::debug_bus::{Context, Detail, Event as BoardEvent, Interrupt},
    av::{self, FrameSink, Retain},
    run::StopWorkspace,
};
use top_host_api::{
    DebugStop, RuleAction, RuleHit, RuleId, RuleStatus, StopDetail, StopReason, Time,
};
use top_probe::{
    a5200::A5200Symbols,
    expression::{
        Diagnostic, ParseError, Unavailable,
        a8::{A8Expression, A8ExpressionContext},
    },
};

use super::{
    A8Operation, A8Refusal, A8Session, A8Staging, debug::SALLY, faults::Faults, memory::Writers,
};
use crate::{
    Pcm,
    a5200::rules::{self, ArmedRule, Condition, Goal, PendingStep, Sample},
    a5200::{
        dma,
        gtia::Render,
        pokey::{Monitor, MonitorMark},
    },
    debug::a2600_collect::{Collector, Snapshot},
    system::stopped,
};

const MAX_PROBES: usize = 4 * 114 * 312;
/// The rule of [`A8Session::inspect`]. Debugger rules are numbered above it.
pub(super) const RULE: u64 = 1;

/// The observer behind every inspected run. It holds what the debugger armed.
#[derive(Default)]
pub(super) struct A8Observer {
    pub collector: Option<Box<Collector>>,
    pub journal: Vec<ProbeEvent>,
    pub collect: bool,
    pub stop_pc: Option<u16>,
    pub rules: BTreeMap<RuleId, ArmedRule<A8Expression>>,
    pub statuses: BTreeMap<RuleId, RuleStatus>,
    pub hits: VecDeque<RuleHit>,
    pub step: Option<PendingStep>,
    pub writers: Option<Writers>,
    pub render: Option<Render>,
    pub video: Option<dma::Capture>,
    pub monitor: Option<Monitor>,
    pub faults: Option<Faults>,
    /// The source of the NMI edge SALLY has not taken yet, and of the one it took.
    nmi: [Option<Interrupt>; 2],
}

impl A8Observer {
    /// Whether a run has to look for stops. A step to a known tick does not:
    /// the session ends the run there.
    pub fn stopping(&self) -> bool {
        self.stop_pc.is_some()
            || self
                .step
                .is_some_and(|step| !matches!(step.goal, Goal::Timing(_)))
            || self
                .rules
                .iter()
                .any(|(id, rule)| rule.action() == RuleAction::Stop && self.live(*id))
    }

    /// Whether a run has to be observed at all.
    fn enabled(&self) -> bool {
        self.collect
            || self.writers.is_some()
            || self.render.is_some()
            || self.video.is_some()
            || self.monitor.is_some()
            || self.faults.is_some()
            || self.stopping()
            || self.rules.keys().any(|id| self.live(*id))
            || self.collector.is_some()
    }

    fn live(&self, id: RuleId) -> bool {
        !self.statuses.get(&id).is_some_and(|status| status.disabled)
    }

    pub fn idle(&self) -> bool {
        !self.collect
            && self.writers.is_none()
            && self.render.is_none()
            && self.video.is_none()
            && self.monitor.is_none()
            && self.faults.is_none()
            && self.stop_pc.is_none()
            && self.step.is_none()
            && self.rules.is_empty()
            && self.collector.is_none()
    }

    /// Forget everything tied to a timeline that a load or a power cycle left.
    /// Last-writer coverage starts again at `cut`.
    pub fn clear_history(&mut self, cut: Time) {
        self.journal.clear();
        self.statuses.clear();
        self.hits.clear();
        self.step = None;
        if self.writers.is_some() {
            self.writers = Some(Writers::new(cut));
        }
        if let Some(render) = &mut self.render {
            render.clear_history();
        }
        self.nmi = [None; 2];
        if self.video.is_some() {
            self.video = Some(dma::Capture::default());
        }
        if let Some(monitor) = &mut self.monitor {
            monitor.clear_history();
        }
        if let Some(faults) = &mut self.faults {
            *faults = Faults::default();
        }
    }

    /// A field starts.
    pub fn clear_field(&mut self) {
        self.journal.clear();
        if let Some(render) = &mut self.render {
            render.clear_field();
        }
        if let Some(video) = &mut self.video {
            video.events.clear();
        }
        if let Some(monitor) = &mut self.monitor {
            monitor.clear_field();
        }
    }
}

impl Condition for A8Expression {
    fn compile(text: &str) -> Result<Self, Diagnostic<ParseError>> {
        Self::compile(text)
    }

    fn evaluate(
        &self,
        sample: &Sample,
        bus: &Context<impl Fn(u16) -> u8>,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        self.evaluate(A8ExpressionContext {
            sally: rules::sally_context(sample, bus),
            backing: bus.backing,
        })
    }
}

impl Observer for A8Observer {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        Flow::Continue
    }

    fn a5200_event(&mut self, mut event: BoardEvent) {
        if matches!(event.detail, Detail::Reset)
            && let Some(collector) = &mut self.collector
        {
            collector.reset();
        }
        match event.detail {
            Detail::NmiEdge {
                source,
                already_pending: false,
            } => self.nmi[0] = Some(source),
            Detail::NmiAccepted => self.nmi[1] = self.nmi[0].take(),
            Detail::InterruptEntry {
                source: Interrupt::Nmi,
                pc,
            } => {
                event.detail = Detail::InterruptEntry {
                    source: self.nmi[1].take().unwrap_or(Interrupt::Nmi),
                    pc,
                };
            }
            Detail::Reset => {
                self.nmi = [None; 2];
                if let Some(faults) = &mut self.faults {
                    faults.forget_instruction();
                }
            }
            _ => {}
        }
        if let Some(video) = &mut self.video {
            video.record(event);
        }
    }

    fn a5200_audio(&mut self, at: Time, stems: [u8; 4], speaker: bool) {
        if let Some(monitor) = &mut self.monitor {
            monitor.edge(at.edge, stems, speaker);
        }
    }

    fn a5200_colour_clock(&mut self, line: u16, x: u8, signals: u32) {
        if let Some(render) = &mut self.render {
            render.record(line, x, signals);
        }
    }

    fn a5200_probe<P: Fn(u16) -> u8>(
        &mut self,
        event: &ProbeEvent,
        ctx: &Context<P>,
        _: bool,
        waived: &[u64],
    ) -> Flow<Self::Reason> {
        if let Some(collector) = &mut self.collector {
            collector.sally_probe(event, ctx);
        }
        if self.collect && self.journal.len() < MAX_PROBES {
            self.journal.push(*event);
        }
        if let Some(writers) = &mut self.writers {
            writers.probe(event, ctx);
        }
        if let Some(video) = &mut self.video {
            video.probe(event);
        }
        let Some(sample) = Sample::new(event, ctx.interrupt, None) else {
            return Flow::Continue;
        };
        if let Some(faults) = &mut self.faults {
            faults.probe(event, ctx, &sample);
        }
        let mut stops = Vec::new();
        if let Some(pc) = sample.pc
            && self.stop_pc == Some(pc)
            && !waived.contains(&RULE)
        {
            stops.push(RuleMatch {
                rule_id: RULE,
                reason: StopDetail::Instruction { pc: u32::from(pc) },
            });
        }
        if let Some(step) = self.step
            && !waived.contains(&step.id)
            && step.matches(&sample, ctx, &A5200Symbols::default())
        {
            stops.push(RuleMatch {
                rule_id: step.id,
                reason: StopDetail::Step(step.unit),
            });
        }
        rules::match_rules(
            (&self.rules, &mut self.statuses, &mut self.hits),
            &sample,
            ctx,
            waived,
            &mut stops,
        );
        if stops.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(stops)
        }
    }
}

pub(super) struct Mark {
    collector: Option<Snapshot>,
    probes: usize,
    writers: Option<(usize, Option<u32>)>,
    render: usize,
    video: Option<dma::Mark>,
    monitor: Option<MonitorMark>,
    faults: Option<Faults>,
    nmi: [Option<Interrupt>; 2],
    statuses: BTreeMap<RuleId, RuleStatus>,
    hits: VecDeque<RuleHit>,
}

impl Rewind for A8Observer {
    type Mark = Mark;

    fn mark(&mut self) -> Mark {
        Mark {
            collector: self.collector.as_deref().map(Collector::mark),
            probes: self.journal.len(),
            writers: self.writers.as_ref().map(Writers::mark),
            render: self.render.as_ref().map_or(0, Render::mark),
            video: self.video.as_ref().map(dma::Capture::mark),
            monitor: self.monitor.as_ref().map(Monitor::mark),
            faults: self.faults,
            nmi: self.nmi,
            statuses: self.statuses.clone(),
            hits: self.hits.clone(),
        }
    }

    fn rewind(&mut self, mark: &Mark) {
        if let (Some(collector), Some(snapshot)) = (&mut self.collector, &mark.collector) {
            collector.rewind(snapshot);
        }
        self.journal.truncate(mark.probes);
        if let (Some(writers), Some(mark)) = (&mut self.writers, mark.writers) {
            writers.rewind(mark);
        }
        if let Some(render) = &mut self.render {
            render.rewind(mark.render);
        }
        if let (Some(video), Some(mark)) = (&mut self.video, mark.video) {
            video.rewind(mark);
        }
        if let (Some(monitor), Some(mark)) = (&mut self.monitor, mark.monitor) {
            monitor.rewind(mark);
        }
        self.faults = mark.faults;
        self.nmi = mark.nmi;
        self.statuses.clone_from(&mark.statuses);
        self.hits.clone_from(&mark.hits);
    }
}

impl A8Session {
    /// Enable native probes. An optional SALLY program counter arms an
    /// exclusive instruction stop. The trace holds the current field only.
    ///
    /// # Errors
    /// Refuses interactive stops in a claim and inspection with run-ahead.
    pub fn inspect(&mut self, stop_pc: Option<u16>) -> Result<(), A8Refusal> {
        self.check_operation(if stop_pc.is_some() {
            A8Operation::DebugAttach
        } else {
            A8Operation::DebugTrace
        })?;
        if self.staging.ahead.is_some() {
            return Err(A8Refusal {
                claim: self.active_integrity_claim(),
                reason: super::A8RefusalReason::Prediction,
            });
        }
        let inspect = self
            .staging
            .inspect
            .get_or_insert_with(|| Inspect::trace(A8Observer::default(), TableKind::Exact));
        if inspect.obs.stop_pc != stop_pc {
            inspect.invalidate_rule(RULE);
        }
        inspect.obs.stop_pc = stop_pc;
        inspect.obs.collect = true;
        inspect.stopping = inspect.obs.stopping();
        Ok(())
    }

    pub fn detach_inspect(&mut self) {
        if let Some(mut inspect) = self.staging.inspect.take() {
            self.staging.collected.clear(&mut inspect.obs.collector);
        }
    }

    #[must_use]
    pub fn observer_journal(&self) -> &[ProbeEvent] {
        self.staging
            .inspect
            .as_ref()
            .map_or(&[], |inspect| &inspect.obs.journal)
    }
}

struct Output<'a, 'field> {
    video: &'a mut av::FieldWriter<'field>,
    pcm: &'a mut Pcm,
}

impl FrameSink for Output<'_, '_> {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.video.span(span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: av::Span, codes: &[av::PixelCode]) {
        self.video.raster_span(origin, span, codes);
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        av::AudioSink::push(self.pcm, batch);
    }
}

impl Retain for Output<'_, '_> {
    type Mark = (av::FieldPrefix, usize, bool);

    fn mark(&self) -> Self::Mark {
        (
            self.video.prefix(),
            self.pcm.frames.len(),
            self.pcm.complete,
        )
    }

    fn resume(&mut self, (prefix, frames, complete): Self::Mark) {
        self.video.resume(prefix);
        self.pcm.frames.truncate(frames);
        self.pcm.complete = complete;
    }
}

fn commit_writers(obs: &mut A8Observer, cut: Time) {
    if let Some(writers) = &mut obs.writers {
        writers.commit(cut);
    }
}

pub(super) fn play(
    system: &mut top_core::System<top_core::a8::A8>,
    staging: &mut A8Staging,
    target: Time,
    video: &mut av::FieldWriter<'_>,
    pcm: &mut Pcm,
) -> Result<(), StopReason> {
    let mut output = Output { video, pcm };
    let observed = staging
        .inspect
        .as_ref()
        .is_some_and(|inspect| inspect.obs.enabled());
    if !observed {
        return crate::SessionSystem::play(system, target, staging, output.video, output.pcm);
    }
    let Some(inspect) = &mut staging.inspect else {
        return Err(stopped(system.cut(), target));
    };
    inspect.stopping = inspect.obs.stopping();
    if !inspect.stopping {
        let result = system.run_a8_with_output(inspect, target, &mut staging.recovery, &mut output);
        if inspect.obs.collector.is_some() {
            staging.collected.end(
                &mut inspect.obs.collector,
                system.cut(),
                matches!(result, top_core::RunOutcome::Reached(cut) if cut == target),
                SALLY,
            );
        }
        commit_writers(&mut inspect.obs, system.cut());
        return match result {
            top_core::RunOutcome::Reached(cut) if cut == target => Ok(()),
            _ => Err(stopped(system.cut(), target)),
        };
    }
    let result = system.run_a8_stoppable(
        inspect,
        target,
        StopWorkspace {
            recovery: &mut staging.recovery,
            equality: &mut staging.equality,
            receipts: None,
        },
        &mut output,
    );
    if inspect.obs.collector.is_some() {
        let kept = match &result {
            top_core::RunOutcome::Reached(cut) => *cut == target,
            top_core::RunOutcome::Stopped { .. } => true,
            _ => false,
        };
        staging
            .collected
            .end(&mut inspect.obs.collector, system.cut(), kept, SALLY);
    }
    commit_writers(&mut inspect.obs, system.cut());
    match result {
        top_core::RunOutcome::Reached(cut) if cut == target => Ok(()),
        top_core::RunOutcome::Stopped { cut, stops } => {
            inspect.resume.replace(&stops);
            let obs = &mut inspect.obs;
            for stop in stops.iter().filter(|stop| stop.pending) {
                rules::commit_pending(
                    (&obs.rules, &mut obs.statuses, &mut obs.hits),
                    stop.rule_id,
                    stop.at,
                    stop.occurrence,
                );
            }
            if obs
                .step
                .is_some_and(|step| stops.iter().any(|stop| stop.rule_id == step.id))
            {
                obs.step = None;
            }
            Err(StopReason {
                step_pending: obs.step.is_some(),
                stops: stops
                    .into_iter()
                    .map(|stop| DebugStop {
                        source: SALLY,
                        at: stop.at,
                        occurrence: stop.occurrence,
                        rule_id: stop.rule_id,
                        pending: stop.pending,
                        detail: stop.reason,
                        location: None,
                        activity: None,
                    })
                    .collect(),
                ..stopped(cut, target)
            })
        }
        _ => Err(stopped(system.cut(), target)),
    }
}

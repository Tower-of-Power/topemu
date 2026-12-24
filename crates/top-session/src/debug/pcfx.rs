// SPDX-License-Identifier: MPL-2.0
//! Rewindable PC-FX rules and capture, shared by every observed V810 run.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    vec::Vec,
};
use top_core::{
    Apply, CycleKind, CycleStatus, Event, Flow, Inspect, Observer, ProbeEvent, Reservation, Rewind,
    RuleMatch, Size, SourceId as BusSource, Time,
    pcfx::{
        CPU_EXCEPTION, PCFX_CPU_MASTER, PcfxBusRegion, PcfxProbeContext, PcfxRetirement,
        PcfxStorageWrite, PcfxTraceItem,
    },
};
use top_host_api::{
    AccessFilter, AccessKind, AccessPhase, AccessSpace, DebugError, Rule, RuleAction, RuleHit,
    RuleHitCategory, RuleId, RuleOptions, RuleSelector, RuleStatus, RuleTrigger, StepUnit,
    StopDetail,
};
use top_probe::expression::{
    Context, Diagnostic, Expression, Selector, Unavailable, pcfx::PcfxExpressionContext,
};
use top_probe::listing::v810::{ControlFlow, control_flow, exception_active};

use crate::pcfx::{PCFX_IO, PCFX_MEMORY, PCFX_V810};

pub(crate) mod capture;
mod timing;

use capture::{Capture, CaptureMark};

pub(crate) const MAX_RULES: usize = 256;
pub(crate) const MAX_HITS: usize = 128;
pub(crate) const STEP_FIELD_LIMIT: u8 = 60;

#[derive(Clone, Copy)]
enum Navigation {
    Into,
    OverStart {
        sp: u32,
    },
    OverReturn {
        pc: u32,
        sp: u32,
    },
    Out {
        calls: u32,
        exceptions: u32,
        in_handler: bool,
    },
    RunTo(u32),
    Field,
}

/// Navigation of a V810 by its retired instructions. The Virtual Boy uses it
/// too.
#[derive(Clone, Copy)]
pub(crate) struct Step {
    pub id: RuleId,
    pub unit: StepUnit,
    pub fields: u8,
    navigation: Navigation,
}

impl Step {
    pub(crate) fn new(id: RuleId, unit: StepUnit, sp: u32, psw: u32) -> Self {
        let navigation = match unit {
            StepUnit::Over { .. } => Navigation::OverStart { sp },
            StepUnit::Out { .. } => Navigation::Out {
                calls: 0,
                exceptions: 0,
                in_handler: exception_active(psw),
            },
            StepUnit::RunTo { pc, .. } => Navigation::RunTo(pc),
            StepUnit::Field => Navigation::Field,
            _ => Navigation::Into,
        };
        Self {
            id,
            unit,
            fields: 0,
            navigation,
        }
    }

    /// Whether the step ends with this instruction.
    pub(crate) fn retirement(&mut self, retired: PcfxRetirement) -> bool {
        let flow = control_flow(retired.first, retired.extension);
        match &mut self.navigation {
            Navigation::Into => true,
            Navigation::OverStart { sp } => {
                if let ControlFlow::Call { len } = flow {
                    let pc = retired.pc.wrapping_add(u32::from(len));
                    self.navigation = Navigation::OverReturn { pc, sp: *sp };
                    pc == retired.next_pc
                } else {
                    true
                }
            }
            Navigation::OverReturn { pc, sp } => *pc == retired.next_pc && *sp == retired.sp,
            Navigation::Out {
                calls,
                exceptions,
                in_handler,
            } => match flow {
                ControlFlow::ExceptionReturn if *exceptions > 0 => {
                    *exceptions -= 1;
                    false
                }
                ControlFlow::ExceptionReturn => *in_handler,
                _ if *exceptions > 0 => false,
                ControlFlow::Call { .. } => {
                    *calls = calls.saturating_add(1);
                    false
                }
                ControlFlow::LinkReturn if *calls != 0 => {
                    *calls -= 1;
                    false
                }
                ControlFlow::LinkReturn => true,
                ControlFlow::Other => false,
            },
            Navigation::RunTo(_) | Navigation::Field => false,
        }
    }

    /// An exception entered its handler.
    pub(crate) fn exception(&mut self) {
        if let Navigation::Out { exceptions, .. } = &mut self.navigation {
            *exceptions = exceptions.saturating_add(1);
        }
    }

    pub(crate) fn needs_scheduler_stop(self) -> bool {
        !matches!(self.navigation, Navigation::Field)
    }
}

enum Trigger {
    Pc(u32),
    /// The instruction addresses of one source line, sorted.
    Lines(Vec<u32>),
    Access(AccessFilter),
}

pub(crate) struct InstalledRule {
    pub rule: Rule,
    trigger: Trigger,
    condition: Option<Expression>,
    action: RuleAction,
    every: u32,
    once: bool,
}

impl InstalledRule {
    pub(crate) fn compile(rule: Rule) -> Result<Self, DebugError> {
        if rule.source != PCFX_V810 {
            return Err(DebugError::InvalidTarget);
        }
        let (trigger, options) = match &rule.selector {
            RuleSelector::Instruction { pc } => (Trigger::Pc(*pc), RuleOptions::default()),
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } => (Trigger::Pc(*pc), options.clone()),
            RuleSelector::Access {
                space,
                addresses,
                kind,
                lanes,
                phase,
                value,
                status,
                action,
            } => (
                Trigger::Access(AccessFilter {
                    space: *space,
                    addresses: addresses.clone(),
                    kind: *kind,
                    lanes: *lanes,
                    phase: *phase,
                    value: *value,
                    status: *status,
                }),
                RuleOptions {
                    action: *action,
                    ..RuleOptions::default()
                },
            ),
            RuleSelector::ConditionalAccess { access, options } => {
                (Trigger::Access(access.clone()), options.clone())
            }
            _ => return Err(DebugError::Unsupported),
        };
        match &trigger {
            Trigger::Pc(pc) if pc & 1 != 0 => return Err(DebugError::InvalidTarget),
            Trigger::Access(access) => validate_access(access)?,
            Trigger::Pc(_) | Trigger::Lines(_) => {}
        }
        let condition = options.condition.as_deref().map(compile).transpose()?;
        Ok(Self {
            rule,
            trigger,
            condition,
            action: options.action,
            every: options.every.map_or(1, core::num::NonZeroU32::get),
            once: options.once,
        })
    }

    /// A `file:line` V810 breakpoint the session has already bound to `pcs`.
    pub(crate) fn lines(rule: Rule, pcs: Vec<u32>) -> Self {
        Self {
            rule,
            trigger: Trigger::Lines(pcs),
            condition: None,
            action: RuleAction::Stop,
            every: 1,
            once: false,
        }
    }

    pub(crate) const fn once(&self) -> bool {
        self.once
    }

    fn detail(&self, site: Site) -> Option<StopDetail> {
        match (&self.trigger, site.detail) {
            (Trigger::Lines(targets), StopDetail::Instruction { pc })
                if targets.binary_search(&pc).is_ok() =>
            {
                Some(site.detail)
            }
            (Trigger::Pc(target), StopDetail::Instruction { pc }) if *target == pc => {
                Some(site.detail)
            }
            (Trigger::Access(filter), StopDetail::Instruction { pc })
                if filter.kind == AccessKind::Execute
                    && filter.addresses.contains(&u64::from(pc)) =>
            {
                Some(StopDetail::Access {
                    space: filter.space,
                    address: u64::from(pc),
                    kind: AccessKind::Execute,
                    lanes: 0,
                    phase: filter.phase,
                    value: None,
                    status: None,
                })
            }
            (
                Trigger::Access(filter),
                StopDetail::Access {
                    space,
                    address,
                    kind,
                    lanes,
                    phase,
                    value,
                    status,
                },
            ) if filter.space == space
                && filter.kind == kind
                && filter.phase == phase
                && filter.addresses.contains(&address)
                && (filter.lanes == 0 || filter.lanes & lanes != 0)
                && (filter.value.is_none() || filter.value == value)
                && (filter.status.is_none() || filter.status == status) =>
            {
                Some(site.detail)
            }
            _ => None,
        }
    }
}

fn validate_access(filter: &AccessFilter) -> Result<(), DebugError> {
    let invalid = !matches!(
        filter.space,
        AccessSpace::Architectural(PCFX_MEMORY | PCFX_IO)
    ) || filter.addresses.is_empty()
        || *filter.addresses.end() > u64::from(u32::MAX)
        || filter.lanes > 0xf
        || filter
            .value
            .is_some_and(|value| value > u64::from(u32::MAX))
        || filter
            .status
            .is_some_and(|status| status > CycleStatus::OpenBus as u32)
        || (filter.phase == AccessPhase::Pre && filter.status.is_some())
        || (filter.phase == AccessPhase::Pre
            && filter.kind == AccessKind::Read
            && filter.value.is_some())
        || (filter.kind == AccessKind::Execute
            && (filter.space != AccessSpace::Architectural(PCFX_MEMORY)
                || filter.lanes != 0
                || filter.status.is_some()
                || filter.value.is_some()));
    if invalid {
        return Err(DebugError::InvalidTarget);
    }
    Ok(())
}

pub(crate) fn compile(text: &str) -> Result<Expression, DebugError> {
    Expression::compile_for(text, Selector::Pcfx, None).map_err(|error| {
        DebugError::InvalidCondition {
            offset: error.offset,
        }
    })
}

#[derive(Clone, Copy)]
struct Site {
    at: Time,
    detail: StopDetail,
}

impl Site {
    fn new(event: ProbeEvent, ctx: &PcfxProbeContext<'_>) -> Option<Self> {
        match event {
            ProbeEvent::Insn {
                master: PCFX_CPU_MASTER,
                pc,
                at,
            } => Some(Self {
                at: Time::pcfx(at),
                detail: StopDetail::Instruction { pc },
            }),
            ProbeEvent::Before {
                master: PCFX_CPU_MASTER,
                addr,
                kind,
                at,
            } => Self::access(ctx, addr, kind, at, None),
            ProbeEvent::AfterWithStatus {
                master: PCFX_CPU_MASTER,
                addr,
                kind,
                status,
                at,
                ..
            } => Self::access(ctx, addr, kind, at, Some(status)),
            _ => None,
        }
    }

    fn access(
        ctx: &PcfxProbeContext<'_>,
        addr: u32,
        kind: CycleKind,
        at: u64,
        status: Option<CycleStatus>,
    ) -> Option<Self> {
        let (space, kind) = match kind {
            CycleKind::Read => (PCFX_MEMORY, AccessKind::Read),
            CycleKind::Write => (PCFX_MEMORY, AccessKind::Write),
            CycleKind::IoRead => (PCFX_IO, AccessKind::Read),
            CycleKind::IoWrite => (PCFX_IO, AccessKind::Write),
            _ => return None,
        };
        let bytes = ctx.size? as u8;
        let lanes = ((1_u8 << bytes) - 1) << (addr & 3);
        Some(Self {
            at: Time::pcfx(at),
            detail: StopDetail::Access {
                space: AccessSpace::Architectural(space),
                address: u64::from(addr),
                kind,
                lanes,
                phase: if status.is_some() {
                    AccessPhase::Post
                } else {
                    AccessPhase::Pre
                },
                value: ctx.value.map(u64::from),
                status: status.map(|value| value as u32),
            },
        })
    }

    fn expression(self, cpu: PcfxProbeContext<'_>) -> Context<'_> {
        let (address, status, lanes) = match self.detail {
            StopDetail::Access {
                address,
                status,
                lanes,
                ..
            } => (u32::try_from(address).ok(), status, Some(lanes)),
            _ => (None, None, None),
        };
        Context::Pcfx(PcfxExpressionContext {
            cpu,
            tick: self.at.edge,
            address,
            status,
            lanes,
        })
    }
}

#[derive(Clone, Copy)]
struct Evaluation {
    id: RuleId,
    detail: StopDetail,
    result: Result<i64, Diagnostic<Unavailable>>,
    pc: u32,
}

#[derive(Clone, Default)]
pub(crate) struct Runtime {
    status: BTreeMap<RuleId, RuleStatus>,
    hits: VecDeque<RuleHit>,
    step: Option<Step>,
}

#[derive(Clone, Copy)]
pub(crate) struct Match {
    pub detail: StopDetail,
    pub instruction_pc: Option<u32>,
}

pub(crate) enum WriteEffect {
    Write(PcfxStorageWrite),
    Reset(Time),
}

#[derive(Default)]
pub(crate) struct PcfxObserver {
    pub events: Option<Box<super::pcfx_events::Capture>>,
    pub rules: BTreeMap<RuleId, InstalledRule>,
    pub tracking_writes: bool,
    pub writes: Vec<WriteEffect>,
    pub capture: Capture,
    runtime: Runtime,
    retirement: Option<PcfxRetirement>,
    evaluated: Vec<Evaluation>,
    evaluated_site: Option<(ProbeEvent, Time)>,
}

pub(crate) type PcfxInspect = Inspect<PcfxObserver>;

impl PcfxObserver {
    pub(crate) fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.rules
            .contains_key(&id)
            .then(|| self.runtime.status.get(&id).copied().unwrap_or_default())
    }

    /// The source-line rule already bound to `pcs`, other than `old`.
    pub(crate) fn line_rule(&self, pcs: &[u32], old: Option<RuleId>) -> Option<RuleId> {
        self.rules.iter().find_map(|(&id, rule)| {
            (Some(id) != old && matches!(&rule.trigger, Trigger::Lines(lines) if lines == pcs))
                .then_some(id)
        })
    }

    pub(crate) fn hits(&self) -> impl Iterator<Item = RuleHit> + '_ {
        self.runtime.hits.iter().copied()
    }

    pub(crate) fn step(&self) -> Option<Step> {
        self.runtime.step
    }

    pub(crate) fn step_mut(&mut self) -> &mut Option<Step> {
        &mut self.runtime.step
    }

    pub(crate) fn active_rules(&self) -> impl Iterator<Item = &InstalledRule> {
        self.rules.iter().filter_map(move |(id, rule)| {
            self.runtime
                .status
                .get(id)
                .is_none_or(|status| !status.disabled)
                .then_some(rule)
        })
    }

    pub(crate) fn stopping(&self) -> bool {
        self.runtime.step.is_some_and(Step::needs_scheduler_stop)
            || self
                .active_rules()
                .any(|rule| rule.action == RuleAction::Stop)
    }

    pub(crate) fn reset_timeline(&mut self) {
        self.runtime = Runtime::default();
        self.writes.clear();
        self.capture.discontinuity();
    }

    pub(crate) fn reset_rules(&mut self) {
        self.runtime.status.clear();
        self.runtime.hits.clear();
    }

    pub(crate) fn remove(&mut self, id: RuleId) {
        self.rules.remove(&id);
        self.runtime.status.remove(&id);
        self.runtime.hits.retain(|hit| hit.rule_id != id);
        if self.runtime.step.is_some_and(|step| step.id == id) {
            self.runtime.step = None;
        }
    }
}

fn record(
    runtime: &mut Runtime,
    rule: &InstalledRule,
    evaluation: Evaluation,
    at: Time,
) -> Option<RuleMatch<Match>> {
    let id = evaluation.id;
    let status = runtime.status.entry(id).or_default();
    if status.disabled {
        return None;
    }
    let category = match evaluation.result {
        Ok(0) => return None,
        Ok(_) => {
            status.matches = status.matches.saturating_add(1);
            if status.matches % u64::from(rule.every) != 0 {
                return None;
            }
            status.actions = status.actions.saturating_add(1);
            status.disabled = rule.once;
            match rule.action {
                RuleAction::Mark => RuleHitCategory::Mark,
                RuleAction::Stop => RuleHitCategory::Stop,
            }
        }
        Err(error) => {
            status.disabled = true;
            status.unavailable = status.unavailable.saturating_add(1);
            RuleHitCategory::Unavailable {
                offset: error.offset,
                reason: unavailable(error.reason),
            }
        }
    };
    let hit = RuleHit {
        rule_id: id,
        source: u16::from(PCFX_CPU_MASTER),
        at,
        occurrence: status.actions.saturating_add(status.unavailable),
        category,
    };
    status.last = Some(hit);
    if runtime.hits.len() == MAX_HITS {
        runtime.hits.pop_front();
    }
    runtime.hits.push_back(hit);
    (category == RuleHitCategory::Stop).then_some(RuleMatch {
        rule_id: id,
        reason: Match {
            detail: evaluation.detail,
            instruction_pc: Some(evaluation.pc),
        },
    })
}

const fn unavailable(reason: Unavailable) -> &'static str {
    match reason {
        Unavailable::Storage(_) => "unmapped peek",
        Unavailable::ByteBudget => "peek byte budget",
        Unavailable::DivisionByZero => "division by zero",
        _ => "operand unavailable at this event",
    }
}

impl Observer for PcfxObserver {
    type Reason = Vec<RuleMatch<Match>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &Event) {}

    fn reserve(&mut self, space: u16, grant: &Reservation) {
        self.capture.timing_event(PcfxTraceItem::Grant {
            space,
            grant: *grant,
        });
    }

    fn apply(&mut self, space: u16, effect: &Apply) {
        if effect.source != BusSource::Master(PCFX_CPU_MASTER) {
            if matches!(
                space,
                top_core::pcfx::debug::ADPCM_WORDS | top_core::pcfx::debug::CDDA_PAIR
            ) {
                self.capture.audio_cd_event(space, effect.sampled);
            }
            return;
        }
        self.capture.timing_event(PcfxTraceItem::Apply {
            space,
            effect: *effect,
        });
        if space == CPU_EXCEPTION {
            self.capture.exception(*effect);
            if effect.sampled != 0
                && let Some(step) = self.runtime.step.as_mut()
            {
                step.exception();
            }
        }
    }

    fn wants_pcfx_events(&self) -> bool {
        self.events.is_some()
    }

    fn pcfx_event(&mut self, event: top_host_api::PcfxEvent) {
        if let Some(capture) = self.events.as_deref_mut() {
            capture.record(event);
        }
    }

    fn wants_pcfx_bus_detail(&self) -> bool {
        self.capture.timing_enabled() || self.wants_pcfx_backing()
    }

    fn wants_pcfx_backing(&self) -> bool {
        self.capture.cdl_config().is_some()
    }

    fn pcfx_bus_detail(&mut self, region: PcfxBusRegion, read: Option<(u32, Size)>, at: Time) {
        self.capture.bus_detail(region, read, at);
    }

    fn wants_pcfx_cache_evictions(&self) -> bool {
        self.capture.timing_enabled()
    }

    fn pcfx_cache_eviction(&mut self, blocks: u8) {
        self.capture.cache_eviction(blocks);
    }

    fn wants_pcfx_probe_context(&self) -> bool {
        !self.rules.is_empty() || self.capture.wants_registers()
    }

    fn pcfx_probe_context(&mut self, event: &ProbeEvent, ctx: PcfxProbeContext<'_>) {
        self.evaluated.clear();
        self.evaluated_site = None;
        if self.capture.wants_registers() {
            self.capture.registers(event, &ctx);
        }
        if self.rules.is_empty() {
            return;
        }
        let Some(site) = Site::new(*event, &ctx) else {
            return;
        };
        let pc = ctx.pc;
        let context = site.expression(ctx);
        for (&id, rule) in &self.rules {
            if self
                .runtime
                .status
                .get(&id)
                .is_some_and(|status| status.disabled)
            {
                continue;
            }
            if let Some(detail) = rule.detail(site) {
                let result = rule
                    .condition
                    .as_ref()
                    .map_or(Ok(1), |expr| expr.evaluate(&context));
                self.evaluated.push(Evaluation {
                    id,
                    detail,
                    result,
                    pc,
                });
            }
        }
        self.evaluated_site = Some((*event, site.at));
    }

    fn pcfx_retired(&mut self, retirement: PcfxRetirement) {
        self.capture.retired(retirement);
        self.retirement = Some(retirement);
    }

    fn wants_pcfx_storage_writes(&self) -> bool {
        self.tracking_writes || self.wants_pcfx_backing()
    }

    fn pcfx_storage_write(&mut self, write: PcfxStorageWrite) {
        self.capture.storage_write(write);
        if self.tracking_writes {
            self.writes.push(WriteEffect::Write(write));
        }
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        self.capture.probe(*event);
        let mut matched = Vec::new();
        if let Some((site, at)) = self.evaluated_site
            && site == *event
        {
            matched.extend(self.evaluated.iter().filter_map(|&candidate| {
                record(&mut self.runtime, &self.rules[&candidate.id], candidate, at)
            }));
        }
        if let ProbeEvent::Accept { kind, at, .. } = *event
            && matches!(kind, top_core::InputKind::Reset)
        {
            self.reset_rules();
            if self.tracking_writes {
                self.writes.push(WriteEffect::Reset(Time::pcfx(at)));
            }
            if let Some(step) = self.runtime.step.as_mut()
                && let Navigation::Out {
                    exceptions,
                    calls,
                    in_handler,
                } = &mut step.navigation
            {
                *exceptions = 0;
                *calls = 0;
                *in_handler = false;
            }
        }
        if let Some(step) = self.runtime.step.as_mut() {
            let done = match *event {
                ProbeEvent::InsnEnd { at, .. } => self
                    .retirement
                    .is_some_and(|retired| retired.at.edge == at && step.retirement(retired)),
                ProbeEvent::Insn { pc, .. } => {
                    matches!(step.navigation, Navigation::RunTo(to) if pc == to)
                }
                _ => false,
            };
            if done {
                matched.push(RuleMatch {
                    rule_id: step.id,
                    reason: Match {
                        detail: StopDetail::Step(step.unit),
                        instruction_pc: None,
                    },
                });
                self.runtime.step = None;
            }
        }
        if matched.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matched)
        }
    }
}

impl Rewind for PcfxObserver {
    type Mark = (
        Runtime,
        usize,
        CaptureMark,
        Option<super::pcfx_events::Mark>,
    );

    fn mark(&mut self) -> Self::Mark {
        (
            self.runtime.clone(),
            self.writes.len(),
            self.capture.mark(),
            self.events
                .as_deref()
                .map(super::pcfx_events::Capture::mark),
        )
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.runtime.clone_from(&mark.0);
        self.writes.truncate(mark.1);
        self.capture.rewind(&mark.2);
        if let (Some(capture), Some(mark)) = (self.events.as_deref_mut(), mark.3) {
            capture.rewind(mark);
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Conditional MD rules. Decisions use source-phase values. The observer
//! folds matching events in semantic order before the core chooses its cut.
mod correlations;
pub use correlations::Correlations;

use crate::{
    MdDebugReason,
    expression::{Context as Eval, Diagnostic, EventOperands, Expression, Selector, Unavailable},
    listing::Cpu,
    symbols::Symbols,
};
use alloc::{
    collections::{BTreeMap, VecDeque},
    vec::Vec,
};
use core::cell::RefCell;
use top_core::{
    Apply, Event, Flow, Observer, ProbeEvent, Rewind, RuleMatch, Time,
    observe::{
        CLAIMS, Cause, Detail, InputKind, InstructionStart, KIND_HANDLER_ENTRY, KINDS,
        ObservationFact, Phase, RegisterSample, RuleAction, RuleHit, RuleHitCategory, RuleStatus,
        RuleTrigger, SOURCE_M68000, SOURCE_Z80, SOURCES, SemanticKey, Stage, cpu_source,
        pack_occurrence, semantic_key,
    },
};

type RuleId = u64;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admission {
    InvalidTarget,
    InvalidCondition { offset: usize },
}

const RULES: usize = 32;
const BATCH: usize = 256;
const LOG: usize = 128;
type Matches = Vec<RuleMatch<MdDebugReason>>;
type Error = Diagnostic<Unavailable>;

pub struct Subscription {
    trigger: RuleTrigger,
    source: Option<u16>,
    expr: Option<Expression>,
    action: RuleAction,
    every: u32,
    once: bool,
}

impl Subscription {
    /// Compile once with the selected source and frozen symbols.
    /// # Errors
    /// Invalid selectors and positioned condition errors refuse admission.
    pub fn compile(
        source: Option<u16>,
        trigger: RuleTrigger,
        condition: Option<&str>,
        action: RuleAction,
        every: Option<core::num::NonZeroU32>,
        once: bool,
        symbols: &Symbols,
    ) -> Result<Self, Admission> {
        let selector = match source {
            Some(SOURCE_M68000) => Selector::Cpu(Cpu::M68k),
            Some(SOURCE_Z80) => Selector::Cpu(Cpu::Z80),
            None => Selector::Any,
            Some(s) if SOURCES.contains(&s) => Selector::Device,
            _ => return Err(Admission::InvalidTarget),
        };
        match trigger {
            RuleTrigger::Pc(pc) => match selector {
                Selector::Cpu(cpu) if pc <= cpu.mask() => (),
                _ => return Err(Admission::InvalidTarget),
            },
            RuleTrigger::Event { kind, claim }
                if !KINDS.contains(&kind) || claim.is_some_and(|c| !CLAIMS.contains(&c)) =>
            {
                return Err(Admission::InvalidTarget);
            }
            RuleTrigger::Event { .. } => (),
        }
        let expr = condition
            .map(|s| Expression::compile_for(s, selector, Some(symbols)))
            .transpose()
            .map_err(|e| Admission::InvalidCondition { offset: e.offset })?;
        Ok(Self {
            source,
            trigger,
            expr,
            action,
            every: every.map_or(1, core::num::NonZeroU32::get),
            once,
        })
    }
    fn evaluate(
        &self,
        fact: &ObservationFact,
        field: u64,
        registers: Option<&RegisterSample>,
    ) -> Result<bool, Error> {
        self.expr.as_ref().map_or(Ok(true), |expr| {
            expr.evaluate(&Eval::Event {
                fact,
                field: Some(field),
                operands: EventOperands {
                    registers: registers
                        .copied()
                        .map(crate::expression::CpuRegisters::Captured)
                        .as_ref(),
                    ..Default::default()
                },
            })
            .map(|n| n != 0)
        })
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    key: SemanticKey,
    rule_id: RuleId,
    kind: u16,
    claim: &'static str,
    error: Option<Error>,
}

#[derive(Clone, Default)]
struct History {
    status: BTreeMap<RuleId, RuleStatus>,
    log: VecDeque<RuleHit>,
    candidates: Vec<Candidate>,
    overflow: Option<u64>,
    correlations: Correlations,
    starts: [Option<InstructionStart>; 2],
    handlers: [Option<ObservationFact>; 2],
}

pub struct RuleEpoch(History, u64);

#[derive(Default)]
pub struct ConditionalRules {
    rules: BTreeMap<RuleId, Subscription>,
    history: History,
    field: u64,
}

impl ConditionalRules {
    #[must_use]
    pub fn full(&self) -> bool {
        self.rules.len() >= RULES
    }
    pub fn insert(&mut self, id: RuleId, sub: Subscription) -> bool {
        if self.full() && !self.rules.contains_key(&id) {
            return false;
        }
        self.remove(id);
        if !self.armed() {
            self.clear_context();
        }
        self.rules.insert(id, sub);
        self.history.status.insert(id, RuleStatus::default());
        self.history
            .candidates
            .reserve(BATCH.saturating_sub(self.history.candidates.len()));
        self.history
            .log
            .reserve(LOG.saturating_sub(self.history.log.len()));
        true
    }
    /// Access rules share the bounded hit journal and its reset epoch. Their
    /// selectors live in the access observer, outside the expression engine.
    pub fn track_access(&mut self, id: RuleId) {
        self.history.status.insert(id, RuleStatus::default());
    }

    pub fn remove(&mut self, id: RuleId) {
        self.rules.remove(&id);
        self.history.status.remove(&id);
        self.history.log.retain(|hit| hit.rule_id != id);
        self.history.candidates.retain(|c| c.rule_id != id);
    }
    fn clear_context(&mut self) {
        self.history.candidates.clear();
        self.history.overflow = None;
        self.history.starts = [None; 2];
        self.history.handlers = [None; 2];
        self.history.correlations = Correlations::default();
        self.field = 0;
    }
    pub fn begin_reset(&mut self) -> RuleEpoch {
        let old = RuleEpoch(self.history.clone(), self.field);
        self.reset();
        old
    }
    pub fn restore_epoch(&mut self, epoch: RuleEpoch) {
        (self.history, self.field) = (epoch.0, epoch.1);
    }
    pub fn reset(&mut self) {
        self.clear_context();
        self.history.log.clear();
        for status in self.history.status.values_mut() {
            *status = RuleStatus::default();
        }
    }
    pub fn next_field(&mut self) {
        self.field = self.field.wrapping_add(1);
    }
    #[must_use]
    pub fn armed(&self) -> bool {
        self.history.status.values().any(|s| !s.disabled)
    }
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
    #[must_use]
    pub fn len(&self) -> usize {
        self.rules.len()
    }
    #[must_use]
    pub fn status(&self, id: RuleId) -> Option<RuleStatus> {
        self.history.status.get(&id).copied()
    }
    #[must_use]
    pub fn hits(&self) -> Vec<RuleHit> {
        self.history.log.iter().copied().collect()
    }

    pub fn apply(
        &mut self,
        id: RuleId,
        source: u16,
        at: Time,
        occurrence: u64,
        error: Option<Error>,
    ) -> bool {
        let (Some(rule), Some(status)) = (self.rules.get(&id), self.history.status.get_mut(&id))
        else {
            return false;
        };
        if status.disabled {
            return false;
        }
        let category = if let Some(error) = error {
            status.unavailable += 1;
            status.disabled = true;
            RuleHitCategory::Unavailable {
                offset: error.offset,
                reason: diagnostic(error.reason),
            }
        } else {
            status.matches = status.matches.saturating_add(1);
            if status.matches % u64::from(rule.every) != 0 {
                return false;
            }
            status.actions = status.actions.saturating_add(1);
            status.disabled = rule.once;
            match rule.action {
                RuleAction::Stop => RuleHitCategory::Stop,
                RuleAction::Mark => RuleHitCategory::Mark,
            }
        };
        self.record(id, source, at, occurrence, category)
    }

    /// Called only on ordered, retained hits after discovery and any replay.
    pub fn apply_access(
        &mut self,
        id: RuleId,
        source: u16,
        at: Time,
        occurrence: u64,
        action: RuleAction,
    ) -> bool {
        let Some(status) = self.history.status.get_mut(&id) else {
            return false;
        };
        status.matches = status.matches.saturating_add(1);
        status.actions = status.actions.saturating_add(1);
        let category = match action {
            RuleAction::Stop => RuleHitCategory::Stop,
            RuleAction::Mark => RuleHitCategory::Mark,
        };
        self.record(id, source, at, occurrence, category)
    }

    fn record(
        &mut self,
        id: RuleId,
        source: u16,
        at: Time,
        occurrence: u64,
        category: RuleHitCategory,
    ) -> bool {
        if self.history.log.len() == LOG {
            self.history.log.pop_front();
        }
        let hit = RuleHit {
            rule_id: id,
            source,
            at,
            occurrence,
            category,
        };
        self.history.log.push_back(hit);
        if let Some(status) = self.history.status.get_mut(&id) {
            status.last = Some(hit);
        }
        category == RuleHitCategory::Stop
    }

    // A CPU can announce handler entry before the raster has reached it.
    // Wait for that semantic edge before binding its field and line.
    fn fact(&mut self, fact: &ObservationFact, regs: Option<&RegisterSample>) {
        if fact.kind == KIND_HANDLER_ENTRY {
            let cpu = usize::from(fact.source == SOURCE_Z80);
            if let Some(old) = self.history.handlers[cpu].replace(*fact)
                && old != *fact
            {
                self.evaluate_fact(old, None);
            }
            return;
        }
        if fact.kind == top_core::observe::KIND_LINE_START {
            self.flush_handlers(fact.at);
        }
        self.evaluate_fact(*fact, regs);
    }
    fn flush_handlers(&mut self, until: Time) {
        for cpu in 0..2 {
            if let Some(fact) = self.history.handlers[cpu].filter(|f| f.at.edge < until.edge) {
                self.history.handlers[cpu] = None;
                self.evaluate_fact(fact, None);
            }
        }
    }

    pub fn seed_capture(
        &mut self,
        field: u64,
        correlations: Correlations,
        starts: [Option<InstructionStart>; 2],
    ) {
        self.field = field;
        self.history.correlations = correlations;
        self.history.starts = starts;
    }
    fn evaluate_fact(&mut self, mut fact: ObservationFact, regs: Option<&RegisterSample>) {
        self.history.correlations.apply(&mut fact);
        let master = match fact.source {
            SOURCE_M68000 => Some(0),
            SOURCE_Z80 => Some(1),
            _ => None,
        };
        if fact.context.beat.is_some()
            && let Some(i) = master
        {
            fact.context.start = self.history.starts[i];
        }
        for (&id, rule) in &self.rules {
            let RuleTrigger::Event { kind, claim } = rule.trigger else {
                continue;
            };
            if self.history.status[&id].disabled
                || kind != fact.kind
                || claim.is_some_and(|c| c != fact.claim && !matches!(fact.context.detail,Detail::Ipl {causes,..} if top_core::observe::claim_index(c).is_some_and(|i|causes.claims & (1<<i)!=0)))
                || rule.source.is_some_and(|s| s != fact.source)
            {
                continue;
            }
            let result = rule.evaluate(&fact, self.field, regs);
            if result == Ok(false) {
                continue;
            }
            self.history.push(Candidate {
                key: semantic_key(&fact),
                rule_id: id,
                kind,
                claim: fact.claim,
                error: result.err(),
            });
        }
    }

    fn finish(
        &mut self,
        from: Time,
        until: Time,
        mut stop: impl FnMut(u16, Time, u64, u16, Matches),
    ) -> Time {
        self.flush_handlers(until);
        let mut cut = self
            .history
            .overflow
            .take()
            .map_or(until.edge, |e| e.min(until.edge));
        let mut batch = core::mem::take(&mut self.history.candidates);
        batch.sort_unstable_by_key(|c| (c.key, c.rule_id));
        batch.dedup_by_key(|c| (c.key, c.rule_id));
        for c in &batch {
            let k = c.key;
            let Some(at) = k.at().filter(|at| at.domain == from.domain) else {
                continue;
            };
            if at.edge >= cut {
                break;
            }
            if at.edge < from.edge {
                continue;
            }
            let occurrence =
                pack_occurrence(k.stage.tag(), k.application_order, k.slot, k.subevent);
            if self.apply(c.rule_id, k.source, at, occurrence, c.error) {
                cut = at.edge + 1;
                stop(
                    k.source,
                    at,
                    occurrence,
                    c.kind,
                    alloc::vec![RuleMatch {
                        rule_id: c.rule_id,
                        reason: MdDebugReason::Event(c.claim)
                    }],
                );
            }
        }
        // Only a CPU handler announcement may precede its own semantic edge.
        // On an overshoot the core rewinds this entire pass before publication.
        batch.retain(|c| c.kind == KIND_HANDLER_ENTRY && c.key.edge >= cut);
        self.history.candidates = batch;
        Time::md(cut)
    }
}

impl History {
    fn push(&mut self, candidate: Candidate) {
        if self.overflow.is_some_and(|edge| candidate.key.edge >= edge) {
            return;
        }
        if self.candidates.len() < BATCH {
            self.candidates.push(candidate);
            return;
        }
        // Keep the earliest complete ticks. Replay to the first omitted edge,
        // then continue the same command with an empty batch.
        let last = self
            .candidates
            .iter_mut()
            .max_by_key(|c| c.key)
            .expect("full batch");
        let omitted = if candidate.key < last.key {
            core::mem::replace(last, candidate)
        } else {
            candidate
        };
        self.overflow = Some(
            self.overflow
                .map_or(omitted.key.edge, |e| e.min(omitted.key.edge)),
        );
    }
}

const fn diagnostic(e: Unavailable) -> &'static str {
    match e {
        Unavailable::NotCaptured => "not captured",
        Unavailable::WrongCpu => "wrong CPU",
        Unavailable::ByteBudget => "peek byte limit",
        Unavailable::DivisionByZero => "division by zero",
        Unavailable::Storage(top_core::PeekError::Unmapped) => "unmapped",
        Unavailable::Storage(top_core::PeekError::DevicePort) => "device port",
        Unavailable::Storage(top_core::PeekError::PartiallyDriven) => "partially driven",
        Unavailable::Storage(top_core::PeekError::UnsupportedSpace) => "unsupported space",
    }
}

pub struct RuleObserver<'a, O> {
    base: &'a mut O,
    book: RefCell<&'a mut ConditionalRules>,
    registers: Option<RegisterSample>,
}
impl<'a, O> RuleObserver<'a, O> {
    #[must_use]
    pub fn new(base: &'a mut O, book: &'a mut ConditionalRules) -> Self {
        Self {
            base,
            book: book.into(),
            registers: None,
        }
    }
}
pub struct Mark<M>(M, History, Option<RegisterSample>);
impl<O: Rewind> Rewind for RuleObserver<'_, O> {
    type Mark = Mark<O::Mark>;
    fn mark(&mut self) -> Self::Mark {
        Mark(
            self.base.mark(),
            self.book.get_mut().history.clone(),
            self.registers,
        )
    }
    fn rewind(&mut self, m: &Self::Mark) {
        self.base.rewind(&m.0);
        let h = &mut self.book.get_mut().history;
        h.status.clone_from(&m.1.status);
        h.log.clone_from(&m.1.log);
        h.candidates.clone_from(&m.1.candidates);
        h.overflow = m.1.overflow;
        h.correlations = m.1.correlations;
        h.starts = m.1.starts;
        h.handlers = m.1.handlers;
        self.registers = m.2;
    }
}
impl<O: Observer<Reason = Matches>> Observer for RuleObserver<'_, O> {
    type Reason = Matches;
    const ENABLED: bool = true;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;
    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, bank: u16) {
        self.base.md_stack(master, event, bank);
    }
    const MD_RAM_WRITES: bool = O::MD_RAM_WRITES;
    fn md_ram_write(&mut self, write: top_core::MdRamWrite) {
        self.base.md_ram_write(write);
    }
    const BUS_PROBES: u8 = O::BUS_PROBES;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const VDP_DMA_FIFO: bool = O::VDP_DMA_FIFO;
    fn wants_vdp_fifo(&self) -> bool {
        self.base.wants_vdp_fifo()
    }
    const VDP_RASTER: bool = O::VDP_RASTER;
    fn wants_vdp_raster(&self) -> bool {
        self.base.wants_vdp_raster()
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.base.md_vdp_raster(event);
    }
    const BUS_IRQ_TELEMETRY: bool = O::BUS_IRQ_TELEMETRY;
    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.base.md_vdp_fifo(event);
    }
    fn wants_bus_irq(&self) -> bool {
        self.base.wants_bus_irq()
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        self.base.md_bus_irq(event);
    }
    const MD_EVENTS: bool = true;
    const MD_BYTES: bool = O::MD_BYTES;
    const RULE_EVENTS: bool = true;
    fn md_instruction(&self, master: u8, start: InstructionStart) {
        self.book.borrow_mut().history.starts[usize::from(master)] = Some(start);
        self.base.md_instruction(master, start);
    }
    fn md_bytes(&self, master: u8, addr: u32, bytes: &[u8]) {
        self.base.md_bytes(master, addr, bytes);
    }
    fn md_announced_handler(&self, fact: &ObservationFact) {
        self.book.borrow_mut().fact(fact, None);
    }
    fn md_fact(&self, fact: ObservationFact) {
        let regs = matches!(
            fact.context.detail,
            Detail::Data { .. }
                | Detail::Control { .. }
                | Detail::Ym { .. }
                | Detail::Psg { .. }
                | Detail::Acknowledge { .. }
        )
        .then_some(self.registers.as_ref())
        .flatten();
        self.book.borrow_mut().fact(&fact, regs);
        self.base.md_fact(fact);
    }
    fn md_finish(
        &mut self,
        from: Time,
        until: Time,
        stop: impl FnMut(u16, Time, u64, u16, Matches),
    ) -> Time {
        self.book.get_mut().finish(from, until, stop)
    }
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.book.borrow().rules.values().any(|r| {
            r.trigger == RuleTrigger::Pc(pc & 0x00ff_ffff)
                && r.source == cpu_source(master)
                && r.expr.is_some()
        })
    }
    fn md_registers(&mut self, regs: Option<RegisterSample>) {
        self.registers = regs;
    }
    fn event(&mut self, m: u8, e: &Event) {
        self.base.event(m, e);
    }
    fn apply(&mut self, r: u16, e: &Apply) {
        self.base.apply(r, e);
    }
    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Matches> {
        let book = self.book.get_mut();
        if let ProbeEvent::InsnEnd { master, .. }
        | ProbeEvent::Accept {
            master,
            kind: InputKind::Interrupt | InputKind::Reset,
            ..
        } = *event
            && let Some(start) = book.history.starts.get_mut(usize::from(master))
        {
            *start = None;
        }
        let result = self.base.probe(event, resumed);
        let ProbeEvent::Insn { master, at, .. } = *event else {
            return result;
        };
        let Some(source) = cpu_source(master) else {
            return result;
        };
        let Flow::Stop(mut hits) = result else {
            return result;
        };
        let mut fact = ObservationFact::new(
            "",
            0,
            source,
            source,
            Time::md(at),
            Cause::Device,
            Detail::Unavailable,
        );
        fact.phase = Phase::Boundary;
        fact.stage = Stage::CpuDecision;
        fact.receiver = None;
        fact.context.start = book.history.starts[usize::from(master)];
        book.history.correlations.apply(&mut fact);
        hits.retain_mut(|hit| {
            let Some(rule) = book.rules.get(&hit.rule_id) else {
                return true;
            };
            if book.history.status[&hit.rule_id].disabled {
                return false;
            }
            let result = rule.evaluate(&fact, book.field, self.registers.as_ref());
            hit.reason = MdDebugReason::ConditionalPc(result.err());
            result != Ok(false)
        });
        if hits.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(hits)
        }
    }
}

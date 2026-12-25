// SPDX-License-Identifier: MPL-2.0
//! Rule validation and matching at synchronous SALLY probes, for the Atari 5200
//! and the Atari XEGS. The boards differ in what a condition can name.

use alloc::{
    collections::{BTreeMap, VecDeque},
    vec::Vec,
};
use top_core::{
    CycleKind, ProbeEvent, RuleMatch, Time,
    a5200::debug_bus::{Context, Interrupt},
};
use top_host_api::{
    A5200_IRQ_POKEY, A5200_NMI, A5200_NMI_DLI, A5200_NMI_VBI, AccessFilter, AccessKind,
    AccessPhase, AccessSpace, DebugError, Rule, RuleAction, RuleHit, RuleHitCategory, RuleId,
    RuleOptions, RuleSelector, RuleStatus, RuleTrigger, StepUnit, StopDetail,
};
use top_probe::{
    a5200::A5200Symbols,
    expression::{
        Diagnostic, ParseError, Unavailable,
        a5200::{A5200Expression, ExpressionContext},
    },
};

use super::debug::{BUS, SALLY};

const MAX_HITS: usize = 128;

/// The condition language of one board.
pub(crate) trait Condition: Sized {
    fn compile(text: &str) -> Result<Self, Diagnostic<ParseError>>;
    fn evaluate(
        &self,
        sample: &Sample,
        bus: &Context<impl Fn(u16) -> u8>,
    ) -> Result<i64, Diagnostic<Unavailable>>;
}

/// The operands both boards share.
pub(crate) fn sally_context<'a>(
    sample: &Sample,
    bus: &'a Context<impl Fn(u16) -> u8>,
) -> ExpressionContext<'a> {
    ExpressionContext {
        registers: bus.registers,
        position: bus.position,
        peek: &bus.peek,
        tick: sample.at,
        address: sample.address.or(sample.pc),
        value: sample.value,
    }
}

impl Condition for A5200Expression {
    fn compile(text: &str) -> Result<Self, Diagnostic<ParseError>> {
        Self::compile(text)
    }

    fn evaluate(
        &self,
        sample: &Sample,
        bus: &Context<impl Fn(u16) -> u8>,
    ) -> Result<i64, Diagnostic<Unavailable>> {
        self.evaluate(sally_context(sample, bus))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Goal {
    Instruction,
    AtPc {
        pc: u16,
        stack: Option<u16>,
    },
    Out {
        stack: u8,
    },
    Wsync,
    Line,
    Beam {
        line: u16,
        clock: u16,
    },
    Timing(Time),
    /// The first instruction on another source line than the step's own.
    Source {
        line: (usize, u32),
    },
}

#[derive(Clone, Copy)]
pub(crate) struct PendingStep {
    pub id: RuleId,
    pub unit: StepUnit,
    pub goal: Goal,
    pub start: Time,
    pub fields: u8,
}

impl PendingStep {
    pub(crate) fn matches(
        self,
        sample: &Sample,
        ctx: &Context<impl Fn(u16) -> u8>,
        symbols: &A5200Symbols,
    ) -> bool {
        if sample.at < self.start.edge {
            return false;
        }
        match self.goal {
            Goal::Instruction => sample.retired || sample.interrupt.is_some(),
            Goal::AtPc { pc, stack } => {
                sample.at > self.start.edge
                    && sample.pc == Some(pc)
                    && stack.is_none_or(|sp| sp == ctx.registers[4])
            }
            Goal::Out { stack } => {
                let current = ctx.registers[4].to_le_bytes()[0];
                // An unwound stack may wrap through page one. While inside
                // a nested call or an IRQ handler its modular depth is negative.
                sample.retired && ctx.returning && (1..=127).contains(&current.wrapping_sub(stack))
            }
            Goal::Wsync => {
                sample.phase == AccessPhase::Post
                    && sample.access == Some(AccessKind::Write)
                    && sample
                        .address
                        .is_some_and(|address| address & 0xff0f == 0xd40a)
            }
            // Code with no line is not a new line to stop on.
            Goal::Source { line } => {
                sample.at > self.start.edge
                    && sample.pc.is_some_and(|pc| {
                        let (bank, image) = sample
                            .window
                            .map_or((0, None), |(bank, image)| (bank.into(), Some(image)));
                        symbols
                            .line_key(pc, bank, image)
                            .is_some_and(|now| now != line)
                    })
            }
            Goal::Line | Goal::Beam { .. } | Goal::Timing(_) => false,
        }
    }
}

/// An instruction a label or source-line breakpoint stops at.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct Code {
    pub address: u16,
    /// Payload offset of the byte: it must be the one mapped.
    pub image: Option<u32>,
    /// Without an offset, the bank that must be mapped, when one is asked for.
    pub bank: Option<u8>,
}

impl Code {
    fn matches(self, pc: u16, window: Option<(u8, u32)>) -> bool {
        match self.image {
            Some(image) => window.is_some_and(|(_, offset)| offset == image),
            None => {
                pc == self.address
                    && self
                        .bank
                        .is_none_or(|bank| window.is_some_and(|(mapped, _)| mapped == bank))
            }
        }
    }
}

enum Selector {
    Code(Vec<Code>),
    Pc(u16),
    Access(AccessFilter),
    Event(u16),
}

pub(crate) struct ArmedRule<C = A5200Expression> {
    pub original: Rule,
    selector: Selector,
    options: RuleOptions,
    condition: Option<C>,
}

impl<C: Condition> ArmedRule<C> {
    /// A rule bound to code a symbol table named.
    pub(crate) fn at(original: Rule, code: Vec<Code>) -> Result<Self, DebugError> {
        if original.source != SALLY || code.is_empty() {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Self {
            original,
            selector: Selector::Code(code),
            options: RuleOptions::default(),
            condition: None,
        })
    }

    pub(crate) fn new(original: Rule) -> Result<Self, DebugError> {
        if original.source != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        let pc = |pc| {
            u16::try_from(pc)
                .map(Selector::Pc)
                .map_err(|_| DebugError::InvalidTarget)
        };
        let (selector, options) = match &original.selector {
            RuleSelector::Instruction { pc: address } => (pc(*address)?, RuleOptions::default()),
            RuleSelector::Conditional { trigger, options } => {
                let selector = match *trigger {
                    RuleTrigger::Pc(address) => pc(address)?,
                    RuleTrigger::Event { kind, claim: None }
                        if (A5200_NMI_DLI..=A5200_NMI).contains(&kind) =>
                    {
                        Selector::Event(kind)
                    }
                    RuleTrigger::Event { .. } => return Err(DebugError::Unsupported),
                };
                (selector, options.clone())
            }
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
                Selector::Access(AccessFilter {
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
                (Selector::Access(access.clone()), options.clone())
            }
            _ => return Err(DebugError::Unsupported),
        };
        if let Selector::Access(filter) = &selector {
            if filter.space != AccessSpace::Architectural(BUS)
                || filter.lanes > 1
                || filter.status.is_some()
            {
                return Err(DebugError::Unsupported);
            }
            if filter.addresses.is_empty()
                || *filter.addresses.end() > 0xffff
                || filter.value.is_some_and(|value| value > 0xff)
                || (filter.phase == AccessPhase::Pre || filter.kind == AccessKind::Execute)
                    && filter.value.is_some()
            {
                return Err(DebugError::InvalidTarget);
            }
        }
        let condition = options
            .condition
            .as_deref()
            .map(C::compile)
            .transpose()
            .map_err(|error| DebugError::InvalidCondition {
                offset: error.offset,
            })?;
        Ok(Self {
            original,
            selector,
            options,
            condition,
        })
    }

    /// Whether a symbol table gave the addresses.
    pub(crate) const fn uses_symbols(&self) -> bool {
        matches!(self.selector, Selector::Code(_))
    }

    pub(crate) const fn action(&self) -> RuleAction {
        self.options.action
    }
    pub(crate) const fn once(&self) -> bool {
        self.options.once
    }
    pub(crate) fn acts_on(&self, matches: u64) -> bool {
        self.options
            .every
            .is_none_or(|n| matches % u64::from(n.get()) == 0)
    }

    pub(crate) fn matches(&self, sample: &Sample) -> Option<StopDetail> {
        match &self.selector {
            Selector::Code(code) => {
                let pc = sample.pc?;
                code.iter()
                    .any(|code| code.matches(pc, sample.window))
                    .then_some(StopDetail::Instruction { pc: u32::from(pc) })
            }
            Selector::Pc(pc) if sample.pc == Some(*pc) => {
                Some(StopDetail::Instruction { pc: u32::from(*pc) })
            }
            Selector::Access(filter) => {
                let (address, lanes) = if filter.kind == AccessKind::Execute {
                    (u64::from(sample.pc?), 0)
                } else {
                    if sample.access != Some(filter.kind) || sample.phase != filter.phase {
                        return None;
                    }
                    (u64::from(sample.address?), 1)
                };
                let value = sample.value.map(u64::from);
                if !filter.addresses.contains(&address)
                    || filter.value.is_some_and(|want| value != Some(want))
                {
                    return None;
                }
                Some(StopDetail::Access {
                    space: filter.space,
                    address,
                    kind: filter.kind,
                    lanes,
                    phase: filter.phase,
                    value,
                    status: None,
                })
            }
            Selector::Event(want) => {
                let (kind, claim) = match sample.interrupt? {
                    Interrupt::Dli => (A5200_NMI_DLI, "DLI NMI"),
                    Interrupt::Vbi => (A5200_NMI_VBI, "VBI NMI"),
                    Interrupt::Nmi => (A5200_NMI, "ANTIC NMI"),
                    Interrupt::Pokey => (A5200_IRQ_POKEY, "POKEY IRQ"),
                };
                (*want == kind || *want == A5200_NMI && kind != A5200_IRQ_POKEY)
                    .then_some(StopDetail::Event { kind, claim })
            }
            Selector::Pc(_) => None,
        }
    }

    pub(crate) fn evaluate(
        &self,
        sample: &Sample,
        bus: &Context<impl Fn(u16) -> u8>,
    ) -> Result<bool, Diagnostic<Unavailable>> {
        self.condition.as_ref().map_or(Ok(true), |condition| {
            condition.evaluate(sample, bus).map(|value| value != 0)
        })
    }
}

/// Evaluate every armed rule at one sample. Keeps the counts and hits, and
/// adds the rules that stop to `stops`.
#[allow(clippy::type_complexity)]
pub(crate) fn match_rules<C: Condition>(
    (rules, statuses, hits): (
        &BTreeMap<RuleId, ArmedRule<C>>,
        &mut BTreeMap<RuleId, RuleStatus>,
        &mut VecDeque<RuleHit>,
    ),
    sample: &Sample,
    ctx: &Context<impl Fn(u16) -> u8>,
    waived: &[u64],
    stops: &mut Vec<RuleMatch<StopDetail>>,
) {
    for (&id, rule) in rules {
        if waived.contains(&id) {
            continue;
        }
        let Some(detail) = rule.matches(sample) else {
            continue;
        };
        let status = statuses.entry(id).or_default();
        if status.disabled {
            continue;
        }
        let action = match rule.evaluate(sample, ctx) {
            Ok(false) => continue,
            Ok(true) => {
                status.matches = status.matches.saturating_add(1);
                if !rule.acts_on(status.matches) {
                    continue;
                }
                match rule.action() {
                    RuleAction::Stop => RuleHitCategory::Stop,
                    RuleAction::Mark => RuleHitCategory::Mark,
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
        record(status, hits, hit, rule.once());
        if action == RuleHitCategory::Stop {
            stops.push(RuleMatch {
                rule_id: id,
                reason: detail,
            });
        }
    }
}

pub(crate) fn record(
    status: &mut RuleStatus,
    hits: &mut VecDeque<RuleHit>,
    hit: RuleHit,
    once: bool,
) {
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

/// Frontier probes are evaluated on a disposable cut. Commit their stop
/// action here, and let the one-use receipt suppress it on the next run.
#[allow(clippy::type_complexity)]
pub(crate) fn commit_pending<C: Condition>(
    (rules, statuses, hits): (
        &BTreeMap<RuleId, ArmedRule<C>>,
        &mut BTreeMap<RuleId, RuleStatus>,
        &mut VecDeque<RuleHit>,
    ),
    id: RuleId,
    at: Time,
    occurrence: u64,
) {
    if let Some(rule) = rules.get(&id) {
        let status = statuses.entry(id).or_default();
        status.matches = status.matches.saturating_add(1);
        record(
            status,
            hits,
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

pub(crate) struct Sample {
    pub at: u64,
    pub retired: bool,
    pub pc: Option<u16>,
    pub address: Option<u16>,
    pub phase: AccessPhase,
    pub value: Option<u8>,
    pub access: Option<AccessKind>,
    pub interrupt: Option<Interrupt>,
    /// Bank and payload offset mapped at `pc`.
    pub window: Option<(u8, u32)>,
}

impl Sample {
    pub(crate) fn new(
        event: &ProbeEvent,
        interrupt: Option<Interrupt>,
        window: Option<(u8, u32)>,
    ) -> Option<Self> {
        let (at, pc, bus, value, phase) = match *event {
            ProbeEvent::Insn { pc, at, .. } => (at, Some(pc), None, None, AccessPhase::Pre),
            ProbeEvent::InsnEnd { at, .. } | ProbeEvent::HandlerEntry { at, .. } => {
                (at, None, None, None, AccessPhase::Post)
            }
            ProbeEvent::Before { at, addr, kind, .. } => {
                (at, None, Some((addr, kind)), None, AccessPhase::Pre)
            }
            ProbeEvent::After {
                at,
                addr,
                kind,
                data,
                ..
            } => (
                at,
                None,
                Some((addr, kind)),
                u8::try_from(data).ok(),
                AccessPhase::Post,
            ),
            _ => return None,
        };
        let (address, access) = bus.map_or((None, None), |(address, kind)| {
            (
                u16::try_from(address).ok(),
                Some(match kind {
                    CycleKind::Fetch => AccessKind::Execute,
                    CycleKind::Write => AccessKind::Write,
                    _ => AccessKind::Read,
                }),
            )
        });
        Some(Self {
            at,
            retired: matches!(event, ProbeEvent::InsnEnd { .. }),
            pc: pc.and_then(|pc| u16::try_from(pc).ok()),
            address,
            phase,
            value,
            access,
            interrupt,
            window,
        })
    }
}

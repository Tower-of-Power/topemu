// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx 65SC02 CPU debugger engine (`#415`, ADR-0013, ADR-0027 §12.2).
//!
//! Coordinates conditional and unconditional exec/read/write breakpoints through
//! `top_probe::expression::lynx`, hit counters (`every`, `once`, `Mark`, and
//! `Unavailable` auto-disable), exact Timer 0 scanline-horizon prediction,
//! Mikey Timer `N` IRQ matching (`N` in `0..=7`), and Suzy completion stops on
//! top of the single concrete non-generic [`crate::LynxSharedObserver`].

use alloc::{
    collections::{BTreeMap, VecDeque},
    string::String,
    vec::Vec,
};
use core::{num::NonZeroU32, ops::RangeInclusive};

use top_core::{
    StopRequest, System, Time,
    lynx::{Lynx, LynxDebugExt, LynxExt, LynxMappedTarget, LynxRunExt, MikeyDebugView},
};
use top_host_api::{
    ANY_EVENT_SOURCE, AccessKind, AccessPhase, AccessSpace, AddressSpace, DebugError, DebugStop,
    Location, Rule, RuleAction, RuleHit, RuleHitCategory, RuleId, RuleOptions, RuleSelector,
    RuleStatus, RuleTrigger, SourceId, StopDetail, lynx as api,
};
use top_probe::{
    expression::{
        Unavailable,
        lynx::{LynxExpression, LynxExpressionContext},
    },
    listing::Cpu,
    m65sc02::{Profile, instruction_len},
    symbols::Symbols,
};

use super::{
    STEP_FIELDS,
    lynx::{LynxSharedObserver, StepGoal},
};

/// `StopDetail::Event::kind` reported when a "run until Suzy is done" step lands.
/// Lives in the `StopDetail::Event` kind namespace, disjoint from `LYNX_APPLY_SUZY_DONE`.
pub const LYNX_EVENT_SUZY_DONE: u16 = 0x4c03;
/// `StopDetail::Event::claim` reported when a "run until Suzy is done" step lands.
pub const LYNX_CLAIM_SUZY_DONE: &str = "lynx.suzy.done";

/// Internal observer sentinel rule ID used to re-predict `StepUnit::Line` when
/// the guest writes any Mikey Timer 0 register (`$FD00..=$FD03`).
pub(crate) const INTERNAL_TIMER0_RETIME_ID: RuleId = RuleId::MAX;

const HIT_LOG: usize = 128;

/// Shared Mikey prescaler tap phases (`crates/top-mikey/src/mikey.rs`).
const MIKEY_PRESCALER_TAPS: [u16; 7] = [1, 17, 56, 120, 120, 376, 897];

/// High-level Atari Lynx CPU/bus breakpoint or watchpoint specification
/// supporting optional `top-probe` conditional expressions across exec, read,
/// and write rules.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxCpuRule {
    pub source: SourceId,
    pub space: AddressSpace,
    pub kind: AccessKind,
    pub phase: AccessPhase,
    pub addresses: RangeInclusive<u16>,
    pub value: Option<u8>,
    pub options: RuleOptions,
}

impl LynxCpuRule {
    /// Unconditional execution breakpoint at a single 16-bit 65SC02 PC.
    #[must_use]
    pub const fn exec(pc: u16) -> Self {
        Self::exec_range(pc..=pc)
    }

    /// Execution breakpoint over an inclusive 16-bit PC range.
    #[must_use]
    pub const fn exec_range(addresses: RangeInclusive<u16>) -> Self {
        Self {
            source: api::CPU,
            space: api::BUS,
            kind: AccessKind::Execute,
            phase: AccessPhase::Post,
            addresses,
            value: None,
            options: RuleOptions {
                condition: None,
                action: RuleAction::Stop,
                every: None,
                once: false,
            },
        }
    }

    /// Data-read watchpoint over an inclusive address range (`Post` phase by default).
    #[must_use]
    pub const fn read(addresses: RangeInclusive<u16>) -> Self {
        Self {
            source: api::CPU,
            space: api::BUS,
            kind: AccessKind::Read,
            phase: AccessPhase::Post,
            addresses,
            value: None,
            options: RuleOptions {
                condition: None,
                action: RuleAction::Stop,
                every: None,
                once: false,
            },
        }
    }

    /// Data-read watchpoint at a single address.
    #[must_use]
    pub const fn read_at(address: u16) -> Self {
        Self::read(address..=address)
    }

    /// Data-write watchpoint over an inclusive address range (`Post` phase by default).
    #[must_use]
    pub const fn write(addresses: RangeInclusive<u16>) -> Self {
        Self {
            source: api::CPU,
            space: api::BUS,
            kind: AccessKind::Write,
            phase: AccessPhase::Post,
            addresses,
            value: None,
            options: RuleOptions {
                condition: None,
                action: RuleAction::Stop,
                every: None,
                once: false,
            },
        }
    }

    /// Data-write watchpoint at a single address.
    #[must_use]
    pub const fn write_at(address: u16) -> Self {
        Self::write(address..=address)
    }

    /// Restrict or widen the watched bus initiator (`api::CPU`, `api::SUZY`, or `ANY_EVENT_SOURCE`).
    #[must_use]
    pub const fn with_source(mut self, source: SourceId) -> Self {
        self.source = source;
        self
    }

    /// Select the address space (`api::BUS`, `api::DRAM`, `api::MIKEY_REGS`, or `api::SUZY_REGS`).
    #[must_use]
    pub const fn with_space(mut self, space: AddressSpace) -> Self {
        self.space = space;
        self
    }

    /// Select `Pre` (before bus effect) or `Post` (after bus effect, capturing transferred byte).
    #[must_use]
    pub const fn with_phase(mut self, phase: AccessPhase) -> Self {
        self.phase = phase;
        self
    }

    /// Match only transfers carrying `value` (`Post` read/write watchpoints).
    #[must_use]
    pub const fn with_value(mut self, value: u8) -> Self {
        self.value = Some(value);
        self
    }

    /// Attach a `top-probe` conditional expression evaluated side-effect-free at the cut.
    #[must_use]
    pub fn with_condition(mut self, condition: impl Into<String>) -> Self {
        self.options.condition = Some(condition.into());
        self
    }

    /// Disable the rule automatically after its first true action.
    #[must_use]
    pub const fn with_once(mut self, once: bool) -> Self {
        self.options.once = once;
        self
    }

    /// Act only on every `every`-th true match.
    #[must_use]
    pub const fn with_every(mut self, every: NonZeroU32) -> Self {
        self.options.every = Some(every);
        self
    }

    /// Choose `RuleAction::Stop` or non-stopping `RuleAction::Mark`.
    #[must_use]
    pub const fn with_action(mut self, action: RuleAction) -> Self {
        self.options.action = action;
        self
    }
}

/// Session-side compiled metadata for one installed Lynx rule.
pub(crate) struct RuleEntry {
    pub(crate) host_rule: Rule,
    pub(crate) space_filter: Option<AddressSpace>,
    pub(crate) condition: Option<LynxExpression>,
    pub(crate) options: RuleOptions,
    pub(crate) status: RuleStatus,
}

/// Outcome of projecting raw core stops through `LynxCpuDebugger`.
pub(crate) struct ProjectedStops {
    pub(crate) stops: Vec<DebugStop>,
    pub(crate) disable_rules: Vec<RuleId>,
}

enum RuleEval {
    Skip,
    Disable,
    Stop { disable: bool },
}

/// Per-session 65SC02 rule metadata, compiled conditions, hit log, and step budget,
/// owned directly inside [`LynxSharedObserver`] so `LynxSession` keeps one concrete observer.
#[derive(Default)]
pub(crate) struct LynxCpuDebugger {
    rules: BTreeMap<RuleId, RuleEntry>,
    hits: VecDeque<RuleHit>,
    step_fields_remaining: u8,
}

impl LynxCpuDebugger {
    /// Validate and compile a standard `top_host_api::Rule`.
    ///
    /// # Errors
    /// Rejects unsupported selectors/spaces, out-of-range addresses, or invalid expressions.
    pub(crate) fn compile_host_rule(
        rule: &Rule,
        symbols: &Symbols,
    ) -> Result<(RuleEntry, Option<Vec<u16>>), DebugError> {
        if !matches!(
            rule.source,
            api::CPU | api::SUZY | api::MIKEY | ANY_EVENT_SOURCE
        ) {
            return Err(DebugError::InvalidTarget);
        }
        match &rule.selector {
            RuleSelector::Instruction { pc } => {
                if rule.source != api::CPU || *pc > 0xffff {
                    return Err(DebugError::InvalidTarget);
                }
                Ok((
                    RuleEntry {
                        host_rule: rule.clone(),
                        space_filter: None,
                        condition: None,
                        options: RuleOptions::default(),
                        status: RuleStatus::default(),
                    },
                    None,
                ))
            }
            RuleSelector::Conditional { trigger, options } => {
                if rule.source != api::CPU {
                    return Err(DebugError::InvalidTarget);
                }
                match trigger {
                    RuleTrigger::Pc(pc) if *pc <= 0xffff => {}
                    _ => return Err(DebugError::InvalidTarget),
                }
                let condition = compile_condition(options.condition.as_deref(), symbols)?;
                Ok((
                    RuleEntry {
                        host_rule: rule.clone(),
                        space_filter: None,
                        condition,
                        options: options.clone(),
                        status: RuleStatus::default(),
                    },
                    None,
                ))
            }
            RuleSelector::Access { .. } => Ok((compile_host_access_rule(rule)?, None)),
            RuleSelector::ConditionalAccess { .. } | RuleSelector::GbaWatch(_) => {
                Err(DebugError::Unsupported)
            }
            RuleSelector::Field { .. } => {
                if rule.source != api::MIKEY {
                    return Err(DebugError::InvalidTarget);
                }
                Ok((
                    RuleEntry {
                        host_rule: rule.clone(),
                        space_filter: None,
                        condition: None,
                        options: RuleOptions::default(),
                        status: RuleStatus::default(),
                    },
                    None,
                ))
            }
            RuleSelector::SourceLine { file, line, .. } => {
                compile_source_line_rule(rule.source, file, *line, symbols)
            }
        }
    }

    /// Validate and compile a [`LynxCpuRule`] into its observer `Rule` and compiled metadata.
    ///
    /// # Errors
    /// Rejects invalid spaces, sources, address ranges, value filters, or condition syntax.
    pub(crate) fn compile_cpu_rule(
        spec: LynxCpuRule,
        symbols: &Symbols,
    ) -> Result<(Rule, RuleEntry), DebugError> {
        if !matches!(
            spec.source,
            api::CPU | api::SUZY | api::MIKEY | ANY_EVENT_SOURCE
        ) {
            return Err(DebugError::InvalidTarget);
        }
        if spec.addresses.is_empty() {
            return Err(DebugError::InvalidTarget);
        }
        let max_addr = match spec.space {
            api::BUS | api::DRAM => 0xffff,
            api::MIKEY_REGS | api::SUZY_REGS => 0xff,
            _ => return Err(DebugError::Unsupported),
        };
        if *spec.addresses.end() > max_addr {
            return Err(DebugError::InvalidTarget);
        }
        if spec.kind == AccessKind::Execute {
            if spec.source != api::CPU || spec.space != api::BUS || spec.value.is_some() {
                return Err(DebugError::InvalidTarget);
            }
        } else if spec.phase == AccessPhase::Pre && spec.value.is_some() {
            return Err(DebugError::InvalidTarget);
        }
        let condition = compile_condition(spec.options.condition.as_deref(), symbols)?;
        let start = *spec.addresses.start();
        let end = *spec.addresses.end();
        let selector = match spec.kind {
            AccessKind::Execute if start == end && spec.options.condition.is_some() => {
                RuleSelector::Conditional {
                    trigger: RuleTrigger::Pc(u32::from(start)),
                    options: spec.options.clone(),
                }
            }
            AccessKind::Execute if start == end => RuleSelector::Instruction {
                pc: u32::from(start),
            },
            AccessKind::Execute => RuleSelector::Access {
                space: AccessSpace::Architectural(api::BUS),
                addresses: u64::from(start)..=u64::from(end),
                kind: AccessKind::Execute,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: spec.options.action,
            },
            AccessKind::Read | AccessKind::Write => RuleSelector::Access {
                space: AccessSpace::Architectural(spec.space),
                addresses: u64::from(start)..=u64::from(end),
                kind: spec.kind,
                lanes: 1,
                phase: spec.phase,
                value: spec.value.map(u64::from),
                status: None,
                action: spec.options.action,
            },
        };
        let host_rule = Rule {
            source: spec.source,
            selector,
        };
        let entry = RuleEntry {
            host_rule: host_rule.clone(),
            space_filter: (spec.kind != AccessKind::Execute).then_some(spec.space),
            condition,
            options: spec.options,
            status: RuleStatus::default(),
        };
        Ok((host_rule, entry))
    }

    pub(crate) fn insert_rule(&mut self, id: RuleId, entry: RuleEntry) {
        self.rules.insert(id, entry);
    }

    pub(crate) fn remove_rule(&mut self, id: RuleId) -> bool {
        self.rules.remove(&id).is_some()
    }

    #[must_use]
    pub(crate) fn contains_rule(&self, id: RuleId) -> bool {
        self.rules.contains_key(&id)
    }

    #[must_use]
    pub(crate) fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.rules
            .iter()
            .map(|(&id, entry)| (id, entry.host_rule.clone()))
            .collect()
    }

    #[must_use]
    pub(crate) fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.rules.get(&id).map(|entry| entry.status)
    }

    #[must_use]
    pub(crate) fn rule_hits(&self) -> Vec<RuleHit> {
        self.hits.iter().copied().collect()
    }

    pub(crate) const fn arm_step_limit(&mut self, bounded: bool) {
        self.step_fields_remaining = if bounded { STEP_FIELDS } else { 0 };
    }

    pub(crate) const fn clear_step_limit(&mut self) {
        self.step_fields_remaining = 0;
    }

    /// Decrement the navigation field budget on field completion. Returns `true`
    /// when a bounded step exhausts its `STEP_FIELDS` budget.
    pub(crate) const fn tick_step_limit(&mut self) -> bool {
        if self.step_fields_remaining == 0 {
            return false;
        }
        self.step_fields_remaining -= 1;
        self.step_fields_remaining == 0
    }

    /// Reset transient status/hits on timeline change (load/rewind/reset) and
    /// return every rule so previously auto-disabled rules re-arm cleanly.
    pub(crate) fn on_timeline_change(&mut self) -> Vec<(RuleId, Rule)> {
        self.hits.clear();
        self.step_fields_remaining = 0;
        let mut restored = Vec::with_capacity(self.rules.len());
        for (&id, entry) in &mut self.rules {
            entry.status = RuleStatus::default();
            restored.push((id, entry.host_rule.clone()));
        }
        restored
    }

    fn space_filter(&self, id: RuleId) -> Option<AddressSpace> {
        self.rules.get(&id).and_then(|entry| entry.space_filter)
    }

    fn evaluate_hit(
        &mut self,
        system: &System<Lynx>,
        rule_id: RuleId,
        source: SourceId,
        at: Time,
        access: Option<(u16, Option<u8>)>,
    ) -> RuleEval {
        let Some(entry) = self.rules.get_mut(&rule_id) else {
            return RuleEval::Skip;
        };
        if entry.status.disabled {
            return RuleEval::Skip;
        }
        let source_u16 = u16::try_from(source.0).unwrap_or(0);
        if let Some(expr) = &entry.condition {
            match LynxExpressionContext::evaluate_system(expr, system, access) {
                Ok(0) => return RuleEval::Skip,
                Ok(_) => {}
                Err(diag) => {
                    entry.status.disabled = true;
                    entry.status.unavailable = entry.status.unavailable.saturating_add(1);
                    let record = RuleHit {
                        rule_id,
                        source: source_u16,
                        at,
                        occurrence: entry.status.unavailable,
                        category: RuleHitCategory::Unavailable {
                            offset: diag.offset,
                            reason: unavailable_reason(diag.reason),
                        },
                    };
                    entry.status.last = Some(record);
                    push_hit(&mut self.hits, record);
                    return RuleEval::Disable;
                }
            }
        }
        entry.status.matches = entry.status.matches.saturating_add(1);
        if let Some(every) = entry.options.every
            && entry.status.matches % u64::from(every.get()) != 0
        {
            return RuleEval::Skip;
        }
        entry.status.actions = entry.status.actions.saturating_add(1);
        let category = match entry.options.action {
            RuleAction::Stop => RuleHitCategory::Stop,
            RuleAction::Mark => RuleHitCategory::Mark,
        };
        let record = RuleHit {
            rule_id,
            source: source_u16,
            at,
            occurrence: entry.status.matches,
            category,
        };
        entry.status.last = Some(record);
        let disable = entry.options.once;
        let action = entry.options.action;
        if disable {
            entry.status.disabled = true;
        }
        push_hit(&mut self.hits, record);
        if action == RuleAction::Mark {
            if disable {
                RuleEval::Disable
            } else {
                RuleEval::Skip
            }
        } else {
            RuleEval::Stop { disable }
        }
    }
}

fn compile_source_line_rule(
    source: SourceId,
    file: &str,
    line: u32,
    symbols: &Symbols,
) -> Result<(RuleEntry, Option<Vec<u16>>), DebugError> {
    if source != api::CPU || line == 0 {
        return Err(DebugError::InvalidTarget);
    }
    let table = symbols.source_lines_for(Cpu::M65sc02);
    let path = table.resolve_file(file).ok_or(DebugError::InvalidTarget)?;
    let (actual, ranges) = table
        .code_at_or_after(path, line)
        .ok_or(DebugError::InvalidTarget)?;
    let pcs: Vec<u16> = ranges
        .iter()
        .filter_map(|range| u16::try_from(range.start).ok())
        .collect();
    if pcs.is_empty() {
        return Err(DebugError::InvalidTarget);
    }
    let host_rule = Rule {
        source,
        selector: RuleSelector::SourceLine {
            file: String::from(path),
            line,
            bound_line: Some(actual),
        },
    };
    Ok((
        RuleEntry {
            host_rule,
            space_filter: None,
            condition: None,
            options: RuleOptions::default(),
            status: RuleStatus::default(),
        },
        Some(pcs),
    ))
}

fn compile_host_access_rule(rule: &Rule) -> Result<RuleEntry, DebugError> {
    let RuleSelector::Access {
        space,
        addresses,
        kind,
        lanes,
        phase,
        value,
        status,
        action,
    } = &rule.selector
    else {
        return Err(DebugError::Unsupported);
    };
    if addresses.is_empty() || status.is_some() || value.is_some_and(|v| v > 0xff) {
        return Err(DebugError::InvalidTarget);
    }
    let arch_space = match space {
        AccessSpace::Architectural(
            s @ (api::BUS | api::DRAM | api::MIKEY_REGS | api::SUZY_REGS),
        ) => *s,
        _ => return Err(DebugError::Unsupported),
    };
    let max_addr = match arch_space {
        api::MIKEY_REGS | api::SUZY_REGS => 0xff,
        _ => 0xffff,
    };
    if *addresses.end() > max_addr {
        return Err(DebugError::InvalidTarget);
    }
    if *kind == AccessKind::Execute {
        if rule.source != api::CPU || arch_space != api::BUS || *lanes != 0 || value.is_some() {
            return Err(DebugError::InvalidTarget);
        }
    } else if *lanes > 1 || (*phase == AccessPhase::Pre && value.is_some()) {
        return Err(DebugError::InvalidTarget);
    }
    Ok(RuleEntry {
        host_rule: rule.clone(),
        space_filter: Some(arch_space),
        condition: None,
        options: RuleOptions {
            condition: None,
            action: *action,
            every: None,
            once: false,
        },
        status: RuleStatus::default(),
    })
}

fn compile_condition(
    source: Option<&str>,
    symbols: &Symbols,
) -> Result<Option<LynxExpression>, DebugError> {
    source
        .map(|text| LynxExpression::compile_with_symbols(text, Some(symbols)))
        .transpose()
        .map_err(|diag| DebugError::InvalidCondition {
            offset: diag.offset,
        })
}

fn push_hit(hits: &mut VecDeque<RuleHit>, record: RuleHit) {
    if hits.len() >= HIT_LOG {
        let _ = hits.pop_front();
    }
    hits.push_back(record);
}

const fn unavailable_reason(reason: Unavailable) -> &'static str {
    match reason {
        Unavailable::NotCaptured => "operand not captured",
        Unavailable::WrongCpu => "wrong cpu",
        Unavailable::Storage(_) => "unmapped address",
        Unavailable::ByteBudget => "peek byte budget exceeded",
        Unavailable::DivisionByZero => "division by zero",
    }
}

/// Predict the exact exclusive master-tick cut immediately after Mikey Timer 0's
/// next terminal borrow (which invokes `Lcd::on_line_start` in Phase 3), assuming
/// no intervening Timer 0 register write.
#[must_use]
pub(crate) fn predict_next_line_edge(system: &System<Lynx>) -> Option<Time> {
    let mikey = system.lynx_mikey_debug();
    if mikey.sysctl & 2 == 0 {
        return None;
    }
    let t0 = mikey.timers[0];
    let selector = t0.control & 7;
    let count_enabled = t0.control & 0x08 != 0;
    let reload_enabled = t0.control & 0x10 != 0;
    let reset_done = t0.control & 0x40 != 0;
    let timer_done = t0.status & 0x08 != 0;
    if !count_enabled || selector == 7 || (!reload_enabled && !reset_done && timer_done) {
        return None;
    }
    let period = 16u64 << selector;
    let mask = period - 1;
    let tap = u64::from(MIKEY_PRESCALER_TAPS[usize::from(selector)]);
    let phase = u64::from(mikey.prescaler_phase);
    let delta = tap.wrapping_sub(phase) & mask;
    let first_clock = if delta == 0 { period } else { delta };
    let total = first_clock.checked_add(u64::from(t0.count).checked_mul(period)?)?;
    let edge = system.cut().edge.checked_add(total)?;
    Some(Time::lynx(edge))
}

/// True when Mikey IRQ source `timer` (`0..=7`) is currently both pending and enabled.
///
/// Timer `4` clocks the `ComLynx` UART, whose IRQ occupies bit 4 of `INTSET`/`INTRST`
/// and is enabled by `SERCTL.7` (`TXINTEN`) or `SERCTL.6` (`RXINTEN`).
#[must_use]
pub(crate) const fn timer_irq_active(mikey: &MikeyDebugView, timer: u8) -> bool {
    if timer > 7 {
        return false;
    }
    let bit = 1u8 << timer;
    let pending = (mikey.irq_pending & bit) != 0;
    let enabled = if timer == 4 {
        (mikey.uart.control & 0xc0) != 0
    } else {
        (mikey.irq_mask & bit) != 0
    };
    pending && enabled
}

/// Verify whether a bus access at `bus_addr` by `master` belongs to `space`
/// under live `MAPCTL` decoding.
#[must_use]
pub(crate) fn space_matches(
    system: &System<Lynx>,
    space: AddressSpace,
    master: u8,
    bus_addr: u16,
    kind: AccessKind,
) -> bool {
    match space {
        api::BUS => true,
        api::DRAM => {
            master == 1
                || system.lynx_decode_address(bus_addr) == LynxMappedTarget::Dram
                || (kind == AccessKind::Write
                    && matches!(bus_addr, 0xfe00..=0xfff7 | 0xfffa..=0xffff))
        }
        api::MIKEY_REGS => {
            master == 0
                && matches!(bus_addr, 0xfd00..=0xfdff)
                && (system.lynx_map_debug().mapctl_latch & 2) == 0
        }
        api::SUZY_REGS => {
            master == 0
                && matches!(bus_addr, 0xfc00..=0xfcff)
                && (system.lynx_map_debug().mapctl_latch & 1) == 0
        }
        _ => false,
    }
}

/// Resolve the nearest 65SC02 label at or below `pc` and its byte offset.
#[must_use]
pub(crate) fn resolve_symbol(symbols: &Symbols, pc: u32) -> Option<(String, u32)> {
    symbols
        .resolve(Cpu::M65sc02, pc & 0xffff)
        .map(|(name, offset)| (String::from(name), offset))
}

/// Resolve a unique 65SC02 symbol by name, accepting optional `65sc02:` or `lynx:` qualification.
#[must_use]
pub(crate) fn lookup_symbol(symbols: &Symbols, name: &str) -> Option<u32> {
    let bare = name
        .strip_prefix("65sc02:")
        .or_else(|| name.strip_prefix("lynx:"))
        .unwrap_or(name);
    symbols.lookup_cpu(Cpu::M65sc02, bare)
}

/// Side-effect-free 65SC02 [`Location`] at the current PC.
#[must_use]
pub(crate) fn cpu_location(system: &System<Lynx>, symbols: &Symbols) -> Location {
    let profile = Profile::from_lynx_model(system.lynx_config().model);
    let pc = system.lynx_registers().pc;
    let opcode = system.lynx_peek(pc);
    let len = instruction_len(opcode, profile);
    let mut bytes = Vec::with_capacity(len);
    let mut addr = pc;
    for _ in 0..len {
        bytes.push(system.lynx_peek(addr));
        addr = addr.wrapping_add(1);
    }
    Location {
        pc: u32::from(pc),
        bytes,
        complete: true,
        label: resolve_symbol(symbols, u32::from(pc)),
    }
}

/// Construct a scanline-step `DebugStop` at `cut`.
#[must_use]
pub(crate) fn line_stop(rule_id: RuleId, cut: Time, system: &System<Lynx>) -> DebugStop {
    DebugStop {
        source: api::MIKEY,
        at: cut,
        occurrence: 0,
        rule_id,
        pending: false,
        detail: StopDetail::Line {
            raster: u16::from(system.lynx_lcd().raster()),
        },
        location: None,
        activity: None,
    }
}

fn project_step_stop(
    system: &System<Lynx>,
    obs: &mut LynxSharedObserver,
    symbols: &Symbols,
    request: &StopRequest<StopDetail>,
) -> Option<DebugStop> {
    let step = obs.step()?;
    match step.goal {
        StepGoal::SuzyDone => {
            let suzy = system.lynx_suzy_debug();
            let mikey = system.lynx_mikey_debug();
            if suzy.sprite_busy || !mikey.suzy_done_pending {
                obs.clear_suzy_done_seen();
                return None;
            }
            obs.clear_step();
            Some(DebugStop {
                source: api::SUZY,
                at: request.at,
                occurrence: request.occurrence,
                rule_id: step.id,
                pending: request.pending,
                detail: StopDetail::Event {
                    kind: LYNX_EVENT_SUZY_DONE,
                    claim: LYNX_CLAIM_SUZY_DONE,
                },
                location: Some(cpu_location(system, symbols)),
                activity: None,
            })
        }
        StepGoal::TimerIrq { timer } => {
            if !timer_irq_active(&system.lynx_mikey_debug(), timer) {
                obs.clear_irq_seq();
                return None;
            }
            obs.clear_step();
            Some(DebugStop {
                source: api::CPU,
                at: request.at,
                occurrence: request.occurrence,
                rule_id: step.id,
                pending: request.pending,
                detail: StopDetail::HandlerEntry {
                    pc: u32::from(system.lynx_registers().pc),
                    accepted_at: None,
                },
                location: Some(cpu_location(system, symbols)),
                activity: None,
            })
        }
        StepGoal::Source { origin_pc } => {
            let table = symbols.source_lines_for(Cpu::M65sc02);
            let start = table.line_for(u32::from(origin_pc));
            let current = table.line_for(u32::from(system.lynx_registers().pc));
            if start.is_some() && (current.is_none() || current == start) {
                obs.update_step_start_edge(request.at.edge);
                return None;
            }
            obs.clear_step();
            Some(DebugStop {
                source: api::CPU,
                at: request.at,
                occurrence: request.occurrence,
                rule_id: step.id,
                pending: request.pending,
                detail: StopDetail::Step(step.unit),
                location: Some(cpu_location(system, symbols)),
                activity: None,
            })
        }
        StepGoal::Instruction
        | StepGoal::Over { .. }
        | StepGoal::Out { .. }
        | StepGoal::RunTo { .. } => {
            obs.clear_step();
            Some(DebugStop {
                source: api::CPU,
                at: request.at,
                occurrence: request.occurrence,
                rule_id: step.id,
                pending: request.pending,
                detail: StopDetail::Step(step.unit),
                location: Some(cpu_location(system, symbols)),
                activity: None,
            })
        }
        StepGoal::Line | StepGoal::Field => None,
    }
}

fn project_rule_stop(
    system: &System<Lynx>,
    obs: &mut LynxSharedObserver,
    symbols: &Symbols,
    request: &StopRequest<StopDetail>,
    master: u8,
    source: SourceId,
    disable_rules: &mut Vec<RuleId>,
) -> Option<DebugStop> {
    let access = match request.reason {
        StopDetail::Access {
            space,
            address,
            kind,
            value,
            ..
        } => {
            let bus_addr = match space {
                AccessSpace::Architectural(api::MIKEY_REGS) => {
                    0xfd00 | u16::try_from(address & 0xff).unwrap_or(0)
                }
                AccessSpace::Architectural(api::SUZY_REGS) => {
                    0xfc00 | u16::try_from(address & 0xff).unwrap_or(0)
                }
                _ => u16::try_from(address & 0xffff).unwrap_or(0),
            };
            if let Some(expected_space) = obs.cpu.space_filter(request.rule_id)
                && !space_matches(system, expected_space, master, bus_addr, kind)
            {
                return None;
            }
            let byte = value.and_then(|v| u8::try_from(v).ok());
            Some((bus_addr, byte))
        }
        _ => None,
    };

    match obs
        .cpu
        .evaluate_hit(system, request.rule_id, source, request.at, access)
    {
        RuleEval::Skip => None,
        RuleEval::Disable => {
            obs.disable_rule_trigger(request.rule_id);
            disable_rules.push(request.rule_id);
            None
        }
        RuleEval::Stop { disable } => {
            if disable {
                obs.disable_rule_trigger(request.rule_id);
                disable_rules.push(request.rule_id);
            }
            Some(DebugStop {
                source,
                at: request.at,
                occurrence: request.occurrence,
                rule_id: request.rule_id,
                pending: request.pending,
                detail: request.reason,
                location: (source == api::CPU).then(|| cpu_location(system, symbols)),
                activity: None,
            })
        }
    }
}

/// Filter and project raw core stops at canonical cut `cut` through conditional
/// expressions, hit counters, address-space filters, Suzy-done checks, and
/// Timer `N` IRQ verification.
pub(crate) fn project_stops(
    system: &System<Lynx>,
    obs: &mut LynxSharedObserver,
    symbols: &Symbols,
    raw_stops: Vec<StopRequest<StopDetail>>,
    cut: Time,
) -> ProjectedStops {
    let mut projected = Vec::new();
    let mut disable_rules = Vec::new();

    for request in raw_stops {
        if request.rule_id == INTERNAL_TIMER0_RETIME_ID {
            if let Some(step) = obs.step()
                && step.goal == StepGoal::Line
                && cut.edge > step.start_edge
                && system.lynx_lcd().elapsed() <= 1
            {
                obs.clear_step();
                projected.push(line_stop(step.id, cut, system));
            }
            continue;
        }
        if obs.step().is_some_and(|step| step.id == request.rule_id) {
            if let Some(stop) = project_step_stop(system, obs, symbols, &request) {
                projected.push(stop);
            }
            continue;
        }
        let (master, source) = match request.source {
            top_core::SourceId::Master(id) => (id, SourceId(u32::from(id))),
            _ => (2, api::MIKEY),
        };
        if obs.cpu.contains_rule(request.rule_id) {
            if let Some(stop) = project_rule_stop(
                system,
                obs,
                symbols,
                &request,
                master,
                source,
                &mut disable_rules,
            ) {
                projected.push(stop);
            }
            continue;
        }
        // Legacy `attach_debugger` watchpoint (rule_id == 1) and SCB step events pass through.
        if matches!(
            request.reason,
            StopDetail::Event {
                kind: top_host_api::LYNX_SCB_STEP_EVENT,
                ..
            }
        ) {
            obs.clear_step();
        }
        projected.push(DebugStop {
            source,
            at: request.at,
            occurrence: request.occurrence,
            rule_id: request.rule_id,
            pending: request.pending,
            detail: request.reason,
            location: (source == api::CPU).then(|| cpu_location(system, symbols)),
            activity: None,
        });
    }

    ProjectedStops {
        stops: projected,
        disable_rules,
    }
}

/// Evaluate an Atari Lynx expression against `system` for `Probe::evaluate_expression`.
///
/// # Errors
/// Maps parse diagnostics to [`DebugError::InvalidCondition`] and evaluation failures
/// to [`DebugError::Unavailable`].
pub(crate) fn evaluate_expression(
    system: &System<Lynx>,
    symbols: &Symbols,
    text: &str,
) -> Result<i64, DebugError> {
    let expr = LynxExpression::compile_with_symbols(text, Some(symbols)).map_err(|diag| {
        DebugError::InvalidCondition {
            offset: diag.offset,
        }
    })?;
    LynxExpressionContext::evaluate_system(&expr, system, None).map_err(|_| DebugError::Unavailable)
}

/// Evaluate an address expression in a Lynx memory space for `Probe::evaluate_address`.
///
/// # Errors
/// Rejects unsupported spaces, invalid syntax, unavailable operands, or out-of-range results.
pub(crate) fn evaluate_address(
    system: &System<Lynx>,
    symbols: &Symbols,
    space: AddressSpace,
    text: &str,
) -> Result<u64, DebugError> {
    let limit = match space {
        api::BUS | api::DRAM => 65_536u64,
        api::MIKEY_REGS | api::SUZY_REGS => 256u64,
        _ => return Err(DebugError::Unsupported),
    };
    let value = evaluate_expression(system, symbols, text)?;
    let addr = u64::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
    if addr >= limit {
        return Err(DebugError::InvalidTarget);
    }
    Ok(addr)
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};
    use core::num::{NonZeroU32, NonZeroU64};

    use top_core::{
        cartridge::lynx::{ResolveOptions, resolve},
        lynx::{LynxConfig, LynxDebugExt, LynxModel, LynxRunExt},
    };
    use top_host_api::{
        AccessPhase, CoreSession, DebugError, ExecutionPhase, FrameOutputs, HostEvent,
        HostEventKind, PcmBatch, Rule, RuleAction, RuleHitCategory, RuleOptions, RuleSelector,
        RuleTrigger, RunControl, RunOutcome, StepUnit, StopDetail, VideoOut, lynx as api,
    };

    use super::{LYNX_CLAIM_SUZY_DONE, LYNX_EVENT_SUZY_DONE, LynxCpuRule};
    use crate::{IntegrityClaim, LynxInitialSaves, LynxSession};

    #[derive(Default)]
    struct AudioCapture {
        first: Option<u64>,
        next: u64,
        count: u64,
    }

    impl top_host_api::AudioSink for AudioCapture {
        fn push(&mut self, batch: PcmBatch<'_>) {
            if self.first.is_none() {
                self.first = Some(batch.first);
                self.next = batch.first;
            }
            assert_eq!(batch.first, self.next);
            let len = batch.frames.len() as u64;
            self.next += len;
            self.count += len;
        }
    }

    struct NoEffects;

    impl top_host_api::EffectSink for NoEffects {
        fn stage(&mut self, _: top_host_api::Effect) {}
    }

    const CONTROL: RunControl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };

    fn bll_image(code: &[u8]) -> Vec<u8> {
        let len = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
        let mut image = vec![0x80, 8, 2, 0, len[0], len[1], b'B', b'S', b'9', b'3'];
        image.extend_from_slice(code);
        image
    }

    fn boot_model(code: &[u8], model: LynxModel) -> LynxSession {
        let image = bll_image(code);
        let cart = resolve(&image, ResolveOptions::default()).unwrap();
        LynxSession::boot(
            &cart,
            LynxConfig {
                model,
                ..LynxConfig::default()
            },
            None,
            LynxInitialSaves::default(),
            None,
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn boot(code: &[u8]) -> LynxSession {
        boot_model(code, LynxModel::LynxII)
    }

    fn run_once(session: &mut LynxSession, audio: &mut AudioCapture) -> RunOutcome {
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut NoEffects,
        };
        session.run_frame(CONTROL, &mut out)
    }

    fn run_until_stop(
        session: &mut LynxSession,
        audio: &mut AudioCapture,
    ) -> top_host_api::StopReason {
        for _ in 0..8 {
            if let RunOutcome::Stopped(stop) = run_once(session, audio) {
                return stop;
            }
        }
        panic!("expected debugger stop within 8 frames");
    }

    fn run_field(session: &mut LynxSession, audio: &mut AudioCapture) {
        assert_eq!(run_once(session, audio), RunOutcome::FrameDone);
    }

    fn store(code: &mut Vec<u8>, address: u16, value: u8) {
        let [lo, hi] = address.to_le_bytes();
        code.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]);
    }

    #[test]
    fn profile_aware_disassembly_via_probe_distinguishes_lynx_i_and_lynx_ii() {
        // $07 $EA (RMB0 $EA on II, 1-byte NOP on I), $CB (1-byte NOP), $5C $34 $12 (3-byte NOP).
        let code = [0x07, 0xea, 0xcb, 0xdb, 0x5c, 0x34, 0x12, 0x80, 0xfe];
        let mut l1 = boot_model(&code, LynxModel::LynxI);
        let mut l2 = boot_model(&code, LynxModel::LynxII);

        let p1 = l1.probe().unwrap();
        assert_eq!(
            p1.disassemble(api::CPU, 0x0200, &[0x07, 0xea]).as_deref(),
            Some("NOP")
        );
        assert_eq!(
            p1.disassemble(api::CPU, 0x0202, &[0xcb]).as_deref(),
            Some("NOP")
        );
        assert_eq!(
            p1.disassemble(api::CPU, 0x0203, &[0xdb]).as_deref(),
            Some("NOP")
        );
        assert_eq!(
            p1.disassemble(api::CPU, 0x0204, &[0x5c, 0x34, 0x12])
                .as_deref(),
            Some("NOP $1234")
        );
        let rows1 = p1.listing(api::CPU, 0x0200, 5).unwrap();
        assert_eq!(rows1[0].bytes, vec![0x07]);
        assert_eq!(rows1[1].bytes, vec![0xea]);
        assert_eq!(rows1[2].bytes, vec![0xcb]);
        assert_eq!(rows1[3].bytes, vec![0xdb]);
        assert_eq!(rows1[4].bytes, vec![0x5c, 0x34, 0x12]);

        let p2 = l2.probe().unwrap();
        assert_eq!(
            p2.disassemble(api::CPU, 0x0200, &[0x07, 0xea]).as_deref(),
            Some("RMB0 $EA")
        );
        assert_eq!(
            p2.disassemble(api::CPU, 0x0200, &[0x8f, 0xea, 0x03])
                .as_deref(),
            Some("BBS0 $EA,$0206")
        );
        let rows2 = p2.listing(api::CPU, 0x0200, 4).unwrap();
        assert_eq!(rows2[0].bytes, vec![0x07, 0xea]);
        assert_eq!(rows2[0].text, "RMB0 $EA");
        assert_eq!(rows2[1].bytes, vec![0xcb]);
        assert_eq!(rows2[2].bytes, vec![0xdb]);
        assert_eq!(rows2[3].bytes, vec![0x5c, 0x34, 0x12]);
    }

    #[test]
    #[allow(clippy::too_many_lines)] // End-to-end conditional breakpoint matrix covering Mikey, Suzy, frame variables, every, once, and Mark.
    fn conditional_breakpoints_with_mikey_suzy_regs_and_frame_variables() {
        // Loop incrementing A ($0200: INC A, STA $80, STA $FDA0, BRA $0200).
        let code = [
            0x1a, // $0200: INC A
            0x85, 0x80, // $0201: STA $80
            0x8d, 0xa0, 0xfd, // $0203: STA GREEN0
            0x80, 0xf8, // $0206: BRA $0200
        ];
        let mut session = boot(&code);
        let mut audio = AudioCapture::default();

        // Conditional PC breakpoint using CPU reg, Mikey reg, and frame vars.
        let cond_bp = session
            .probe()
            .unwrap()
            .set_rule(Rule {
                source: api::CPU,
                selector: RuleSelector::Conditional {
                    trigger: RuleTrigger::Pc(0x0206),
                    options: RuleOptions {
                        condition: Some(
                            "A == $05 && GREEN0 == 5 && line >= 0 && frame == 0 && !suzy_active && !sleeping && mapctl == $FC"
                                .into(),
                        ),
                        action: RuleAction::Stop,
                        every: None,
                        once: true,
                    },
                },
            })
            .unwrap();

        let stop = run_until_stop(&mut session, &mut audio);
        assert_eq!(stop.stops.len(), 1);
        assert_eq!(stop.stops[0].rule_id, cond_bp);
        assert_eq!(session.lynx_cpu_debug().registers.pc, 0x0206);
        assert_eq!(session.lynx_cpu_debug().registers.a, 0x05);
        assert_eq!(session.evaluate_lynx_expression("GREEN0").unwrap(), 5);
        assert_eq!(session.evaluate_lynx_expression("timer0 >= 0").unwrap(), 1);
        let status = session.probe().unwrap().rule_status(cond_bp).unwrap();
        assert!(status.disabled);
        assert_eq!(status.matches, 1);
        assert_eq!(status.actions, 1);

        // Conditional write watchpoint on $80 with `every: 2` and value condition.
        let write_bp = session
            .set_lynx_cpu_rule(
                LynxCpuRule::write_at(0x0080)
                    .with_condition("val >= $08 && SPRSYS == 0")
                    .with_every(NonZeroU32::new(2).unwrap()),
            )
            .unwrap();
        let stop2 = run_until_stop(&mut session, &mut audio);
        assert_eq!(stop2.stops[0].rule_id, write_bp);
        // First matching write is $08 (match 1, skipped by every=2); second is $09 (match 2, stops).
        assert_eq!(session.system.lynx_peek_dram(0x0080), 0x09);
        assert_eq!(
            session
                .probe()
                .unwrap()
                .rule_status(write_bp)
                .unwrap()
                .matches,
            2
        );

        // Invalid syntax is rejected at admission with exact offset.
        assert!(matches!(
            session.set_lynx_cpu_rule(LynxCpuRule::exec(0x0200).with_condition("1 + badname")),
            Err(DebugError::InvalidCondition { offset: 4 })
        ));

        // Unavailable expression auto-disables and logs a diagnostic hit without stopping.
        let bad_eval = session
            .set_lynx_cpu_rule(LynxCpuRule::exec(0x0200).with_condition("1 / 0"))
            .unwrap();
        let mark_bp = session
            .set_lynx_cpu_rule(
                LynxCpuRule::exec(0x0201)
                    .with_action(RuleAction::Mark)
                    .with_once(true),
            )
            .unwrap();
        let stop_next = session
            .set_lynx_cpu_rule(
                LynxCpuRule::exec(0x0203)
                    .with_condition("A == $0A")
                    .with_once(true),
            )
            .unwrap();
        let stop3 = run_until_stop(&mut session, &mut audio);
        assert_eq!(stop3.stops[0].rule_id, stop_next);
        assert_eq!(session.lynx_cpu_debug().registers.a, 0x0a);
        let bad_status = session.probe().unwrap().rule_status(bad_eval).unwrap();
        assert!(bad_status.disabled);
        assert_eq!(bad_status.unavailable, 1);
        assert!(matches!(
            bad_status.last.unwrap().category,
            RuleHitCategory::Unavailable { .. }
        ));
        let mark_status = session.probe().unwrap().rule_status(mark_bp).unwrap();
        assert!(mark_status.disabled);
        assert_eq!(mark_status.actions, 1);
        assert_eq!(mark_status.last.unwrap().category, RuleHitCategory::Mark);
    }

    fn nested_jsr_program() -> Vec<u8> {
        // $0200: JSR $0210  (3 bytes -> return_pc = $0203)
        // $0203: INX        (1 byte)
        // $0204: BRA $0200  (2 bytes)
        // $0210: JSR $0216  (nested call -> return_pc = $0213)
        // $0213: INY; $0214: RTS; $0216: INC A; $0217: RTS
        let mut code = vec![0xea; 0x18];
        code[0x00..0x06].copy_from_slice(&[0x20, 0x10, 0x02, 0xe8, 0x80, 0xfa]);
        code[0x10..0x18].copy_from_slice(&[0x20, 0x16, 0x02, 0xc8, 0x60, 0xea, 0x1a, 0x60]);
        code
    }

    #[test]
    fn step_instruction_over_out_and_run_to_land_on_exact_boundaries() {
        let mut session = boot(&nested_jsr_program());
        let mut audio = AudioCapture::default();

        // 1. Step Over JSR $0210 from $0200 -> lands at $0203 with S restored and A=1, Y=1.
        let over_id = session
            .probe()
            .unwrap()
            .step(StepUnit::Over { master: api::CPU })
            .unwrap();
        let over_stop = run_until_stop(&mut session, &mut audio);
        assert_eq!(over_stop.stops[0].rule_id, over_id);
        assert_eq!(
            over_stop.stops[0].detail,
            StopDetail::Step(StepUnit::Over { master: api::CPU })
        );
        let regs = session.lynx_cpu_debug().registers;
        assert_eq!(
            (regs.pc, regs.s, regs.a, regs.y, regs.x),
            (0x0203, 0xff, 1, 1, 0)
        );

        // 2. Instruction step on INX ($0203) -> lands at $0204 with X == 1.
        let insn_id = session
            .probe()
            .unwrap()
            .step(StepUnit::Instruction { master: api::CPU })
            .unwrap();
        let insn_stop = run_until_stop(&mut session, &mut audio);
        assert_eq!(insn_stop.stops[0].rule_id, insn_id);
        assert_eq!(session.lynx_cpu_debug().registers.pc, 0x0204);
        assert_eq!(session.lynx_cpu_debug().registers.x, 1);

        // Step BRA -> $0200, then step into JSR $0210 -> lands at $0210 (S = $FD).
        for expected_pc in [0x0200u16, 0x0210] {
            session
                .probe()
                .unwrap()
                .step(StepUnit::Instruction { master: api::CPU })
                .unwrap();
            let _ = run_until_stop(&mut session, &mut audio);
            assert_eq!(session.lynx_cpu_debug().registers.pc, expected_pc);
        }
        assert_eq!(session.lynx_cpu_debug().registers.s, 0xfd);

        // 3. Step Out from $0210 (nested JSR $0216) -> ignores inner RTS and lands at $0203.
        let out_id = session
            .probe()
            .unwrap()
            .step(StepUnit::Out { master: api::CPU })
            .unwrap();
        let out_stop = run_until_stop(&mut session, &mut audio);
        assert_eq!(out_stop.stops[0].rule_id, out_id);
        assert_eq!(
            out_stop.stops[0].detail,
            StopDetail::Step(StepUnit::Out { master: api::CPU })
        );
        let regs = session.lynx_cpu_debug().registers;
        assert_eq!((regs.pc, regs.s, regs.a, regs.y), (0x0203, 0xff, 2, 2));

        // 4. RunTo lands at the exact requested PC.
        let run_to_id = session
            .probe()
            .unwrap()
            .step(StepUnit::RunTo {
                master: api::CPU,
                pc: 0x0216,
            })
            .unwrap();
        let run_to_stop = run_until_stop(&mut session, &mut audio);
        assert_eq!(run_to_stop.stops[0].rule_id, run_to_id);
        assert_eq!(session.lynx_cpu_debug().registers.pc, 0x0216);
    }

    #[test]
    fn step_line_and_frame_land_on_exact_boundaries_and_match_digests() {
        let code = nested_jsr_program();
        let mut session = boot(&code);
        let mut audio = AudioCapture::default();

        // Advance past the initial line-0 borrow, then verify exact 2,544-tick scanline steps.
        let line0_id = session.probe().unwrap().step(StepUnit::Line).unwrap();
        let line0 = run_until_stop(&mut session, &mut audio);
        assert_eq!(line0.stops[0].rule_id, line0_id);
        assert!(matches!(line0.stops[0].detail, StopDetail::Line { .. }));
        assert_eq!(session.system.lynx_lcd().elapsed(), 1);

        let line1_id = session.probe().unwrap().step(StepUnit::Line).unwrap();
        let line1 = run_until_stop(&mut session, &mut audio);
        assert_eq!(line1.stops[0].rule_id, line1_id);
        assert_eq!(line1.cut.edge - line0.cut.edge, 2_544);
        assert_eq!(session.system.lynx_lcd().elapsed(), 1);

        // Frame step completes the field and matches uninterrupted VID2/AUD1/state digests.
        let mut baseline = boot(&code);
        let mut base_audio = AudioCapture::default();
        run_field(&mut baseline, &mut base_audio);

        let frame_id = session.probe().unwrap().step(StepUnit::Field).unwrap();
        let frame_stop = run_until_stop(&mut session, &mut audio);
        assert_eq!(frame_stop.stops[0].rule_id, frame_id);
        assert_eq!(
            frame_stop.stops[0].detail,
            StopDetail::Step(StepUnit::Field)
        );
        assert!(frame_stop.field_finalized);
        assert_eq!(session.cut(), baseline.cut());
        assert_eq!(session.digests(), baseline.digests());
        assert_eq!(
            session.state_hash().unwrap(),
            baseline.state_hash().unwrap()
        );
        assert_eq!(audio.count, base_audio.count);
    }

    fn suzy_burst_program() -> (Vec<u8>, u16, u16) {
        const SCB: u16 = 0x1000;
        const SOURCE: u16 = 0x1200;
        const STRIDE: u16 = 17;
        const WATCH: u16 = SOURCE + 20 * STRIDE;

        let mut code = vec![0xad, 0xb0, 0xfc, 0x29, 1, 0xf0, 0xf9]; // Wait for A button.
        for (address, value) in [
            (0xfc08, 0x00),
            (0xfc09, 0x40),
            (0xfc10, 0x00),
            (0xfc11, 0x10),
            (0xfc90, 0x01),
            (0xfd90, 0x00),
            (0xfc91, 0x01),
            (0xfd91, 0x00),
        ] {
            store(&mut code, address, value);
        }
        let post_sleep_pc = 0x0200 + u16::try_from(code.len()).unwrap();
        code.extend_from_slice(&[0x1a, 0x80, 0xfd]); // INC A; BRA -3
        code.resize(usize::from(SOURCE + 40 * STRIDE + 1 - 0x0200), 0);
        let scb = [0xc4, 0x98, 0x20, 0, 0, 0, 0x12, 0, 0, 0, 0, 0, 1, 0, 1];
        let start = usize::from(SCB - 0x0200);
        code[start..start + scb.len()].copy_from_slice(&scb);
        for line in 0..40 {
            let offset = usize::from(SOURCE + line * STRIDE - 0x0200);
            code[offset] = 17;
            code[offset + 1..offset + usize::from(STRIDE)].fill(0x99);
        }
        (code, WATCH, post_sleep_pc)
    }

    #[test]
    fn mid_suzy_burst_stop_run_until_suzy_done_and_resume_match_digests() {
        let (code, watch_addr, post_sleep_pc) = suzy_burst_program();
        let mut straight = boot(&code);
        let mut debug = boot(&code);
        let (mut pcm_straight, mut pcm_debug) = (AudioCapture::default(), AudioCapture::default());

        run_field(&mut straight, &mut pcm_straight);
        run_field(&mut debug, &mut pcm_debug);
        for seat in [&mut straight, &mut debug] {
            seat.push_event(HostEvent {
                at: None,
                kind: HostEventKind::Pad {
                    port: 0,
                    buttons: 1 << 8,
                },
            })
            .unwrap();
        }

        // Stop cleanly in the middle of the Suzy sprite burst using a Suzy read watchpoint.
        let wp = debug
            .set_lynx_cpu_rule(
                LynxCpuRule::read_at(watch_addr)
                    .with_source(api::SUZY)
                    .with_phase(AccessPhase::Pre)
                    .with_condition("suzy_active && sleeping"),
            )
            .unwrap();
        let mid_stop = run_until_stop(&mut debug, &mut pcm_debug);
        assert_eq!(mid_stop.stops[0].rule_id, wp);
        assert_eq!(mid_stop.stops[0].source, api::SUZY);
        assert!(debug.lynx_suzy_debug().sprite_busy);
        assert!(debug.lynx_mikey_debug().sleeping);
        assert_eq!(
            debug
                .evaluate_lynx_expression("suzy_active && sleeping")
                .unwrap(),
            1
        );
        debug.probe().unwrap().clear_rule(wp).unwrap();

        // Now run until Suzy is done: must land on the exact first CPU instruction after CPUSLEEP.
        let suzy_step = debug.step_until_suzy_done().unwrap();
        let done_stop = run_until_stop(&mut debug, &mut pcm_debug);
        assert_eq!(done_stop.stops[0].rule_id, suzy_step);
        assert_eq!(
            done_stop.stops[0].detail,
            StopDetail::Event {
                kind: LYNX_EVENT_SUZY_DONE,
                claim: LYNX_CLAIM_SUZY_DONE,
            }
        );
        assert!(!debug.lynx_suzy_debug().sprite_busy);
        assert!(!debug.lynx_mikey_debug().sleeping);
        assert!(debug.lynx_mikey_debug().suzy_done_pending);
        assert_eq!(debug.lynx_cpu_debug().registers.pc, post_sleep_pc);

        // Resume through the end of the field and confirm bit-for-bit VID2/AUD1/state parity.
        debug.detach_debugger();
        run_field(&mut debug, &mut pcm_debug);
        run_field(&mut straight, &mut pcm_straight);
        assert_eq!(debug.cut(), straight.cut());
        assert_eq!(debug.digests(), straight.digests());
        assert_eq!(debug.state_hash().unwrap(), straight.state_hash().unwrap());
        assert_eq!(pcm_debug.count, pcm_straight.count);
    }

    #[test]
    fn step_until_timer_n_irq_lands_on_exact_handler_entry_and_filters_other_timers() {
        // Install IRQ handler at $0300: acknowledge INTRST and RTI.
        // Main code at $0200:
        // - Write IRQ vector ($FFFE/$FFFF) = $0300 (MAPCTL already has vectors=RAM under BLL)
        // - Enable Timer 1 IRQ (short period, fires first!) AND Timer 3 IRQ (slightly longer)
        // - CLI and spin loop
        const ISR_PC: u16 = 0x0300;
        let mut code = Vec::new();
        // Set $FFFE/$FFFF -> $0300
        store(&mut code, 0xfffe, 0x00);
        store(&mut code, 0xffff, 0x03);
        // Timer 1: backup=4, count=4, CTLA=$98 (INT_EN | RELOAD | COUNT | 1us) — fires first.
        store(&mut code, 0xfd04, 4);
        store(&mut code, 0xfd06, 4);
        store(&mut code, 0xfd05, 0x98);
        // Timer 3: backup=12, count=12, CTLA=$98 (INT_EN | RELOAD | COUNT | 1us) — fires second.
        store(&mut code, 0xfd0c, 12);
        store(&mut code, 0xfd0e, 12);
        store(&mut code, 0xfd0d, 0x98);
        // Clear pending IRQs, enable CPU IRQ (CLI = $58), spin (BRA -2).
        store(&mut code, 0xfd80, 0xff);
        code.extend_from_slice(&[0x58, 0x80, 0xfe]);

        code.resize(usize::from(ISR_PC - 0x0200), 0xea);
        // ISR at $0300: LDA $FD80; STA $FD80; RTI
        code.extend_from_slice(&[0xad, 0x80, 0xfd, 0x8d, 0x80, 0xfd, 0x40]);

        let mut session = boot(&code);
        let mut audio = AudioCapture::default();

        // Reject out-of-range timer index.
        assert_eq!(
            session.step_until_timer_irq(8),
            Err(DebugError::InvalidTarget)
        );

        // Ask specifically for Timer 3 IRQ: Timer 1 fires first and must be skipped!
        let irq3 = session.step_until_timer_irq(3).unwrap();
        let stop = run_until_stop(&mut session, &mut audio);
        assert_eq!(stop.stops[0].rule_id, irq3);
        assert_eq!(
            stop.stops[0].detail,
            StopDetail::HandlerEntry {
                pc: u32::from(ISR_PC),
                accepted_at: None,
            }
        );
        let regs = session.lynx_cpu_debug().registers;
        assert_eq!(regs.pc, ISR_PC);
        assert_ne!(regs.p & 0x04, 0); // I flag set on IRQ entry
        assert_eq!(regs.p & 0x08, 0); // D flag cleared on CMOS IRQ entry
        let mikey = session.lynx_mikey_debug();
        assert_ne!(mikey.irq_pending & (1 << 3), 0);
        assert_ne!(mikey.irq_mask & (1 << 3), 0);
    }

    #[test]
    fn step_until_timer4_uart_irq_and_midline_timer0_retime() {
        // Timer 4 / ComLynx UART IRQ (bit 4) via local self-echo with RXINTEN.
        const ISR_PC: u16 = 0x0300;
        let mut code = Vec::new();
        store(&mut code, 0xfffe, 0x00);
        store(&mut code, 0xffff, 0x03);
        store(&mut code, 0xfd80, 0xff);
        store(&mut code, 0xfd9c, 0x10); // MTEST0.4 = 1 MHz UART turbo clock
        store(&mut code, 0xfd8c, 0x44); // SERCTL = RXINTEN | TXOPEN
        store(&mut code, 0xfd8d, 0x5a); // SERDAT = $5A (echoes back into RX)
        code.extend_from_slice(&[0x58, 0x80, 0xfe]); // CLI; BRA -2
        code.resize(usize::from(ISR_PC - 0x0200), 0xea);
        code.extend_from_slice(&[0xad, 0x8d, 0xfd, 0x8d, 0x80, 0xfd, 0x40]);

        let mut session = boot(&code);
        let mut audio = AudioCapture::default();
        let irq4 = session.step_until_timer_irq(4).unwrap();
        let stop = run_until_stop(&mut session, &mut audio);
        assert_eq!(stop.stops[0].rule_id, irq4);
        assert_eq!(session.lynx_cpu_debug().registers.pc, ISR_PC);
        let mikey = session.lynx_mikey_debug();
        assert_ne!(mikey.irq_pending & 0x10, 0);
        assert_eq!(mikey.uart.rx_head_data, 0x5a);

        // Mid-line TIM0CNT shorten: StepUnit::Line re-predicts and lands at elapsed == 1.
        let mut retime_code = vec![0xad, 0xb0, 0xfc, 0x29, 1, 0xf0, 0xf9]; // Wait for A.
        store(&mut retime_code, 0xfd02, 10); // Shorten TIM0CNT from 158 to 10.
        retime_code.extend_from_slice(&[0x80, 0xfe]);
        let mut retime = boot(&retime_code);
        let mut retime_audio = AudioCapture::default();
        run_field(&mut retime, &mut retime_audio);
        let _ = retime.probe().unwrap().step(StepUnit::Line).unwrap();
        let line_start = run_until_stop(&mut retime, &mut retime_audio);
        retime
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Pad {
                    port: 0,
                    buttons: 1 << 8,
                },
            })
            .unwrap();
        let line_id = retime.probe().unwrap().step(StepUnit::Line).unwrap();
        let line_stop = run_until_stop(&mut retime, &mut retime_audio);
        assert_eq!(line_stop.stops[0].rule_id, line_id);
        assert_eq!(retime.system.lynx_lcd().elapsed(), 1);
        assert!(line_stop.cut.edge - line_start.cut.edge < 2_544);
    }

    #[test]
    fn opening_debugger_leaves_integrity_claims_and_gates_cpu_debugger_methods() {
        let code = [0x1a, 0x80, 0xfd];
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            let mut session = boot(&code);
            session.enter_test_claim(claim);
            assert_eq!(
                session.set_lynx_cpu_rule(LynxCpuRule::exec(0x0200)),
                Err(DebugError::Refused)
            );
            assert_eq!(session.step_until_suzy_done(), Err(DebugError::Refused));
            assert_eq!(session.step_until_timer_irq(0), Err(DebugError::Refused));
            assert_eq!(
                session.evaluate_lynx_expression("pc"),
                Err(DebugError::Refused)
            );
            assert_eq!(session.active_integrity_claim(), Some(claim));

            session.open_debugger_leaving_claim().unwrap();
            assert_eq!(session.active_integrity_claim(), None);
            assert_eq!(session.evaluate_lynx_expression("pc").unwrap(), 0x0200);
            assert!(session.set_lynx_cpu_rule(LynxCpuRule::exec(0x0200)).is_ok());
            assert_eq!(
                session.enter_integrity_claim(claim),
                Err(DebugError::IntegrityRequiresColdBoot)
            );
        }
    }
}

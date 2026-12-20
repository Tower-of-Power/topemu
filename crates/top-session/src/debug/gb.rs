// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color debugger controller (`#819`, ADR-0013, ADR-0025).
//!
//! Coordinates bank-aware rules, conditional expressions (with SM83 registers,
//! GB/CGB I/O registers, and beam variables), stepping (instruction, over, out,
//! run-to, line, frame, beam position, next interrupt), and separately gated
//! mutation/freeze tables on top of the non-generic [`GbSharedObserver`].

use alloc::{
    collections::{BTreeMap, VecDeque},
    format,
    string::String,
    vec,
    vec::Vec,
};
use core::ops::RangeInclusive;

use top_core::{
    System, Time,
    gb::{
        Gb, GbAccessKind, GbArmedStep, GbBankedAddress, GbCollectorFlags, GbMemoryRegion,
        GbMutationError, GbObservedEvent, GbSharedObserver, GbStepGoal, GbStopHit, GbStopReason,
        GbWatchRule, Sm83Registers,
    },
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, BeamPosition, BeamTarget, ConsoleView,
    CpuActivity, DebugCpu, DebugError, DebugStop, FreezeEntry, GbConsoleConfig, GbEventsView,
    ListingLine, Location, MutationChange, MutationOrigin, Register, RegisterPoke, Rule,
    RuleAction, RuleHit, RuleHitCategory, RuleId, RuleOptions, RuleSelector, RuleStatus,
    RuleTrigger, SourceId, StepUnit, StopDetail, TranscriptEntry, TranscriptView,
};
use top_probe::{
    expression::{
        Unavailable,
        gb::{GbExpression, GbExpressionContext},
    },
    gb::{self as probe_gb, GbDisassembled},
    gb_symbols::{GbSymbolAddress, GbSymbols},
};

use super::{
    DEBUG_PAUSE, FIELD_PAUSE, PauseHandle, STEP_FIELDS, field_stop,
    gb_console::{GB_LD_BB_CLAIM, GB_LD_BB_EVENT_KIND, GbConsole},
    gb_symbols,
};

/// PPU source ID for Game Boy frame, line, and beam events.
pub const PPU: SourceId = SourceId(0);
/// SM83 CPU source ID.
pub const SM83: SourceId = SourceId(1);

/// 16-bit logical SM83 CPU bus view.
pub const BUS: AddressSpace = AddressSpace(0);
/// Physical cartridge ROM in bank order.
pub const ROM: AddressSpace = AddressSpace(1);
/// Physical VRAM (`8 KiB` DMG, `16 KiB` CGB).
pub const VRAM: AddressSpace = AddressSpace(2);
/// Physical cartridge SRAM in bank order.
pub const SRAM: AddressSpace = AddressSpace(3);
/// Physical WRAM (`8 KiB` DMG, `32 KiB` CGB).
pub const WRAM: AddressSpace = AddressSpace(4);
/// Physical OAM (`160` bytes).
pub const OAM: AddressSpace = AddressSpace(5);
/// Memory-mapped I/O registers (`$FF00..=$FF7F`).
pub const IO: AddressSpace = AddressSpace(6);
/// High RAM (`$FF80..=$FFFE`, `127` bytes).
pub const HRAM: AddressSpace = AddressSpace(7);
/// Interrupt Enable register (`$FFFF`, `1` byte).
pub const IE: AddressSpace = AddressSpace(8);

pub const CPUS: [DebugCpu; 1] = [DebugCpu {
    source: SM83,
    name: "SM83",
    address_digits: 4,
    space: BUS,
    ram_start: 0xc000,
}];

pub const SOURCES: [(SourceId, &str); 2] = [(PPU, "PPU"), (SM83, "SM83")];

pub const SPACES: [(AddressSpace, &str); 9] = [
    (BUS, "SM83 bus"),
    (ROM, "Cartridge ROM"),
    (VRAM, "VRAM"),
    (SRAM, "Cartridge SRAM"),
    (WRAM, "WRAM"),
    (OAM, "OAM"),
    (IO, "I/O registers"),
    (HRAM, "HRAM"),
    (IE, "IE register"),
];

const HIT_LOG: usize = 128;
const MAX_FREEZES: usize = 256;
const MAX_FREEZE_BYTES: usize = 65_536;
const MAX_TRANSCRIPT_ENTRIES: usize = 256;
const MAX_EDIT_BYTES: usize = 65_536;

/// Bank-aware Game Boy breakpoint or watchpoint specification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbBankedRule {
    pub kind: GbAccessKind,
    pub region: Option<GbMemoryRegion>,
    pub bank: Option<u16>,
    pub addresses: RangeInclusive<u16>,
    pub value: Option<u8>,
    pub options: RuleOptions,
}

impl GbBankedRule {
    /// Unconditional execution breakpoint at a flat 16-bit PC.
    #[must_use]
    pub const fn exec_at(pc: u16) -> Self {
        Self {
            kind: GbAccessKind::Execute,
            region: None,
            bank: None,
            addresses: pc..=pc,
            value: None,
            options: RuleOptions {
                condition: None,
                action: RuleAction::Stop,
                every: None,
                once: false,
            },
        }
    }

    /// Execution breakpoint qualified by bank (`BB:AAAA`).
    #[must_use]
    pub const fn exec_banked(bank: u16, pc: u16) -> Self {
        Self {
            bank: Some(bank),
            ..Self::exec_at(pc)
        }
    }

    /// Data-read watchpoint over `addresses`.
    #[must_use]
    pub const fn read_range(addresses: RangeInclusive<u16>) -> Self {
        Self {
            kind: GbAccessKind::Read,
            region: None,
            bank: None,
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

    /// Data-write watchpoint over `addresses`.
    #[must_use]
    pub const fn write_range(addresses: RangeInclusive<u16>) -> Self {
        Self {
            kind: GbAccessKind::Write,
            region: None,
            bank: None,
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

    #[must_use]
    pub const fn with_bank(mut self, bank: u16) -> Self {
        self.bank = Some(bank);
        self
    }

    #[must_use]
    pub const fn with_region(mut self, region: GbMemoryRegion) -> Self {
        self.region = Some(region);
        self
    }

    #[must_use]
    pub const fn with_value(mut self, value: u8) -> Self {
        self.value = Some(value);
        self
    }

    #[must_use]
    pub fn with_condition(mut self, condition: impl Into<String>) -> Self {
        self.options.condition = Some(condition.into());
        self
    }

    #[must_use]
    pub const fn with_once(mut self, once: bool) -> Self {
        self.options.once = once;
        self
    }

    #[must_use]
    pub const fn with_every(mut self, every: core::num::NonZeroU32) -> Self {
        self.options.every = Some(every);
        self
    }

    #[must_use]
    pub const fn with_action(mut self, action: RuleAction) -> Self {
        self.options.action = action;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct GbDebugGates(u8);

impl GbDebugGates {
    const ATTACHED: u8 = 1 << 0;
    const MUTATION: u8 = 1 << 1;
    const FREEZE: u8 = 1 << 2;

    const fn has(self, bit: u8) -> bool {
        (self.0 & bit) != 0
    }

    const fn set(&mut self, bit: u8, on: bool) {
        if on {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
    }
}

struct StoredRule {
    rule: Rule,
    watch: Option<GbWatchRule>,
    condition: Option<GbExpression>,
    options: RuleOptions,
    status: RuleStatus,
    field_index: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StepDescriptor {
    Host(StepUnit),
    NextInterrupt,
    Source { origin: Option<GbSymbolAddress> },
    RunToBanked { bank: Option<u16>, pc: u16 },
}

impl StepDescriptor {
    const fn to_step_unit(self) -> StepUnit {
        match self {
            Self::Host(unit) => unit,
            Self::NextInterrupt => StepUnit::Instruction { master: SM83 },
            Self::Source { .. } => StepUnit::Source { master: SM83 },
            Self::RunToBanked { pc, .. } => StepUnit::RunTo {
                master: SM83,
                pc: u32::from(pc),
            },
        }
    }

    const fn has_field_limit(self) -> bool {
        match self {
            Self::Host(unit) => unit.navigation_cpu().is_some(),
            Self::NextInterrupt | Self::RunToBanked { .. } => true,
            Self::Source { origin } => origin.is_some(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ActiveStep {
    id: RuleId,
    descriptor: StepDescriptor,
}

#[derive(Default)]
struct MutationLog {
    entries: Vec<TranscriptEntry>,
    cursor: usize,
    next_seq: u64,
    lost_entries: u64,
    lost_bytes: u64,
    pub(crate) outside_writes: u64,
    historical: bool,
}

impl MutationLog {
    fn mark_historical(&mut self) {
        self.historical = true;
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.cursor = 0;
        self.historical = true;
    }

    fn push(
        &mut self,
        cut: Time,
        epoch: u64,
        origin: MutationOrigin,
        changes: Vec<MutationChange>,
    ) {
        if changes.is_empty() {
            return;
        }
        self.entries.truncate(self.cursor);
        if self.entries.len() >= MAX_TRANSCRIPT_ENTRIES {
            let evicted = self.entries.remove(0);
            self.lost_entries = self.lost_entries.saturating_add(1);
            self.lost_bytes = self.lost_bytes.saturating_add(entry_bytes(&evicted));
            self.cursor = self.cursor.saturating_sub(1);
        }
        self.next_seq = self.next_seq.wrapping_add(1);
        self.entries.push(TranscriptEntry {
            seq: self.next_seq,
            cut,
            epoch,
            origin,
            changes,
        });
        self.cursor = self.entries.len();
        self.outside_writes = self.outside_writes.saturating_add(1);
        self.historical = false;
    }

    fn view(&self, cut: Time, epoch: u64) -> TranscriptView {
        let can_undo = !self.historical
            && self.cursor > 0
            && self
                .entries
                .get(self.cursor - 1)
                .is_some_and(|entry| entry.cut == cut && entry.epoch == epoch);
        let can_redo = !self.historical
            && self.cursor < self.entries.len()
            && self
                .entries
                .get(self.cursor)
                .is_some_and(|entry| entry.cut == cut && entry.epoch == epoch);
        TranscriptView {
            entries: self.entries.clone(),
            lost_entries: self.lost_entries,
            lost_bytes: self.lost_bytes,
            can_undo,
            can_redo,
        }
    }
}

fn entry_bytes(entry: &TranscriptEntry) -> u64 {
    entry.changes.iter().fold(0u64, |sum, change| {
        sum.saturating_add(match change {
            MutationChange::Memory { before, after, .. } => {
                u64::try_from(before.len().saturating_add(after.len())).unwrap_or(u64::MAX)
            }
            MutationChange::Register { .. } => 16,
        })
    })
}

/// Complete session-side Game Boy debugger state owned by [`crate::GbSession`].
pub(crate) struct GbDebugger {
    gates: GbDebugGates,
    pub(crate) observer: GbSharedObserver,
    user_collectors: GbCollectorFlags,
    consumed_events: usize,
    pub(crate) tools: super::gb_tools::GbTools,
    pub(crate) apu: super::gb_apu::ApuMonitor,
    rules: BTreeMap<RuleId, StoredRule>,
    hits: VecDeque<RuleHit>,
    step: Option<ActiveStep>,
    remaining: u8,
    next_id: RuleId,
    pause: PauseHandle,
    freezes: Vec<FreezeEntry>,
    next_freeze_id: u64,
    mutations: MutationLog,
    events: Option<super::gb_events::GbEventsLog>,
    events_epoch: u64,
    console: GbConsole,
    pub(crate) symbols: GbSymbols,
}

impl Default for GbDebugger {
    fn default() -> Self {
        Self::new()
    }
}

impl GbDebugger {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            gates: GbDebugGates::default(),
            observer: GbSharedObserver::new(),
            user_collectors: GbCollectorFlags::NONE,
            consumed_events: 0,
            tools: super::gb_tools::GbTools::default(),
            apu: super::gb_apu::ApuMonitor::default(),
            rules: BTreeMap::new(),
            hits: VecDeque::new(),
            step: None,
            remaining: 0,
            next_id: 1,
            pause: PauseHandle::default(),
            freezes: Vec::new(),
            next_freeze_id: 1,
            mutations: MutationLog::default(),
            events: None,
            events_epoch: 0,
            console: GbConsole::new(),
            symbols: GbSymbols::default(),
        }
    }

    #[must_use]
    pub(crate) const fn attached(&self) -> bool {
        self.gates.has(GbDebugGates::ATTACHED)
    }

    pub(crate) const fn set_attached(&mut self, attached: bool) {
        self.gates.set(GbDebugGates::ATTACHED, attached);
    }

    #[must_use]
    pub(crate) const fn mutation_allowed(&self) -> bool {
        self.gates.has(GbDebugGates::MUTATION)
    }

    pub(crate) const fn set_mutation_allowed(&mut self, allowed: bool) {
        self.gates.set(GbDebugGates::MUTATION, allowed);
    }

    #[must_use]
    pub(crate) const fn freeze_allowed(&self) -> bool {
        self.gates.has(GbDebugGates::FREEZE)
    }

    pub(crate) const fn set_freeze_allowed(&mut self, allowed: bool) {
        self.gates.set(GbDebugGates::FREEZE, allowed);
    }

    #[must_use]
    pub(crate) const fn armed(&self) -> bool {
        self.observer.is_active() || !self.rules.is_empty() || self.step.is_some()
    }

    #[must_use]
    pub(crate) const fn step_pending(&self) -> bool {
        self.step.is_some()
    }

    #[must_use]
    pub(crate) fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }

    pub(crate) fn take_pause(&self) -> bool {
        self.pause.update(DEBUG_PAUSE, false)
    }

    pub(crate) fn take_field_pause(&self) -> bool {
        self.pause.update(FIELD_PAUSE, false)
    }

    #[must_use]
    pub(crate) const fn collectors(&self) -> GbCollectorFlags {
        self.user_collectors
    }

    pub(crate) const fn set_collectors(&mut self, flags: GbCollectorFlags) {
        self.user_collectors = flags;
        self.sync_collectors();
    }

    pub(crate) const fn sync_collectors(&mut self) {
        let mut flags = self.user_collectors.union(self.tools.required_collectors());
        if self.events.is_some() {
            flags = flags.union(GbCollectorFlags::FRAME_EVENTS);
        }
        self.observer.set_collectors(flags);
    }

    #[must_use]
    pub(crate) fn observed_events(&self) -> &[GbObservedEvent] {
        self.observer.events()
    }

    pub(crate) fn clear_observed_events(&mut self) {
        self.observer.clear_events();
        self.consumed_events = 0;
    }

    /// Cap a pass horizon when DBG-5 tools are active without user collectors so
    /// the bounded observer log never overflows mid-frame.
    #[must_use]
    pub(crate) fn tool_chunk_horizon(&self, from: Time, horizon: Time) -> Time {
        if self.tools.needs_events() && self.user_collectors.is_empty() {
            let cap = from.edge.saturating_add(super::gb_tools::TOOL_CHUNK_TICKS);
            Time::gb(horizon.edge.min(cap))
        } else {
            horizon
        }
    }

    /// Deliver retained observer events from `[from, system.cut())` to active DBG-5 tools.
    pub(crate) fn consume_pass_events(&mut self, system: &System<Gb>, from: Time) {
        if !self.tools.needs_events() {
            return;
        }
        let all = self.observer.events();
        let start = self.consumed_events.min(all.len());
        self.tools.consume_events(system, from, &all[start..]);
        if self.user_collectors.is_empty() {
            self.observer.clear_events();
            self.consumed_events = 0;
        } else {
            self.consumed_events = self.observer.events().len();
        }
    }

    #[must_use]
    pub(crate) const fn outside_writes(&self) -> u64 {
        self.mutations.outside_writes
    }

    #[must_use]
    pub(crate) const fn gb_events_on(&self) -> bool {
        self.events.is_some()
    }

    pub(crate) fn set_gb_events(&mut self, enabled: bool, cut: Time) {
        if enabled {
            if self.events.is_none() {
                self.events_epoch = self.events_epoch.wrapping_add(1);
                self.events = Some(super::gb_events::GbEventsLog::new(self.events_epoch, cut));
                self.observer.clear_frame_events();
                self.sync_collectors();
            }
        } else if self.events.take().is_some() {
            self.events_epoch = self.events_epoch.wrapping_add(1);
            self.sync_collectors();
            self.observer.clear_frame_events();
        }
    }

    /// Snapshot of retained Game Boy event frames and per-line PPU mode timelines.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when event capture is disabled.
    pub(crate) fn gb_events_view(&self, cut: Time) -> Result<GbEventsView, DebugError> {
        self.events
            .as_ref()
            .map(|log| log.view(cut))
            .ok_or(DebugError::Unavailable)
    }

    /// Clear retained event frames and bump the capture epoch without disabling.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when event capture is disabled.
    pub(crate) fn clear_gb_events(&mut self, cut: Time) -> Result<(), DebugError> {
        let Some(log) = self.events.as_mut() else {
            return Err(DebugError::Unavailable);
        };
        self.events_epoch = self.events_epoch.wrapping_add(1);
        log.clear(self.events_epoch, cut);
        self.observer.clear_frame_events();
        Ok(())
    }

    pub(crate) fn retain_events_pass(&mut self, from: Time, end: Time) {
        let Some(log) = self.events.as_mut() else {
            return;
        };
        let drained = self.observer.take_frame_events();
        log.retain_pass(from, end, drained);
    }

    pub(crate) fn finish_events_frame(&mut self, sequence: u64, cut: Time) {
        if let Some(log) = self.events.as_mut() {
            log.finish_frame(sequence, cut);
        }
    }

    #[must_use]
    pub(crate) fn console_view(&self) -> ConsoleView {
        self.console.view()
    }

    #[must_use]
    pub(crate) const fn console_config(&self) -> GbConsoleConfig {
        self.console.config()
    }

    pub(crate) fn set_console_config(&mut self, config: GbConsoleConfig) {
        self.console.set_config(config);
        self.observer.set_homebrew_hooks(self.console.hooks());
    }

    pub(crate) fn clear_console(&mut self) -> Result<(), DebugError> {
        if !self.console.is_enabled() {
            return Err(DebugError::Unavailable);
        }
        self.console.clear();
        Ok(())
    }
    pub(crate) fn detach(&mut self) {
        self.apu = super::gb_apu::ApuMonitor::default();
        self.gates = GbDebugGates::default();
        self.user_collectors = GbCollectorFlags::NONE;
        self.consumed_events = 0;
        self.tools.detach();
        self.cancel_step();
        self.rules.clear();
        self.hits.clear();
        self.freezes.clear();
        self.console.detach();
        self.observer.set_homebrew_hooks(self.console.hooks());
        self.observer.clear_rules();
        self.observer.clear_events();
        self.observer.clear_frame_events();
        self.observer.set_collectors(GbCollectorFlags::NONE);
        self.observer.stop_faults();
        self.observer.set_frame_step(None);
        self.observer.invalidate_history();
        if self.events.take().is_some() {
            self.events_epoch = self.events_epoch.wrapping_add(1);
        }
        self.mutations.clear();
        self.take_pause();
        self.take_field_pause();
    }

    pub(crate) fn timeline_changed(&mut self) {
        self.observer.invalidate_faults();
        self.apu.timeline_changed();
        self.cancel_step();
        self.freezes.clear();
        self.console.new_history();
        self.observer.invalidate_history();
        self.observer.clear_events();
        self.consumed_events = 0;
        self.tools.timeline_changed();
        self.observer.clear_frame_events();
        if let Some(log) = self.events.as_mut() {
            self.events_epoch = self.events_epoch.wrapping_add(1);
            log.discontinuity(self.events_epoch);
        }
        self.sync_collectors();
        self.hits.clear();
        self.mutations.mark_historical();
        let mut reenable = Vec::new();
        for (&id, entry) in &mut self.rules {
            entry.status = RuleStatus::default();
            if let Some(watch) = entry.watch {
                reenable.push((id, watch));
            }
        }
        for (_, watch) in reenable {
            self.observer.add_rule(watch);
        }
        self.sync_frame_step();
    }

    pub(crate) fn mutated(&mut self) {
        self.observer.invalidate_faults();
        self.cancel_step();
        self.observer.invalidate_history();
    }

    pub(crate) fn cancel_source_step(&mut self) {
        if self
            .step
            .is_some_and(|step| matches!(step.descriptor, StepDescriptor::Source { .. }))
        {
            self.cancel_step();
        }
    }

    pub(crate) fn cancel_step(&mut self) {
        self.step = None;
        self.remaining = 0;
        self.observer.clear_step();
        self.sync_frame_step();
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn sync_frame_step(&mut self) {
        let frame_rule = self
            .step
            .and_then(|step| {
                matches!(step.descriptor, StepDescriptor::Host(StepUnit::Field)).then_some(step.id)
            })
            .or_else(|| {
                self.rules
                    .iter()
                    .find_map(|(&id, entry)| entry.field_index.map(|_| id))
            });
        self.observer.set_frame_step(frame_rule);
    }

    pub(crate) fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.rules
            .iter()
            .map(|(&id, entry)| (id, entry.rule.clone()))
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

    /// Install a standard `top_host_api::Rule`, optionally replacing `old`.
    ///
    /// # Errors
    /// Returns `DebugError` on invalid source, address, expression, or unknown replacement ID.
    pub(crate) fn install_rule(
        &mut self,
        rule: Rule,
        old: Option<RuleId>,
    ) -> Result<RuleId, DebugError> {
        if old.is_some_and(|id| !self.rules.contains_key(&id)) {
            return Err(DebugError::UnknownRule);
        }
        let (watch_template, condition, options, field_index) = validate_host_rule(&rule)?;
        let id = self.allocate()?;
        if let Some(old_id) = old {
            self.drop_rule(old_id);
        }
        let watch = watch_template.map(|mut w| {
            w.rule_id = id;
            w
        });
        if let Some(w) = watch {
            self.observer.add_rule(w);
        }
        self.rules.insert(
            id,
            StoredRule {
                rule,
                watch,
                condition,
                options,
                status: RuleStatus::default(),
                field_index,
            },
        );
        self.sync_frame_step();
        Ok(id)
    }

    /// Install a bank-aware Game Boy breakpoint or watchpoint rule.
    ///
    /// # Errors
    /// Rejects empty address ranges or invalid condition expressions.
    pub(crate) fn install_banked_rule(&mut self, spec: GbBankedRule) -> Result<RuleId, DebugError> {
        if spec.addresses.is_empty() {
            return Err(DebugError::InvalidTarget);
        }
        if spec.kind == GbAccessKind::Execute && spec.value.is_some() {
            return Err(DebugError::InvalidTarget);
        }
        let condition = spec
            .options
            .condition
            .as_deref()
            .map(GbExpression::compile)
            .transpose()
            .map_err(|diag| DebugError::InvalidCondition {
                offset: diag.offset,
            })?;
        let id = self.allocate()?;
        let start = *spec.addresses.start();
        let end = *spec.addresses.end();
        let watch = GbWatchRule {
            rule_id: id,
            kind: spec.kind,
            region: spec.region,
            bank: spec.bank,
            start,
            end,
            value: spec.value,
        };
        let host_rule = Rule {
            source: SM83,
            selector: match spec.kind {
                GbAccessKind::Execute if start == end && spec.options.condition.is_some() => {
                    RuleSelector::Conditional {
                        trigger: RuleTrigger::Pc(u32::from(start)),
                        options: spec.options.clone(),
                    }
                }
                GbAccessKind::Execute if start == end => RuleSelector::Instruction {
                    pc: u32::from(start),
                },
                GbAccessKind::Execute => RuleSelector::Access {
                    space: AccessSpace::Architectural(BUS),
                    addresses: u64::from(start)..=u64::from(end),
                    kind: AccessKind::Execute,
                    lanes: 0,
                    phase: AccessPhase::Post,
                    value: None,
                    status: None,
                    action: spec.options.action,
                },
                GbAccessKind::Read | GbAccessKind::Write => RuleSelector::Access {
                    space: AccessSpace::Architectural(BUS),
                    addresses: u64::from(start)..=u64::from(end),
                    kind: if spec.kind == GbAccessKind::Write {
                        AccessKind::Write
                    } else {
                        AccessKind::Read
                    },
                    lanes: 1,
                    phase: AccessPhase::Post,
                    value: spec.value.map(u64::from),
                    status: None,
                    action: spec.options.action,
                },
            },
        };
        self.observer.add_rule(watch);
        self.rules.insert(
            id,
            StoredRule {
                rule: host_rule,
                watch: Some(watch),
                condition,
                options: spec.options,
                status: RuleStatus::default(),
                field_index: None,
            },
        );
        Ok(id)
    }

    pub(crate) fn drop_rule(&mut self, id: RuleId) -> bool {
        if self.step.is_some_and(|step| step.id == id) {
            self.cancel_step();
            return true;
        }
        let removed = self.rules.remove(&id).is_some();
        if removed {
            self.observer.remove_rule(id);
            self.sync_frame_step();
        }
        removed
    }

    /// Arm a standard `StepUnit` against `system` at the current cut.
    ///
    /// # Errors
    /// Rejects unsupported step units or invalid masters / beam coordinates.
    pub(crate) fn arm_step(
        &mut self,
        system: &System<Gb>,
        unit: StepUnit,
    ) -> Result<RuleId, DebugError> {
        let regs = system.gb_registers();
        let goal = match unit {
            StepUnit::Instruction { master } => {
                check_sm83(master)?;
                GbStepGoal::Instruction
            }
            StepUnit::Over { master } => {
                check_sm83(master)?;
                let opcode = system.gb_peek(regs.pc);
                if probe_gb::call_will_be_taken(opcode, regs.f) {
                    let len = u16::from(probe_gb::instruction_len(opcode));
                    let return_pc = regs.pc.wrapping_add(len);
                    let return_bank =
                        (regs.pc < 0x8000).then(|| system.gb_banked_address(regs.pc).bank);
                    GbStepGoal::Over {
                        return_pc,
                        return_bank,
                        caller_sp: regs.sp,
                    }
                } else {
                    GbStepGoal::Instruction
                }
            }
            StepUnit::Out { master } => {
                check_sm83(master)?;
                GbStepGoal::Out { caller_sp: regs.sp }
            }
            StepUnit::RunTo { master, pc } => {
                check_sm83(master)?;
                let target = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
                GbStepGoal::RunTo {
                    pc: target,
                    bank: None,
                }
            }
            StepUnit::Line => GbStepGoal::Line,
            StepUnit::Field => GbStepGoal::Frame,
            StepUnit::Beam(BeamTarget::Position { line, clock }) => {
                if line >= 154 || clock >= 456 {
                    return Err(DebugError::InvalidTarget);
                }
                GbStepGoal::Beam { line, dot: clock }
            }
            StepUnit::Source { master } => {
                check_sm83(master)?;
                let origin =
                    gb_symbols::source_origin(&self.symbols, system.gb_banked_address(regs.pc));
                return self.install_step(
                    system.cut().edge,
                    StepDescriptor::Source { origin },
                    GbStepGoal::Instruction,
                );
            }
            StepUnit::Beam(BeamTarget::Wsync) => return Err(DebugError::Unsupported),
        };
        self.install_step(system.cut().edge, StepDescriptor::Host(unit), goal)
    }

    /// Arm a run-to-next-interrupt step stopping on interrupt dispatch entry.
    ///
    /// # Errors
    /// Returns `QueueFull` if rule IDs are exhausted.
    pub(crate) fn arm_next_interrupt(&mut self, system: &System<Gb>) -> Result<RuleId, DebugError> {
        self.install_step(
            system.cut().edge,
            StepDescriptor::NextInterrupt,
            GbStepGoal::NextInterrupt,
        )
    }

    /// Arm a bank-aware run-to-address step (`BB:AAAA`).
    ///
    /// # Errors
    /// Returns `QueueFull` if rule IDs are exhausted.
    pub(crate) fn arm_run_to_banked(
        &mut self,
        system: &System<Gb>,
        bank: Option<u16>,
        pc: u16,
    ) -> Result<RuleId, DebugError> {
        self.install_step(
            system.cut().edge,
            StepDescriptor::RunToBanked { bank, pc },
            GbStepGoal::RunTo { pc, bank },
        )
    }

    fn install_step(
        &mut self,
        start_edge: u64,
        descriptor: StepDescriptor,
        goal: GbStepGoal,
    ) -> Result<RuleId, DebugError> {
        self.cancel_step();
        let id = self.allocate()?;
        self.step = Some(ActiveStep { id, descriptor });
        self.remaining = if descriptor.has_field_limit() {
            STEP_FIELDS
        } else {
            0
        };
        self.observer.set_step(Some(GbArmedStep {
            rule_id: id,
            goal,
            start_edge,
        }));
        self.sync_frame_step();
        Ok(id)
    }

    /// Evaluate conditional expressions, hit counters, and `once`/`Mark` options
    /// on raw core stops, projecting surviving hits to `top_host_api::DebugStop`.
    pub(crate) fn project_hits(
        &mut self,
        system: &System<Gb>,
        raw_hits: Vec<GbStopHit>,
        out: &mut Vec<DebugStop>,
    ) {
        self.observer.install_resume(&raw_hits);
        for hit in raw_hits {
            match hit.reason {
                GbStopReason::HomebrewBreak { banked } => {
                    out.push(DebugStop {
                        source: SM83,
                        at: hit.at,
                        occurrence: hit.occurrence,
                        rule_id: hit.rule_id,
                        pending: hit.pending,
                        detail: StopDetail::Event {
                            kind: GB_LD_BB_EVENT_KIND,
                            claim: GB_LD_BB_CLAIM,
                        },
                        location: Some(gb_location(system, &self.symbols, banked.addr)),
                        activity: None,
                    });
                    continue;
                }
                GbStopReason::HomebrewMessage { banked } => {
                    self.console.handle_ld_dd(system, hit.at, banked);
                    continue;
                }
                _ => {}
            }
            if let Some(active) = self.step
                && active.id == hit.rule_id
            {
                if let StepDescriptor::Source {
                    origin: Some(origin),
                } = active.descriptor
                    && let GbStopReason::Step { banked, .. } = hit.reason
                    && gb_symbols::keep_stepping(&self.symbols, origin, banked)
                {
                    // Preserve the step ID and field budget. The edge excludes
                    // the instruction about to execute from the next match.
                    self.observer.set_step(Some(GbArmedStep {
                        rule_id: active.id,
                        goal: GbStepGoal::Instruction,
                        start_edge: hit.at.edge,
                    }));
                    continue;
                }
                self.cancel_step();
                out.push(project_step_hit(
                    system,
                    &self.symbols,
                    hit,
                    active.descriptor,
                ));
                continue;
            }
            if let Some(stop) = self.evaluate_rule_hit(system, hit) {
                out.push(stop);
            }
        }
    }

    fn evaluate_rule_hit(&mut self, system: &System<Gb>, hit: GbStopHit) -> Option<DebugStop> {
        let entry = self.rules.get_mut(&hit.rule_id)?;
        if entry.status.disabled {
            return None;
        }
        if let Some(expected_seq) = entry.field_index {
            let GbStopReason::FieldEnd { sequence } = hit.reason else {
                return None;
            };
            if sequence != expected_seq {
                return None;
            }
            return Some(field_stop(hit.rule_id, hit.at));
        }

        if let Some(expr) = &entry.condition {
            let access = match hit.reason {
                GbStopReason::Access { banked, data, .. } => Some((banked.addr, data)),
                _ => None,
            };
            match GbExpressionContext::evaluate_system(expr, system, access) {
                Ok(0) => return None,
                Ok(_) => {}
                Err(diag) => {
                    entry.status.disabled = true;
                    entry.status.unavailable = entry.status.unavailable.saturating_add(1);
                    let record = RuleHit {
                        rule_id: hit.rule_id,
                        source: u16::try_from(SM83.0).unwrap_or(1),
                        at: hit.at,
                        occurrence: hit.occurrence,
                        category: RuleHitCategory::Unavailable {
                            offset: diag.offset,
                            reason: unavailable_reason(diag.reason),
                        },
                    };
                    entry.status.last = Some(record);
                    push_hit(&mut self.hits, record);
                    self.observer.remove_rule(hit.rule_id);
                    return None;
                }
            }
        }

        entry.status.matches = entry.status.matches.saturating_add(1);
        if let Some(every) = entry.options.every
            && entry.status.matches % u64::from(every.get()) != 0
        {
            return None;
        }
        entry.status.actions = entry.status.actions.saturating_add(1);
        let category = match entry.options.action {
            RuleAction::Stop => RuleHitCategory::Stop,
            RuleAction::Mark => RuleHitCategory::Mark,
        };
        let record = RuleHit {
            rule_id: hit.rule_id,
            source: u16::try_from(SM83.0).unwrap_or(1),
            at: hit.at,
            occurrence: entry.status.matches,
            category,
        };
        entry.status.last = Some(record);
        let disable = entry.options.once;
        let action = entry.options.action;
        if disable {
            entry.status.disabled = true;
            self.observer.remove_rule(hit.rule_id);
        }
        push_hit(&mut self.hits, record);

        if action == RuleAction::Mark {
            return None;
        }
        Some(project_rule_stop(system, &self.symbols, hit))
    }

    /// Account for a completed logical frame, enforcing `STEP_FIELDS` navigation
    /// deadlines and field-index rules.
    pub(crate) fn field_done(&mut self, cut: Time, sequence: u64, out: &mut Vec<DebugStop>) {
        for (&id, entry) in &self.rules {
            if entry.field_index == Some(sequence) && out.iter().all(|s| s.rule_id != id) {
                out.push(field_stop(id, cut));
            }
        }
        if let Some(active) = self.step
            && matches!(active.descriptor, StepDescriptor::Host(StepUnit::Field))
        {
            if out.iter().all(|s| s.rule_id != active.id) {
                out.push(field_stop(active.id, cut));
            }
            self.cancel_step();
            return;
        }
        if self.remaining != 0 {
            self.remaining -= 1;
            if self.remaining == 0
                && let Some(active) = self.step
            {
                let unit = active.descriptor.to_step_unit();
                out.push(DebugStop {
                    source: SM83,
                    detail: StopDetail::StepLimit {
                        unit,
                        fields: STEP_FIELDS,
                    },
                    ..field_stop(active.id, cut)
                });
                self.cancel_step();
            }
        }
    }

    // -----------------------------------------------------------------------
    // Gated memory edits, register pokes, undo/redo, and freezes
    // -----------------------------------------------------------------------

    /// Atomically edit writable physical storage, recording a transcript entry
    /// only when at least one byte changes after masking.
    ///
    /// # Errors
    /// Rejects non-writable spaces, oversized writes, absent SRAM, or out-of-range offsets.
    pub(crate) fn edit_memory(
        &mut self,
        system: &mut System<Gb>,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<bool, DebugError> {
        if bytes.is_empty() {
            return Ok(false);
        }
        if bytes.len() > MAX_EDIT_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        let region = writable_region(space)?;
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let max_len = physical_len(system, space).ok_or(DebugError::Unavailable)?;
        let end = start
            .checked_add(bytes.len())
            .ok_or(DebugError::InvalidTarget)?;
        if end > max_len {
            return Err(DebugError::InvalidTarget);
        }

        let mut before = Vec::with_capacity(bytes.len());
        let mut after = Vec::with_capacity(bytes.len());
        let mut bumped = false;
        for (i, &val) in bytes.iter().enumerate() {
            let prev = system
                .gb_debug_write_physical(region, start + i, val, !bumped)
                .map_err(map_mutation_error)?;
            let stored = peek_physical_byte(system, space, start + i).unwrap_or(val);
            if prev != stored {
                bumped = true;
            }
            before.push(prev);
            after.push(stored);
        }
        if !bumped {
            return Ok(false);
        }
        self.tools
            .record_debug_write(space, address, &after, system.cut());
        let change = MutationChange::Memory {
            space,
            address,
            before,
            after,
        };
        self.mutations
            .push(system.cut(), system.gb_debug_epoch(), origin, vec![change]);
        self.mutated();
        Ok(true)
    }

    /// Atomically poke SM83 registers at an instruction boundary.
    ///
    /// # Errors
    /// Rejects invalid targets, mid-instruction cuts, or out-of-range values.
    pub(crate) fn poke_registers(
        &mut self,
        system: &mut System<Gb>,
        pokes: &[RegisterPoke],
    ) -> Result<bool, DebugError> {
        if pokes.is_empty() {
            return Ok(false);
        }
        if !system.gb_at_instruction_start() {
            return Err(DebugError::Refused);
        }
        let before_regs = system.gb_registers();
        let before_ime = system.gb_ime();
        let mut regs = before_regs;
        let mut ime = before_ime;
        for &poke in pokes {
            if poke.master != SM83 {
                return Err(DebugError::InvalidTarget);
            }
            apply_register_poke(&mut regs, &mut ime, poke.name, poke.value)?;
        }
        regs.f &= 0xf0;
        if regs == before_regs && ime == before_ime {
            return Ok(false);
        }
        system
            .gb_debug_poke_registers(regs, (ime != before_ime).then_some(ime))
            .map_err(map_mutation_error)?;
        let changes = diff_registers(before_regs, before_ime, regs, ime);
        self.mutations.push(
            system.cut(),
            system.gb_debug_epoch(),
            MutationOrigin::RegisterPoke,
            changes,
        );
        self.mutated();
        Ok(true)
    }

    /// Undo or redo the head mutation transaction when cut, epoch, and image match.
    ///
    /// # Errors
    /// Returns `Unavailable` when no undo/redo entry is eligible or state drifted.
    pub(crate) fn undo_redo(
        &mut self,
        system: &mut System<Gb>,
        undo: bool,
    ) -> Result<(), DebugError> {
        if self.mutations.historical {
            return Err(DebugError::Unavailable);
        }
        let idx = if undo {
            self.mutations
                .cursor
                .checked_sub(1)
                .ok_or(DebugError::Unavailable)?
        } else if self.mutations.cursor < self.mutations.entries.len() {
            self.mutations.cursor
        } else {
            return Err(DebugError::Unavailable);
        };
        let entry = self.mutations.entries[idx].clone();
        if entry.cut != system.cut() || entry.epoch != system.gb_debug_epoch() {
            return Err(DebugError::Unavailable);
        }
        apply_transcript_changes(system, &entry.changes, undo)?;
        let cut = system.cut();
        for change in &entry.changes {
            if let MutationChange::Memory {
                space,
                address,
                before,
                after,
            } = change
            {
                let written = if undo { before } else { after };
                self.tools
                    .record_debug_write(*space, *address, written, cut);
            }
        }
        if undo {
            self.mutations.cursor -= 1;
        } else {
            self.mutations.cursor += 1;
        }
        // Keep epoch synchronized on the adjacent cursor slot for repeated undo/redo.
        let new_epoch = system.gb_debug_epoch();
        if self.mutations.cursor > 0 {
            self.mutations.entries[self.mutations.cursor - 1].epoch = new_epoch;
        }
        if self.mutations.cursor < self.mutations.entries.len() {
            self.mutations.entries[self.mutations.cursor].epoch = new_epoch;
        }
        self.mutated();
        Ok(())
    }

    #[must_use]
    pub(crate) fn transcript(&self, system: &System<Gb>) -> TranscriptView {
        self.mutations.view(system.cut(), system.gb_debug_epoch())
    }

    /// Register a bounded physical memory freeze capturing its current bytes.
    ///
    /// # Errors
    /// Rejects non-writable spaces, invalid ranges, absent SRAM, or full freeze tables.
    pub(crate) fn add_freeze(
        &mut self,
        system: &System<Gb>,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        let _ = writable_region(space)?;
        let len_usize = usize::try_from(len).map_err(|_| DebugError::InvalidTarget)?;
        if len_usize == 0 || len_usize > MAX_FREEZE_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let max_len = physical_len(system, space).ok_or(DebugError::Unavailable)?;
        let end = start
            .checked_add(len_usize)
            .ok_or(DebugError::InvalidTarget)?;
        if end > max_len {
            return Err(DebugError::InvalidTarget);
        }
        let total_bytes: usize = self.freezes.iter().map(|f| f.bytes.len()).sum();
        if self.freezes.len() >= MAX_FREEZES
            || total_bytes.saturating_add(len_usize) > MAX_FREEZE_BYTES
        {
            return Err(DebugError::QueueFull);
        }
        let mut bytes = Vec::with_capacity(len_usize);
        for offset in start..end {
            bytes.push(peek_physical_byte(system, space, offset).ok_or(DebugError::Unavailable)?);
        }
        let id = self.next_freeze_id;
        self.next_freeze_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        self.freezes.push(FreezeEntry {
            id,
            space,
            address,
            bytes,
        });
        Ok(id)
    }

    /// Remove a freeze entry by ID.
    ///
    /// # Errors
    /// Returns `InvalidTarget` when `id` is unknown.
    pub(crate) fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        let before = self.freezes.len();
        self.freezes.retain(|entry| entry.id != id);
        if self.freezes.len() == before {
            Err(DebugError::InvalidTarget)
        } else {
            Ok(())
        }
    }

    #[must_use]
    pub(crate) fn freezes(&self) -> Vec<FreezeEntry> {
        self.freezes.clone()
    }

    pub(crate) fn clear_freezes(&mut self) {
        self.freezes.clear();
    }

    #[must_use]
    pub(crate) fn has_freezes(&self) -> bool {
        !self.freezes.is_empty()
    }

    /// Reassert every registered freeze onto physical storage. Returns `true` if
    /// any byte changed.
    pub(crate) fn reassert_freezes(&mut self, system: &mut System<Gb>) -> bool {
        let mut changed = false;
        let cut = system.cut();
        for entry in &self.freezes {
            let Ok(region) = writable_region(entry.space) else {
                continue;
            };
            let Ok(start) = usize::try_from(entry.address) else {
                continue;
            };
            for (i, &byte) in entry.bytes.iter().enumerate() {
                if let Ok(prev) = system.gb_debug_write_physical(region, start + i, byte, !changed)
                    && prev != byte
                {
                    changed = true;
                    if let Ok(offset) = u64::try_from(i) {
                        self.tools.record_debug_write(
                            entry.space,
                            entry.address.saturating_add(offset),
                            &[byte],
                            cut,
                        );
                    }
                }
            }
        }
        if changed {
            self.mutations.outside_writes = self.mutations.outside_writes.saturating_add(1);
            self.mutations.mark_historical();
        }
        changed
    }
}

// ---------------------------------------------------------------------------
// Helpers: validation, projection, inspection, and mutation utilities
// ---------------------------------------------------------------------------

const fn check_sm83(master: SourceId) -> Result<(), DebugError> {
    if master == SM83 {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}

type ValidatedRule = (
    Option<GbWatchRule>,
    Option<GbExpression>,
    RuleOptions,
    Option<u64>,
);

fn validate_host_rule(rule: &Rule) -> Result<ValidatedRule, DebugError> {
    match &rule.selector {
        RuleSelector::Instruction { pc } => {
            check_sm83(rule.source)?;
            let addr = u16::try_from(*pc).map_err(|_| DebugError::InvalidTarget)?;
            Ok((
                Some(GbWatchRule {
                    rule_id: 0,
                    kind: GbAccessKind::Execute,
                    region: None,
                    bank: None,
                    start: addr,
                    end: addr,
                    value: None,
                }),
                None,
                RuleOptions::default(),
                None,
            ))
        }
        RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(pc),
            options,
        } => {
            check_sm83(rule.source)?;
            let addr = u16::try_from(*pc).map_err(|_| DebugError::InvalidTarget)?;
            let condition = options
                .condition
                .as_deref()
                .map(GbExpression::compile)
                .transpose()
                .map_err(|diag| DebugError::InvalidCondition {
                    offset: diag.offset,
                })?;
            Ok((
                Some(GbWatchRule {
                    rule_id: 0,
                    kind: GbAccessKind::Execute,
                    region: None,
                    bank: None,
                    start: addr,
                    end: addr,
                    value: None,
                }),
                condition,
                options.clone(),
                None,
            ))
        }
        RuleSelector::Access {
            space: AccessSpace::Architectural(BUS),
            addresses,
            kind,
            lanes,
            phase: AccessPhase::Post,
            value,
            status: None,
            action,
        } => validate_access_rule(rule.source, addresses, *kind, *lanes, *value, *action),
        RuleSelector::Field { index } => {
            if rule.source != PPU {
                return Err(DebugError::InvalidTarget);
            }
            Ok((None, None, RuleOptions::default(), Some(*index)))
        }
        _ => Err(DebugError::Unsupported),
    }
}

fn validate_access_rule(
    source: SourceId,
    addresses: &RangeInclusive<u64>,
    kind: AccessKind,
    lanes: u8,
    value: Option<u64>,
    action: RuleAction,
) -> Result<ValidatedRule, DebugError> {
    check_sm83(source)?;
    if addresses.is_empty() {
        return Err(DebugError::InvalidTarget);
    }
    let start = u16::try_from(*addresses.start()).map_err(|_| DebugError::InvalidTarget)?;
    let end = u16::try_from(*addresses.end()).map_err(|_| DebugError::InvalidTarget)?;
    let (gb_kind, byte_val) = match kind {
        AccessKind::Execute => {
            if lanes != 0 || value.is_some() {
                return Err(DebugError::InvalidTarget);
            }
            (GbAccessKind::Execute, None)
        }
        AccessKind::Read | AccessKind::Write => {
            if !matches!(lanes, 0 | 1) {
                return Err(DebugError::InvalidTarget);
            }
            let val = match value {
                Some(v) => Some(u8::try_from(v).map_err(|_| DebugError::InvalidTarget)?),
                None => None,
            };
            let k = if kind == AccessKind::Write {
                GbAccessKind::Write
            } else {
                GbAccessKind::Read
            };
            (k, val)
        }
    };
    Ok((
        Some(GbWatchRule {
            rule_id: 0,
            kind: gb_kind,
            region: None,
            bank: None,
            start,
            end,
            value: byte_val,
        }),
        None,
        RuleOptions {
            condition: None,
            action,
            every: None,
            once: false,
        },
        None,
    ))
}

fn push_hit(hits: &mut VecDeque<RuleHit>, hit: RuleHit) {
    if hits.len() == HIT_LOG {
        hits.pop_front();
    }
    hits.push_back(hit);
}

const fn unavailable_reason(reason: Unavailable) -> &'static str {
    match reason {
        Unavailable::NotCaptured => "operand not captured",
        Unavailable::WrongCpu => "wrong CPU",
        Unavailable::Storage(_) => "unmapped address",
        Unavailable::ByteBudget => "more than 32 bytes read",
        Unavailable::DivisionByZero => "division by zero",
    }
}

fn project_step_hit(
    system: &System<Gb>,
    symbols: &GbSymbols,
    hit: GbStopHit,
    descriptor: StepDescriptor,
) -> DebugStop {
    let pc = system.gb_registers().pc;
    match hit.reason {
        GbStopReason::Interrupt { irq_bit, vector } => DebugStop {
            source: SM83,
            at: hit.at,
            occurrence: hit.occurrence,
            rule_id: hit.rule_id,
            pending: hit.pending,
            detail: StopDetail::HandlerEntry {
                pc: u32::from(vector),
                accepted_at: Some(hit.at),
            },
            location: Some(gb_location(system, symbols, vector)),
            activity: Some(CpuActivity {
                access: None,
                address_registers: Vec::new(),
                exception_vector: Some(irq_bit),
                interrupt_accepted: true,
            }),
        },
        GbStopReason::FieldEnd { .. } => field_stop(hit.rule_id, hit.at),
        _ => DebugStop {
            source: match descriptor {
                StepDescriptor::Host(StepUnit::Line | StepUnit::Field | StepUnit::Beam(_)) => PPU,
                _ => SM83,
            },
            at: hit.at,
            occurrence: hit.occurrence,
            rule_id: hit.rule_id,
            pending: hit.pending,
            detail: StopDetail::Step(descriptor.to_step_unit()),
            location: Some(gb_location(system, symbols, pc)),
            activity: None,
        },
    }
}

fn project_rule_stop(system: &System<Gb>, symbols: &GbSymbols, hit: GbStopHit) -> DebugStop {
    let pc = system.gb_registers().pc;
    match hit.reason {
        GbStopReason::Exec { banked } => DebugStop {
            source: SM83,
            at: hit.at,
            occurrence: hit.occurrence,
            rule_id: hit.rule_id,
            pending: hit.pending,
            detail: StopDetail::Instruction {
                pc: u32::from(banked.addr),
            },
            location: Some(gb_location(system, symbols, banked.addr)),
            activity: None,
        },
        GbStopReason::Access {
            banked,
            write,
            data,
        } => DebugStop {
            source: SM83,
            at: hit.at,
            occurrence: hit.occurrence,
            rule_id: hit.rule_id,
            pending: hit.pending,
            detail: StopDetail::Access {
                space: AccessSpace::Architectural(BUS),
                address: u64::from(banked.addr),
                kind: if write {
                    AccessKind::Write
                } else {
                    AccessKind::Read
                },
                lanes: 1,
                phase: AccessPhase::Post,
                value: Some(u64::from(data)),
                status: None,
            },
            location: Some(gb_location(system, symbols, pc)),
            activity: None,
        },
        GbStopReason::Interrupt { irq_bit, vector } => DebugStop {
            source: SM83,
            at: hit.at,
            occurrence: hit.occurrence,
            rule_id: hit.rule_id,
            pending: hit.pending,
            detail: StopDetail::HandlerEntry {
                pc: u32::from(vector),
                accepted_at: Some(hit.at),
            },
            location: Some(gb_location(system, symbols, vector)),
            activity: Some(CpuActivity {
                access: None,
                address_registers: Vec::new(),
                exception_vector: Some(irq_bit),
                interrupt_accepted: true,
            }),
        },
        GbStopReason::Step { banked, .. } | GbStopReason::HomebrewMessage { banked } => DebugStop {
            source: SM83,
            at: hit.at,
            occurrence: hit.occurrence,
            rule_id: hit.rule_id,
            pending: hit.pending,
            detail: StopDetail::Instruction {
                pc: u32::from(banked.addr),
            },
            location: Some(gb_location(system, symbols, banked.addr)),
            activity: None,
        },
        GbStopReason::HomebrewBreak { banked } => DebugStop {
            source: SM83,
            at: hit.at,
            occurrence: hit.occurrence,
            rule_id: hit.rule_id,
            pending: hit.pending,
            detail: StopDetail::Event {
                kind: GB_LD_BB_EVENT_KIND,
                claim: GB_LD_BB_CLAIM,
            },
            location: Some(gb_location(system, symbols, banked.addr)),
            activity: None,
        },
        GbStopReason::FieldEnd { .. } => field_stop(hit.rule_id, hit.at),
    }
}

/// Build a [`Location`] for `pc` with its bank-aware `BB:AAAA` label.
#[must_use]
pub(crate) fn gb_location(system: &System<Gb>, symbols: &GbSymbols, pc: u16) -> Location {
    let banked = system.gb_banked_address(pc);
    let label =
        Some(gb_symbols::label(symbols, banked).unwrap_or_else(|| (format!("{banked}"), 0)));
    if let Some(row) = probe_gb::decode_at(system, pc) {
        Location {
            pc: u32::from(pc),
            bytes: row.bytes,
            complete: true,
            label,
        }
    } else {
        Location {
            pc: u32::from(pc),
            bytes: vec![system.gb_peek(pc)],
            complete: false,
            label,
        }
    }
}

/// Build a [`BeamPosition`] from `system`'s PPU state.
#[must_use]
pub(crate) fn gb_beam_position(system: &System<Gb>) -> BeamPosition {
    let beam = system.gb_beam();
    BeamPosition {
        frame: beam.frame,
        line: u16::from(beam.line),
        clock: beam.dot,
        held: system.gb_dma().vram.next_tick_at != u64::MAX,
    }
}

/// Build the SM83 architectural register list for [`top_host_api::Probe::registers`].
#[must_use]
pub(crate) fn gb_registers(system: &System<Gb>) -> Vec<Register> {
    let r = system.gb_registers();
    let af = u16::from_be_bytes([r.a, r.f]);
    let bc = u16::from_be_bytes([r.b, r.c]);
    let de = u16::from_be_bytes([r.d, r.e]);
    let hl = u16::from_be_bytes([r.h, r.l]);
    vec![
        Register {
            name: "PC",
            value: u64::from(r.pc),
            bits: 16,
        },
        Register {
            name: "SP",
            value: u64::from(r.sp),
            bits: 16,
        },
        Register {
            name: "AF",
            value: u64::from(af),
            bits: 16,
        },
        Register {
            name: "BC",
            value: u64::from(bc),
            bits: 16,
        },
        Register {
            name: "DE",
            value: u64::from(de),
            bits: 16,
        },
        Register {
            name: "HL",
            value: u64::from(hl),
            bits: 16,
        },
        Register {
            name: "A",
            value: u64::from(r.a),
            bits: 8,
        },
        Register {
            name: "F",
            value: u64::from(r.f),
            bits: 8,
        },
        Register {
            name: "B",
            value: u64::from(r.b),
            bits: 8,
        },
        Register {
            name: "C",
            value: u64::from(r.c),
            bits: 8,
        },
        Register {
            name: "D",
            value: u64::from(r.d),
            bits: 8,
        },
        Register {
            name: "E",
            value: u64::from(r.e),
            bits: 8,
        },
        Register {
            name: "H",
            value: u64::from(r.h),
            bits: 8,
        },
        Register {
            name: "L",
            value: u64::from(r.l),
            bits: 8,
        },
        Register {
            name: "IME",
            value: u64::from(system.gb_ime()),
            bits: 1,
        },
    ]
}

/// Convert bank-aware SM83 disassembly rows into [`ListingLine`] entries.
#[must_use]
pub(crate) fn gb_listing(
    system: &System<Gb>,
    symbols: &GbSymbols,
    pc: u16,
    rows: usize,
) -> Vec<ListingLine> {
    probe_gb::disassemble_range(system, pc, rows)
        .into_iter()
        .map(|row| disassembled_to_listing_line(system, symbols, row))
        .collect()
}

fn disassembled_to_listing_line(
    system: &System<Gb>,
    symbols: &GbSymbols,
    row: GbDisassembled,
) -> ListingLine {
    ListingLine {
        pc: u32::from(row.pc),
        bytes: row.bytes,
        label: gb_symbols::label(symbols, row.address).or(Some((row.formatted_address, 0))),
        text: row.text,
        target: row.target.map(|target| {
            gb_symbols::label(symbols, system.gb_banked_address(target))
                .unwrap_or_else(|| (format!("${target:04X}"), 0))
        }),
    }
}

/// Physical byte length of a Game Boy debugger address space.
#[must_use]
pub(crate) fn physical_len(system: &System<Gb>, space: AddressSpace) -> Option<usize> {
    match space {
        BUS => Some(0x1_0000),
        ROM => Some(system.gb_cart().rom().len()),
        VRAM => Some(system.gb_vram_len()),
        SRAM => {
            let len = system.gb_cart().ram_bytes().len();
            (len != 0).then_some(len)
        }
        WRAM => Some(system.gb_wram_len()),
        OAM => Some(160),
        IO => Some(128),
        HRAM => Some(127),
        IE => Some(1),
        _ => None,
    }
}

/// Side-effect-free peek of one byte from a physical or logical GB address space.
#[must_use]
pub(crate) fn peek_physical_byte(
    system: &System<Gb>,
    space: AddressSpace,
    offset: usize,
) -> Option<u8> {
    match space {
        BUS => u16::try_from(offset).ok().map(|addr| system.gb_peek(addr)),
        ROM => system.gb_cart().rom().get(offset).copied(),
        VRAM => system.gb_vram().get(offset).copied(),
        SRAM => system.gb_cart().ram_bytes().get(offset).copied(),
        WRAM => system.gb_wram().get(offset).copied(),
        OAM => system.gb_oam().get(offset).copied(),
        IO => (offset < 128).then(|| {
            let addr = 0xff00_u16.wrapping_add(u16::try_from(offset).unwrap_or(0));
            system.gb_peek(addr)
        }),
        HRAM => system.gb_hram().get(offset).copied(),
        IE => (offset == 0).then(|| system.gb_board().ie_reg),
        _ => None,
    }
}

const fn writable_region(space: AddressSpace) -> Result<GbMemoryRegion, DebugError> {
    match space {
        WRAM => Ok(GbMemoryRegion::Wram0),
        VRAM => Ok(GbMemoryRegion::Vram),
        OAM => Ok(GbMemoryRegion::Oam),
        HRAM => Ok(GbMemoryRegion::Hram),
        SRAM => Ok(GbMemoryRegion::Sram),
        IE => Ok(GbMemoryRegion::Ie),
        BUS | ROM | IO => Err(DebugError::Refused),
        _ => Err(DebugError::Unsupported),
    }
}

const fn map_mutation_error(error: GbMutationError) -> DebugError {
    match error {
        GbMutationError::Provisional | GbMutationError::Unavailable => DebugError::Unavailable,
        GbMutationError::NotAtInstructionBoundary | GbMutationError::ReadOnlyRegion => {
            DebugError::Refused
        }
        GbMutationError::OutOfRange => DebugError::InvalidTarget,
    }
}

fn apply_register_poke(
    regs: &mut Sm83Registers,
    ime: &mut bool,
    name: &str,
    value: u64,
) -> Result<(), DebugError> {
    let upper = name.to_ascii_uppercase();
    match upper.as_str() {
        "A" => regs.a = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?,
        "F" => regs.f = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)? & 0xf0,
        "B" => regs.b = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?,
        "C" => regs.c = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?,
        "D" => regs.d = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?,
        "E" => regs.e = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?,
        "H" => regs.h = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?,
        "L" => regs.l = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?,
        "AF" => {
            let [a, f] = u16::try_from(value)
                .map_err(|_| DebugError::InvalidTarget)?
                .to_be_bytes();
            regs.a = a;
            regs.f = f & 0xf0;
        }
        "BC" => {
            let [b, c] = u16::try_from(value)
                .map_err(|_| DebugError::InvalidTarget)?
                .to_be_bytes();
            regs.b = b;
            regs.c = c;
        }
        "DE" => {
            let [d, e] = u16::try_from(value)
                .map_err(|_| DebugError::InvalidTarget)?
                .to_be_bytes();
            regs.d = d;
            regs.e = e;
        }
        "HL" => {
            let [h, l] = u16::try_from(value)
                .map_err(|_| DebugError::InvalidTarget)?
                .to_be_bytes();
            regs.h = h;
            regs.l = l;
        }
        "SP" => regs.sp = u16::try_from(value).map_err(|_| DebugError::InvalidTarget)?,
        "PC" => regs.pc = u16::try_from(value).map_err(|_| DebugError::InvalidTarget)?,
        "IME" => match value {
            0 => *ime = false,
            1 => *ime = true,
            _ => return Err(DebugError::InvalidTarget),
        },
        _ => return Err(DebugError::InvalidTarget),
    }
    Ok(())
}

fn diff_registers(
    before: Sm83Registers,
    before_ime: bool,
    after: Sm83Registers,
    after_ime: bool,
) -> Vec<MutationChange> {
    let mut changes = Vec::new();
    let mut push = |name: &'static str, old: u64, new: u64| {
        if old != new {
            changes.push(MutationChange::Register {
                master: SM83,
                name,
                before: old,
                after: new,
            });
        }
    };
    push("PC", u64::from(before.pc), u64::from(after.pc));
    push("SP", u64::from(before.sp), u64::from(after.sp));
    push("A", u64::from(before.a), u64::from(after.a));
    push("F", u64::from(before.f), u64::from(after.f));
    push("B", u64::from(before.b), u64::from(after.b));
    push("C", u64::from(before.c), u64::from(after.c));
    push("D", u64::from(before.d), u64::from(after.d));
    push("E", u64::from(before.e), u64::from(after.e));
    push("H", u64::from(before.h), u64::from(after.h));
    push("L", u64::from(before.l), u64::from(after.l));
    push("IME", u64::from(before_ime), u64::from(after_ime));
    changes
}

fn apply_transcript_changes(
    system: &mut System<Gb>,
    changes: &[MutationChange],
    undo: bool,
) -> Result<(), DebugError> {
    // Phase 1: verify exact state match before applying any byte or register.
    let before_ime = system.gb_ime();
    let mut reg_target = (system.gb_registers(), before_ime);
    let mut has_reg = false;
    for change in changes {
        match change {
            MutationChange::Memory {
                space,
                address,
                before,
                after,
            } => {
                let expected = if undo { after } else { before };
                let start = usize::try_from(*address).map_err(|_| DebugError::Unavailable)?;
                for (i, &want) in expected.iter().enumerate() {
                    let cur = peek_physical_byte(system, *space, start + i)
                        .ok_or(DebugError::Unavailable)?;
                    if cur != want {
                        return Err(DebugError::Unavailable);
                    }
                }
            }
            MutationChange::Register {
                name,
                before,
                after,
                ..
            } => {
                if !system.gb_at_instruction_start() {
                    return Err(DebugError::Unavailable);
                }
                has_reg = true;
                let expected = if undo { *after } else { *before };
                let replacement = if undo { *before } else { *after };
                let current = read_named_reg(system.gb_registers(), system.gb_ime(), name)
                    .ok_or(DebugError::Unavailable)?;
                if current != expected {
                    return Err(DebugError::Unavailable);
                }
                apply_register_poke(&mut reg_target.0, &mut reg_target.1, name, replacement)?;
            }
        }
    }

    // Phase 2: apply verified memory and register updates.
    let mut bumped = false;
    for change in changes {
        if let MutationChange::Memory {
            space,
            address,
            before,
            after,
        } = change
        {
            let region = writable_region(*space)?;
            let start = usize::try_from(*address).map_err(|_| DebugError::Unavailable)?;
            let target = if undo { before } else { after };
            for (i, &byte) in target.iter().enumerate() {
                let prev = system
                    .gb_debug_write_physical(region, start + i, byte, !bumped)
                    .map_err(map_mutation_error)?;
                if prev != byte {
                    bumped = true;
                }
            }
        }
    }
    if has_reg {
        system
            .gb_debug_poke_registers(
                reg_target.0,
                (reg_target.1 != before_ime).then_some(reg_target.1),
            )
            .map_err(map_mutation_error)?;
    }
    Ok(())
}

fn read_named_reg(regs: Sm83Registers, ime: bool, name: &str) -> Option<u64> {
    Some(match name {
        "PC" => u64::from(regs.pc),
        "SP" => u64::from(regs.sp),
        "A" => u64::from(regs.a),
        "F" => u64::from(regs.f),
        "B" => u64::from(regs.b),
        "C" => u64::from(regs.c),
        "D" => u64::from(regs.d),
        "E" => u64::from(regs.e),
        "H" => u64::from(regs.h),
        "L" => u64::from(regs.l),
        "IME" => u64::from(ime),
        _ => return None,
    })
}

/// Evaluate a Game Boy address expression against `system` side-effect-free.
///
/// # Errors
/// Returns `InvalidCondition` on parse error or `Unavailable` on evaluation error.
pub(crate) fn evaluate_gb_expression(system: &System<Gb>, source: &str) -> Result<i64, DebugError> {
    let expr = GbExpression::compile(source).map_err(|diag| DebugError::InvalidCondition {
        offset: diag.offset,
    })?;
    GbExpressionContext::evaluate_system(&expr, system, None).map_err(|_| DebugError::Unavailable)
}

/// Format a [`GbBankedAddress`] for display.
#[must_use]
pub fn format_gb_banked_address(address: GbBankedAddress) -> String {
    format!("{address}")
}

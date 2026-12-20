// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color non-generic debugger observer (`GbSharedObserver`),
//! bank-aware address resolution, side-effect-free inspection, and gated debug
//! mutation primitives (`#819`, ADR-0013, ADR-0025).
//!
//! # Observer contract
//!
//! [`GbSharedObserver`] is a single concrete, non-generic multiplexer. All
//! collectors, breakpoints, watchpoints, and stepping goals route through it so
//! adding future GB debugger collectors (`#826`–`#838`) never adds generic
//! scheduler monomorphisations or touches the Mega Drive observer budget.
//!
//! - **Zero-cost when off**: when [`GbSharedObserver::is_active`] is `false`,
//!   [`crate::System::gb_run_frame_debug`] dispatches straight to the unmodified
//!   `Play` fast path (`DEBUG = false`).
//! - **Passive**: enabling any subset of collectors never alters emulation
//!   state, timings, or canonical A/V digests.
//! - **ADR-0013 stop and replay**: [`crate::System::gb_run_frame_debug`] uses
//!   the same exclusive-cut discovery, recovery rollback, retain replay, and
//!   equal-cut tie probe as `gb_run_frame_stoppable`, rewinding observer state
//!   and collector logs whenever a tentative pass is rolled back.

use alloc::{boxed::Box, vec::Vec};
use core::fmt;

use top_bus::guest::GuestDiagnostic;
use top_state::StateError;
use top_time::{GbTimebase, Time};

pub use top_sm83::{
    Dormant as Sm83Dormant, Kind as Sm83CycleKind, Registers as Sm83Registers,
    Role as Sm83CycleRole,
};

use super::fault_probe::{FaultProbe, Mark as FaultMark};
use super::{
    ArbitrationStrobe, BootRom, CGB_VRAM_LEN, CGB_WRAM_LEN, CartInspect, CpuAccessDecision,
    DMG_VRAM_LEN, DMG_WRAM_LEN, Gb, GbDmaState, GbDrainedFrameEvents, GbFrameBoundary,
    GbFrameWorkspace, GbPpu, GbRetain, HRAM_LEN, Machine, MapperKind, OAM_LEN, StandaloneOutput,
    debug_events::{
        GbBeamSample, GbEventCollector, GbEventCollectorMark, GbOamDmaPre, GbPpuDotPre, GbStatPre,
        GbVramDmaBurstInfo,
    },
};
use crate::{Composition, Execution, Play, Rewind, System};

/// Maximum number of retained events in [`GbSharedObserver`]'s bounded log.
pub const MAX_OBSERVED_EVENTS: usize = 16_384;

/// Reserved rule ID reported by built-in Game Boy homebrew debug hooks (`ld b,b` / `ld d,d`).
pub const HOMEBREW_RULE_ID: u64 = 0;

/// Opt-in Game Boy homebrew debug hooks on [`GbSharedObserver`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct GbHomebrewHooks(u8);

impl GbHomebrewHooks {
    /// Both `ld b,b` breakpoints and `ld d,d` debug messages disabled.
    pub const NONE: Self = Self(0);
    /// Stop execution on SM83 `ld b,b` (`$40`) source breakpoints.
    pub const LD_BB_BREAK: Self = Self(1 << 0);
    /// Trigger structured `ld d,d` (`$52`) homebrew debug-message capture.
    pub const LD_DD_MESSAGE: Self = Self(1 << 1);

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Architectural memory region resolved for a Game Boy 16-bit bus address.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum GbMemoryRegion {
    Boot,
    Rom0,
    RomX,
    Vram,
    Sram,
    Wram0,
    WramX,
    Oam,
    Unused,
    Io,
    Hram,
    Ie,
}

impl GbMemoryRegion {
    /// Short label for display and diagnostics.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Boot => "BOOT",
            Self::Rom0 => "ROM0",
            Self::RomX => "ROMX",
            Self::Vram => "VRAM",
            Self::Sram => "SRAM",
            Self::Wram0 => "WRAM0",
            Self::WramX => "WRAMX",
            Self::Oam => "OAM",
            Self::Unused => "UNUSED",
            Self::Io => "IO",
            Self::Hram => "HRAM",
            Self::Ie => "IE",
        }
    }
}

/// Bank-qualified Game Boy address formatted canonically as `BB:AAAA`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct GbBankedAddress {
    pub region: GbMemoryRegion,
    pub bank: u16,
    pub addr: u16,
}

impl GbBankedAddress {
    #[must_use]
    pub const fn new(region: GbMemoryRegion, bank: u16, addr: u16) -> Self {
        Self { region, bank, addr }
    }
}

impl fmt::Display for GbBankedAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02X}:{:04X}", self.bank, self.addr)
    }
}

/// Side-effect-free PPU beam position at the current cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GbBeam {
    pub frame: u64,
    pub line: u8,
    pub dot: u16,
    pub mode: u8,
    pub lcd_enabled: bool,
}

/// Opt-in collector bitmask for [`GbSharedObserver`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct GbCollectorFlags(u32);

impl GbCollectorFlags {
    pub const NONE: Self = Self(0);
    pub const INSTRUCTIONS: Self = Self(1 << 0);
    pub const BUS_ACCESSES: Self = Self(1 << 1);
    pub const INTERRUPTS: Self = Self(1 << 2);
    pub const PPU_LINES: Self = Self(1 << 3);
    pub const FRAME_EVENTS: Self = Self(1 << 4);

    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub const fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }
}

/// One event captured by an opt-in collector inside [`GbSharedObserver`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbObservedEvent {
    Insn {
        at: u64,
        banked: GbBankedAddress,
        a: u8,
        f: u8,
        sp: u16,
    },
    BusAccess {
        at: u64,
        banked: GbBankedAddress,
        kind: Sm83CycleKind,
        role: Sm83CycleRole,
        data: u8,
    },
    Interrupt {
        at: u64,
        irq_bit: u8,
        vector: u16,
    },
    PpuLine {
        at: u64,
        line: u8,
        mode: u8,
    },
}

/// Access kind matched by a [`GbWatchRule`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbAccessKind {
    Execute,
    Read,
    Write,
}

/// Breakpoint or watchpoint installed in [`GbSharedObserver`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbWatchRule {
    pub rule_id: u64,
    pub kind: GbAccessKind,
    pub region: Option<GbMemoryRegion>,
    pub bank: Option<u16>,
    pub start: u16,
    pub end: u16,
    pub value: Option<u8>,
}

impl GbWatchRule {
    #[must_use]
    pub fn matches(&self, banked: GbBankedAddress, value: Option<u8>) -> bool {
        banked.addr >= self.start
            && banked.addr <= self.end
            && self.region.is_none_or(|region| region == banked.region)
            && self.bank.is_none_or(|bank| bank == banked.bank)
            && self.value.is_none_or(|expected| value == Some(expected))
    }
}

/// Stepping target armed in [`GbSharedObserver`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbStepGoal {
    Instruction,
    RunTo {
        pc: u16,
        bank: Option<u16>,
    },
    Over {
        return_pc: u16,
        return_bank: Option<u16>,
        caller_sp: u16,
    },
    Out {
        caller_sp: u16,
    },
    Line,
    Beam {
        line: u16,
        dot: u16,
    },
    Frame,
    NextInterrupt,
}

/// Armed step record tracked across passes and frames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbArmedStep {
    pub rule_id: u64,
    pub goal: GbStepGoal,
    pub start_edge: u64,
}

/// Reason a [`GbSharedObserver`] rule or step stopped execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbStopReason {
    Exec {
        banked: GbBankedAddress,
    },
    Access {
        banked: GbBankedAddress,
        write: bool,
        data: u8,
    },
    Step {
        goal: GbStepGoal,
        banked: GbBankedAddress,
    },
    Interrupt {
        irq_bit: u8,
        vector: u16,
    },
    FieldEnd {
        sequence: u64,
    },
    /// Opt-in SM83 `ld b,b` (`$40`) source breakpoint.
    HomebrewBreak {
        banked: GbBankedAddress,
    },
    /// Opt-in SM83 `ld d,d` (`$52`) structured debug-message trigger.
    HomebrewMessage {
        banked: GbBankedAddress,
    },
}

/// Exact site of a Game Boy debugger stop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbStopSite {
    Exec {
        banked: GbBankedAddress,
    },
    Access {
        banked: GbBankedAddress,
        write: bool,
        data: u8,
    },
    Interrupt {
        irq_bit: u8,
        vector: u16,
    },
    Beam {
        line: u8,
        dot: u16,
    },
    FieldEnd {
        sequence: u64,
    },
}

impl GbStopSite {
    const fn order(self) -> u8 {
        match self {
            Self::Beam { .. } => 0,
            Self::Exec { .. } => 1,
            Self::Access { .. } => 2,
            Self::Interrupt { .. } => 3,
            Self::FieldEnd { .. } => 4,
        }
    }
}

/// One stop produced by [`System::gb_run_frame_debug`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbStopHit {
    pub site: GbStopSite,
    pub at: Time,
    pub occurrence: u64,
    pub rule_id: u64,
    pub reason: GbStopReason,
    pub pending: bool,
}

/// Outcome of a debugged frame run.
#[derive(Debug, Eq, PartialEq)]
pub enum GbDebugOutcome {
    Reached(Time),
    Stopped { cut: Time, stops: Vec<GbStopHit> },
    InvalidTarget,
    StateError(StateError),
}

/// Result of [`System::gb_run_frame_debug`].
#[derive(Debug, Eq, PartialEq)]
pub struct GbDebugRun {
    pub outcome: GbDebugOutcome,
    pub boundary: Option<GbFrameBoundary>,
}

/// Errors returned by gated Game Boy debug mutation primitives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbMutationError {
    Provisional,
    NotAtInstructionBoundary,
    ReadOnlyRegion,
    OutOfRange,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GbPass {
    Armed,
    Retain,
    Ties,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct GbDebugHistory {
    instance: u64,
    epoch: u64,
    admissions: u64,
    cut: Time,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct GbResumeKey {
    site: GbStopSite,
    at: u64,
    occurrence: u64,
    rule_id: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingHit {
    hit: GbStopHit,
    cut: u64,
}

/// Rewind snapshot for [`GbSharedObserver`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbObserverMark {
    faults: Option<FaultMark>,
    events_len: usize,
    dropped_events: u64,
    last_opcode: Option<u8>,
    saw_return: bool,
    insn_occ: u64,
    access_occ: u64,
    irq_occ: u64,
    line_occ: u64,
    frame_events: GbEventCollectorMark,
}

/// Non-generic concrete observer multiplexer for Game Boy / Game Boy Color.
#[derive(Debug, Default)]
pub struct GbSharedObserver {
    faults: Option<Box<FaultProbe>>,
    faults_suspended: bool,
    collectors: GbCollectorFlags,
    homebrew_hooks: GbHomebrewHooks,
    exec_rules: Vec<GbWatchRule>,
    read_rules: Vec<GbWatchRule>,
    write_rules: Vec<GbWatchRule>,
    step: Option<GbArmedStep>,
    frame_step: Option<u64>,
    events: Vec<GbObservedEvent>,
    dropped_events: u64,
    frame_events: GbEventCollector,
    last_opcode: Option<u8>,
    saw_return: bool,
    pass: Option<GbPass>,
    from_edge: u64,
    stop_at: u64,
    last_executed_at: Option<u64>,
    hits: Vec<PendingHit>,
    insn_occ: u64,
    access_occ: u64,
    irq_occ: u64,
    line_occ: u64,
    history: Option<GbDebugHistory>,
    resume: Vec<GbResumeKey>,
}

impl GbSharedObserver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// True when any breakpoint, watchpoint, step, or collector is enabled.
    /// When false, [`System::gb_run_frame_debug`] takes the unmodified `Play` path.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        !self.collectors.is_empty()
            || !self.homebrew_hooks.is_empty()
            || !self.exec_rules.is_empty()
            || !self.read_rules.is_empty()
            || !self.write_rules.is_empty()
            || self.step.is_some()
            || self.frame_step.is_some()
            || (self.faults.is_some() && !self.faults_suspended)
    }

    /// Turn on passive guest-fault observation.
    pub fn start_faults(&mut self, system: &System<Gb>) {
        if self.faults.is_none() {
            let cold = system.cut().edge == 0 && system.gb_debug_epoch() == 0;
            self.faults = Some(Box::new(FaultProbe::new(&system.machine.sys, cold)));
        }
    }

    /// Stop observing and discard the debugger-side findings.
    pub fn stop_faults(&mut self) {
        self.faults = None;
    }

    /// Whether passive guest-fault observation is enabled.
    #[must_use]
    pub const fn faults_enabled(&self) -> bool {
        self.faults.is_some()
    }

    /// Skip diagnostics for a host-side speculative run.
    pub const fn suspend_faults(&mut self, suspended: bool) {
        self.faults_suspended = suspended;
    }

    /// Retained findings and whether the read-before-write rule is armed.
    #[must_use]
    pub fn faults(&self) -> Option<(&[GuestDiagnostic], bool)> {
        let probe = self.faults.as_deref()?;
        Some((probe.found(), probe.ram_armed()))
    }

    /// Clear the findings and release the report-once mask.
    pub fn clear_faults(&mut self) {
        if let Some(probe) = &mut self.faults {
            probe.rearm();
        }
    }

    /// Forget the prior timeline after a load or debugger mutation.
    pub fn invalidate_faults(&mut self) {
        if let Some(probe) = &mut self.faults {
            probe.reset();
            probe.rearm();
        }
    }

    /// Take new findings without clearing the debugger history.
    #[must_use]
    pub fn take_faults(&mut self) -> Vec<GuestDiagnostic> {
        self.faults
            .as_deref_mut()
            .map_or_else(Vec::new, FaultProbe::take)
    }

    pub(super) fn fault_probe(&mut self) -> Option<&mut FaultProbe> {
        if self.faults_suspended || self.pass == Some(GbPass::Ties) {
            None
        } else {
            self.faults.as_deref_mut()
        }
    }

    #[must_use]
    pub const fn homebrew_hooks(&self) -> GbHomebrewHooks {
        self.homebrew_hooks
    }

    pub fn set_homebrew_hooks(&mut self, hooks: GbHomebrewHooks) {
        if self.homebrew_hooks != hooks {
            self.homebrew_hooks = hooks;
            self.resume.retain(|key| key.rule_id != HOMEBREW_RULE_ID);
        }
    }

    pub(super) const fn wants_homebrew_hooks(&self) -> bool {
        !self.homebrew_hooks.is_empty()
    }

    #[must_use]
    pub const fn collectors(&self) -> GbCollectorFlags {
        self.collectors
    }

    pub const fn set_collectors(&mut self, flags: GbCollectorFlags) {
        self.collectors = flags;
    }

    #[must_use]
    pub fn events(&self) -> &[GbObservedEvent] {
        &self.events
    }

    #[must_use]
    pub const fn dropped_events(&self) -> u64 {
        self.dropped_events
    }

    pub fn clear_events(&mut self) {
        self.events.clear();
        self.dropped_events = 0;
    }

    /// Drain retained frame events and completed scanline timelines accumulated
    /// since the previous drain, keeping in-progress scanline and DMA spans alive.
    pub fn take_frame_events(&mut self) -> GbDrainedFrameEvents {
        self.frame_events.take_drained()
    }

    /// Discard all buffered frame events, scanlines, and in-progress DMA state.
    pub fn clear_frame_events(&mut self) {
        self.frame_events.clear_all();
    }

    #[must_use]
    pub(super) const fn wants_frame_events(&self) -> bool {
        self.collectors.contains(GbCollectorFlags::FRAME_EVENTS)
    }

    const fn recording_frame_events(&self) -> bool {
        self.wants_frame_events() && !matches!(self.pass, Some(GbPass::Ties))
    }

    pub(super) fn on_frame_ppu_dot(&mut self, at: u64, pre: GbPpuDotPre, ppu: &GbPpu) {
        if self.recording_frame_events() {
            self.frame_events.on_ppu_dot(at, pre, ppu);
        }
    }

    pub(super) fn on_frame_lcd_off(&mut self) {
        if self.recording_frame_events() {
            self.frame_events.on_lcd_off();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_frame_bus_access(
        &mut self,
        at: u64,
        beam: GbBeamSample,
        proposal: top_sm83::Proposal,
        data: u8,
        decision: CpuAccessDecision,
        strobe: ArbitrationStrobe,
        fallback_pc: GbBankedAddress,
    ) {
        if self.recording_frame_events() {
            self.frame_events.on_bus_access(
                at,
                beam,
                proposal,
                data,
                decision,
                strobe,
                fallback_pc,
            );
        }
    }

    pub(super) fn on_frame_stat_flush(
        &mut self,
        at: u64,
        pre: GbStatPre,
        ppu: &GbPpu,
        vblank_irq: bool,
        stat_irq: bool,
        fallback_pc: GbBankedAddress,
    ) {
        if self.recording_frame_events() {
            self.frame_events
                .on_stat_flush(at, pre, ppu, vblank_irq, stat_irq, fallback_pc);
        }
    }

    pub(super) fn on_frame_oam_dma_end_m_cycle(
        &mut self,
        at: u64,
        beam: GbBeamSample,
        pre: GbOamDmaPre,
        dma: &GbDmaState,
        fallback_pc: GbBankedAddress,
    ) {
        if self.recording_frame_events() {
            self.frame_events
                .on_oam_dma_end_m_cycle(at, beam, pre, dma, fallback_pc);
        }
    }

    pub(super) const fn on_frame_oam_dma_byte(&mut self) {
        if self.recording_frame_events() {
            self.frame_events.on_oam_dma_byte();
        }
    }

    pub(super) fn on_frame_oam_dma_finish(&mut self, at: u64, completed: bool) {
        if self.recording_frame_events() {
            self.frame_events.finish_oam_dma(at, completed);
        }
    }

    pub(super) fn on_frame_vram_dma_start(&mut self, info: GbVramDmaBurstInfo) {
        if self.recording_frame_events() {
            self.frame_events.on_vram_dma_start(info);
        }
    }

    pub(super) const fn on_frame_vram_dma_byte(&mut self) {
        if self.recording_frame_events() {
            self.frame_events.on_vram_dma_byte();
        }
    }

    pub(super) fn on_frame_vram_dma_end(&mut self, at: u64) {
        if self.recording_frame_events() {
            self.frame_events.on_vram_dma_end(at);
        }
    }

    pub fn add_rule(&mut self, rule: GbWatchRule) {
        self.remove_rule(rule.rule_id);
        match rule.kind {
            GbAccessKind::Execute => self.exec_rules.push(rule),
            GbAccessKind::Read => self.read_rules.push(rule),
            GbAccessKind::Write => self.write_rules.push(rule),
        }
    }

    pub fn remove_rule(&mut self, rule_id: u64) {
        self.exec_rules.retain(|rule| rule.rule_id != rule_id);
        self.read_rules.retain(|rule| rule.rule_id != rule_id);
        self.write_rules.retain(|rule| rule.rule_id != rule_id);
        self.resume.retain(|key| key.rule_id != rule_id);
    }

    pub fn clear_rules(&mut self) {
        self.exec_rules.clear();
        self.read_rules.clear();
        self.write_rules.clear();
        self.resume.clear();
    }

    #[must_use]
    pub const fn step(&self) -> Option<GbArmedStep> {
        self.step
    }

    pub fn set_step(&mut self, step: Option<GbArmedStep>) {
        if let Some(prev) = self.step {
            self.resume.retain(|key| key.rule_id != prev.rule_id);
        }
        self.step = step;
        self.saw_return = false;
        self.last_opcode = None;
    }

    pub fn clear_step(&mut self) {
        self.set_step(None);
    }

    pub const fn set_frame_step(&mut self, rule_id: Option<u64>) {
        self.frame_step = rule_id;
    }

    pub fn invalidate_history(&mut self) {
        self.history = None;
        self.resume.clear();
        self.saw_return = false;
        self.last_opcode = None;
    }

    pub fn clear_resume(&mut self) {
        self.resume.clear();
    }

    /// Record pending stops so resuming from the same cut waives them once.
    pub fn install_resume(&mut self, stops: &[GbStopHit]) {
        let mut pending = stops.iter().filter(|stop| stop.pending).peekable();
        if let Some(first) = pending.peek() {
            let cut_at = first.at.edge;
            self.resume.retain(|key| key.at == cut_at);
        }
        for stop in pending {
            let key = GbResumeKey {
                site: stop.site,
                at: stop.at.edge,
                occurrence: stop.occurrence,
                rule_id: stop.rule_id,
            };
            if !self.resume.contains(&key) {
                self.resume.push(key);
            }
        }
    }

    fn begin_pass(&mut self, pass: GbPass, from_edge: u64, stop_at: u64) {
        self.pass = Some(pass);
        self.from_edge = from_edge;
        self.stop_at = stop_at;
        self.last_executed_at = None;
        self.hits.clear();
    }

    pub(super) const fn stop_at(&self) -> u64 {
        self.stop_at
    }

    pub(super) const fn mark_executed(&mut self, at: u64) {
        self.last_executed_at = Some(at);
    }

    const fn overshot(&self, cut: u64) -> bool {
        match self.last_executed_at {
            Some(at) => at >= cut,
            None => false,
        }
    }

    fn push_event(&mut self, event: GbObservedEvent) {
        if self.pass == Some(GbPass::Ties) {
            return;
        }
        if self.events.len() < MAX_OBSERVED_EVENTS {
            self.events.push(event);
        } else {
            self.dropped_events = self.dropped_events.saturating_add(1);
        }
    }

    fn is_waived(&self, site: GbStopSite, at: u64, occurrence: u64, rule_id: u64) -> bool {
        self.resume.iter().any(|key| {
            key.site == site
                && key.at == at
                && key.occurrence == occurrence
                && key.rule_id == rule_id
        })
    }

    fn record_hit(
        &mut self,
        site: GbStopSite,
        at: u64,
        cut: u64,
        occurrence: u64,
        rule_id: u64,
        reason: GbStopReason,
    ) {
        let pending = cut == at;
        if cut < self.from_edge {
            return;
        }
        if pending && self.is_waived(site, at, occurrence, rule_id) {
            return;
        }
        if self.pass == Some(GbPass::Armed) && cut <= self.stop_at {
            self.stop_at = cut;
        }
        self.hits.push(PendingHit {
            hit: GbStopHit {
                site,
                at: Time::gb(at),
                occurrence,
                rule_id,
                reason,
                pending,
            },
            cut,
        });
    }

    pub(super) const fn wants_beam_events(&self) -> bool {
        self.collectors.contains(GbCollectorFlags::PPU_LINES)
            || matches!(
                self.step,
                Some(GbArmedStep {
                    goal: GbStepGoal::Line | GbStepGoal::Beam { .. },
                    ..
                })
            )
    }

    pub(super) const fn wants_opcode(&self) -> bool {
        matches!(
            self.step,
            Some(GbArmedStep {
                goal: GbStepGoal::Out { .. },
                ..
            })
        )
    }

    pub(super) fn on_ppu_dot(
        &mut self,
        at: u64,
        line: u8,
        dot: u16,
        mode: u8,
        banked_pc: GbBankedAddress,
    ) {
        if dot == 0 && self.collectors.contains(GbCollectorFlags::PPU_LINES) {
            self.push_event(GbObservedEvent::PpuLine { at, line, mode });
        }
        let Some(step) = self.step else {
            return;
        };
        if at <= step.start_edge {
            return;
        }
        let matched = match step.goal {
            GbStepGoal::Line => dot == 0,
            GbStepGoal::Beam {
                line: target_line,
                dot: target_dot,
            } => u16::from(line) == target_line && dot == target_dot,
            _ => false,
        };
        if matched {
            let occ = self.line_occ;
            self.line_occ = self.line_occ.wrapping_add(1);
            self.record_hit(
                GbStopSite::Beam { line, dot },
                at,
                at,
                occ,
                step.rule_id,
                GbStopReason::Step {
                    goal: step.goal,
                    banked: banked_pc,
                },
            );
        }
    }

    pub(super) fn on_insn_start(
        &mut self,
        at: u64,
        banked: GbBankedAddress,
        regs: Sm83Registers,
        completed_at: Option<u64>,
    ) {
        if self.recording_frame_events() {
            self.frame_events.on_insn_start(banked);
        }
        if let Some(faults) = self.fault_probe() {
            faults.instruction(regs.pc);
        }
        if self.collectors.contains(GbCollectorFlags::INSTRUCTIONS) {
            self.push_event(GbObservedEvent::Insn {
                at,
                banked,
                a: regs.a,
                f: regs.f,
                sp: regs.sp,
            });
        }
        let occ = self.insn_occ;
        self.insn_occ = self.insn_occ.wrapping_add(1);
        let cut = completed_at.map_or(at, |edge| edge.saturating_add(1).max(at));
        let site = GbStopSite::Exec { banked };

        if !self.exec_rules.is_empty() {
            let mut matched_ids = Vec::new();
            for rule in &self.exec_rules {
                if rule.matches(banked, None) {
                    matched_ids.push(rule.rule_id);
                }
            }
            for rule_id in matched_ids {
                self.record_hit(site, at, cut, occ, rule_id, GbStopReason::Exec { banked });
            }
        }

        let saw_return = core::mem::take(&mut self.saw_return);
        let Some(step) = self.step else {
            return;
        };
        if at <= step.start_edge {
            return;
        }
        let reached = match step.goal {
            GbStepGoal::Instruction => true,
            GbStepGoal::RunTo { pc, bank } => {
                banked.addr == pc && bank.is_none_or(|b| b == banked.bank)
            }
            GbStepGoal::Over {
                return_pc,
                return_bank,
                caller_sp,
            } => {
                banked.addr == return_pc
                    && return_bank.is_none_or(|b| b == banked.bank)
                    && stack_at_or_above(regs.sp, caller_sp)
            }
            GbStepGoal::Out { caller_sp } => saw_return && stack_above(regs.sp, caller_sp),
            GbStepGoal::Line
            | GbStepGoal::Beam { .. }
            | GbStepGoal::Frame
            | GbStepGoal::NextInterrupt => false,
        };
        if reached {
            self.record_hit(
                site,
                at,
                cut,
                occ,
                step.rule_id,
                GbStopReason::Step {
                    goal: step.goal,
                    banked,
                },
            );
        }
    }

    pub(super) fn on_homebrew_hook(
        &mut self,
        at: u64,
        banked: GbBankedAddress,
        completed_at: Option<u64>,
        is_message: bool,
    ) {
        let reason = if is_message {
            if !self.homebrew_hooks.contains(GbHomebrewHooks::LD_DD_MESSAGE) {
                return;
            }
            GbStopReason::HomebrewMessage { banked }
        } else {
            if !self.homebrew_hooks.contains(GbHomebrewHooks::LD_BB_BREAK) {
                return;
            }
            GbStopReason::HomebrewBreak { banked }
        };
        let occ = self.insn_occ.wrapping_sub(1);
        let cut = completed_at.map_or(at, |edge| edge.saturating_add(1).max(at));
        let site = GbStopSite::Exec { banked };
        self.record_hit(site, at, cut, occ, HOMEBREW_RULE_ID, reason);
    }

    pub(super) fn on_opcode_fetched(&mut self, opcode: u8) {
        self.last_opcode = Some(opcode);
        if matches!(opcode, 0xc0 | 0xc8 | 0xc9 | 0xd0 | 0xd8 | 0xd9) {
            self.saw_return = true;
        }
    }

    pub(super) fn on_bus_access(
        &mut self,
        at: u64,
        banked: GbBankedAddress,
        kind: Sm83CycleKind,
        role: Sm83CycleRole,
        data: u8,
    ) {
        if self.collectors.contains(GbCollectorFlags::BUS_ACCESSES) {
            self.push_event(GbObservedEvent::BusAccess {
                at,
                banked,
                kind,
                role,
                data,
            });
        }
        let write = match kind {
            Sm83CycleKind::Read if matches!(role, Sm83CycleRole::Data | Sm83CycleRole::Stack) => {
                false
            }
            Sm83CycleKind::Write => true,
            _ => return,
        };
        let rules = if write {
            &self.write_rules
        } else {
            &self.read_rules
        };
        if rules.is_empty() {
            return;
        }
        let mut matched_ids = Vec::new();
        for rule in rules {
            if rule.matches(banked, Some(data)) {
                matched_ids.push(rule.rule_id);
            }
        }
        if matched_ids.is_empty() {
            return;
        }
        let occ = self.access_occ;
        self.access_occ = self.access_occ.wrapping_add(1);
        let cut = at.saturating_add(1);
        let site = GbStopSite::Access {
            banked,
            write,
            data,
        };
        for rule_id in matched_ids {
            self.record_hit(
                site,
                at,
                cut,
                occ,
                rule_id,
                GbStopReason::Access {
                    banked,
                    write,
                    data,
                },
            );
        }
    }

    pub(super) fn on_interrupt(&mut self, at: u64, irq_bit: u8, vector: u16) {
        if self.collectors.contains(GbCollectorFlags::INTERRUPTS) {
            self.push_event(GbObservedEvent::Interrupt {
                at,
                irq_bit,
                vector,
            });
        }
        if let Some(step) = self.step
            && matches!(step.goal, GbStepGoal::NextInterrupt)
            && at >= step.start_edge
        {
            let occ = self.irq_occ;
            self.irq_occ = self.irq_occ.wrapping_add(1);
            let cut = at.saturating_add(1);
            self.record_hit(
                GbStopSite::Interrupt { irq_bit, vector },
                at,
                cut,
                occ,
                step.rule_id,
                GbStopReason::Interrupt { irq_bit, vector },
            );
        }
    }
}

impl Rewind for GbSharedObserver {
    type Mark = GbObserverMark;

    fn mark(&mut self) -> Self::Mark {
        GbObserverMark {
            faults: self.faults.as_deref().map(FaultProbe::mark),
            events_len: self.events.len(),
            dropped_events: self.dropped_events,
            last_opcode: self.last_opcode,
            saw_return: self.saw_return,
            insn_occ: self.insn_occ,
            access_occ: self.access_occ,
            irq_occ: self.irq_occ,
            line_occ: self.line_occ,
            frame_events: self.frame_events.mark(),
        }
    }

    fn rewind(&mut self, to: &Self::Mark) {
        if let Some((faults, mark)) = self.faults.as_deref_mut().zip(to.faults) {
            faults.rewind(mark);
        }
        self.events.truncate(to.events_len);
        self.dropped_events = to.dropped_events;
        self.last_opcode = to.last_opcode;
        self.saw_return = to.saw_return;
        self.insn_occ = to.insn_occ;
        self.access_occ = to.access_occ;
        self.irq_occ = to.irq_occ;
        self.line_occ = to.line_occ;
        self.frame_events.rewind(&to.frame_events);
    }
}

/// True when `current` is strictly above `caller` in SM83 descending-stack order.
#[must_use]
const fn stack_above(current: u16, caller: u16) -> bool {
    let delta = current.wrapping_sub(caller);
    delta >= 2 && delta < 0x8000
}

/// True when `current` is at or above `caller` in SM83 descending-stack order.
#[must_use]
const fn stack_at_or_above(current: u16, caller: u16) -> bool {
    let delta = current.wrapping_sub(caller);
    delta < 0x8000
}

impl Machine {
    /// Side-effect-free resolution of a 16-bit logical address to its active
    /// region and bank.
    #[must_use]
    pub(super) fn banked_address(&self, addr: u16) -> GbBankedAddress {
        let profile = self.profile();
        match addr {
            0x0000..=0x3fff => {
                if self.board.boot_overlay && BootRom::covers_addr(profile, addr) {
                    GbBankedAddress::new(GbMemoryRegion::Boot, 0, addr)
                } else {
                    GbBankedAddress::new(
                        GbMemoryRegion::Rom0,
                        self.cart.active_rom_banks()[0],
                        addr,
                    )
                }
            }
            0x4000..=0x7fff => {
                GbBankedAddress::new(GbMemoryRegion::RomX, self.cart.active_rom_banks()[1], addr)
            }
            0x8000..=0x9fff => {
                let bank = if profile.is_color() {
                    u16::from(self.ppu.cgb.vbk & 1)
                } else {
                    0
                };
                GbBankedAddress::new(GbMemoryRegion::Vram, bank, addr)
            }
            0xa000..=0xbfff => GbBankedAddress::new(
                GbMemoryRegion::Sram,
                u16::from(self.cart.active_ram_bank().unwrap_or(0)),
                addr,
            ),
            0xc000..=0xcfff | 0xe000..=0xefff => {
                GbBankedAddress::new(GbMemoryRegion::Wram0, 0, addr)
            }
            0xd000..=0xdfff | 0xf000..=0xfdff => {
                let bank = if profile.is_color() {
                    u16::from(self.board.effective_wram_bank())
                } else {
                    1
                };
                GbBankedAddress::new(GbMemoryRegion::WramX, bank, addr)
            }
            0xfe00..=0xfe9f => GbBankedAddress::new(GbMemoryRegion::Oam, 0, addr),
            0xfea0..=0xfeff => GbBankedAddress::new(GbMemoryRegion::Unused, 0, addr),
            0xff00..=0xff7f => GbBankedAddress::new(GbMemoryRegion::Io, 0, addr),
            0xff80..=0xfffe => GbBankedAddress::new(GbMemoryRegion::Hram, 0, addr),
            0xffff => GbBankedAddress::new(GbMemoryRegion::Ie, 0, addr),
        }
    }

    #[must_use]
    pub(super) const fn beam(&self) -> GbBeam {
        GbBeam {
            frame: match self.board.last_boundary {
                Some(boundary) => boundary.sequence,
                None => 0,
            },
            line: self.ppu.line,
            dot: self.ppu.dot,
            mode: self.ppu.physical_mode(),
            lcd_enabled: self.ppu.lcd_enabled(),
        }
    }

    #[must_use]
    pub(super) fn at_instruction_start(&self) -> bool {
        if self.cpu.instruction_boundary() {
            return true;
        }
        self.is_granted_base_fetch()
    }

    #[must_use]
    pub(super) fn is_granted_base_fetch(&self) -> bool {
        let Some((timing, false)) = self.cpu.granted() else {
            return false;
        };
        let Some(proposal) = self.cpu.proposal() else {
            return false;
        };
        if proposal.kind != Sm83CycleKind::Fetch || proposal.role != Sm83CycleRole::Opcode {
            return false;
        }
        // Distinguish `Stage::Fetch` from `Stage::Base` (`CbFetch`) without mutating
        // `self.cpu`: feeding `$76` to a temporary snapshot copy yields `Role::Dummy`
        // (`HALT`) in `Stage::Fetch` vs `Role::Data` (`BIT 6, (HL)`) in `CbFetch`.
        let Some(effect_at) = timing.effect else {
            return false;
        };
        let mut probe = top_sm83::Sm83::new(self.profile().sm83_model(), self.cpu.registers());
        if probe.restore(&self.cpu.snapshot()).is_err() {
            return false;
        }
        let effect = top_sm83::Effect {
            data: 0x76,
            if_before_write: self.board.if_reg,
        };
        if probe.effect(proposal.seq, effect_at, effect).is_err() {
            return false;
        }
        if probe
            .complete(proposal.seq, timing.end, self.cpu_inputs())
            .is_err()
        {
            return false;
        }
        probe
            .proposal()
            .is_some_and(|next| next.role == Sm83CycleRole::Dummy)
    }

    #[must_use]
    pub(super) fn peek_banked(
        &self,
        region: GbMemoryRegion,
        bank: u16,
        addr: u16,
        at: u64,
    ) -> Option<u8> {
        match region {
            GbMemoryRegion::Boot => self.boot.read(self.profile(), addr),
            GbMemoryRegion::Rom0 | GbMemoryRegion::RomX => {
                let offset = usize::from(bank) * 0x4000 + usize::from(addr & 0x3fff);
                self.cart.rom().get(offset).copied()
            }
            GbMemoryRegion::Vram => {
                let banks = if self.profile().is_color() { 2 } else { 1 };
                if usize::from(bank) >= banks {
                    return None;
                }
                let offset = usize::from(bank) * 0x2000 + usize::from(addr & 0x1fff);
                self.vram.get(offset)
            }
            GbMemoryRegion::Sram => {
                let ram = self.cart.ram_bytes();
                if ram.is_empty() {
                    return None;
                }
                let offset = usize::from(bank) * 0x2000 + usize::from(addr & 0x1fff);
                ram.get(offset).copied()
            }
            GbMemoryRegion::Wram0 => {
                if bank != 0 {
                    return None;
                }
                self.wram.get(usize::from(addr & 0x0fff))
            }
            GbMemoryRegion::WramX => {
                let max_banks = if self.profile().is_color() { 8 } else { 2 };
                if bank == 0 || usize::from(bank) >= max_banks {
                    return None;
                }
                let offset = usize::from(bank) * 0x1000 + usize::from(addr & 0x0fff);
                self.wram.get(offset)
            }
            GbMemoryRegion::Oam => {
                let idx = usize::from(addr.checked_sub(0xfe00)?);
                self.oam.get(idx)
            }
            GbMemoryRegion::Unused => (0xfea0..=0xfeff)
                .contains(&addr)
                .then(|| self.board.read_extra_oam(self.profile(), addr)),
            GbMemoryRegion::Io => (0xff00..=0xff7f)
                .contains(&addr)
                .then(|| self.peek(addr, at)),
            GbMemoryRegion::Hram => {
                let idx = usize::from(addr.checked_sub(0xff80)?);
                self.hram.get(idx)
            }
            GbMemoryRegion::Ie => (addr == 0xffff).then_some(self.board.ie_reg),
        }
    }
}

impl System<Gb> {
    /// Side-effect-free resolution of `addr` to its active region and bank.
    #[must_use]
    pub fn gb_banked_address(&self, addr: u16) -> GbBankedAddress {
        self.machine.sys.banked_address(addr)
    }

    /// Side-effect-free PPU beam snapshot at the current cut.
    #[must_use]
    pub const fn gb_beam(&self) -> GbBeam {
        self.machine.sys.beam()
    }

    /// Monotonic debug epoch bumped on admitted mutations and state loads.
    #[must_use]
    pub const fn gb_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    /// Whether the SM83 `EI` delay latch is armed.
    #[must_use]
    pub const fn gb_ei_armed(&self) -> bool {
        self.machine.sys.cpu.ei_armed()
    }

    /// Side-effect-free peek of a specific region/bank/address, even if that
    /// bank is not currently mapped onto the bus.
    #[must_use]
    pub fn gb_peek_banked(&self, region: GbMemoryRegion, bank: u16, addr: u16) -> Option<u8> {
        self.machine
            .sys
            .peek_banked(region, bank, addr, self.cut().edge)
    }

    /// Physical length of the writable WRAM backing block (`8 KiB` DMG, `32 KiB` CGB).
    #[must_use]
    pub const fn gb_wram_len(&self) -> usize {
        if self.gb_profile().is_color() {
            CGB_WRAM_LEN
        } else {
            DMG_WRAM_LEN
        }
    }

    /// Physical length of the VRAM backing block (`8 KiB` DMG, `16 KiB` CGB).
    #[must_use]
    pub const fn gb_vram_len(&self) -> usize {
        if self.gb_profile().is_color() {
            CGB_VRAM_LEN
        } else {
            DMG_VRAM_LEN
        }
    }

    /// True when the SM83 stands at an instruction boundary or before an
    /// un-strobed base opcode fetch (`Stage::Fetch`, never `CbFetch`).
    #[must_use]
    pub fn gb_at_instruction_start(&self) -> bool {
        self.machine.sys.at_instruction_start()
    }

    /// Write one byte to writable physical storage for gated debugger edits and freezes.
    /// Returns the previous byte value.
    ///
    /// # Errors
    /// Rejects provisional cuts, read-only regions, absent SRAM, and out-of-range offsets.
    pub fn gb_debug_write_physical(
        &mut self,
        region: GbMemoryRegion,
        offset: usize,
        value: u8,
        bump_epoch: bool,
    ) -> Result<u8, GbMutationError> {
        if self.machine.canonical().is_err() {
            return Err(GbMutationError::Provisional);
        }
        let sys = &mut self.machine.sys;
        let (previous, stored) = match region {
            GbMemoryRegion::Wram0 | GbMemoryRegion::WramX => {
                let old = sys.wram.get(offset).ok_or(GbMutationError::OutOfRange)?;
                if old != value {
                    let _ = sys.wram.set(offset, value);
                }
                (old, value)
            }
            GbMemoryRegion::Vram => {
                let old = sys.vram.get(offset).ok_or(GbMutationError::OutOfRange)?;
                if old != value {
                    let _ = sys.vram.set(offset, value);
                }
                (old, value)
            }
            GbMemoryRegion::Oam => {
                if offset >= OAM_LEN {
                    return Err(GbMutationError::OutOfRange);
                }
                let old = sys.oam.get(offset).ok_or(GbMutationError::OutOfRange)?;
                if old != value {
                    let _ = sys.oam.set(offset, value);
                }
                (old, value)
            }
            GbMemoryRegion::Hram => {
                if offset >= HRAM_LEN {
                    return Err(GbMutationError::OutOfRange);
                }
                let old = sys.hram.get(offset).ok_or(GbMutationError::OutOfRange)?;
                if old != value {
                    let _ = sys.hram.set(offset, value);
                }
                (old, value)
            }
            GbMemoryRegion::Ie => {
                if offset != 0 {
                    return Err(GbMutationError::OutOfRange);
                }
                let old = sys.board.ie_reg;
                sys.board.ie_reg = value;
                (old, value)
            }
            GbMemoryRegion::Sram => {
                let config = sys.cart.config();
                if config.ram_bytes == 0
                    || config.mapper == MapperKind::Tama5
                    || config.mapper.eeprom_bytes() != 0
                {
                    return Err(GbMutationError::Unavailable);
                }
                if offset >= config.ram_bytes {
                    return Err(GbMutationError::OutOfRange);
                }
                let masked = if config.mapper == MapperKind::Mbc2 {
                    value & 0x0f
                } else {
                    value
                };
                let ram = sys
                    .cart
                    .ram_block_mut()
                    .ok_or(GbMutationError::Unavailable)?;
                let old = ram.get(offset).ok_or(GbMutationError::OutOfRange)?;
                if old != masked {
                    let _ = ram.set(offset, masked);
                    if config.battery {
                        let scalars = sys.cart.scalars();
                        let _ = sys.cart.restore(&scalars);
                    }
                }
                (old, masked)
            }
            GbMemoryRegion::Boot
            | GbMemoryRegion::Rom0
            | GbMemoryRegion::RomX
            | GbMemoryRegion::Unused
            | GbMemoryRegion::Io => return Err(GbMutationError::ReadOnlyRegion),
        };
        if bump_epoch && previous != stored {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(previous)
    }

    /// Atomically replace SM83 architectural registers (and optionally `IME`)
    /// at an instruction start cut.
    ///
    /// # Errors
    /// Rejects provisional cuts or mid-instruction cuts where an opcode fetch
    /// has already taken effect or is mid-execution.
    pub fn gb_debug_poke_registers(
        &mut self,
        mut regs: Sm83Registers,
        ime: Option<bool>,
    ) -> Result<(), GbMutationError> {
        if self.machine.canonical().is_err() {
            return Err(GbMutationError::Provisional);
        }
        if !self.gb_at_instruction_start() {
            return Err(GbMutationError::NotAtInstructionBoundary);
        }
        regs.f &= 0xf0;
        let pending_grant = self.machine.sys.cpu.granted();
        let next_ime = ime.unwrap_or(self.machine.sys.cpu.ime());
        let next_ei = if ime.is_some() {
            false
        } else {
            self.machine.sys.cpu.ei_armed()
        };
        self.machine.sys.cpu.reset(regs);
        let _ = self.machine.sys.cpu.load_interrupt_state(next_ime, next_ei);
        if let Some((timing, false)) = pending_grant
            && let Some(proposal) = self.machine.sys.cpu.proposal()
        {
            let _ = self.machine.sys.cpu.grant(proposal.seq, timing);
        }
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Run one bounded logical frame with the non-generic [`GbSharedObserver`].
    ///
    /// When [`GbSharedObserver::is_active`] is `false`, delegates directly to
    /// the zero-cost `Play` path. When active, executes ADR-0013 exclusive-cut
    /// discovery, recovery rollback, retain replay, and equal-cut tie probing
    /// without altering emulation state or canonical digests.
    pub fn gb_run_frame_debug<S: GbRetain>(
        &mut self,
        observer: &mut GbSharedObserver,
        horizon: Time,
        workspace: &mut GbFrameWorkspace<'_>,
        output: Option<&mut S>,
    ) -> GbDebugRun {
        let from = self.cut();
        if !observer.is_active() {
            let run = match output {
                Some(writer) => self.gb_run_frame_video(&mut Play, horizon, workspace, writer),
                None => self.gb_run_frame_bounded(&mut Play, horizon, workspace),
            };
            let outcome = match run.outcome {
                crate::RunOutcome::Reached(cut) => GbDebugOutcome::Reached(cut),
                crate::RunOutcome::StateError(err) => GbDebugOutcome::StateError(err),
                _ => GbDebugOutcome::InvalidTarget,
            };
            return GbDebugRun {
                outcome,
                boundary: run.boundary,
            };
        }
        let outcome = self.run_frame_debug_inner(observer, horizon, workspace, output);
        let boundary = match &outcome {
            GbDebugOutcome::Reached(cut) | GbDebugOutcome::Stopped { cut, .. } => self
                .gb_last_frame_boundary()
                .filter(|b| b.at > from.edge && b.at == cut.edge),
            GbDebugOutcome::InvalidTarget | GbDebugOutcome::StateError(_) => None,
        };
        if !observer.faults_suspended
            && let Some(faults) = &mut observer.faults
            && matches!(
                outcome,
                GbDebugOutcome::Reached(_) | GbDebugOutcome::Stopped { .. }
            )
            && self.cut() != from
        {
            let cut = self.cut();
            faults.header(cut.edge);
            if boundary.is_some() {
                faults.frame_end(cut.edge);
            }
            faults.commit();
        }
        GbDebugRun { outcome, boundary }
    }

    #[allow(clippy::too_many_lines)]
    fn run_frame_debug_inner<S: GbRetain>(
        &mut self,
        observer: &mut GbSharedObserver,
        horizon: Time,
        workspace: &mut GbFrameWorkspace<'_>,
        mut output: Option<&mut S>,
    ) -> GbDebugOutcome {
        let from = self.cut();
        if Gb::reference_bounds(&self.machine.sys, from, horizon).is_none() {
            return GbDebugOutcome::InvalidTarget;
        }
        if let Err(error) = workspace
            .equality
            .check(&self.machine)
            .and_then(|()| self.save(workspace.recovery))
        {
            return GbDebugOutcome::StateError(error);
        }
        if from == horizon {
            return GbDebugOutcome::Reached(from);
        }

        // Sync or invalidate debug history when timeline or admissions changed.
        if let Some(history) = observer.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                observer.invalidate_history();
                if !observer.faults_suspended {
                    observer.invalidate_faults();
                }
            } else if history.admissions != self.debug_admissions {
                observer.clear_resume();
            }
        }

        // If stepping by line while LCD is off, bound the pass to one scanline
        // duration so `StepUnit::Line` always terminates deterministically.
        let lcd_off_line_step = matches!(
            observer.step,
            Some(GbArmedStep {
                goal: GbStepGoal::Line,
                ..
            })
        ) && !self.machine.sys.ppu.lcd_enabled();
        let pass_horizon = if lcd_off_line_step {
            Time::gb(horizon.edge.min(from.edge.saturating_add(GbTimebase::LINE)))
        } else {
            horizon
        };

        let table = Gb::table(crate::TableKind::Fast);
        let obs_mark = observer.mark();
        let prefix = output.as_deref().map(GbRetain::mark);

        // Pass 1: Armed discovery pass.
        observer.begin_pass(GbPass::Armed, from.edge, pass_horizon.edge);
        self.machine.begin_provisional();
        let cut_edge = {
            let mut play = Play;
            let mut run = Execution::new_reference(&mut play, pass_horizon, table);
            if let Some(writer) = output.as_deref_mut() {
                self.machine.sys.advance_observed::<Play, _, true>(
                    &mut run,
                    from.edge,
                    true,
                    false,
                    &mut StandaloneOutput(writer),
                    Some(observer),
                );
            } else {
                self.machine.sys.advance_observed::<Play, _, true>(
                    &mut run,
                    from.edge,
                    true,
                    false,
                    &mut StandaloneOutput(&mut ()),
                    Some(observer),
                );
            }
            run.stop_at.min(observer.stop_at())
        };
        let cut = Time::gb(cut_edge);

        let mut ties: Vec<GbStopHit> = observer
            .hits
            .iter()
            .filter(|entry| entry.cut == cut_edge)
            .map(|entry| entry.hit)
            .collect();

        // Pass 2: If discovery executed an edge >= cut (pre-edge pending stop),
        // roll back recovery + observer + output prefix and replay cleanly to cut.
        if observer.overshot(cut_edge) {
            observer.rewind(&obs_mark);
            if let Some((writer, mark)) = output.as_deref_mut().zip(prefix) {
                writer.resume(mark);
            }
            if let Err(error) = top_state::load(&mut self.machine, workspace.recovery) {
                return GbDebugOutcome::StateError(error);
            }
            observer.begin_pass(GbPass::Retain, from.edge, cut_edge);
            self.machine.begin_provisional();
            let mut play = Play;
            let mut retain = Execution::new_reference(&mut play, cut, table);
            if let Some(writer) = output.as_deref_mut() {
                self.machine.sys.advance_observed::<Play, _, true>(
                    &mut retain,
                    from.edge,
                    true,
                    false,
                    &mut StandaloneOutput(writer),
                    Some(observer),
                );
            } else {
                self.machine.sys.advance_observed::<Play, _, true>(
                    &mut retain,
                    from.edge,
                    true,
                    false,
                    &mut StandaloneOutput(&mut ()),
                    Some(observer),
                );
            }
            ties.retain(|hit| hit.at.edge < cut_edge);
        }

        self.machine.set_cut(cut);

        // Pass 3: Equal-cut tie probe for pending events exactly at `cut`.
        if let Err(error) = self.debug_equal_cut(observer, cut, workspace.equality, &mut ties) {
            observer.rewind(&obs_mark);
            if let Some((writer, mark)) = output.zip(prefix) {
                writer.resume(mark);
            }
            return GbDebugOutcome::StateError(
                top_state::load(&mut self.machine, workspace.recovery)
                    .err()
                    .unwrap_or(error),
            );
        }

        // LCD-off line step reached its synthetic scanline boundary.
        if lcd_off_line_step
            && cut == pass_horizon
            && cut.edge > from.edge
            && let Some(step) = observer.step
            && ties.iter().all(|hit| hit.rule_id != step.rule_id)
        {
            let banked = self.gb_banked_address(self.gb_registers().pc);
            let beam = self.gb_beam();
            ties.push(GbStopHit {
                site: GbStopSite::Beam {
                    line: beam.line,
                    dot: beam.dot,
                },
                at: cut,
                occurrence: 0,
                rule_id: step.rule_id,
                reason: GbStopReason::Step {
                    goal: step.goal,
                    banked,
                },
                pending: false,
            });
        }

        // Frame-end step or field rule when ending on a logical frame boundary.
        if let Some(boundary) = self
            .gb_last_frame_boundary()
            .filter(|b| b.at > from.edge && b.at == cut.edge)
        {
            let frame_rule = observer.frame_step.or_else(|| {
                observer
                    .step
                    .and_then(|step| matches!(step.goal, GbStepGoal::Frame).then_some(step.rule_id))
            });
            if let Some(rule_id) = frame_rule {
                ties.push(GbStopHit {
                    site: GbStopSite::FieldEnd {
                        sequence: boundary.sequence,
                    },
                    at: cut,
                    occurrence: boundary.sequence,
                    rule_id,
                    reason: GbStopReason::FieldEnd {
                        sequence: boundary.sequence,
                    },
                    pending: false,
                });
            }
        }

        observer.history = Some(GbDebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            observer.clear_resume();
        }
        ties.sort_by_key(|stop| {
            (
                stop.at.edge,
                stop.site.order(),
                stop.occurrence,
                stop.rule_id,
            )
        });
        if ties.is_empty() {
            GbDebugOutcome::Reached(cut)
        } else {
            GbDebugOutcome::Stopped { cut, stops: ties }
        }
    }

    fn debug_equal_cut(
        &mut self,
        observer: &mut GbSharedObserver,
        cut: Time,
        equality: &mut crate::Slot<Machine>,
        ties: &mut Vec<GbStopHit>,
    ) -> Result<(), StateError> {
        if cut.edge >= GbTimebase::HORIZON - 1 {
            return Ok(());
        }
        self.save(equality)?;
        let mark = observer.mark();
        let table = Gb::table(crate::TableKind::Fast);
        observer.begin_pass(GbPass::Ties, cut.edge, cut.edge + 1);
        self.machine.begin_provisional();
        let mut play = Play;
        let mut instant = Execution::new_reference(&mut play, Time::gb(cut.edge + 1), table);
        self.machine.sys.advance_observed::<Play, _, true>(
            &mut instant,
            cut.edge,
            false,
            false,
            &mut StandaloneOutput(&mut ()),
            Some(observer),
        );
        for entry in &observer.hits {
            if entry.cut == cut.edge && !ties.contains(&entry.hit) {
                ties.push(entry.hit);
            }
        }
        observer.rewind(&mark);
        top_state::load(&mut self.machine, equality)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn banked_address_formats_as_bb_aaaa() {
        let rom0 = GbBankedAddress::new(GbMemoryRegion::Rom0, 0x00, 0x0150);
        let romx = GbBankedAddress::new(GbMemoryRegion::RomX, 0x0a, 0x4000);
        let large = GbBankedAddress::new(GbMemoryRegion::RomX, 0x1ff, 0x7fff);
        let vram = GbBankedAddress::new(GbMemoryRegion::Vram, 0x01, 0x8000);
        assert_eq!(format!("{rom0}"), "00:0150");
        assert_eq!(format!("{romx}"), "0A:4000");
        assert_eq!(format!("{large}"), "1FF:7FFF");
        assert_eq!(format!("{vram}"), "01:8000");
    }

    #[test]
    fn shared_observer_inactive_by_default_and_rewinds_events() {
        let mut obs = GbSharedObserver::new();
        assert!(!obs.is_active());
        obs.set_collectors(GbCollectorFlags::INSTRUCTIONS);
        assert!(obs.is_active());
        let mark = obs.mark();
        obs.begin_pass(GbPass::Armed, 0, 100);
        obs.on_insn_start(
            16,
            GbBankedAddress::new(GbMemoryRegion::Rom0, 0, 0x0100),
            Sm83Registers::default(),
            None,
        );
        assert_eq!(obs.events().len(), 1);
        obs.rewind(&mark);
        assert!(obs.events().is_empty());
    }
}

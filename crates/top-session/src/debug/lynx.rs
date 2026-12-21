// SPDX-License-Identifier: MPL-2.0
//! Non-generic Atari Lynx debug observer multiplexer (`LynxSharedObserver`)
//! and 65SC02 disassembly helpers (`#414`, ADR-0013, ADR-0027 §12.2).
//!
//! # Monomorphization & LTO budget
//!
//! All Lynx debugger collectors, breakpoints, watchpoints, and stepping goals
//! route through the single concrete, non-generic [`LynxSharedObserver`] so
//! downstream Lynx debugger panels (`#415`..`#443`) never add extra generic
//! `Observer` instantiations of `System<Lynx>::run_lynx_stoppable*` and never
//! touch `Play` or the Mega Drive scheduler budget (`CONTRIBUTING.md`).
//!
//! - **Zero cost when off**: when [`LynxSharedObserver::is_active`] is `false`,
//!   `LynxSession` runs the unmodified `Play` path (`System::run_lynx_with_av`).
//! - **Passive**: enabling any subset of collectors never alters machine state,
//!   timing, or canonical `VID2`/`AUD1` digests.
//! - **ADR-0013 staging**: observations collected during tentative passes or the
//!   one-tick tie probe stage into rewindable vectors and commit only after the
//!   cut is retained.

use alloc::{
    boxed::Box,
    collections::{BTreeMap, VecDeque},
    format,
    string::String,
    vec::Vec,
};

use top_core::{
    Apply, CycleKind, Event, Flow, Observer, ProbeEvent, Rewind, RuleMatch, Time,
    lynx::{
        LYNX_APPLY_AUDIO_MONITOR, LYNX_APPLY_AUDIO_STEMS, LYNX_APPLY_CART_ACCESS,
        LYNX_APPLY_CPU_CYCLE, LYNX_APPLY_EVENT_BUS, LYNX_APPLY_EVENT_IRQ, LYNX_APPLY_FIELD_EDGE,
        LYNX_APPLY_IRQ_WAKE, LYNX_APPLY_LCD_DMA, LYNX_APPLY_MIKEY_TIMER, LYNX_APPLY_PALETTE_WRITE,
        LYNX_APPLY_SUZY_DONE, LYNX_APPLY_UART_TICK, lynx_scb_trace,
    },
};
use top_host_api::{
    ANY_EVENT_SOURCE, AccessKind, AccessPhase, AccessSpace, AddressSpace, AppliedWrite, CdlConfig,
    CdlFlags, CdlSummary, DebugCpu, DebugError, LYNX_SCB_STEP_EVENT, LastWriter, LynxBufferFlipLog,
    LynxEventsView, LynxScbLaunch, ProfilerView, Rule, RuleId, RuleSelector, RuleTrigger, SourceId,
    StepUnit, StopDetail, TraceConfig, TraceLogView, WriterOrigin, lynx as api,
};
use top_probe::m65sc02;

use super::cdl::PhysicalCdlSpace;
use super::lynx_audio::{AudioMark, AudioMonitor};
use super::lynx_buffers::{LynxBufferAddresses, LynxBufferFlipTracker};
use super::lynx_cpu::{INTERNAL_TIMER0_RETIME_ID, LynxCpuDebugger};
pub use super::lynx_cpu::{LYNX_CLAIM_SUZY_DONE, LYNX_EVENT_SUZY_DONE, LynxCpuRule};
use super::lynx_events::{LynxEventsCollector, LynxTailState};
use super::lynx_guest::LynxGuest;
use super::lynx_memory::{
    LynxCdl, LynxProfiler, LynxProfilerMark, LynxTrace, LynxTraceMark, LynxWriters,
};
use super::lynx_mikey::{HistoryMark, MikeyCollector};
use super::lynx_scb::ScbInspector;

/// Maximum number of retained non-trace events in [`LynxSharedObserver`].
pub const MAX_OBSERVED_EVENTS: usize = 16_384;

/// Single 65SC02 CPU descriptor for the Atari Lynx probe.
pub const CPUS: [DebugCpu; 1] = [DebugCpu {
    source: api::CPU,
    name: "65SC02",
    address_digits: 4,
    space: api::BUS,
    ram_start: 0x0200,
}];

/// Named event sources exposed by the Atari Lynx probe.
pub const SOURCES: [(SourceId, &str); 3] = [
    (api::CPU, "65SC02"),
    (api::SUZY, "Suzy"),
    (api::MIKEY, "Mikey"),
];

/// Named side-effect-free address spaces exposed by the Atari Lynx probe.
pub const SPACES: [(AddressSpace, &str); 8] = [
    (api::BUS, "65SC02 bus"),
    (api::DRAM, "Physical DRAM"),
    (api::MIKEY_REGS, "Mikey MMIO"),
    (api::SUZY_REGS, "Suzy MMIO"),
    (api::BOOT_ROM, "Boot ROM"),
    (api::CART_ROM, "Cartridge ROM"),
    (api::CART_NVRAM, "Cartridge NVRAM"),
    (api::EEPROM, "EEPROM"),
];

/// Opt-in collector bitmask fanned out by [`LynxSharedObserver`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct LynxCollectorFlags(u32);

impl LynxCollectorFlags {
    /// No telemetry collectors active.
    pub const NONE: Self = Self(0);
    /// 65SC02 instruction fetch + register snapshot trace (`#415`, `#434`, `#440`).
    pub const CPU_TRACE: Self = Self(1 << 0);
    /// 65SC02 and Suzy bus access & cycle timing trace (`#424`, `#429`, `#437`, `#440`).
    pub const BUS_TRACE: Self = Self(1 << 1);
    /// LCD DMA bursts, DRAM refresh stalls, `VBlank` edges, and raster/palette writes (`#419`, `#421`, `#424`).
    pub const RASTER_LCD_DMA: Self = Self(1 << 2);
    /// Suzy sprite engine DRAM transfers, control writes, and completion events (`#417`, `#419`, `#424`, `#437`).
    pub const SUZY_SPRITE: Self = Self(1 << 3);
    /// Mikey audio writes/stem changes and `ComLynx` UART ticks/register accesses (`#421`, `#426`, `#437`).
    pub const MIKEY_AUDIO_UART: Self = Self(1 << 4);
    /// SCB launch, preview, timing, and write attribution records.
    pub const SCB_INSPECTOR: Self = Self(1 << 5);
    /// Timer clocks and palette changes for the Mikey panels (#421).
    pub const MIKEY_PANELS: Self = Self(1 << 8);
    /// Line × time bus ownership, sleep, timer IRQ, and frame budget viewer (`#424`).
    pub const EVENT_VIEWER: Self = Self(1 << 9);
    /// Oscilloscope capture and informed audio presentation (#426).
    pub const AUDIO_PANEL: Self = Self(1 << 10);
    /// Memory tools: CDL, last writer, split-safe trace, and per-function profiler (`#429`).
    pub const MEMORY_TOOLS: Self = Self(1 << 11);
    /// Passive guest fault and diagnostic detectors (#437).
    pub const GUEST_DIAGNOSTICS: Self = Self(1 << 12);
    /// Every Lynx collector enabled simultaneously.
    pub const ALL: Self = Self(
        Self::CPU_TRACE.0
            | Self::BUS_TRACE.0
            | Self::RASTER_LCD_DMA.0
            | Self::SUZY_SPRITE.0
            | Self::MIKEY_AUDIO_UART.0
            | Self::SCB_INSPECTOR.0
            | Self::MIKEY_PANELS.0
            | Self::EVENT_VIEWER.0
            | Self::AUDIO_PANEL.0
            | Self::MEMORY_TOOLS.0
            | Self::GUEST_DIAGNOSTICS.0,
    );

    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits & Self::ALL.0)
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

/// One passive telemetry event captured by an opt-in collector inside [`LynxSharedObserver`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxObservedEvent {
    CpuInsn {
        at: u64,
        pc: u16,
        a: u8,
        x: u8,
        y: u8,
        s: u8,
        p: u8,
    },
    BusCycle {
        at: u64,
        master: u8,
        target: u16,
        addr: u16,
        kind: CycleKind,
        data: u8,
        wait_ticks: u16,
    },
    LcdDma {
        at: u64,
        is_lcd_dma: bool,
        dma_addr: u16,
        ticks: u8,
        raster: u8,
    },
    FieldEdge {
        at: u64,
        dispadr: u16,
        visible_lines: u8,
        field_index: u32,
    },
    IrqWake {
        at: u64,
        irq_pending: u8,
    },
    SuzyAccess {
        at: u64,
        addr: u16,
        write: bool,
        data: u8,
    },
    SuzyDone {
        at: u64,
        scb: u16,
        sprsys: u8,
    },
    MikeyAudioStems {
        at: u64,
        stems: [i8; 4],
        ultrasonic_mute: u8,
        mstereo: u8,
    },
    MikeyUartTick {
        at: u64,
        wire_high: bool,
        serctl: u8,
        serdat: u8,
    },
    MmioWrite {
        at: u64,
        addr: u16,
        data: u8,
    },
}

/// Stepping target armed in [`LynxSharedObserver`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StepGoal {
    Instruction,
    Source { origin_pc: u16 },
    Over { return_pc: u16, caller_sp: u8 },
    Out { caller_sp: u8 },
    RunTo { pc: u16 },
    Line,
    Field,
    SuzyDone,
    TimerIrq { timer: u8 },
}

/// Active step record tracked across passes and frames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ArmedStep {
    pub(crate) id: RuleId,
    pub(crate) unit: StepUnit,
    pub(crate) goal: StepGoal,
    pub(crate) start_edge: u64,
}

/// Rewind mark for [`LynxSharedObserver`], restoring every tentative pass or tie probe.
#[derive(Clone, Debug)]
pub struct LynxObserverMark {
    guest: Option<Box<LynxGuest>>,
    pending_events_len: usize,
    pending_scb_len: usize,
    pending_event_viewer_len: usize,
    mikey: [HistoryMark; 2],
    audio: Option<AudioMark>,
    trace: LynxTraceMark,
    pending_cdl_len: usize,
    profiler: LynxProfilerMark,
    pending_writers_len: usize,
    last_regs: Option<[u16; 6]>,
    last_pc: Option<u16>,
    saw_return: bool,
    suzy_done_seen: bool,
    irq_seq: u8,
}

/// Single concrete, non-generic observer multiplexer for Atari Lynx (`#414`, ADR-0027 §12.2).
///
/// Fans out opt-in collectors, breakpoints, watchpoints, and stepping without
/// multiplying `Inspect<...>` scheduler instantiations.
pub struct LynxSharedObserver {
    /// Optional start-tick filter for the legacy `attach_debugger(address)` watchpoint.
    pub after: u64,
    watch_before: Option<u32>,
    collectors: LynxCollectorFlags,
    lynx_ii: bool,
    rules: BTreeMap<RuleId, Rule>,
    source_pcs: BTreeMap<RuleId, Vec<u16>>,
    pub(crate) cpu: LynxCpuDebugger,
    step: Option<ArmedStep>,
    source_step_ranges: Vec<(u32, u32)>,
    scb_step: Option<RuleId>,
    scb: Option<Box<ScbInspector>>,
    guest: Option<Box<LynxGuest>>,
    last_regs: Option<[u16; 6]>,
    last_pc: Option<u16>,
    saw_return: bool,
    suzy_done_seen: bool,
    irq_seq: u8,
    events: VecDeque<LynxObservedEvent>,
    pending_events: Vec<LynxObservedEvent>,
    dropped_events: u64,
    pub(crate) mikey: MikeyCollector,
    pub(crate) audio: Option<Box<AudioMonitor>>,
    trace: LynxTrace,
    cdl: LynxCdl,
    profiler: LynxProfiler,
    writers: LynxWriters,
    buffer_tracker: Option<LynxBufferFlipTracker>,
    buffer_epoch: u64,
    event_viewer: Option<Box<LynxEventsCollector>>,
    event_viewer_epoch: u64,
}

impl Default for LynxSharedObserver {
    fn default() -> Self {
        Self::new(true)
    }
}

impl LynxSharedObserver {
    /// Construct a fresh idle observer multiplexer with zero collectors or rules armed.
    #[must_use]
    pub fn new(lynx_ii: bool) -> Self {
        Self {
            after: 0,
            watch_before: None,
            collectors: LynxCollectorFlags::NONE,
            lynx_ii,
            rules: BTreeMap::new(),
            source_pcs: BTreeMap::new(),
            cpu: LynxCpuDebugger::default(),
            step: None,
            source_step_ranges: Vec::new(),
            scb_step: None,
            scb: None,
            guest: None,
            last_regs: None,
            last_pc: None,
            saw_return: false,
            suzy_done_seen: false,
            irq_seq: 0,
            events: VecDeque::new(),
            pending_events: Vec::new(),
            dropped_events: 0,
            mikey: MikeyCollector::default(),
            audio: None,
            trace: LynxTrace::default(),
            cdl: LynxCdl::default(),
            profiler: LynxProfiler::default(),
            writers: LynxWriters::default(),
            buffer_tracker: None,
            buffer_epoch: 0,
            event_viewer: None,
            event_viewer_epoch: 0,
        }
    }

    /// True when any collector, rule, step, trace logger, CDL, profiler, last-writer
    /// tracker, or watchpoint is active. When `false`, `LynxSession` takes the
    /// unmodified `Play` path.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !self.collectors.is_empty()
            || self.watch_before.is_some()
            || !self.rules.is_empty()
            || self.step.is_some()
            || self.scb_step.is_some()
            || self.trace.is_active()
            || self.cdl.is_active()
            || self.profiler.is_active()
            || self.writers.is_active()
            || self.buffer_tracker.is_some()
    }

    const fn sync_memory_tools_flag(&mut self) {
        if self.trace.is_active()
            || self.cdl.is_active()
            || self.profiler.is_active()
            || self.writers.is_active()
        {
            self.collectors.insert(LynxCollectorFlags::MEMORY_TOOLS);
        } else {
            self.collectors.remove(LynxCollectorFlags::MEMORY_TOOLS);
        }
    }

    #[must_use]
    pub const fn collectors(&self) -> LynxCollectorFlags {
        self.collectors
    }

    pub fn set_collectors(&mut self, flags: LynxCollectorFlags) {
        if self.collectors.contains(LynxCollectorFlags::MIKEY_PANELS)
            && !flags.contains(LynxCollectorFlags::MIKEY_PANELS)
        {
            self.mikey.clear();
        }
        if !flags.contains(LynxCollectorFlags::EVENT_VIEWER) && self.event_viewer.take().is_some() {
            self.event_viewer_epoch = self.event_viewer_epoch.wrapping_add(1);
        }
        if flags.contains(LynxCollectorFlags::AUDIO_PANEL) {
            self.audio.get_or_insert_with(Box::default);
        } else {
            self.audio = None;
        }
        self.collectors = flags;
        if flags.contains(LynxCollectorFlags::GUEST_DIAGNOSTICS) {
            self.guest.get_or_insert_with(Box::default);
        } else {
            self.guest = None;
        }
        if !flags.contains(LynxCollectorFlags::SCB_INSPECTOR) {
            self.scb = None;
            self.scb_step = None;
        }
    }

    pub(crate) fn guest_power_on(&mut self, loaded: core::ops::Range<usize>) {
        if let Some(guest) = &mut self.guest {
            guest.power_on(loaded);
        }
    }

    pub(crate) fn guest_view(&self) -> Option<top_host_api::GuestFaultsView> {
        let guest = self.guest.as_ref()?;
        Some(top_host_api::GuestFaultsView {
            found: guest.found().to_vec(),
            ram_armed: guest.ram_armed(),
        })
    }

    pub(crate) fn take_guest(&mut self) -> Vec<top_host_api::guest::GuestDiagnostic> {
        self.guest
            .as_mut()
            .map_or_else(Vec::new, |guest| guest.take())
    }

    pub(crate) fn clear_guest(&mut self) -> Result<(), top_host_api::DebugError> {
        self.guest
            .as_mut()
            .ok_or(top_host_api::DebugError::Unavailable)?
            .clear();
        Ok(())
    }

    pub(crate) fn guest_external_write(&mut self, address: u16) {
        if let Some(guest) = &mut self.guest {
            guest.write_dram(address);
        }
    }

    pub(crate) fn prepare_events(&mut self, cut: Time, state: LynxTailState) {
        if !self.collectors.contains(LynxCollectorFlags::EVENT_VIEWER) {
            return;
        }
        if let Some(collector) = &mut self.event_viewer {
            collector.sync_if_needed(cut, state);
        } else {
            self.event_viewer_epoch = self.event_viewer_epoch.wrapping_add(1);
            self.event_viewer = Some(Box::new(LynxEventsCollector::new(
                self.event_viewer_epoch,
                cut,
                state,
            )));
        }
    }

    #[must_use]
    pub(crate) const fn event_viewer_enabled(&self) -> bool {
        self.collectors.contains(LynxCollectorFlags::EVENT_VIEWER) && self.event_viewer.is_some()
    }

    #[must_use]
    pub(crate) fn event_viewer_snapshot(&self, cut: Time) -> Option<LynxEventsView> {
        self.event_viewer.as_ref().map(|col| col.view(cut))
    }

    pub(crate) fn clear_event_viewer(&mut self, cut: Time, state: LynxTailState) -> bool {
        let Some(collector) = &mut self.event_viewer else {
            return false;
        };
        self.event_viewer_epoch = self.event_viewer_epoch.wrapping_add(1);
        collector.clear(self.event_viewer_epoch, cut, state);
        true
    }

    pub(crate) fn finish_event_frame(&mut self, sequence: u64, end: Time) {
        if let Some(collector) = &mut self.event_viewer {
            collector.finish_frame(sequence, end);
        }
    }

    pub(crate) fn prepare_scb(&mut self, cut: Time) {
        if self.collectors.contains(LynxCollectorFlags::SCB_INSPECTOR) && self.scb.is_none() {
            self.scb = Some(Box::new(ScbInspector::new(cut)));
        }
    }

    pub(crate) fn scb_launches(&self) -> Option<&VecDeque<LynxScbLaunch>> {
        self.scb.as_ref().map(|inspector| inspector.launches())
    }

    pub(crate) fn scb_last_writer(&self, address: u16) -> Option<LastWriter> {
        self.scb
            .as_ref()
            .map(|inspector| inspector.last_writer(address))
    }

    pub(crate) fn scb_external_write(&mut self, address: u16, value: u8, at: Time) {
        if let Some(inspector) = &mut self.scb {
            inspector.external_write(address, value, at);
        }
    }

    pub(crate) fn set_scb_step(&mut self, id: RuleId) {
        self.clear_step();
        self.scb_step = Some(id);
    }

    pub(crate) const fn step_pending(&self) -> bool {
        self.step.is_some() || self.scb_step.is_some()
    }

    pub(crate) const fn set_watch_before(&mut self, address: Option<u32>) {
        self.watch_before = address;
    }

    #[must_use]
    pub fn observed_events(&self) -> &VecDeque<LynxObservedEvent> {
        &self.events
    }

    #[must_use]
    pub const fn dropped_events(&self) -> u64 {
        self.dropped_events
    }

    pub fn clear_observed_events(&mut self) {
        self.events.clear();
        self.pending_events.clear();
        self.dropped_events = 0;
        self.mikey.clear();
    }

    pub(crate) fn rules(&self) -> &BTreeMap<RuleId, Rule> {
        &self.rules
    }

    pub(crate) fn insert_rule(&mut self, id: RuleId, rule: Rule) {
        self.rules.insert(id, rule);
    }

    pub(crate) fn insert_source_pcs(&mut self, id: RuleId, pcs: Vec<u16>) {
        self.source_pcs.insert(id, pcs);
    }

    pub(crate) fn drop_source_rules(&mut self) -> Vec<RuleId> {
        let ids: Vec<RuleId> = self.source_pcs.keys().copied().collect();
        for &id in &ids {
            let _ = self.source_pcs.remove(&id);
            let _ = self.rules.remove(&id);
            let _ = self.cpu.remove_rule(id);
        }
        ids
    }

    pub(crate) fn remove_rule(&mut self, id: RuleId) -> bool {
        if self.step.is_some_and(|step| step.id == id) || self.scb_step == Some(id) {
            self.clear_step();
            return true;
        }
        let removed_source = self.source_pcs.remove(&id).is_some();
        let removed_trigger = self.rules.remove(&id).is_some();
        let removed_meta = self.cpu.remove_rule(id);
        removed_source || removed_trigger || removed_meta
    }

    pub(crate) fn disable_rule_trigger(&mut self, id: RuleId) {
        let _ = self.source_pcs.remove(&id);
        let _ = self.rules.remove(&id);
    }

    pub(crate) const fn step(&self) -> Option<ArmedStep> {
        self.step
    }

    pub(crate) fn set_step(&mut self, step: Option<ArmedStep>) {
        self.scb_step = None;
        self.step = step;
        self.source_step_ranges.clear();
        self.saw_return = false;
        self.suzy_done_seen = false;
        self.irq_seq = 0;
    }

    pub(crate) fn set_source_step_ranges(&mut self, ranges: Vec<(u32, u32)>) {
        self.source_step_ranges = ranges;
    }

    pub(crate) const fn update_step_start_edge(&mut self, start_edge: u64) {
        if let Some(step) = &mut self.step {
            step.start_edge = start_edge;
        }
    }

    pub(crate) fn clear_step(&mut self) {
        self.scb_step = None;
        self.step = None;
        self.source_step_ranges.clear();
        self.saw_return = false;
        self.suzy_done_seen = false;
        self.irq_seq = 0;
        self.cpu.clear_step_limit();
    }

    pub(crate) const fn clear_suzy_done_seen(&mut self) {
        self.suzy_done_seen = false;
    }

    pub(crate) const fn clear_irq_seq(&mut self) {
        self.irq_seq = 0;
    }

    pub(crate) const fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.config()
    }

    pub(crate) fn set_trace_config(&mut self, config: Option<TraceConfig>) {
        self.trace.set_config(config);
        self.sync_memory_tools_flag();
    }

    pub(crate) fn clear_trace_log(&mut self) {
        self.trace.clear();
    }

    #[must_use]
    pub(crate) fn trace_view(&self) -> TraceLogView {
        self.trace.view()
    }

    pub(crate) fn cdl_config(&self) -> Option<CdlConfig> {
        self.cdl.config()
    }

    pub(crate) fn set_cdl_config(
        &mut self,
        config: Option<CdlConfig>,
        spaces: &[PhysicalCdlSpace],
    ) {
        self.cdl.set_config(config, spaces);
        self.sync_memory_tools_flag();
    }

    pub(crate) fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.cdl.read(space, offset, len)
    }

    #[must_use]
    pub(crate) fn cdl_summary(&self) -> CdlSummary {
        self.cdl.summary()
    }

    pub(crate) fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.cdl.clear()
    }

    pub(crate) const fn profiler_enabled(&self) -> bool {
        self.profiler.is_active()
    }

    pub(crate) fn set_profiler_enabled(&mut self, enabled: bool) {
        self.profiler.set_enabled(enabled);
        self.sync_memory_tools_flag();
    }

    pub(crate) fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        self.profiler.view()
    }

    pub(crate) fn clear_profiler(&mut self) -> Result<(), DebugError> {
        self.profiler.clear()
    }

    pub(crate) const fn last_writer_tracking(&self) -> bool {
        self.writers.is_active()
    }

    pub(crate) fn set_last_writer_tracking(
        &mut self,
        enabled: bool,
        cut: Time,
        spaces: &[(AddressSpace, usize)],
    ) {
        self.writers.set_enabled(enabled, cut, spaces);
        self.sync_memory_tools_flag();
    }

    pub(crate) fn tracked_last_writer(
        &self,
        space: AddressSpace,
        offset: u64,
    ) -> Result<LastWriter, DebugError> {
        self.writers.last_writer(space, offset)
    }

    pub(crate) fn record_external_write(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) {
        self.writers.record_external(space, address, bytes, at);
        if space == api::DRAM
            && let Ok(mut addr) = u16::try_from(address)
        {
            for &byte in bytes {
                self.scb_external_write(addr, byte, at);
                self.guest_external_write(addr);
                addr = addr.wrapping_add(1);
            }
        }
    }

    #[must_use]
    pub(crate) const fn buffer_tracking_enabled(&self) -> bool {
        self.buffer_tracker.is_some()
    }

    #[must_use]
    pub(crate) const fn buffer_tracker(&self) -> Option<&LynxBufferFlipTracker> {
        self.buffer_tracker.as_ref()
    }

    pub(crate) fn set_buffer_tracking(
        &mut self,
        enabled: bool,
        initial: Option<LynxBufferAddresses>,
    ) {
        if enabled {
            self.buffer_epoch = self.buffer_epoch.wrapping_add(1);
            self.buffer_tracker = Some(LynxBufferFlipTracker::new(self.buffer_epoch, initial));
        } else if self.buffer_tracker.take().is_some() {
            self.buffer_epoch = self.buffer_epoch.wrapping_add(1);
        }
    }

    pub(crate) fn record_buffer_frame(&mut self, at: Time, addresses: LynxBufferAddresses) {
        if let Some(tracker) = &mut self.buffer_tracker {
            tracker.record_frame(at, addresses);
        }
    }

    #[must_use]
    pub(crate) fn buffer_flip_log(&self) -> Option<LynxBufferFlipLog> {
        self.buffer_tracker.as_ref().map(LynxBufferFlipTracker::log)
    }

    pub(crate) fn clear_buffer_flips(&mut self) -> bool {
        let Some(tracker) = &mut self.buffer_tracker else {
            return false;
        };
        self.buffer_epoch = self.buffer_epoch.wrapping_add(1);
        tracker.clear(self.buffer_epoch);
        true
    }

    /// Commit staged events, trace entries, CDL flags, profiler events, and
    /// last-writer updates from a retained stoppable pass.
    pub(crate) fn commit_pending(&mut self, from: Time, cut: Time, tail: LynxTailState) {
        self.mikey.commit();
        if let Some(audio) = &mut self.audio {
            audio.commit(cut.edge);
        }
        if let Some(inspector) = &mut self.scb {
            inspector.commit(cut);
        }
        if let Some(collector) = &mut self.event_viewer {
            collector.commit_pass(from, cut, tail);
        }
        for event in self.pending_events.drain(..) {
            if self.events.len() >= MAX_OBSERVED_EVENTS {
                let _ = self.events.pop_front();
                self.dropped_events = self.dropped_events.saturating_add(1);
            }
            self.events.push_back(event);
        }
        self.trace.commit();
        self.cdl.commit();
        self.profiler.commit(cut);
        self.writers.commit(cut);
    }

    /// Discard staged events after a failed pass.
    pub(crate) fn discard_pending(&mut self) {
        self.mikey.discard();
        if let Some(audio) = &mut self.audio {
            audio.discard();
        }
        if let Some(inspector) = &mut self.scb {
            inspector.rewind(0);
        }
        if let Some(collector) = &mut self.event_viewer {
            collector.discard();
        }
        self.pending_events.clear();
        self.trace.discard();
        self.cdl.discard();
        self.profiler.discard();
        self.writers.discard();
    }

    /// Reset transient pass state after a load, rewind, or power reset.
    pub(crate) fn on_timeline_change(&mut self, cut: Time) {
        self.mikey.clear();
        if let Some(audio) = &mut self.audio {
            audio.timeline_changed();
        }
        self.scb = None;
        if let Some(guest) = &mut self.guest {
            guest.forget_timeline();
        }
        self.clear_step();
        self.last_regs = None;
        self.last_pc = None;
        self.pending_events.clear();
        self.trace.on_timeline_change();
        self.cdl.on_timeline_change();
        self.profiler.on_timeline_change();
        self.writers.on_timeline_change(cut);
        for (id, rule) in self.cpu.on_timeline_change() {
            self.rules.insert(id, rule);
        }
        if let Some(tracker) = &mut self.buffer_tracker {
            self.buffer_epoch = self.buffer_epoch.wrapping_add(1);
            tracker.on_timeline_change(self.buffer_epoch);
        }
        if let Some(collector) = &mut self.event_viewer {
            self.event_viewer_epoch = self.event_viewer_epoch.wrapping_add(1);
            collector.discontinuity(self.event_viewer_epoch);
        }
    }

    fn stage_event(&mut self, event: LynxObservedEvent) {
        if self.pending_events.len() < MAX_OBSERVED_EVENTS {
            self.pending_events.push(event);
        } else {
            self.dropped_events = self.dropped_events.saturating_add(1);
        }
    }

    fn match_access_rules(
        &self,
        master: u8,
        addr: u32,
        kind: CycleKind,
        phase: AccessPhase,
        value: Option<u8>,
        out: &mut Vec<RuleMatch<StopDetail>>,
    ) {
        let access_kind = match kind {
            CycleKind::Read | CycleKind::IoRead | CycleKind::RmwRead => AccessKind::Read,
            CycleKind::Write | CycleKind::IoWrite | CycleKind::RmwWrite => AccessKind::Write,
            CycleKind::Fetch | CycleKind::Iack | CycleKind::Pin => return,
        };
        let addr16 = u16::try_from(addr & 0xffff).expect("masked 16-bit Lynx address");
        for (&rule_id, rule) in &self.rules {
            let source_ok = match rule.source {
                api::CPU => master == 0,
                api::SUZY => master == 1,
                api::MIKEY | ANY_EVENT_SOURCE => true,
                _ => false,
            };
            if !source_ok {
                continue;
            }
            let RuleSelector::Access {
                space,
                addresses,
                kind: wanted_kind,
                phase: wanted_phase,
                value: wanted_value,
                ..
            } = &rule.selector
            else {
                continue;
            };
            if *wanted_kind != access_kind || *wanted_phase != phase {
                continue;
            }
            let matched_addr = match space {
                AccessSpace::Architectural(api::BUS | api::DRAM) => u64::from(addr16),
                AccessSpace::Architectural(api::MIKEY_REGS)
                    if master == 0 && matches!(addr16, 0xfd00..=0xfdff) =>
                {
                    u64::from(addr16 & 0xff)
                }
                AccessSpace::Architectural(api::SUZY_REGS)
                    if master == 0 && matches!(addr16, 0xfc00..=0xfcff) =>
                {
                    u64::from(addr16 & 0xff)
                }
                _ => continue,
            };
            if !addresses.contains(&matched_addr) {
                continue;
            }
            if let Some(expected) = wanted_value
                && value.map(u64::from) != Some(*expected)
            {
                continue;
            }
            out.push(RuleMatch {
                rule_id,
                reason: StopDetail::Access {
                    space: *space,
                    address: matched_addr,
                    kind: access_kind,
                    lanes: 1,
                    phase,
                    value: value.map(u64::from),
                    status: None,
                },
            });
        }
    }
}

impl Rewind for LynxSharedObserver {
    type Mark = LynxObserverMark;

    fn mark(&mut self) -> Self::Mark {
        LynxObserverMark {
            guest: self.guest.clone(),
            pending_events_len: self.pending_events.len(),
            pending_scb_len: self
                .scb
                .as_ref()
                .map_or(0, |inspector| inspector.pending_len()),
            pending_event_viewer_len: self
                .event_viewer
                .as_ref()
                .map_or(0, |collector| collector.pending_len()),
            mikey: self.mikey.mark(),
            audio: self.audio.as_deref().map(AudioMonitor::mark),
            trace: self.trace.mark(),
            pending_cdl_len: self.cdl.mark(),
            profiler: self.profiler.mark(),
            pending_writers_len: self.writers.mark(),
            last_regs: self.last_regs,
            last_pc: self.last_pc,
            saw_return: self.saw_return,
            suzy_done_seen: self.suzy_done_seen,
            irq_seq: self.irq_seq,
        }
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.guest.clone_from(&mark.guest);
        self.pending_events.truncate(mark.pending_events_len);
        if let Some(inspector) = &mut self.scb {
            inspector.rewind(mark.pending_scb_len);
        }
        if let Some(collector) = &mut self.event_viewer {
            collector.rewind(mark.pending_event_viewer_len);
        }
        self.mikey.rewind(mark.mikey);
        if let (Some(audio), Some(mark)) = (&mut self.audio, mark.audio.as_ref()) {
            audio.rewind(mark);
        }
        self.trace.rewind(&mark.trace);
        self.cdl.rewind(mark.pending_cdl_len);
        self.profiler.rewind(&mark.profiler);
        self.writers.rewind(mark.pending_writers_len);
        self.last_regs = mark.last_regs;
        self.last_pc = mark.last_pc;
        self.saw_return = mark.saw_return;
        self.suzy_done_seen = mark.suzy_done_seen;
        self.irq_seq = mark.irq_seq;
    }
}

impl Observer for LynxSharedObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const CPU_REGISTERS: bool = true;
    const BUS_STREAMS: bool = true;
    const CYCLE_FACTS: bool = true;

    fn wants_lynx_audio(&self) -> bool {
        self.audio.is_some()
    }

    fn wants_cycle_facts(&self) -> bool {
        self.scb.is_some() || self.guest.is_some()
    }

    fn wants_lynx_guest_facts(&self) -> bool {
        self.guest.is_some()
    }

    fn cpu_registers(&mut self, master: u8, _pc: u32, registers: [u16; 6]) {
        if master == 0 {
            self.last_regs = Some(registers);
        }
    }

    fn event(&mut self, master: u8, event: &Event) {
        if master == 0
            && let Some(inspector) = &mut self.scb
            && let Event::Cycle {
                target: lynx_scb_trace::DRAM_TARGET,
                kind: CycleKind::Write,
                addr,
                data,
                effect,
                ..
            } = *event
        {
            inspector.write(
                u16::try_from(addr).expect("Lynx DRAM address"),
                AppliedWrite {
                    origin: self.last_pc.map_or(WriterOrigin::Unknown, |pc| {
                        WriterOrigin::Instruction { pc: u32::from(pc) }
                    }),
                    source: api::CPU,
                    lanes: 1,
                    value: u64::from(data),
                    at: Time::lynx(effect),
                },
            );
        }
        if master == 0
            && let Some(collector) = &mut self.event_viewer
            && let Event::Cycle {
                target,
                kind,
                addr,
                data,
                request,
                grant,
                effect,
                end,
                ..
            } = *event
        {
            collector.stage_cpu_cycle(
                request,
                grant,
                effect,
                end,
                target,
                kind,
                u16::try_from(addr & 0xffff).expect("masked 16-bit Lynx address"),
                u8::try_from(data & 0xff).expect("masked Lynx byte"),
            );
        }
        if !self.collectors.contains(LynxCollectorFlags::BUS_TRACE) {
            return;
        }
        if let Event::Cycle {
            target,
            kind,
            addr,
            data,
            request,
            grant,
            effect,
            ..
        } = *event
        {
            let wait_ticks = u16::try_from(grant.saturating_sub(request)).unwrap_or(u16::MAX);
            self.stage_event(LynxObservedEvent::BusCycle {
                at: effect,
                master,
                target,
                addr: u16::try_from(addr & 0xffff).expect("masked 16-bit Lynx address"),
                kind,
                data: u8::try_from(data & 0xff).expect("masked Lynx byte"),
                wait_ticks,
            });
        }
    }

    #[allow(clippy::too_many_lines)] // Single-pass Apply event fan-out for all Lynx collectors.
    fn apply(&mut self, resource: u16, event: &Apply) {
        if let Some(guest) = &mut self.guest {
            match resource {
                top_core::lynx::lynx_guest_trace::RESOURCE => guest.apply(event, self.last_pc),
                lynx_scb_trace::RESOURCE => guest.scb(event),
                LYNX_APPLY_SUZY_DONE => guest.end_chain(),
                _ => {}
            }
        }
        match resource {
            lynx_scb_trace::RESOURCE => {
                if let Some(inspector) = &mut self.scb {
                    inspector.apply(*event);
                }
            }
            LYNX_APPLY_MIKEY_TIMER
                if self.collectors.contains(LynxCollectorFlags::MIKEY_PANELS) =>
            {
                self.mikey.stage_timer(event);
            }
            LYNX_APPLY_PALETTE_WRITE
                if self.collectors.contains(LynxCollectorFlags::MIKEY_PANELS) =>
            {
                self.mikey.stage_palette(event);
            }
            LYNX_APPLY_EVENT_BUS => {
                if let Some(collector) = &mut self.event_viewer {
                    collector.stage_bus_apply(event);
                }
            }
            LYNX_APPLY_EVENT_IRQ => {
                if let Some(collector) = &mut self.event_viewer {
                    collector.stage_irq_apply(event);
                }
            }
            LYNX_APPLY_LCD_DMA => {
                if self.collectors.contains(LynxCollectorFlags::RASTER_LCD_DMA) {
                    self.stage_event(LynxObservedEvent::LcdDma {
                        at: event.at.edge,
                        is_lcd_dma: event.order != 0,
                        dma_addr: u16::try_from(event.addr & 0xffff).expect("masked DMA address"),
                        ticks: u8::try_from(event.written & 0xff).expect("masked DMA ticks"),
                        raster: u8::try_from(event.sampled & 0xff).expect("masked raster"),
                    });
                }
            }
            LYNX_APPLY_FIELD_EDGE => {
                if self.collectors.contains(LynxCollectorFlags::RASTER_LCD_DMA) {
                    self.stage_event(LynxObservedEvent::FieldEdge {
                        at: event.at.edge,
                        dispadr: u16::try_from(event.addr & 0xffff).expect("masked DISPADR"),
                        visible_lines: u8::try_from(event.written & 0xff).expect("masked lines"),
                        field_index: event.sampled,
                    });
                }
            }
            LYNX_APPLY_IRQ_WAKE => {
                if let Some(collector) = &mut self.event_viewer {
                    collector.stage_irq_wake(event);
                }
                if self.collectors.contains(LynxCollectorFlags::RASTER_LCD_DMA)
                    || self.collectors.contains(LynxCollectorFlags::SUZY_SPRITE)
                {
                    self.stage_event(LynxObservedEvent::IrqWake {
                        at: event.at.edge,
                        irq_pending: u8::try_from(event.written & 0xff).expect("masked IRQ byte"),
                    });
                }
            }
            LYNX_APPLY_SUZY_DONE => {
                if let Some(collector) = &mut self.event_viewer {
                    collector.stage_suzy_done(event);
                }
                if matches!(
                    self.step,
                    Some(ArmedStep {
                        goal: StepGoal::SuzyDone,
                        ..
                    })
                ) {
                    self.suzy_done_seen = true;
                }
                if self.collectors.contains(LynxCollectorFlags::SUZY_SPRITE) {
                    self.stage_event(LynxObservedEvent::SuzyDone {
                        at: event.at.edge,
                        scb: u16::try_from(event.addr & 0xffff).expect("masked SCB address"),
                        sprsys: u8::try_from(event.written & 0xff).expect("masked SPRSYS"),
                    });
                }
            }
            LYNX_APPLY_UART_TICK => {
                if self
                    .collectors
                    .contains(LynxCollectorFlags::MIKEY_AUDIO_UART)
                {
                    self.stage_event(LynxObservedEvent::MikeyUartTick {
                        at: event.at.edge,
                        wire_high: event.order != 0,
                        serctl: u8::try_from(event.written & 0xff).expect("masked SERCTL"),
                        serdat: u8::try_from(event.sampled & 0xff).expect("masked SERDAT"),
                    });
                }
            }
            LYNX_APPLY_AUDIO_MONITOR => {
                if let Some(audio) = &mut self.audio {
                    audio.change(event);
                }
            }
            LYNX_APPLY_AUDIO_STEMS => {
                if self
                    .collectors
                    .contains(LynxCollectorFlags::MIKEY_AUDIO_UART)
                {
                    let bytes = event.written.to_le_bytes();
                    self.stage_event(LynxObservedEvent::MikeyAudioStems {
                        at: event.at.edge,
                        stems: bytes.map(|b| i8::from_le_bytes([b])),
                        ultrasonic_mute: event.order,
                        mstereo: u8::try_from(event.sampled & 0xff).expect("masked MSTEREO"),
                    });
                }
            }
            LYNX_APPLY_CPU_CYCLE => {
                self.trace.on_cpu_cycle(event, self.lynx_ii);
                self.cdl.on_cpu_cycle(event);
                self.profiler.on_cpu_cycle(event);
                self.writers.on_cpu_cycle(event, self.last_pc);
            }
            LYNX_APPLY_CART_ACCESS => {
                self.cdl.on_cart_access(event);
                self.writers.on_cart_access(event, self.last_pc);
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_lines)] // Keep all Lynx probe dispatch in one non-generic site.
    fn probe(&mut self, event: &ProbeEvent, _resumed: bool) -> Flow<Self::Reason> {
        let mut matches = Vec::new();
        match *event {
            ProbeEvent::InsnEnd { master: 1, .. } => {
                if let Some(rule_id) = self.scb_step {
                    matches.push(RuleMatch {
                        rule_id,
                        reason: StopDetail::Event {
                            kind: LYNX_SCB_STEP_EVENT,
                            claim: "Lynx SCB completed",
                        },
                    });
                }
            }
            ProbeEvent::Insn {
                master: 0, pc, at, ..
            } => {
                let pc16 = u16::try_from(pc & 0xffff).expect("masked 16-bit Lynx PC");
                self.last_pc = Some(pc16);
                if let Some(collector) = &mut self.event_viewer {
                    collector.stage_insn(pc16);
                }
                let regs = self.last_regs.unwrap_or([pc16, 0, 0, 0, 0, 0]);
                let [_, acc, ix, iy, sp, status] =
                    regs.map(|v| u8::try_from(v & 0xff).expect("byte reg"));

                if self.collectors.contains(LynxCollectorFlags::CPU_TRACE) {
                    self.stage_event(LynxObservedEvent::CpuInsn {
                        at,
                        pc: pc16,
                        a: acc,
                        x: ix,
                        y: iy,
                        s: sp,
                        p: status,
                    });
                }

                self.trace.on_insn(pc, at, [acc, ix, iy, sp, status]);
                self.profiler.on_insn(pc, at);

                for (&rule_id, rule) in &self.rules {
                    if rule.source != api::CPU {
                        continue;
                    }
                    let detail = match &rule.selector {
                        RuleSelector::Instruction { pc: want }
                        | RuleSelector::Conditional {
                            trigger: RuleTrigger::Pc(want),
                            ..
                        } if (*want & 0xffff) == u32::from(pc16) => {
                            Some(StopDetail::Instruction { pc })
                        }
                        RuleSelector::SourceLine { .. }
                            if self
                                .source_pcs
                                .get(&rule_id)
                                .is_some_and(|pcs| pcs.contains(&pc16)) =>
                        {
                            Some(StopDetail::Instruction { pc })
                        }
                        RuleSelector::Access {
                            space,
                            addresses,
                            kind: AccessKind::Execute,
                            ..
                        } if addresses.contains(&u64::from(pc16)) => Some(StopDetail::Access {
                            space: *space,
                            address: u64::from(pc16),
                            kind: AccessKind::Execute,
                            lanes: 0,
                            phase: AccessPhase::Post,
                            value: None,
                            status: None,
                        }),
                        _ => None,
                    };
                    if let Some(reason) = detail {
                        matches.push(RuleMatch { rule_id, reason });
                    }
                }

                let saw_return = core::mem::take(&mut self.saw_return);
                let suzy_done_seen = core::mem::take(&mut self.suzy_done_seen);
                let entered_irq = core::mem::replace(&mut self.irq_seq, 0) == 3;
                if let Some(step) = self.step
                    && at > step.start_edge
                {
                    match step.goal {
                        StepGoal::Instruction => {
                            matches.push(RuleMatch {
                                rule_id: step.id,
                                reason: StopDetail::Step(step.unit),
                            });
                        }
                        StepGoal::Source { .. }
                            if !self.source_step_ranges.iter().any(|&(start, end)| {
                                u32::from(pc16) >= start && u32::from(pc16) < end
                            }) =>
                        {
                            matches.push(RuleMatch {
                                rule_id: step.id,
                                reason: StopDetail::Step(step.unit),
                            });
                        }
                        StepGoal::RunTo { pc: target } if pc16 == target => {
                            matches.push(RuleMatch {
                                rule_id: step.id,
                                reason: StopDetail::Step(step.unit),
                            });
                        }
                        StepGoal::Over {
                            return_pc,
                            caller_sp,
                        } if pc16 == return_pc && stack_at_or_above(sp, caller_sp) => {
                            matches.push(RuleMatch {
                                rule_id: step.id,
                                reason: StopDetail::Step(step.unit),
                            });
                        }
                        StepGoal::Out { caller_sp } if saw_return && stack_above(sp, caller_sp) => {
                            matches.push(RuleMatch {
                                rule_id: step.id,
                                reason: StopDetail::Step(step.unit),
                            });
                        }
                        StepGoal::SuzyDone if suzy_done_seen => {
                            matches.push(RuleMatch {
                                rule_id: step.id,
                                reason: StopDetail::Event {
                                    kind: LYNX_EVENT_SUZY_DONE,
                                    claim: LYNX_CLAIM_SUZY_DONE,
                                },
                            });
                        }
                        StepGoal::TimerIrq { .. } if entered_irq => {
                            matches.push(RuleMatch {
                                rule_id: step.id,
                                reason: StopDetail::HandlerEntry {
                                    pc,
                                    accepted_at: None,
                                },
                            });
                        }
                        _ => {}
                    }
                }
            }
            ProbeEvent::Before {
                master,
                addr,
                kind,
                at,
                ..
            } => {
                if self.watch_before == Some(addr) && at >= self.after {
                    matches.push(RuleMatch {
                        rule_id: 1,
                        reason: StopDetail::Event {
                            kind: 0,
                            claim: "Lynx bus access",
                        },
                    });
                }
                self.match_access_rules(master, addr, kind, AccessPhase::Pre, None, &mut matches);
            }
            ProbeEvent::After {
                master,
                addr,
                data,
                kind,
                at,
                ..
            } => {
                let addr16 = u16::try_from(addr & 0xffff).expect("masked 16-bit Lynx address");
                let byte = u8::try_from(data & 0xff).expect("masked Lynx byte");

                if master == 0 {
                    if matches!(
                        self.step,
                        Some(ArmedStep {
                            goal: StepGoal::TimerIrq { .. },
                            ..
                        })
                    ) {
                        self.irq_seq = match (self.irq_seq, kind, addr16, byte) {
                            (0 | 1, CycleKind::Write, 0x0100..=0x01ff, b) if (b & 0x30) == 0x20 => {
                                1
                            }
                            (1, CycleKind::Read, 0xfffe, _) => 2,
                            (2, CycleKind::Read, 0xffff, _) => 3,
                            _ => 0,
                        };
                    }
                    if kind == CycleKind::Write {
                        if matches!(
                            self.step,
                            Some(ArmedStep {
                                goal: StepGoal::SuzyDone,
                                ..
                            })
                        ) && addr16 == 0xfc91
                        {
                            self.suzy_done_seen = true;
                        }
                        if matches!(
                            self.step,
                            Some(ArmedStep {
                                goal: StepGoal::Line,
                                ..
                            })
                        ) && matches!(addr16, 0xfd00..=0xfd03)
                        {
                            matches.push(RuleMatch {
                                rule_id: INTERNAL_TIMER0_RETIME_ID,
                                reason: StopDetail::Event {
                                    kind: 0,
                                    claim: "lynx.timer0.retime",
                                },
                            });
                        }
                    }
                    if kind == CycleKind::Fetch
                        && matches!(
                            self.step,
                            Some(ArmedStep {
                                goal: StepGoal::Out { .. },
                                ..
                            })
                        )
                        && matches!(byte, 0x40 | 0x60)
                    {
                        self.saw_return = true;
                    }

                    if kind == CycleKind::Write {
                        let raster_mmio = matches!(addr16, 0xfd92..=0xfdbf);
                        let suzy_mmio = matches!(addr16, 0xfc00..=0xfcff);
                        let audio_uart_mmio = matches!(addr16, 0xfd20..=0xfd50 | 0xfd8c..=0xfd8d);
                        if (raster_mmio
                            && self.collectors.contains(LynxCollectorFlags::RASTER_LCD_DMA))
                            || (suzy_mmio
                                && self.collectors.contains(LynxCollectorFlags::SUZY_SPRITE))
                            || (audio_uart_mmio
                                && self
                                    .collectors
                                    .contains(LynxCollectorFlags::MIKEY_AUDIO_UART))
                        {
                            self.stage_event(LynxObservedEvent::MmioWrite {
                                at,
                                addr: addr16,
                                data: byte,
                            });
                        }
                    }
                } else if master == 1 {
                    if kind.is_write() {
                        self.writers.on_suzy_write(addr16, byte, at);
                    }
                    if let Some(inspector) = &mut self.scb {
                        if kind.is_write() {
                            inspector.write(
                                addr16,
                                AppliedWrite {
                                    origin: WriterOrigin::Dma { beat: at },
                                    source: api::SUZY,
                                    lanes: 1,
                                    value: u64::from(byte),
                                    at: Time::lynx(at),
                                },
                            );
                        } else {
                            inspector.read(addr16, byte);
                        }
                    }
                    if self.collectors.contains(LynxCollectorFlags::SUZY_SPRITE) {
                        self.stage_event(LynxObservedEvent::SuzyAccess {
                            at,
                            addr: addr16,
                            write: kind.is_write(),
                            data: byte,
                        });
                    }
                }

                self.match_access_rules(
                    master,
                    addr,
                    kind,
                    AccessPhase::Post,
                    Some(byte),
                    &mut matches,
                );
            }
            _ => {}
        }
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

const fn stack_at_or_above(current: u8, caller: u8) -> bool {
    let diff = current.wrapping_sub(caller);
    diff < 0x80
}

const fn stack_above(current: u8, caller: u8) -> bool {
    let diff = current.wrapping_sub(caller);
    diff > 0 && diff < 0x80
}

/// Byte length (`1..=3`) of a 65SC02 instruction for Lynx I (`lynx_ii == false`)
/// or Lynx II (`lynx_ii == true`), delegating to the shared `top-probe` decoder.
#[must_use]
pub fn instruction_len_65sc02(opcode: u8, lynx_ii: bool) -> u8 {
    let profile = m65sc02::Profile::from_lynx_ii(lynx_ii);
    u8::try_from(m65sc02::instruction_len(opcode, profile)).expect("65SC02 length fits in u8")
}

/// Disassemble one 65SC02 instruction from `bytes` at `pc`, returning `(length, text)`
/// via the shared `top-probe` decoder.
#[must_use]
pub fn disassemble_65sc02(pc: u16, bytes: &[u8], lynx_ii: bool) -> Option<(usize, String)> {
    let &opcode = bytes.first()?;
    let profile = m65sc02::Profile::from_lynx_ii(lynx_ii);
    match m65sc02::decode(pc, bytes, profile) {
        Some(row) => Some((row.bytes.len(), row.text)),
        None => Some((1, format!(".BYTE ${opcode:02X}"))),
    }
}

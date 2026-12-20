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
        LYNX_APPLY_AUDIO_STEMS, LYNX_APPLY_EVENT_BUS, LYNX_APPLY_EVENT_IRQ, LYNX_APPLY_FIELD_EDGE,
        LYNX_APPLY_IRQ_WAKE, LYNX_APPLY_LCD_DMA, LYNX_APPLY_MIKEY_TIMER, LYNX_APPLY_PALETTE_WRITE,
        LYNX_APPLY_SUZY_DONE, LYNX_APPLY_UART_TICK, lynx_scb_trace,
    },
};
use top_host_api::{
    AccessKind, AccessPhase, AddressSpace, AppliedWrite, DebugCpu, LYNX_SCB_STEP_EVENT, LastWriter,
    LynxBufferFlipLog, LynxEventsView, LynxScbLaunch, MAX_TRACE_BYTES, Rule, RuleId, RuleSelector,
    RuleTrigger, SourceId, StepUnit, StopDetail, TraceConfig, TraceEntry, TraceLogView,
    TraceRegisters, WriterOrigin, lynx as api,
};

use super::lynx_buffers::{LynxBufferAddresses, LynxBufferFlipTracker};
use super::lynx_events::{LynxEventsCollector, LynxTailState};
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
    /// LCD DMA bursts, DRAM refresh stalls, VBlank edges, and raster/palette writes (`#419`, `#421`, `#424`).
    pub const RASTER_LCD_DMA: Self = Self(1 << 2);
    /// Suzy sprite engine DRAM transfers, control writes, and completion events (`#417`, `#419`, `#424`, `#437`).
    pub const SUZY_SPRITE: Self = Self(1 << 3);
    /// Mikey audio writes/stem changes and ComLynx UART ticks/register accesses (`#421`, `#426`, `#437`).
    pub const MIKEY_AUDIO_UART: Self = Self(1 << 4);
    /// SCB launch, preview, timing, and write attribution records.
    pub const SCB_INSPECTOR: Self = Self(1 << 5);
    /// Timer clocks and palette changes for the Mikey panels (#421).
    pub const MIKEY_PANELS: Self = Self(1 << 8);
    /// Line × time bus ownership, sleep, timer IRQ, and frame budget viewer (`#424`).
    pub const EVENT_VIEWER: Self = Self(1 << 9);
    /// Every Lynx collector enabled simultaneously.
    pub const ALL: Self = Self(
        Self::CPU_TRACE.0
            | Self::BUS_TRACE.0
            | Self::RASTER_LCD_DMA.0
            | Self::SUZY_SPRITE.0
            | Self::MIKEY_AUDIO_UART.0
            | Self::SCB_INSPECTOR.0
            | Self::MIKEY_PANELS.0
            | Self::EVENT_VIEWER.0,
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
    Over { return_pc: u16, caller_sp: u8 },
    Out { caller_sp: u8 },
    RunTo { pc: u16 },
    Line,
    Field,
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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxObserverMark {
    pending_events_len: usize,
    pending_scb_len: usize,
    pending_event_viewer_len: usize,
    mikey: [HistoryMark; 2],
    pending_trace_len: usize,
    trace_next_seq: u64,
    trace_expected_len: u8,
    last_regs: Option<[u16; 6]>,
    last_pc: Option<u16>,
    saw_return: bool,
    line_crossed: bool,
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
    step: Option<ArmedStep>,
    scb_step: Option<RuleId>,
    scb: Option<Box<ScbInspector>>,
    last_regs: Option<[u16; 6]>,
    last_pc: Option<u16>,
    saw_return: bool,
    line_crossed: bool,
    events: VecDeque<LynxObservedEvent>,
    pending_events: Vec<LynxObservedEvent>,
    dropped_events: u64,
    pub(crate) mikey: MikeyCollector,
    trace_config: Option<TraceConfig>,
    trace: VecDeque<TraceEntry>,
    pending_trace: Vec<TraceEntry>,
    trace_total: u64,
    trace_dropped: u64,
    trace_next_seq: u64,
    trace_epoch: u64,
    trace_expected_len: u8,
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
            step: None,
            scb_step: None,
            scb: None,
            last_regs: None,
            last_pc: None,
            saw_return: false,
            line_crossed: false,
            events: VecDeque::new(),
            pending_events: Vec::new(),
            dropped_events: 0,
            mikey: MikeyCollector::default(),
            trace_config: None,
            trace: VecDeque::new(),
            pending_trace: Vec::new(),
            trace_total: 0,
            trace_dropped: 0,
            trace_next_seq: 0,
            trace_epoch: 0,
            trace_expected_len: 0,
            buffer_tracker: None,
            buffer_epoch: 0,
            event_viewer: None,
            event_viewer_epoch: 0,
        }
    }

    /// True when any collector, rule, step, trace logger, or watchpoint is active.
    /// When `false`, `LynxSession` takes the unmodified `Play` path.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !self.collectors.is_empty()
            || self.watch_before.is_some()
            || !self.rules.is_empty()
            || self.step.is_some()
            || self.trace_config.is_some()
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
        self.collectors = flags;
        if !flags.contains(LynxCollectorFlags::SCB_INSPECTOR) {
            self.scb = None;
            self.scb_step = None;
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

    pub(crate) const fn set_scb_step(&mut self, id: RuleId) {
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

    pub(crate) fn remove_rule(&mut self, id: RuleId) -> bool {
        if self.step.is_some_and(|step| step.id == id) || self.scb_step == Some(id) {
            self.clear_step();
            return true;
        }
        self.rules.remove(&id).is_some()
    }

    pub(crate) const fn step(&self) -> Option<ArmedStep> {
        self.step
    }

    pub(crate) const fn set_step(&mut self, step: Option<ArmedStep>) {
        self.scb_step = None;
        self.step = step;
        self.saw_return = false;
        self.line_crossed = false;
    }

    pub(crate) const fn clear_step(&mut self) {
        self.scb_step = None;
        self.step = None;
        self.saw_return = false;
        self.line_crossed = false;
    }

    pub(crate) const fn trace_config(&self) -> Option<TraceConfig> {
        self.trace_config
    }

    pub(crate) fn set_trace_config(&mut self, config: Option<TraceConfig>) {
        self.trace_config = config;
        self.trace.clear();
        self.pending_trace.clear();
        self.trace_total = 0;
        self.trace_dropped = 0;
        self.trace_expected_len = 0;
        self.trace_epoch = self.trace_epoch.wrapping_add(1);
    }

    pub(crate) fn clear_trace_log(&mut self) {
        self.trace.clear();
        self.pending_trace.clear();
        self.trace_total = 0;
        self.trace_dropped = 0;
        self.trace_expected_len = 0;
        self.trace_epoch = self.trace_epoch.wrapping_add(1);
    }

    #[must_use]
    pub(crate) fn trace_view(&self) -> TraceLogView {
        TraceLogView {
            config: self.trace_config,
            entries: self.trace.iter().copied().collect(),
            total_recorded: self.trace_total,
            dropped: self.trace_dropped,
            epoch: self.trace_epoch,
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

    /// Commit staged events and trace entries from a retained stoppable pass.
    pub(crate) fn commit_pending(&mut self, from: Time, cut: Time, tail: LynxTailState) {
        self.mikey.commit();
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
        if let Some(config) = self.trace_config {
            for entry in self.pending_trace.drain(..) {
                self.trace_total = self.trace_total.saturating_add(1);
                if self.trace.len() >= config.capacity {
                    let _ = self.trace.pop_front();
                    self.trace_dropped = self.trace_dropped.saturating_add(1);
                }
                self.trace.push_back(entry);
            }
        } else {
            self.pending_trace.clear();
        }
    }

    /// Discard staged events after a failed pass.
    pub(crate) fn discard_pending(&mut self) {
        self.mikey.discard();
        if let Some(inspector) = &mut self.scb {
            inspector.rewind(0);
        }
        if let Some(collector) = &mut self.event_viewer {
            collector.discard();
        }
        self.pending_events.clear();
        self.pending_trace.clear();
    }

    /// Reset transient pass state after a load, rewind, or power reset.
    pub(crate) fn on_timeline_change(&mut self) {
        self.mikey.clear();
        self.scb = None;
        self.clear_step();
        self.last_regs = None;
        self.last_pc = None;
        self.pending_events.clear();
        self.pending_trace.clear();
        self.trace_expected_len = 0;
        if self.trace_config.is_some() {
            self.clear_trace_log();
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
        let addr64 = u64::from(addr);
        for (&rule_id, rule) in &self.rules {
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
            if *wanted_kind != access_kind || *wanted_phase != phase || !addresses.contains(&addr64)
            {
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
                    address: addr64,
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
            pending_trace_len: self.pending_trace.len(),
            trace_next_seq: self.trace_next_seq,
            trace_expected_len: self.trace_expected_len,
            last_regs: self.last_regs,
            last_pc: self.last_pc,
            saw_return: self.saw_return,
            line_crossed: self.line_crossed,
        }
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.pending_events.truncate(mark.pending_events_len);
        if let Some(inspector) = &mut self.scb {
            inspector.rewind(mark.pending_scb_len);
        }
        if let Some(collector) = &mut self.event_viewer {
            collector.rewind(mark.pending_event_viewer_len);
        }
        self.mikey.rewind(mark.mikey);
        self.pending_trace.truncate(mark.pending_trace_len);
        self.trace_next_seq = mark.trace_next_seq;
        self.trace_expected_len = mark.trace_expected_len;
        self.last_regs = mark.last_regs;
        self.last_pc = mark.last_pc;
        self.saw_return = mark.saw_return;
        self.line_crossed = mark.line_crossed;
    }
}

impl Observer for LynxSharedObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const CPU_REGISTERS: bool = true;
    const BUS_STREAMS: bool = true;
    const CYCLE_FACTS: bool = true;

    fn wants_cycle_facts(&self) -> bool {
        self.scb.is_some()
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

    fn apply(&mut self, resource: u16, event: &Apply) {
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
                if matches!(
                    self.step,
                    Some(ArmedStep {
                        goal: StepGoal::Line,
                        ..
                    })
                ) && event.order != 0
                {
                    self.line_crossed = true;
                }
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
                if matches!(
                    self.step,
                    Some(ArmedStep {
                        goal: StepGoal::Line,
                        ..
                    })
                ) {
                    self.line_crossed = true;
                }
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
                let [_, a, x, y, s, p] = regs.map(|v| u8::try_from(v & 0xff).expect("byte reg"));

                if self.collectors.contains(LynxCollectorFlags::CPU_TRACE) {
                    self.stage_event(LynxObservedEvent::CpuInsn {
                        at,
                        pc: pc16,
                        a,
                        x,
                        y,
                        s,
                        p,
                    });
                }

                if let Some(config) = self.trace_config {
                    let seq = self.trace_next_seq;
                    self.trace_next_seq = self.trace_next_seq.wrapping_add(1);
                    self.trace_expected_len = 0;
                    self.pending_trace.push(TraceEntry {
                        seq,
                        cut: Time::lynx(at),
                        source: api::CPU,
                        pc,
                        bank: None,
                        bytes: [0; MAX_TRACE_BYTES],
                        len: 0,
                        registers: config.capture_registers.then_some(TraceRegisters::Mos6502 {
                            a,
                            x,
                            y,
                            s,
                            p,
                        }),
                        snes: None,
                    });
                }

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
                let line_crossed = core::mem::take(&mut self.line_crossed);
                if let Some(step) = self.step
                    && at > step.start_edge
                {
                    let reached = match step.goal {
                        StepGoal::Instruction => true,
                        StepGoal::RunTo { pc: target } => pc16 == target,
                        StepGoal::Over {
                            return_pc,
                            caller_sp,
                        } => pc16 == return_pc && stack_at_or_above(s, caller_sp),
                        StepGoal::Out { caller_sp } => saw_return && stack_above(s, caller_sp),
                        StepGoal::Line => line_crossed,
                        StepGoal::Field => false,
                    };
                    if reached {
                        matches.push(RuleMatch {
                            rule_id: step.id,
                            reason: StopDetail::Step(step.unit),
                        });
                    }
                }
            }
            ProbeEvent::Before { addr, kind, at, .. } => {
                if self.watch_before == Some(addr) && at >= self.after {
                    matches.push(RuleMatch {
                        rule_id: 1,
                        reason: StopDetail::Event {
                            kind: 0,
                            claim: "Lynx bus access",
                        },
                    });
                }
                self.match_access_rules(addr, kind, AccessPhase::Pre, None, &mut matches);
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
                    if kind == CycleKind::Fetch {
                        if matches!(
                            self.step,
                            Some(ArmedStep {
                                goal: StepGoal::Out { .. },
                                ..
                            })
                        ) && matches!(byte, 0x40 | 0x60)
                        {
                            self.saw_return = true;
                        }
                        if let Some(entry) = self.pending_trace.last_mut()
                            && entry.len == 0
                            && entry.pc == u32::from(addr16)
                        {
                            entry.bytes[0] = byte;
                            entry.len = 1;
                            self.trace_expected_len = instruction_len_65sc02(byte, self.lynx_ii);
                        }
                    } else if kind == CycleKind::Read
                        && let Some(entry) = self.pending_trace.last_mut()
                    {
                        let len = usize::from(entry.len);
                        let expected = usize::from(self.trace_expected_len);
                        if len > 0
                            && len < expected
                            && len < MAX_TRACE_BYTES
                            && entry.pc.wrapping_add(u32::from(entry.len)) & 0xffff
                                == u32::from(addr16)
                        {
                            entry.bytes[len] = byte;
                            entry.len += 1;
                        }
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

                self.match_access_rules(addr, kind, AccessPhase::Post, Some(byte), &mut matches);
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

#[derive(Clone, Copy)]
enum Mode65sc02 {
    Imp,
    Acc,
    Imm,
    Rel,
    Zp,
    ZpX,
    ZpY,
    ZpInd,
    Abs,
    AbsX,
    AbsY,
    IndX,
    IndY,
    Ind,
    AbsIndX,
    ZpRel,
}

impl Mode65sc02 {
    const fn len(self) -> u8 {
        match self {
            Self::Imp | Self::Acc => 1,
            Self::Imm
            | Self::Rel
            | Self::Zp
            | Self::ZpX
            | Self::ZpY
            | Self::ZpInd
            | Self::IndX
            | Self::IndY => 2,
            Self::Abs | Self::AbsX | Self::AbsY | Self::Ind | Self::AbsIndX | Self::ZpRel => 3,
        }
    }
}

#[allow(clippy::too_many_lines)] // Complete 65SC02 opcode decode table.
fn decode_65sc02_opcode(opcode: u8, lynx_ii: bool) -> (&'static str, Mode65sc02) {
    use Mode65sc02::{
        Abs, AbsIndX, AbsX, AbsY, Acc, Imm, Imp, Ind, IndX, IndY, Rel, Zp, ZpInd, ZpRel, ZpX, ZpY,
    };
    if lynx_ii {
        match opcode & 0x0f {
            0x07 => {
                let mnemonics = [
                    "RMB0", "RMB1", "RMB2", "RMB3", "RMB4", "RMB5", "RMB6", "RMB7", "SMB0", "SMB1",
                    "SMB2", "SMB3", "SMB4", "SMB5", "SMB6", "SMB7",
                ];
                return (mnemonics[usize::from(opcode >> 4)], Zp);
            }
            0x0f => {
                let mnemonics = [
                    "BBR0", "BBR1", "BBR2", "BBR3", "BBR4", "BBR5", "BBR6", "BBR7", "BBS0", "BBS1",
                    "BBS2", "BBS3", "BBS4", "BBS5", "BBS6", "BBS7",
                ];
                return (mnemonics[usize::from(opcode >> 4)], ZpRel);
            }
            _ => {}
        }
    }
    match opcode {
        0x00 => ("BRK", Imm),
        0x01 => ("ORA", IndX),
        0x04 => ("TSB", Zp),
        0x05 => ("ORA", Zp),
        0x06 => ("ASL", Zp),
        0x08 => ("PHP", Imp),
        0x09 => ("ORA", Imm),
        0x0a => ("ASL", Acc),
        0x0c => ("TSB", Abs),
        0x0d => ("ORA", Abs),
        0x0e => ("ASL", Abs),
        0x10 => ("BPL", Rel),
        0x11 => ("ORA", IndY),
        0x12 => ("ORA", ZpInd),
        0x14 => ("TRB", Zp),
        0x15 => ("ORA", ZpX),
        0x16 => ("ASL", ZpX),
        0x18 => ("CLC", Imp),
        0x19 => ("ORA", AbsY),
        0x1a => ("INC", Acc),
        0x1c => ("TRB", Abs),
        0x1d => ("ORA", AbsX),
        0x1e => ("ASL", AbsX),
        0x20 => ("JSR", Abs),
        0x21 => ("AND", IndX),
        0x24 => ("BIT", Zp),
        0x25 => ("AND", Zp),
        0x26 => ("ROL", Zp),
        0x28 => ("PLP", Imp),
        0x29 => ("AND", Imm),
        0x2a => ("ROL", Acc),
        0x2c => ("BIT", Abs),
        0x2d => ("AND", Abs),
        0x2e => ("ROL", Abs),
        0x30 => ("BMI", Rel),
        0x31 => ("AND", IndY),
        0x32 => ("AND", ZpInd),
        0x34 => ("BIT", ZpX),
        0x35 => ("AND", ZpX),
        0x36 => ("ROL", ZpX),
        0x38 => ("SEC", Imp),
        0x39 => ("AND", AbsY),
        0x3a => ("DEC", Acc),
        0x3c => ("BIT", AbsX),
        0x3d => ("AND", AbsX),
        0x3e => ("ROL", AbsX),
        0x40 => ("RTI", Imp),
        0x41 => ("EOR", IndX),
        0x45 => ("EOR", Zp),
        0x46 => ("LSR", Zp),
        0x48 => ("PHA", Imp),
        0x49 => ("EOR", Imm),
        0x4a => ("LSR", Acc),
        0x4c => ("JMP", Abs),
        0x4d => ("EOR", Abs),
        0x4e => ("LSR", Abs),
        0x50 => ("BVC", Rel),
        0x51 => ("EOR", IndY),
        0x52 => ("EOR", ZpInd),
        0x55 => ("EOR", ZpX),
        0x56 => ("LSR", ZpX),
        0x58 => ("CLI", Imp),
        0x59 => ("EOR", AbsY),
        0x5a => ("PHY", Imp),
        0x5d => ("EOR", AbsX),
        0x5e => ("LSR", AbsX),
        0x60 => ("RTS", Imp),
        0x61 => ("ADC", IndX),
        0x64 => ("STZ", Zp),
        0x65 => ("ADC", Zp),
        0x66 => ("ROR", Zp),
        0x68 => ("PLA", Imp),
        0x69 => ("ADC", Imm),
        0x6a => ("ROR", Acc),
        0x6c => ("JMP", Ind),
        0x6d => ("ADC", Abs),
        0x6e => ("ROR", Abs),
        0x70 => ("BVS", Rel),
        0x71 => ("ADC", IndY),
        0x72 => ("ADC", ZpInd),
        0x74 => ("STZ", ZpX),
        0x75 => ("ADC", ZpX),
        0x76 => ("ROR", ZpX),
        0x78 => ("SEI", Imp),
        0x79 => ("ADC", AbsY),
        0x7a => ("PLY", Imp),
        0x7c => ("JMP", AbsIndX),
        0x7d => ("ADC", AbsX),
        0x7e => ("ROR", AbsX),
        0x80 => ("BRA", Rel),
        0x81 => ("STA", IndX),
        0x84 => ("STY", Zp),
        0x85 => ("STA", Zp),
        0x86 => ("STX", Zp),
        0x88 => ("DEY", Imp),
        0x89 => ("BIT", Imm),
        0x8a => ("TXA", Imp),
        0x8c => ("STY", Abs),
        0x8d => ("STA", Abs),
        0x8e => ("STX", Abs),
        0x90 => ("BCC", Rel),
        0x91 => ("STA", IndY),
        0x92 => ("STA", ZpInd),
        0x94 => ("STY", ZpX),
        0x95 => ("STA", ZpX),
        0x96 => ("STX", ZpY),
        0x98 => ("TYA", Imp),
        0x99 => ("STA", AbsY),
        0x9a => ("TXS", Imp),
        0x9c => ("STZ", Abs),
        0x9d => ("STA", AbsX),
        0x9e => ("STZ", AbsX),
        0xa0 => ("LDY", Imm),
        0xa1 => ("LDA", IndX),
        0xa2 => ("LDX", Imm),
        0xa4 => ("LDY", Zp),
        0xa5 => ("LDA", Zp),
        0xa6 => ("LDX", Zp),
        0xa8 => ("TAY", Imp),
        0xa9 => ("LDA", Imm),
        0xaa => ("TAX", Imp),
        0xac => ("LDY", Abs),
        0xad => ("LDA", Abs),
        0xae => ("LDX", Abs),
        0xb0 => ("BCS", Rel),
        0xb1 => ("LDA", IndY),
        0xb2 => ("LDA", ZpInd),
        0xb4 => ("LDY", ZpX),
        0xb5 => ("LDA", ZpX),
        0xb6 => ("LDX", ZpY),
        0xb8 => ("CLV", Imp),
        0xb9 => ("LDA", AbsY),
        0xba => ("TSX", Imp),
        0xbc => ("LDY", AbsX),
        0xbd => ("LDA", AbsX),
        0xbe => ("LDX", AbsY),
        0xc0 => ("CPY", Imm),
        0xc1 => ("CMP", IndX),
        0xc4 => ("CPY", Zp),
        0xc5 => ("CMP", Zp),
        0xc6 => ("DEC", Zp),
        0xc8 => ("INY", Imp),
        0xc9 => ("CMP", Imm),
        0xca => ("DEX", Imp),
        0xcc => ("CPY", Abs),
        0xcd => ("CMP", Abs),
        0xce => ("DEC", Abs),
        0xd0 => ("BNE", Rel),
        0xd1 => ("CMP", IndY),
        0xd2 => ("CMP", ZpInd),
        0xd5 => ("CMP", ZpX),
        0xd6 => ("DEC", ZpX),
        0xd8 => ("CLD", Imp),
        0xd9 => ("CMP", AbsY),
        0xda => ("PHX", Imp),
        0xdd => ("CMP", AbsX),
        0xde => ("DEC", AbsX),
        0xe0 => ("CPX", Imm),
        0xe1 => ("SBC", IndX),
        0xe4 => ("CPX", Zp),
        0xe5 => ("SBC", Zp),
        0xe6 => ("INC", Zp),
        0xe8 => ("INX", Imp),
        0xe9 => ("SBC", Imm),
        0xec => ("CPX", Abs),
        0xed => ("SBC", Abs),
        0xee => ("INC", Abs),
        0xf0 => ("BEQ", Rel),
        0xf1 => ("SBC", IndY),
        0xf2 => ("SBC", ZpInd),
        0xf5 => ("SBC", ZpX),
        0xf6 => ("INC", ZpX),
        0xf8 => ("SED", Imp),
        0xf9 => ("SBC", AbsY),
        0xfa => ("PLX", Imp),
        0xfd => ("SBC", AbsX),
        0xfe => ("INC", AbsX),
        // Multi-byte CMOS reserved NOPs (per crates/top-6502/src/lib.rs).
        0x02 | 0x22 | 0x42 | 0x62 | 0x82 | 0xc2 | 0xe2 | 0x44 | 0x54 | 0xd4 | 0xf4 => ("NOP", Imm),
        0x5c | 0xdc | 0xfc => ("NOP", Abs),
        // $EA and 1-byte CMOS reserved NOPs.
        _ => ("NOP", Imp),
    }
}

/// Byte length (`1..=3`) of a 65SC02 instruction for Lynx I (`lynx_ii == false`)
/// or Lynx II (`lynx_ii == true`).
#[must_use]
pub fn instruction_len_65sc02(opcode: u8, lynx_ii: bool) -> u8 {
    decode_65sc02_opcode(opcode, lynx_ii).1.len()
}

/// Disassemble one 65SC02 instruction from `bytes` at `pc`, returning `(length, text)`.
#[must_use]
pub fn disassemble_65sc02(pc: u16, bytes: &[u8], lynx_ii: bool) -> Option<(usize, String)> {
    let &opcode = bytes.first()?;
    let (mnem, mode) = decode_65sc02_opcode(opcode, lynx_ii);
    let len = usize::from(mode.len());
    if bytes.len() < len {
        return Some((1, format!(".BYTE ${opcode:02X}")));
    }
    let text = match mode {
        Mode65sc02::Imp => String::from(mnem),
        Mode65sc02::Acc => format!("{mnem} A"),
        Mode65sc02::Imm => format!("{mnem} #${:02X}", bytes[1]),
        Mode65sc02::Rel => {
            let offset = i16::from(i8::from_le_bytes([bytes[1]]));
            let target = pc.wrapping_add(2).wrapping_add_signed(offset);
            format!("{mnem} ${target:04X}")
        }
        Mode65sc02::Zp => format!("{mnem} ${:02X}", bytes[1]),
        Mode65sc02::ZpX => format!("{mnem} ${:02X},X", bytes[1]),
        Mode65sc02::ZpY => format!("{mnem} ${:02X},Y", bytes[1]),
        Mode65sc02::ZpInd => format!("{mnem} (${:02X})", bytes[1]),
        Mode65sc02::IndX => format!("{mnem} (${:02X},X)", bytes[1]),
        Mode65sc02::IndY => format!("{mnem} (${:02X}),Y", bytes[1]),
        Mode65sc02::Abs => {
            let addr = u16::from_le_bytes([bytes[1], bytes[2]]);
            format!("{mnem} ${addr:04X}")
        }
        Mode65sc02::AbsX => {
            let addr = u16::from_le_bytes([bytes[1], bytes[2]]);
            format!("{mnem} ${addr:04X},X")
        }
        Mode65sc02::AbsY => {
            let addr = u16::from_le_bytes([bytes[1], bytes[2]]);
            format!("{mnem} ${addr:04X},Y")
        }
        Mode65sc02::Ind => {
            let addr = u16::from_le_bytes([bytes[1], bytes[2]]);
            format!("{mnem} (${addr:04X})")
        }
        Mode65sc02::AbsIndX => {
            let addr = u16::from_le_bytes([bytes[1], bytes[2]]);
            format!("{mnem} (${addr:04X},X)")
        }
        Mode65sc02::ZpRel => {
            let offset = i16::from(i8::from_le_bytes([bytes[2]]));
            let target = pc.wrapping_add(3).wrapping_add_signed(offset);
            format!("{mnem} ${:02X},${target:04X}", bytes[1])
        }
    };
    Some((len, text))
}

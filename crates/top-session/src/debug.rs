// SPDX-License-Identifier: MPL-2.0

pub(crate) mod a2600;
pub(crate) mod a2600_cdl;
pub(crate) mod a2600_collect;
mod a2600_condition;
pub(crate) mod a2600_edit;
pub(crate) mod a2600_events;
pub(crate) mod a2600_faults;
pub(crate) mod a2600_profiler;
mod access_observer;
mod audio;
pub(crate) use audio::opn2_view;
mod bus_irq;
pub(crate) mod byte_console;
mod call_paths;
pub(crate) mod cdl;
pub(crate) mod cpu_profile;
mod dma_fifo;
pub mod evidence;
pub(crate) mod expansion_edges;
pub(crate) mod gb;
pub(crate) mod gb_apu;
pub(crate) mod gb_cdl;
pub(crate) mod gb_console;
pub(crate) mod gb_events;
pub(crate) mod gb_export;
pub(crate) mod gb_faults;
pub(crate) mod gb_ppu;
pub(crate) mod gb_profiler;
pub(crate) mod gb_symbols;
pub(crate) mod gb_tools;
pub(crate) mod huc6270;
mod kdebug;
pub(crate) mod lspc;
pub(crate) mod lynx;
pub(crate) mod lynx_audio;
pub(crate) mod lynx_buffers;
pub(crate) mod lynx_cpu;
pub(crate) mod lynx_events;
pub(crate) mod lynx_export;
mod lynx_guest;
pub(crate) mod lynx_memory;
pub(crate) mod lynx_mikey;
mod lynx_scb;
pub(crate) mod md_chains;
mod md_dma;
mod md_edges;
pub(crate) mod md_evidence;
pub(crate) mod md_overlays;
pub(crate) mod md_segments;
pub(crate) mod md_symbols;
pub(crate) mod memory_search;
pub(crate) mod mutation;
pub(crate) mod neo;
pub(crate) mod neo_analysis;
mod neo_bus;
pub(crate) mod neo_edges;
mod neo_events;
pub(crate) mod neo_system;
pub(crate) mod nes;
pub(crate) mod nes_apu;
pub(crate) mod nes_board;
pub(crate) mod nes_cpu;
pub(crate) mod nes_events;
mod nes_faults;
pub(crate) mod nes_ppu;
pub(crate) mod nes_symbols;
pub(crate) mod ngp;
mod ngp_bios;
mod ngp_cdl;
mod ngp_condition;
mod ngp_faults;
mod ngp_profiler;
mod ngp_views;
pub(crate) mod overlays;
pub(crate) mod pce_audio_cd;
pub(crate) mod pce_code;
pub(crate) mod pce_events;
pub(crate) mod pcfx;
pub(crate) mod pcfx_audio_cd;
pub(crate) mod pcfx_events;
mod profiler;
pub(crate) mod provenance;
pub(crate) mod snes;
mod snes_capture;
pub(crate) mod snes_cdl;
pub(crate) mod snes_events;
mod snes_faults;
pub(crate) mod snes_hw;
mod snes_mutation;
pub(crate) mod snes_ppu;
pub(crate) mod snes_stack;
pub(crate) mod snes_symbols;
mod snes_tools;
pub(crate) mod source;
pub(crate) mod svp;
pub(crate) mod svp_evidence;
pub(crate) mod tdo_audio;
pub(crate) mod tdo_portfolio;
pub(crate) mod tdo_system;
pub(crate) mod tdo_video;
pub(crate) mod trace;
mod vdp_raster;
pub(crate) mod ym2610;

use alloc::{boxed::Box, collections::BTreeMap, string::String, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicU8, Ordering};
use top_core::observe::StackLevel;
use top_core::{
    AddressRegister, CycleStatus, Inspect, MasterSlot, Md, MdMachine, ProbeEvent, Slot, StopSite,
    System, TableKind,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CpuAccess, CpuActivity, DebugCpu,
    DebugError, DebugStop, Field, LastWriter, ListingLine, Location, Probe, Register,
    RegisterChange, RegisterFlag, Rule, RuleId, RuleSelector, SourceId, StepUnit, StopDetail,
    StopReason, Time,
};
use top_host_api::{MD_SSP1601, MdProbeExt};
use top_probe::rules::{Admission, ConditionalRules as Book, RuleObserver, Subscription};
use top_probe::{
    MdDebugReason, MdRules, Mux,
    access::{AccessObserver, AccessRules, BusRule, ExecuteRule},
    expression::{Context, Expression, Selector},
    listing::{self, Cpu},
    symbols::Symbols,
    writes::{WriteObserver, WriteRule},
};

/// Native debugger driver. Commands use the same machine and output owner as Play.
pub type DebugSession = crate::NativeSession<Md>;
pub(crate) const STEP_FIELDS: u8 = 60;
pub const VDP: SourceId = SourceId(0);
pub const M68K: SourceId = SourceId(1);
pub const Z80: SourceId = SourceId(2);
pub const M68K_SPACE: AddressSpace = AddressSpace(0);
pub const Z80_SPACE: AddressSpace = AddressSpace(1);
const ROM: AddressSpace = AddressSpace(2);
const WORK_RAM: AddressSpace = AddressSpace(3);
const Z80_RAM: AddressSpace = AddressSpace(4);
const VRAM: AddressSpace = AddressSpace(5);
const CRAM: AddressSpace = AddressSpace(6);
const VSRAM: AddressSpace = AddressSpace(7);
const SRAM: AddressSpace = AddressSpace(8);
const SPACES: &[(AddressSpace, &str)] = &[
    (M68K_SPACE, "m68k"),
    (Z80_SPACE, "z80"),
    (ROM, "ROM"),
    (WORK_RAM, "68000 work RAM"),
    (Z80_RAM, "Z80 RAM"),
    (VRAM, "VRAM"),
    (CRAM, "CRAM"),
    (VSRAM, "VSRAM"),
    (SRAM, "SRAM"),
];

const M68K_CLOCK_REFUSAL: &str = "68000 clock multiplier requires a new load at 100% (hardware).";

/// Asynchronous pause requests. The session returns the admitted cut through
/// `run_frame`, then the driver controls when to continue.
#[derive(Clone, Default)]
pub struct PauseHandle(Arc<AtomicU8>);
const DEBUG_PAUSE: u8 = 1;
const FIELD_PAUSE: u8 = 2;

impl PauseHandle {
    /// Request a debugger pause at the next chunk boundary.
    pub fn request(&self) {
        self.update(DEBUG_PAUSE, true);
    }

    /// Request a player pause after completing the current field. Debugger
    /// requests through [`Self::request`] retain their chunk-boundary behavior.
    pub fn request_field_boundary(&self) {
        self.update(FIELD_PAUSE, true);
    }

    pub(crate) fn take_debug_pause(&self) -> bool {
        self.0.load(Ordering::Acquire) & DEBUG_PAUSE != 0 && self.update(DEBUG_PAUSE, false)
    }

    pub(crate) fn take_field_pause(&self) -> bool {
        self.0.load(Ordering::Acquire) & FIELD_PAUSE != 0 && self.update(FIELD_PAUSE, false)
    }

    fn update(&self, mask: u8, requested: bool) -> bool {
        let mut current = self.0.load(Ordering::Acquire);
        loop {
            let next = if requested {
                current | mask
            } else {
                current & !mask
            };
            match self
                .0
                .compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(previous) => return previous & mask != 0,
                Err(actual) => current = actual,
            }
        }
    }
}

/// Session-only palette override command. Live changes coalesce until the next
/// field starts, or until a stopped partial field finishes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PaletteEdit {
    Set { index: u8, word: u16, locked: bool },
    ResetLocks,
}

pub(crate) mod writers;
use writers::{WriterObserver, Writers};

// Push one collector layer onto `SharedObserver` and immediately erase its
// concrete type back to `SharedObserver` so MD scheduler entrypoints stay
// non-generic (`Inspect<Mux>` armed fast path + `Inspect<SharedObserver<'_>>`
// armed and unarmed, #96).
macro_rules! push_shared {
    ($exec:expr, $adapt:expr, $run:expr) => {
        $exec.with_observer($adapt, |exec| {
            exec.with_observer(|base| access_observer::SharedObserver::new(base), $run)
        })
    };
}

pub(crate) struct DebugState {
    palette_locks: [Option<u16>; 64],
    palette_pending: [Option<u16>; 64],
    /// General freezes (§6), unified with the palette sub-table above
    /// for the 256-entry / 64 KiB bounds. Session metadata only.
    freezes: Vec<top_host_api::FreezeEntry>,
    next_freeze_id: u64,
    exec: Inspect<Mux>,
    access: AccessRules,
    writes: Vec<WriteRule>,
    writers: Option<Writers>,
    console: Option<kdebug::Console>,
    trace: Option<trace::TraceLog>,
    trace_epoch: u64,
    trace_next_seq: u64,
    cdl: Option<cdl::CdlLog>,
    cdl_epoch: u64,
    cdl_access: Option<Arc<()>>,
    dma_fifo: Option<dma_fifo::DmaFifoLog>,
    dma_fifo_epoch: u64,
    dma_segment: u64,
    pub(crate) chains: md_chains::Recorder,
    bus_irq: Option<bus_irq::BusIrqLog>,
    bus_irq_epoch: u64,
    vdp_raster: Option<vdp_raster::Log>,
    vdp_raster_epoch: u64,
    profiler: Option<Box<profiler::Log>>,
    profiler_epoch: u64,
    ceiling: Option<Slot<MdMachine>>,
    rules: BTreeMap<RuleId, Rule>,
    source_rule_pcs: BTreeMap<RuleId, Vec<u32>>,
    pub(crate) conditional: Book,
    step: Option<(RuleId, StepUnit)>,
    remaining: u8,
    observed_until: Option<Time>,
    next_id: u64,
    symbols: Symbols,
    pause: Option<PauseHandle>,
    pub(crate) mutations: mutation::MutationLog,
    memory_search: Option<alloc::boxed::Box<memory_search::Search>>,
}

impl Default for DebugState {
    fn default() -> Self {
        let mut exec = Inspect::trace(Mux::default(), TableKind::Fast);
        exec.stopping = true;
        Self {
            palette_locks: [None; 64],
            palette_pending: [None; 64],
            freezes: Vec::new(),
            next_freeze_id: 1,
            exec,
            access: AccessRules::default(),
            writes: Vec::new(),
            writers: None,
            console: None,
            trace: None,
            trace_epoch: 0,
            trace_next_seq: 0,
            cdl: None,
            cdl_epoch: 0,
            cdl_access: None,
            dma_fifo: None,
            dma_fifo_epoch: 0,
            dma_segment: 0,
            chains: md_chains::Recorder::default(),
            bus_irq: None,
            bus_irq_epoch: 0,
            vdp_raster: None,
            vdp_raster_epoch: 0,
            profiler: None,
            profiler_epoch: 0,
            ceiling: None,
            rules: BTreeMap::new(),
            source_rule_pcs: BTreeMap::new(),
            conditional: Book::default(),
            step: None,
            remaining: 0,
            observed_until: None,
            next_id: 1,
            symbols: Symbols::default(),
            pause: None,
            mutations: mutation::MutationLog::default(),
            memory_search: None,
        }
    }
}

fn ram_watch(master: SourceId) -> Option<(AddressSpace, core::ops::RangeInclusive<u64>, u8)> {
    match master {
        M68K => Some((M68K_SPACE, 0xe0_0000..=0xff_ffff, 3)),
        Z80 => Some((Z80_SPACE, 0..=0x3fff, 1)),
        _ => None,
    }
}

fn port_watch(master: MasterSlot, start: u64, end: u64) -> bool {
    // Match the issued address. The VDP mirror mask is the board decoder's
    // mask; a range stays within one 32-byte window.
    if master == MasterSlot::M68000 {
        match start {
            0xa1_0000..=0xa1_001f => end <= 0xa1_001f,
            0xa1_1100..=0xa1_12ff => end <= (start | 0xff),
            0xc0_0000..=0xdf_ffff if start & 0xe7_00e0 == 0xc0_0000 => end <= (start | 0x1f),
            _ => false,
        }
    } else {
        match start {
            0x4000..=0x5fff => end <= 0x5fff,
            0x6000..=0x60ff => end <= 0x60ff,
            0x7f11 => end == start,
            _ => false,
        }
    }
}

fn stack_level(system: &System<Md>, master: MasterSlot) -> StackLevel {
    if master == MasterSlot::M68000 {
        let r = system.main_registers();
        let supervisor = r.sr & 0x2000 != 0;
        StackLevel {
            sp: if supervisor { r.ssp } else { r.usp },
            supervisor,
        }
    } else {
        StackLevel {
            sp: u32::from(system.sound_registers().sp),
            supervisor: false,
        }
    }
}

impl DebugState {
    fn observe_from(&mut self, system: &System<Md>) {
        if let Some(log) = self.profiler.as_deref_mut() {
            log.sync(system.cut(), system.debug_epoch());
        }
        let gap = self.observed_until != Some(system.cut());
        if let Some(log) = &mut self.dma_fifo {
            log.track_writers = self.writers.is_some();
        }
        if let Some(log) = &mut self.dma_fifo
            && (gap || log.needs_sync())
        {
            log.sync(system.cut(), &system.debug_fifo_view());
        }
        if gap {
            if self.observed_until.is_some() {
                self.invalidate_cart_history();
            }
            if let Some(log) = &mut self.bus_irq {
                log.forget_pending();
            }
            self.exec
                .obs
                .reset_stack([MasterSlot::M68000, MasterSlot::Z80].map(|master| {
                    system
                        .debug_location(master)
                        .map(|_| stack_level(system, master))
                }));
            self.observed_until = Some(system.cut());
        }
    }

    /// Fold what the last observed run collected.
    fn finish_observed(&mut self, cut: Time) {
        self.apply_dma_fifo_writers();
        let pass = self.dma_fifo.as_mut().and_then(|log| log.chains.take());
        self.chains.retain(cut, cut, None, pass);
        self.observed_until = Some(cut);
    }

    fn install_access(&mut self, rule: &Rule, native_md: bool) -> Result<RuleId, DebugError> {
        let RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            ref addresses,
            kind,
            lanes,
            phase: AccessPhase::Post,
            value,
            status,
            ..
        } = rule.selector
        else {
            return Err(DebugError::Unsupported);
        };
        let (expected, ram, mask) = ram_watch(rule.source).ok_or(DebugError::Unsupported)?;
        if space != expected {
            return Err(DebugError::Unsupported);
        }
        let (start, end) = (*addresses.start(), *addresses.end());
        let main = rule.source == M68K;
        let master = slot(rule.source)?;
        if addresses.is_empty() || end > if main { 0xff_ffff } else { 0xffff } {
            return Err(DebugError::InvalidTarget);
        }
        if kind == AccessKind::Execute {
            if lanes != 0 || value.is_some() || status.is_some() {
                return Err(DebugError::InvalidTarget);
            }
            let id = self.allocate()?;
            self.access.executes.push(ExecuteRule {
                id,
                master,
                addresses: addresses.clone(),
            });
            self.conditional.track_access(id);
            return Ok(id);
        }

        let port = native_md && port_watch(master, start, end);
        // Native 68000 and Z80 read probes see the issued bus address
        // regardless of the board's mapping. Status filters remain specific
        // to ports.
        let bus_read = native_md && kind == AccessKind::Read;
        if !bus_read && !port && (!ram.contains(&start) || !ram.contains(&end)) {
            return Err(DebugError::Unsupported);
        }
        let status = match status {
            None => None,
            Some(0) if port => Some(CycleStatus::Ok),
            Some(1) if port => Some(CycleStatus::BusError),
            Some(2) if port => Some(CycleStatus::OpenBus),
            Some(_) => return Err(DebugError::Unsupported),
        };
        if lanes == 0
            || lanes & !mask != 0
            || value.is_some_and(|v| v > if main { 0xffff } else { 0xff })
        {
            return Err(DebugError::InvalidTarget);
        }
        let id = self.allocate()?;
        let memory = WriteRule {
            id,
            master,
            addresses: addresses.clone(),
            lanes,
            value,
        };
        match kind {
            AccessKind::Read => self.access.reads.push(BusRule { memory, status }),
            AccessKind::Write if port => self.access.port_writes.push(BusRule { memory, status }),
            AccessKind::Write => self.writes.push(memory),
            AccessKind::Execute => unreachable!("instruction selector already installed"),
        }
        self.conditional.track_access(id);
        Ok(id)
    }

    /// Unified lock-table totals (§6): palette locks count as 2-byte
    /// `PaletteEdit` entries alongside general freezes.
    pub(crate) fn freeze_totals(&self) -> (usize, usize) {
        let palette = self.palette_locks.iter().filter(|w| w.is_some()).count();
        let bytes: usize = self.freezes.iter().map(|f| f.bytes.len()).sum::<usize>() + palette * 2;
        (self.freezes.len() + palette, bytes)
    }

    /// Cheap emptiness test for the field-boundary application points:
    /// with an empty table and nothing pending the Play path takes its
    /// baseline route with no per-instruction work added (§§6, 7.1).
    pub(crate) fn has_active_freezes_or_pending(&self) -> bool {
        !self.freezes.is_empty()
            || self.palette_pending.iter().any(Option::is_some)
            || self.palette_locks.iter().any(Option::is_some)
    }

    /// Clear every lock/freeze/pending edit (§6 lifecycle: savestate
    /// load, content reload, integrity-on).
    pub(crate) fn clear_locks(&mut self) {
        self.palette_locks.fill(None);
        self.palette_pending.fill(None);
        self.freezes.clear();
    }

    /// Like [`Self::loaded`], plus the §6 savestate-load clearing of
    /// locks, freezes and pending edits.
    pub(crate) fn loaded_clearing(&mut self, cut: Time) {
        self.clear_locks();
        self.loaded(cut);
    }
    fn allocate(&mut self) -> Result<u64, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }
    pub(crate) fn has_conditional(&self) -> bool {
        !self.conditional.is_empty() || !self.writes.is_empty() || self.access.armed()
    }
    pub(crate) fn reset_rules(&mut self) {
        self.conditional.reset();
    }
    pub(crate) fn clear_memory_search(&mut self) {
        self.memory_search = None;
    }
    pub(crate) fn invalidate_cart_history(&mut self) {
        self.reset_dma_history();
        self.chains.disturbed();
        if let Some(log) = &mut self.cdl {
            self.cdl_access = Some(Arc::new(()));
            self.cdl_epoch += 1;
            log.discontinuity_physical();
        }
        if let Some(trace) = &mut self.trace {
            trace.invalidate_origins();
        }
    }

    /// The machine now stands at `cut` of another timeline.
    pub(crate) fn loaded(&mut self, cut: Time) {
        self.cdl_access = self.cdl.as_ref().map(|_| Arc::new(()));
        self.reset_dma_history();
        self.chains.reset_timeline(cut);
        self.clear_memory_search();
        if let Some(console) = &mut self.console {
            console.new_history();
        }
        if let Some(trace) = &mut self.trace {
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
            trace.discontinuity(self.trace_epoch);
        }
        if let Some(cdl) = &mut self.cdl {
            self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
            cdl.discontinuity(self.cdl_epoch);
        }
        if let Some(dma_fifo) = &mut self.dma_fifo {
            self.dma_fifo_epoch = self.dma_fifo_epoch.wrapping_add(1);
            dma_fifo.discontinuity(self.dma_fifo_epoch);
        }
        if let Some(bus_irq) = &mut self.bus_irq {
            self.bus_irq_epoch = self.bus_irq_epoch.wrapping_add(1);
            bus_irq.discontinuity(self.bus_irq_epoch);
        }
        if let Some(log) = &mut self.vdp_raster {
            self.vdp_raster_epoch = self.vdp_raster_epoch.wrapping_add(1);
            *log = vdp_raster::Log::new(self.vdp_raster_epoch);
        }
        if let Some(log) = self.profiler.as_deref_mut() {
            self.profiler_epoch = self.profiler_epoch.wrapping_add(1);
            *log = profiler::Log::new(self.profiler_epoch);
        }
        self.exec.invalidate_history();
        self.exec.obs.reset_stack([None; 2]);
        self.observed_until = None;
        self.conditional.reset();
        self.cancel_step();
        self.take_pause();
        self.take_field_pause();
        self.mutations.mark_historical();
    }
    pub(crate) fn cancel_navigation(&mut self) {
        if self.remaining != 0 {
            self.cancel_step();
        }
    }
    fn cancel_step(&mut self) {
        self.remaining = 0;
        if let Some((id, _)) = self.step.take() {
            self.exec.clear_rule(id);
        }
    }
    fn remove_rule(&mut self, id: RuleId) -> bool {
        if self.rules.remove(&id).is_none() {
            return false;
        }
        self.source_rule_pcs.remove(&id);
        self.access.reads.retain(|rule| rule.memory.id != id);
        self.access.port_writes.retain(|rule| rule.memory.id != id);
        self.writes.retain(|rule| rule.id != id);
        self.access.executes.retain(|rule| rule.id != id);
        self.conditional.remove(id);
        self.exec.clear_rule(id);
        true
    }

    pub(crate) fn detach(&mut self) {
        self.cdl_access = None;
        self.clear_memory_search();
        self.writers = None;
        self.console = None;
        if let Some(trace) = self.trace.take() {
            self.trace_next_seq = trace.next_seq();
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
        }
        if self.cdl.take().is_some() {
            self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
        }
        if self.dma_fifo.take().is_some() {
            self.dma_fifo_epoch = self.dma_fifo_epoch.wrapping_add(1);
        }
        self.chains.detach();
        if self.bus_irq.take().is_some() {
            self.bus_irq_epoch = self.bus_irq_epoch.wrapping_add(1);
        }
        if self.vdp_raster.take().is_some() {
            self.vdp_raster_epoch = self.vdp_raster_epoch.wrapping_add(1);
        }
        if self.profiler.take().is_some() {
            self.profiler_epoch = self.profiler_epoch.wrapping_add(1);
        }
        self.exec.obs.reset_stack([None; 2]);
        self.observed_until = None;
        self.cancel_step();
        for id in core::mem::take(&mut self.rules).into_keys() {
            self.exec.clear_rule(id);
        }
        self.source_rule_pcs.clear();
        self.access = AccessRules::default();
        self.writes.clear();
        self.conditional = Book::default();
        self.take_pause();
        self.take_field_pause();
        self.mutations.mark_historical();
    }

    pub(crate) fn armed(&self) -> bool {
        self.console.is_some()
            || self.step.is_some()
            || self.rules.len() > self.conditional.len()
            || self.conditional.armed()
    }
    #[cfg(test)]
    pub(crate) fn set_debug_table(&mut self, table: TableKind) {
        self.exec.table = table;
    }

    #[cfg(test)]
    pub(crate) fn writer_counts(&self) -> (usize, usize) {
        let writers = self.writers.as_ref().unwrap();
        (writers.applications, writers.publications)
    }

    /// Whether a run took the stoppable entry, which allocates this slot.
    #[cfg(test)]
    pub(crate) const fn took_stoppable_entry(&self) -> bool {
        self.ceiling.is_some()
    }

    pub(crate) fn tracking_writers(&self) -> bool {
        self.writers.is_some()
    }

    pub(crate) fn tracing(&self) -> bool {
        self.trace.is_some()
    }

    pub(crate) fn cdl_active(&self) -> bool {
        self.cdl.is_some()
    }

    fn telemetry_active(&self) -> bool {
        self.tracing()
            || self.cdl_active()
            || self.dma_fifo.is_some()
            || self.bus_irq.is_some()
            || self.vdp_raster_active()
            || self.profiler.is_some()
    }

    pub(crate) fn collecting(&self) -> bool {
        self.tracking_writers() || self.telemetry_active()
    }

    fn vdp_raster_active(&self) -> bool {
        self.vdp_raster.is_some()
    }

    pub(crate) fn finish_vdp_raster_field(&mut self, field: top_core::av::FieldInfo) {
        if let Some(log) = &mut self.vdp_raster {
            log.finish_field(field);
        }
    }

    pub(crate) fn restore_profiler_prediction(&mut self, cut: Time, previous: u64, current: u64) {
        if let Some(log) = self.profiler.as_deref_mut() {
            log.restore_prediction(cut, previous, current);
        }
    }

    pub(crate) fn reset_writers(&mut self, cut: Time) {
        if let Some(writers) = &mut self.writers {
            writers.reset(cut);
        }
        // Evicting a rewind entry only shortens writer coverage. A real
        // timeline change clears the independent telemetry logs in loaded().
    }

    /// Apply retained DMA/FIFO commits to the writers table (M4-1).
    pub(crate) fn apply_dma_fifo_writers(&mut self) {
        let Some(log) = &mut self.dma_fifo else {
            return;
        };
        if let Some(writers) = &mut self.writers {
            writers.retain_vdp_commits(log.pending_commits.drain(..));
        } else {
            log.pending_commits.clear();
        }
    }

    pub(crate) fn chunked(&self) -> bool {
        self.armed()
            || self.telemetry_active()
            || self.pause.as_ref().is_some_and(|handle| {
                Arc::strong_count(&handle.0) > 1 || handle.0.load(Ordering::Acquire) != 0
            })
    }
    pub(crate) fn take_pause(&self) -> bool {
        self.pause
            .as_ref()
            .is_some_and(|p| p.update(DEBUG_PAUSE, false))
    }
    pub(crate) fn take_field_pause(&self) -> bool {
        self.pause
            .as_ref()
            .is_some_and(|p| p.update(FIELD_PAUSE, false))
    }
    pub(crate) fn field_pause_pending(&self) -> bool {
        self.pause
            .as_ref()
            .is_some_and(|p| p.0.load(Ordering::Acquire) & FIELD_PAUSE != 0)
    }
    pub(crate) fn step_pending(&self) -> bool {
        self.step.is_some()
    }
    pub(crate) fn finish_field(&mut self, index: u64, result: &mut StopReason) {
        self.conditional.next_field();
        let field_start = result.stops.len();
        for (&id, rule) in &self.rules {
            if rule.selector == (RuleSelector::Field { index }) {
                result.stops.push(field_stop(id, result.cut));
            }
        }
        if let Some((id, StepUnit::Field)) = self.step {
            result.stops.push(field_stop(id, result.cut));
            self.cancel_step();
        }
        if self.remaining != 0 {
            self.remaining -= 1;
            if self.remaining == 0
                && let Some((id, unit)) = self.step
            {
                result.stops.push(DebugStop {
                    source: unit
                        .navigation_cpu()
                        .expect("only navigation has a deadline"),
                    detail: StopDetail::StepLimit {
                        unit,
                        fields: STEP_FIELDS,
                    },
                    ..field_stop(id, result.cut)
                });
                self.cancel_step();
            }
        }
        result.stops[field_start..].sort_unstable_by_key(|s| s.rule_id);
        result.step_pending = self.step_pending();
        result.field_finalized = true;
    }

    #[allow(clippy::too_many_arguments)] // The run borrows the same machine and output in every policy.
    #[allow(clippy::too_many_lines)] // Keep execution dispatch and the stop/resume loop together.
    pub(crate) fn run(
        &mut self,
        system: &mut System<Md>,
        target: Time,
        recovery: &mut Slot<MdMachine>,
        output: &mut top_core::MdOutput,
        mut journal: Option<&mut crate::Observation>,
        video: &mut impl top_core::av::FrameSink,
        audio: &mut impl top_core::av::AudioSink,
    ) -> Result<(), StopReason> {
        use top_core::RunOutcome as Core;
        loop {
            self.observe_from(system);
            // The DMA/FIFO observer carries the pass. Only a run takes it: a
            // step observes its start ahead of the run.
            if let Some(log) = &mut self.dma_fifo {
                log.chains = self.chains.begin(system.cut(), Vec::new);
            }
            let armed = self.armed();
            let collecting = !armed && self.collecting();
            let collectors = (self.bus_irq.as_mut(), self.vdp_raster.as_mut());
            let profile = self.profiler.as_deref_mut().map(|log| (log, &self.symbols));
            if !armed {
                if collecting || journal.is_some() {
                    let writers = self.writers.as_mut();
                    let from = system.cut();
                    let outcome = self.exec.with_observer(
                        |base| access_observer::SharedObserver::new(base),
                        |exec| {
                            with_device_collectors(exec, collectors, from, |exec| {
                                run_unarmed_observed(
                                    exec,
                                    writers,
                                    (
                                        journal.as_deref_mut(),
                                        self.trace.as_mut(),
                                        (self.cdl.as_mut(), profile, None),
                                        self.dma_fifo.as_mut(),
                                    ),
                                    system,
                                    target,
                                    (recovery, output),
                                    (video, audio),
                                )
                            })
                        },
                    );
                    self.finish_observed(system.cut());
                    return completed(outcome, system.cut(), target);
                }
                let outcome = system.run_with_output(
                    &mut top_core::Play,
                    target,
                    recovery,
                    output,
                    video,
                    audio,
                );
                return completed(outcome, system.cut(), target);
            }
            let entry = system.cut();
            let ceiling = self.ceiling.get_or_insert_with(|| system.slot());
            let book = &mut self.conditional;
            let console = self.console.as_mut();
            let trace = self.trace.as_mut();
            let cdl = self.cdl.as_mut();
            let dma_fifo = self.dma_fifo.as_mut();
            let journal = journal.as_deref_mut();
            let svp = svp::Rules {
                rules: &self.rules,
                step: self.step,
            };
            let svp = (system.debug_svp().is_some() && svp.armed()).then_some(svp);
            let plain_mux = svp.is_none()
                && !self.access.armed()
                && self.writes.is_empty()
                && self.writers.is_none()
                && journal.is_none()
                && book.is_empty()
                && console.is_none()
                && trace.is_none()
                && cdl.is_none()
                && dma_fifo.is_none()
                && collectors.0.is_none()
                && collectors.1.is_none()
                && profile.is_none();
            let outcome = if plain_mux {
                // Fast path: plain breakpoints and stepping without collectors
                // or access/write watches keep a direct `Inspect<Mux>` driver.
                system.run_stoppable(&mut self.exec, target, recovery, ceiling, video, audio)
            } else {
                run_armed_shared(
                    (
                        &mut self.exec,
                        &self.access,
                        &self.writes,
                        self.writers.as_mut(),
                    ),
                    (
                        book,
                        collectors,
                        (journal, console, trace, (cdl, profile, svp), dma_fifo),
                    ),
                    system,
                    target,
                    (recovery, ceiling),
                    (video, audio),
                )
            };
            self.finish_observed(system.cut());
            let (mut stop, hits) = match outcome {
                Core::Reached(t) if t == target => return Ok(()),
                Core::Reached(t) if t.edge > entry.edge && t.edge < target.edge => continue,
                Core::Stopped { cut, stops } => (crate::system::stopped(cut, target), stops),
                Core::DeviceStopped { cut, errors, stops } => {
                    (crate::md::device_stop(cut, target, errors), stops)
                }
                _ => return Err(crate::system::stopped(system.cut(), target)),
            };
            self.exec.resume.replace(&hits);
            stop.stops.extend(
                hits.into_iter()
                    .filter_map(|hit| self.project_hit(system, hit)),
            );
            stop.step_pending = self.step_pending();
            if !stop.stops.is_empty() || !stop.device_errors.is_empty() {
                return Err(stop);
            }
            if system.cut() == target {
                return Ok(());
            }
        }
    }

    fn project_hit(
        &mut self,
        system: &System<Md>,
        hit: top_core::StopRequest<top_probe::MdDebugReason>,
    ) -> Option<DebugStop> {
        if let StopSite::Observed { kind } = hit.site {
            let detail = match hit.reason {
                top_probe::MdDebugReason::Event(claim) => StopDetail::Event { kind, claim },
                top_probe::MdDebugReason::KDebugHalt => StopDetail::KDebugHalt,
                _ => unreachable!("MD event reason"),
            };
            return Some(event_stop(&hit, detail));
        }
        if hit.source == top_core::SourceId::Master(top_core::SSP1601_MASTER) {
            if self.step.is_some_and(|(id, _)| id == hit.rule_id) {
                self.cancel_step();
            }
            let view = svp_view(system.cut(), system.debug_svp()).expect("SVP probe");
            return Some(svp::stop(&hit, &view));
        }
        let (source, cpu, master) = match hit.source {
            top_core::SourceId::Master(0) => (M68K, Cpu::M68k, MasterSlot::M68000),
            top_core::SourceId::Master(1) => (Z80, Cpu::Z80, MasterSlot::Z80),
            _ => unreachable!("MD CPU observer"),
        };
        if let top_probe::MdDebugReason::ConditionalPc(error) = hit.reason
            && !self.conditional.apply(
                hit.rule_id,
                u16::try_from(source.0).expect("CPU source"),
                hit.at,
                hit.occurrence,
                error,
            )
        {
            return None;
        }
        let (mut detail, pc) = match (hit.reason, hit.site) {
            (MdDebugReason::Write { lanes } | MdDebugReason::Access { lanes }, _) => {
                self.access_detail(&hit, source, lanes)?
            }
            (_, StopSite::Probe(ProbeEvent::Insn { pc, .. })) => (
                StopDetail::Instruction {
                    pc: pc & 0x00ff_ffff,
                },
                Some(pc),
            ),
            (_, StopSite::Probe(ProbeEvent::InsnEnd { .. })) => (
                StopDetail::Step(StepUnit::Instruction { master: source }),
                Some(if cpu == Cpu::M68k {
                    system.main_debug_pc()
                } else {
                    u32::from(system.sound_registers().pc)
                }),
            ),
            (
                _,
                StopSite::HandlerEntry {
                    pc, accepted_at, ..
                },
            ) => (StopDetail::HandlerEntry { pc, accepted_at }, Some(pc)),
            _ => unreachable!("MD CPU rule site"),
        };
        if let Some((id, unit)) = self.step
            && id == hit.rule_id
        {
            if self.remaining != 0 && !matches!(detail, StopDetail::HandlerEntry { .. }) {
                detail = StopDetail::Step(unit);
            }
            self.cancel_step();
        }
        Some(DebugStop {
            source,
            at: hit.at,
            occurrence: hit.occurrence,
            rule_id: hit.rule_id,
            pending: hit.pending,
            detail,
            location: pc.map(|pc| self.location(system, cpu, master, pc)),
            activity: hit.activity.map(cpu_activity),
        })
    }

    fn access_detail(
        &mut self,
        hit: &top_core::StopRequest<MdDebugReason>,
        source: SourceId,
        lanes: u8,
    ) -> Option<(StopDetail, Option<u32>)> {
        let RuleSelector::Access {
            space,
            kind,
            phase,
            action,
            ..
        } = self.rules[&hit.rule_id].selector
        else {
            unreachable!("access subscription");
        };
        if !self.conditional.apply_access(
            hit.rule_id,
            u16::try_from(source.0).expect("CPU source"),
            hit.at,
            hit.occurrence,
            action,
        ) {
            return None;
        }
        let (address, value, status, pc) = match hit.site {
            StopSite::Probe(ProbeEvent::After { addr, data, pc, .. }) => (
                addr,
                Some(u64::from(data)),
                Some(CycleStatus::Ok as u32),
                pc,
            ),
            StopSite::Probe(ProbeEvent::AfterWithStatus {
                addr,
                data,
                status,
                pc,
                ..
            }) => (addr, Some(u64::from(data)), Some(status as u32), pc),
            StopSite::Probe(ProbeEvent::Insn { pc, .. }) => (pc & 0xff_ffff, None, None, Some(pc)),
            _ => unreachable!("access rule site"),
        };
        Some((
            StopDetail::Access {
                space,
                address: u64::from(address),
                kind,
                lanes,
                phase,
                value,
                status,
            },
            pc,
        ))
    }

    fn location(&self, system: &System<Md>, cpu: Cpu, master: MasterSlot, pc: u32) -> Location {
        let mut location = decode_location(cpu, pc, |at| system.debug_byte(master, at));
        location.label = self
            .symbols
            .resolve(cpu, location.pc)
            .map(|(label, offset)| (label.into(), offset));
        location
    }
}

#[allow(clippy::type_complexity)] // Fixed unarmed observer-layer tuple.
fn run_unarmed_observed(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    writers: Option<&mut Writers>,
    (journal, trace, cpu, dma_fifo): (
        Option<&mut crate::Observation>,
        Option<&mut trace::TraceLog>,
        CpuCollectors<'_>,
        Option<&mut dma_fifo::DmaFifoLog>,
    ),
    system: &mut System<Md>,
    target: Time,
    (recovery, output): (&mut Slot<MdMachine>, &mut top_core::MdOutput),
    (video, audio): (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<Vec<top_core::RuleMatch<MdDebugReason>>> {
    if let Some(writers) = writers {
        let outcome = push_shared!(exec, |base| WriterObserver { base, writers }, |exec| {
            run_unarmed_journal(
                exec,
                (journal, trace, cpu, dma_fifo),
                system,
                target,
                (recovery, output),
                (video, audio),
            )
        });
        retain_writers(writers, &outcome, system.cut());
        outcome
    } else {
        run_unarmed_journal(
            exec,
            (journal, trace, cpu, dma_fifo),
            system,
            target,
            (recovery, output),
            (video, audio),
        )
    }
}

#[allow(clippy::type_complexity)] // Fixed unarmed observer-layer tuple.
fn run_unarmed_journal(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    (journal, trace, cpu, dma_fifo): (
        Option<&mut crate::Observation>,
        Option<&mut trace::TraceLog>,
        CpuCollectors<'_>,
        Option<&mut dma_fifo::DmaFifoLog>,
    ),
    system: &mut System<Md>,
    target: Time,
    (recovery, output): (&mut Slot<MdMachine>, &mut top_core::MdOutput),
    (video, audio): (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<Vec<top_core::RuleMatch<MdDebugReason>>> {
    if let Some(journal) = journal {
        push_shared!(
            exec,
            |base| crate::observe::CaptureJournal(journal.into(), base),
            |exec| run_unarmed_trace(
                exec,
                (trace, cpu, dma_fifo),
                system,
                target,
                (recovery, output),
                (video, audio),
            )
        )
    } else {
        run_unarmed_trace(
            exec,
            (trace, cpu, dma_fifo),
            system,
            target,
            (recovery, output),
            (video, audio),
        )
    }
}

#[allow(clippy::type_complexity)] // Fixed unarmed observer-layer tuple.
fn run_unarmed_trace(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    (trace, cpu, dma_fifo): (
        Option<&mut trace::TraceLog>,
        CpuCollectors<'_>,
        Option<&mut dma_fifo::DmaFifoLog>,
    ),
    system: &mut System<Md>,
    target: Time,
    (recovery, output): (&mut Slot<MdMachine>, &mut top_core::MdOutput),
    (video, audio): (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<Vec<top_core::RuleMatch<MdDebugReason>>> {
    if let Some(trace) = trace {
        let capture_regs = trace.config().capture_registers;
        let mut pass = trace.begin();
        let outcome = if capture_regs {
            push_shared!(
                exec,
                |base| trace::TraceObserver::<_, true>::new(base, &mut pass),
                |exec| run_unarmed_dma_fifo(
                    exec,
                    (cpu, dma_fifo),
                    system,
                    target,
                    (recovery, output),
                    (video, audio),
                )
            )
        } else {
            push_shared!(
                exec,
                |base| trace::TraceObserver::<_, false>::new(base, &mut pass),
                |exec| run_unarmed_dma_fifo(
                    exec,
                    (cpu, dma_fifo),
                    system,
                    target,
                    (recovery, output),
                    (video, audio),
                )
            )
        };
        if is_retained_outcome(&outcome) {
            trace.retain(pass, system);
        } else {
            trace.discard(pass);
        }
        outcome
    } else {
        run_unarmed_dma_fifo(
            exec,
            (cpu, dma_fifo),
            system,
            target,
            (recovery, output),
            (video, audio),
        )
    }
}

fn run_unarmed_dma_fifo(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    (cpu, dma_fifo): (CpuCollectors<'_>, Option<&mut dma_fifo::DmaFifoLog>),
    system: &mut System<Md>,
    target: Time,
    (recovery, output): (&mut Slot<MdMachine>, &mut top_core::MdOutput),
    (video, audio): (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<Vec<top_core::RuleMatch<MdDebugReason>>> {
    if let Some(dma_fifo) = dma_fifo {
        let mut pass = dma_fifo.begin();
        let outcome = push_shared!(
            exec,
            |base| dma_fifo::DmaFifoObserver::new(base, &mut pass),
            |exec| run_unarmed_cdl(
                exec,
                cpu,
                system,
                target,
                (recovery, output),
                (video, audio)
            )
        );
        if is_retained_outcome(&outcome) {
            dma_fifo.retain(pass);
        } else {
            dma_fifo.discard(pass);
        }
        outcome
    } else {
        run_unarmed_cdl(
            exec,
            cpu,
            system,
            target,
            (recovery, output),
            (video, audio),
        )
    }
}

fn run_unarmed_cdl(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    (cdl, profile, _): CpuCollectors<'_>,
    system: &mut System<Md>,
    target: Time,
    (recovery, output): (&mut Slot<MdMachine>, &mut top_core::MdOutput),
    (video, audio): (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<Vec<top_core::RuleMatch<MdDebugReason>>> {
    let cdl = cdl.map(|log| {
        log.physical.seed(system.debug_svp());
        let pass = log.begin(system.debug_md_latches());
        (log, pass)
    });
    let run = |exec: &mut Inspect<access_observer::SharedObserver<'_>>| {
        with_profiler(exec, profile, |exec| {
            exec.stopping = false;
            system.run_with_output(exec, target, recovery, output, video, audio)
        })
    };
    if let Some((cdl, mut pass)) = cdl {
        let outcome = push_shared!(exec, |base| cdl::CdlObserver::new(base, &mut pass), run);
        if is_retained_outcome(&outcome) {
            cdl.retain(pass, system.cut());
        } else {
            cdl.discard(pass);
        }
        outcome
    } else {
        run(exec)
    }
}

type DeviceCollectors<'a> = (
    Option<&'a mut bus_irq::BusIrqLog>,
    Option<&'a mut vdp_raster::Log>,
);

fn with_device_collectors<R>(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    (irq, raster): DeviceCollectors<'_>,
    from: Time,
    run: impl FnOnce(&mut Inspect<access_observer::SharedObserver<'_>>) -> top_core::RunOutcome<R>,
) -> top_core::RunOutcome<R> {
    with_bus_irq(exec, irq, |exec| {
        let Some(log) = raster else {
            return run(exec);
        };
        let mut pass = log.begin(from);
        let outcome = push_shared!(
            exec,
            |base| vdp_raster::RasterObserver::new(base, &mut pass),
            run
        );
        log.retain(pass, &outcome);
        outcome
    })
}

type ProfileCapture<'a> = Option<(&'a mut profiler::Log, &'a Symbols)>;
type CpuCollectors<'a> = (
    Option<&'a mut cdl::CdlLog>,
    ProfileCapture<'a>,
    Option<svp::Rules<'a>>,
);

// Wrap the scheduler-facing observer so profiling sees instruction starts even
// when another collector (such as CaptureJournal) consumes its own copy.
fn with_profiler<R>(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    profile: ProfileCapture<'_>,
    run: impl FnOnce(&mut Inspect<access_observer::SharedObserver<'_>>) -> top_core::RunOutcome<R>,
) -> top_core::RunOutcome<R> {
    let Some((log, symbols)) = profile else {
        return run(exec);
    };
    let mut pass = log.begin();
    let outcome = push_shared!(
        exec,
        |base| profiler::ProfilerObserver::new(base, &mut pass),
        run
    );
    log.finish(pass, &outcome, symbols);
    outcome
}

fn with_bus_irq<R>(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    log: Option<&mut bus_irq::BusIrqLog>,
    run: impl FnOnce(&mut Inspect<access_observer::SharedObserver<'_>>) -> top_core::RunOutcome<R>,
) -> top_core::RunOutcome<R> {
    let Some(log) = log else {
        return run(exec);
    };
    let mut pass = log.begin();
    let outcome = push_shared!(
        exec,
        |base| bus_irq::BusIrqObserver::new(base, &mut pass),
        run
    );
    if is_retained_outcome(&outcome) {
        log.retain(pass);
    } else {
        log.discard(pass);
    }
    outcome
}

fn is_retained_outcome<R>(outcome: &top_core::RunOutcome<R>) -> bool {
    use top_core::RunOutcome as Core;
    matches!(
        outcome,
        Core::Reached(_)
            | Core::Stopped { .. }
            | Core::DeviceStopped { .. }
            | Core::UnknownHardware { .. }
            | Core::MediaFault { .. }
    )
}

#[allow(clippy::type_complexity)] // Fixed observer-layer tuple.
fn run_armed_shared(
    (exec, access, write_rules, writers): (
        &mut Inspect<Mux>,
        &AccessRules,
        &[WriteRule],
        Option<&mut Writers>,
    ),
    (book, collectors, observation): (
        &mut Book,
        DeviceCollectors<'_>,
        (
            Option<&mut crate::Observation>,
            Option<&mut kdebug::Console>,
            Option<&mut trace::TraceLog>,
            CpuCollectors<'_>,
            Option<&mut dma_fifo::DmaFifoLog>,
        ),
    ),
    system: &mut System<Md>,
    target: Time,
    slots: (&mut Slot<MdMachine>, &mut Slot<MdMachine>),
    sinks: (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<top_probe::MdDebugReason> {
    let from = system.cut();
    if access.armed() {
        push_shared!(
            exec,
            |base| AccessObserver {
                base,
                writes: write_rules,
                rules: access,
            },
            |exec| with_device_collectors(exec, collectors, from, |exec| run_armed_writers(
                exec,
                (writers, book),
                observation,
                system,
                target,
                slots,
                sinks
            ))
        )
    } else if !write_rules.is_empty() {
        push_shared!(
            exec,
            |base| WriteObserver {
                base,
                rules: write_rules,
            },
            |exec| {
                with_device_collectors(exec, collectors, from, |exec| {
                    run_armed_writers(
                        exec,
                        (writers, book),
                        observation,
                        system,
                        target,
                        slots,
                        sinks,
                    )
                })
            }
        )
    } else {
        exec.with_observer(
            |base| access_observer::SharedObserver::new(base),
            |exec| {
                with_device_collectors(exec, collectors, from, |exec| {
                    run_armed_writers(
                        exec,
                        (writers, book),
                        observation,
                        system,
                        target,
                        slots,
                        sinks,
                    )
                })
            },
        )
    }
}

#[allow(clippy::type_complexity)] // Fixed observer-layer tuple.
fn run_armed_writers(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    (writers, book): (Option<&mut Writers>, &mut Book),
    observation: (
        Option<&mut crate::Observation>,
        Option<&mut kdebug::Console>,
        Option<&mut trace::TraceLog>,
        CpuCollectors<'_>,
        Option<&mut dma_fifo::DmaFifoLog>,
    ),
    system: &mut System<Md>,
    target: Time,
    slots: (&mut Slot<MdMachine>, &mut Slot<MdMachine>),
    sinks: (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<top_probe::MdDebugReason> {
    if let Some(writers) = writers {
        let outcome = push_shared!(exec, |base| WriterObserver { base, writers }, |exec| {
            run_armed(exec, book, observation, system, target, slots, sinks)
        });
        retain_writers(writers, &outcome, system.cut());
        outcome
    } else {
        run_armed(exec, book, observation, system, target, slots, sinks)
    }
}

fn retain_writers<R>(writers: &mut Writers, outcome: &top_core::RunOutcome<R>, cut: Time) {
    if is_retained_outcome(outcome) {
        writers.retain(cut);
    } else {
        writers.discard();
    }
}

// Layer extra collectors onto the single shared MD debug scheduler instantiation.
#[allow(clippy::type_complexity)] // Fixed observer-layer tuple.
fn run_armed(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    book: &mut Book,
    (journal, console, trace, cpu, dma_fifo): (
        Option<&mut crate::Observation>,
        Option<&mut kdebug::Console>,
        Option<&mut trace::TraceLog>,
        CpuCollectors<'_>,
        Option<&mut dma_fifo::DmaFifoLog>,
    ),
    system: &mut System<Md>,
    target: Time,
    slots: (&mut Slot<MdMachine>, &mut Slot<MdMachine>),
    sinks: (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<top_probe::MdDebugReason> {
    let advanced = !book.is_empty();
    if let Some(journal) = journal {
        if advanced {
            journal.seed_rules(book);
        }
        push_shared!(
            exec,
            |rules| crate::observe::CaptureJournal(journal.into(), rules),
            |exec| {
                if advanced {
                    push_shared!(exec, |base| RuleObserver::new(base, book), |exec| {
                        run_console(
                            exec,
                            (console, trace, cpu, dma_fifo),
                            system,
                            target,
                            slots,
                            sinks,
                        )
                    })
                } else {
                    run_console(
                        exec,
                        (console, trace, cpu, dma_fifo),
                        system,
                        target,
                        slots,
                        sinks,
                    )
                }
            }
        )
    } else if advanced {
        push_shared!(exec, |base| RuleObserver::new(base, book), |exec| {
            run_console(
                exec,
                (console, trace, cpu, dma_fifo),
                system,
                target,
                slots,
                sinks,
            )
        })
    } else {
        run_console(
            exec,
            (console, trace, cpu, dma_fifo),
            system,
            target,
            slots,
            sinks,
        )
    }
}

#[allow(clippy::type_complexity)] // Fixed observer-layer tuple.
fn run_console(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    (console, trace, cpu, dma_fifo): (
        Option<&mut kdebug::Console>,
        Option<&mut trace::TraceLog>,
        CpuCollectors<'_>,
        Option<&mut dma_fifo::DmaFifoLog>,
    ),
    system: &mut System<Md>,
    target: Time,
    (recovery, ceiling): (&mut Slot<MdMachine>, &mut Slot<MdMachine>),
    (video, audio): (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<top_probe::MdDebugReason> {
    use top_core::RunOutcome as Core;
    let Some(console) = console else {
        return run_trace_armed(
            exec,
            (trace, cpu, dma_fifo),
            system,
            target,
            (recovery, ceiling),
            (video, audio),
        );
    };
    let mut pass = console.begin();
    let outcome = push_shared!(
        exec,
        |base| kdebug::ConsoleObserver::new(base, &mut pass),
        |exec| run_trace_armed(
            exec,
            (trace, cpu, dma_fifo),
            system,
            target,
            (recovery, ceiling),
            (video, audio),
        )
    );
    if matches!(
        outcome,
        Core::Reached(_) | Core::Stopped { .. } | Core::DeviceStopped { .. }
    ) {
        console.retain(pass);
    }
    outcome
}

#[allow(clippy::type_complexity)] // Fixed observer-layer tuple.
fn run_trace_armed(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    (trace, cpu, dma_fifo): (
        Option<&mut trace::TraceLog>,
        CpuCollectors<'_>,
        Option<&mut dma_fifo::DmaFifoLog>,
    ),
    system: &mut System<Md>,
    target: Time,
    (recovery, ceiling): (&mut Slot<MdMachine>, &mut Slot<MdMachine>),
    (video, audio): (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<top_probe::MdDebugReason> {
    let Some(trace) = trace else {
        return run_dma_fifo_armed(
            exec,
            (cpu, dma_fifo),
            system,
            target,
            (recovery, ceiling),
            (video, audio),
        );
    };
    let capture_regs = trace.config().capture_registers;
    let mut pass = trace.begin();
    let outcome = if capture_regs {
        push_shared!(
            exec,
            |base| trace::TraceObserver::<_, true>::new(base, &mut pass),
            |exec| run_dma_fifo_armed(
                exec,
                (cpu, dma_fifo),
                system,
                target,
                (recovery, ceiling),
                (video, audio),
            )
        )
    } else {
        push_shared!(
            exec,
            |base| trace::TraceObserver::<_, false>::new(base, &mut pass),
            |exec| run_dma_fifo_armed(
                exec,
                (cpu, dma_fifo),
                system,
                target,
                (recovery, ceiling),
                (video, audio),
            )
        )
    };
    if is_retained_outcome(&outcome) {
        trace.retain(pass, system);
    } else {
        trace.discard(pass);
    }
    outcome
}

fn run_dma_fifo_armed(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    (cpu, dma_fifo): (CpuCollectors<'_>, Option<&mut dma_fifo::DmaFifoLog>),
    system: &mut System<Md>,
    target: Time,
    (recovery, ceiling): (&mut Slot<MdMachine>, &mut Slot<MdMachine>),
    (video, audio): (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<top_probe::MdDebugReason> {
    let Some(dma_fifo) = dma_fifo else {
        return run_cdl_armed(
            exec,
            cpu,
            system,
            target,
            (recovery, ceiling),
            (video, audio),
        );
    };
    let mut pass = dma_fifo.begin();
    let outcome = push_shared!(
        exec,
        |base| dma_fifo::DmaFifoObserver::new(base, &mut pass),
        |exec| run_cdl_armed(
            exec,
            cpu,
            system,
            target,
            (recovery, ceiling),
            (video, audio)
        )
    );
    if is_retained_outcome(&outcome) {
        dma_fifo.retain(pass);
    } else {
        dma_fifo.discard(pass);
    }
    outcome
}

fn run_cdl_armed(
    exec: &mut Inspect<access_observer::SharedObserver<'_>>,
    (cdl, profile, svp): CpuCollectors<'_>,
    system: &mut System<Md>,
    target: Time,
    (recovery, ceiling): (&mut Slot<MdMachine>, &mut Slot<MdMachine>),
    (video, audio): (
        &mut impl top_core::av::FrameSink,
        &mut impl top_core::av::AudioSink,
    ),
) -> top_core::RunOutcome<top_probe::MdDebugReason> {
    let cdl = cdl.map(|log| {
        log.physical.seed(system.debug_svp());
        let pass = log.begin(system.debug_md_latches());
        (log, pass)
    });
    let run = |exec: &mut Inspect<access_observer::SharedObserver<'_>>| {
        with_profiler(exec, profile, |exec| {
            if let Some(rules) = svp {
                return exec.with_observer(
                    |base| access_observer::SharedObserver::with_svp(base, rules),
                    |exec| system.run_stoppable(exec, target, recovery, ceiling, video, audio),
                );
            }
            system.run_stoppable(exec, target, recovery, ceiling, video, audio)
        })
    };
    let Some((cdl, mut pass)) = cdl else {
        return run(exec);
    };
    let outcome = push_shared!(exec, |base| cdl::CdlObserver::new(base, &mut pass), run);
    if is_retained_outcome(&outcome) {
        cdl.retain(pass, system.cut());
    } else {
        cdl.discard(pass);
    }
    outcome
}

pub(crate) fn decode_location(cpu: Cpu, pc: u32, peek: impl Fn(u32) -> Option<u8>) -> Location {
    let mask = if cpu == Cpu::M68k { 0xff_ffff } else { 0xffff };
    let pc = pc & mask;
    let mut bytes = Vec::new();
    // A Z80 prefix train may wrap the PC. Stop once we have examined
    // its whole address space. Doubling keeps the total decode work linear.
    let limit = if cpu == Cpu::M68k { 16 } else { 65_536 };
    let mut end = 16;
    let complete = loop {
        let from = u32::try_from(bytes.len()).unwrap();
        bytes.extend((from..end).map_while(|offset| peek((pc + offset) & mask)));
        if let Some(row) = listing::decode(cpu, pc, &bytes) {
            let length = row.bytes.len();
            bytes.truncate(length);
            break true;
        }
        if bytes.len() < end as usize || end == limit {
            break false;
        }
        end *= 2;
    };
    Location {
        pc,
        bytes,
        complete,
        label: None,
    }
}

fn completed<R>(
    outcome: top_core::RunOutcome<R>,
    cut: Time,
    target: Time,
) -> Result<(), StopReason> {
    match outcome {
        top_core::RunOutcome::Reached(t) if t == target => Ok(()),
        top_core::RunOutcome::DeviceStopped { errors, .. } => {
            Err(crate::md::device_stop(cut, target, errors))
        }
        _ => Err(crate::system::stopped(cut, target)),
    }
}
const A: [&str; 8] = ["A0", "A1", "A2", "A3", "A4", "A5", "A6", "A7"];
pub(crate) fn cpu_activity(a: top_core::MasterActivity) -> CpuActivity {
    CpuActivity {
        access: a.access.map(|x| CpuAccess {
            address: x.address,
            kind: x.kind,
            pending: x.pending,
        }),
        address_registers: a
            .address_registers
            .into_iter()
            .map(|r| RegisterChange {
                name: reg_name(r.register),
                before: r.before,
                after: r.after,
            })
            .collect(),
        exception_vector: a.exception_vector,
        interrupt_accepted: a.interrupt_accepted,
    }
}

fn reg_name(reg: AddressRegister) -> &'static str {
    match reg {
        AddressRegister::Main(i) => A[usize::from(i)],
        AddressRegister::UserSp => "USP",
        AddressRegister::SupervisorSp => "SSP",
        AddressRegister::SoundSp => "SP",
        AddressRegister::Bc => "BC",
        AddressRegister::De => "DE",
        AddressRegister::Hl => "HL",
        AddressRegister::Ix => "IX",
        AddressRegister::Iy => "IY",
    }
}
fn event_stop(
    hit: &top_core::StopRequest<top_probe::MdDebugReason>,
    detail: StopDetail,
) -> DebugStop {
    let source = match hit.source {
        top_core::SourceId::Master(id) => SourceId(u32::from(id) + 1),
        top_core::SourceId::Device(id) => SourceId(u32::from(id)),
        _ => unreachable!("MD event source"),
    };
    DebugStop {
        source,
        at: hit.at,
        occurrence: hit.occurrence,
        rule_id: hit.rule_id,
        pending: false,
        detail,
        location: None,
        activity: None,
    }
}

pub(crate) fn field_stop(rule_id: RuleId, at: Time) -> DebugStop {
    DebugStop {
        source: VDP,
        at,
        occurrence: 0,
        rule_id,
        pending: false,
        detail: StopDetail::FieldEnd,
        location: None,
        activity: None,
    }
}
fn slot(source: SourceId) -> Result<MasterSlot, DebugError> {
    match source {
        M68K => Ok(MasterSlot::M68000),
        Z80 => Ok(MasterSlot::Z80),
        _ => Err(DebugError::Unsupported),
    }
}

impl DebugSession {
    /// Fixed-cut ADR-0013 benchmark entry. Uses the shipping command matcher
    /// and ignores video/audio in exactly the same sinks as matched Play.
    /// # Panics
    /// A benchmark rule matched or the fixed target failed.
    #[cfg(feature = "md-bench")]
    pub fn bench_debug_interval(&mut self, target: Time) {
        self.staging
            .debug
            .run(
                &mut self.system,
                target,
                &mut self.staging.recovery,
                &mut self.staging.output,
                None,
                &mut (),
                &mut (),
            )
            .expect("benchmark rule missed");
    }
    /// Enable debug-only attribution between runs. No machine state changes.
    /// # Errors
    /// Refuses integrity mode.
    pub fn capture_palette_pixels(&mut self, enable: bool) -> Result<(), DebugError> {
        if enable {
            self.admit_debug()?;
            self.palette
                .get_or_insert_with(crate::palette::Capture::new);
        } else {
            self.palette = None;
            self.staging.output.capture_palette(false);
        }
        Ok(())
    }

    /// Admit a debug edit on the owning thread. Locks and pending edits are
    /// session metadata, never part of a machine state.
    /// # Errors
    /// Refuses integrity mode and an invalid CRAM index or colour word.
    pub fn edit_palette(&mut self, edit: PaletteEdit) -> Result<(), DebugError> {
        self.admit_debug()?;
        match edit {
            PaletteEdit::ResetLocks => self.staging.debug.palette_locks.fill(None),
            PaletteEdit::Set {
                index,
                word,
                locked,
            } => {
                if index >= 64 || word & !0x0eee != 0 {
                    return Err(DebugError::InvalidTarget);
                }
                let index = usize::from(index);
                // Admission counts nothing (§6): no outside-write or
                // epoch movement until a boundary application actually
                // changes CRAM. A new lock must fit the unified table.
                if locked && self.staging.debug.palette_locks[index].is_none() {
                    let (entries, bytes) = self.staging.debug.freeze_totals();
                    if entries >= mutation::MAX_FREEZE_ENTRIES
                        || bytes + 2 > mutation::MAX_FREEZE_BYTES
                    {
                        return Err(DebugError::QueueFull);
                    }
                }
                self.staging.debug.palette_pending[index] = Some(word);
                self.staging.debug.palette_locks[index] = locked.then_some(word);
            }
        }
        // The latest command wins until the field owner commits the entry.
        // Never mutate CRAM on command admission, even at a paused field cut.
        Ok(())
    }

    /// The active ADR-0005 integrity claim, if one is currently held.
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<crate::IntegrityClaim> {
        self.integrity_gate.active_claim()
    }

    /// Admit an ADR-0005 integrity claim from a clean cold boot.
    ///
    /// # Errors
    /// Refuses machine-altering or informed-presentation options, active
    /// cheats or run-ahead, and any timeline tainted since power-on.
    pub fn enter_integrity_claim(
        &mut self,
        claim: crate::IntegrityClaim,
    ) -> Result<(), DebugError> {
        if self.system.md_options().effective_main_clock() != top_core::MainClock::Stock {
            return Err(DebugError::IntegrityOption(M68K_CLOCK_REFUSAL));
        }
        if self
            .system
            .video_hacks()
            .used(top_core::HackId::SvpClockMultiplier)
        {
            return Err(DebugError::IntegrityOption(
                "SVP clock multiplier requires a new load at 1× (hardware).",
            ));
        }
        if self.settings.enhanced_mix() {
            return Err(DebugError::IntegrityOption(
                "Audio enhancements must be off for an integrity claim.",
            ));
        }
        if self.run_ahead_depth().is_some() {
            return Err(DebugError::IntegrityOption(
                "Run-ahead must be disabled for an integrity claim.",
            ));
        }
        if !self.cheats.is_empty() {
            return Err(DebugError::IntegrityOption(
                "Cheats must be disabled for an integrity claim.",
            ));
        }
        self.integrity_gate.check_entry(self.cut().edge)?;
        crate::execution::check_session(self, claim)?;
        self.detach_for_integrity();
        self.integrity_gate.enter(claim);
        self.system.set_audio_mix(top_core::MdAudioMix::VA3);
        self.system
            .set_board_filter(top_core::MdBoardFilter::COMMON);
        Ok(())
    }

    /// End the active integrity claim immediately. Re-entering requires a
    /// fresh cold boot so no claim spans a gap.
    pub fn leave_integrity_claim(&mut self) {
        self.integrity_gate.leave();
        self.system.set_audio_mix(self.settings.audio_mix());
        self.system.set_board_filter(self.settings.board_filter());
    }

    fn detach_for_integrity(&mut self) {
        self.clear_cheats_for_integrity();
        self.palette = None;
        self.staging.output.capture_palette(false);
        self.detach_observation();
        self.staging.debug.detach();
        self.rebuild_reset_mirror();
        self.staging.debug.palette_locks.fill(None);
        self.staging.debug.palette_pending.fill(None);
        self.staging.debug.freezes.clear();
        self.disable_rewind();
        self.staging.run_ahead = None;
    }

    /// Detach before closing the gate so no refused rule can hold the machine stopped.
    ///
    /// Delegates to [`Self::enter_integrity_claim`] when the timeline is a clean
    /// cold boot. On a tainted or otherwise ineligible timeline, closes the
    /// mutation gate without minting an [`crate::IntegrityClaim`].
    ///
    /// # Errors
    /// An SVP or 68000 clock enhancement requires a new load at hardware speed.
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled && self.system.md_options().effective_main_clock() != top_core::MainClock::Stock
        {
            return Err(DebugError::IntegrityOption(M68K_CLOCK_REFUSAL));
        }
        if enabled
            && self
                .system
                .video_hacks()
                .used(top_core::HackId::SvpClockMultiplier)
        {
            return Err(DebugError::IntegrityOption(
                "SVP clock multiplier requires a new load at 1× (hardware).",
            ));
        }
        if enabled {
            if self.integrity_gate.active_claim().is_some() {
                return Ok(());
            }
            if self
                .enter_integrity_claim(crate::IntegrityClaim::Hardcore)
                .is_err()
            {
                self.detach_for_integrity();
                self.integrity_gate.force_without_claim();
                self.system.set_audio_mix(top_core::MdAudioMix::VA3);
                self.system
                    .set_board_filter(top_core::MdBoardFilter::COMMON);
            }
        } else {
            self.leave_integrity_claim();
        }
        Ok(())
    }

    /// Author symbols shared by command replies and label breakpoints.
    pub fn symbols(&mut self) -> &mut Symbols {
        &mut self.staging.debug.symbols
    }

    /// Format a trace entry using `top-probe::trace` and this session's symbols.
    #[must_use]
    pub fn format_trace_entry(
        &self,
        entry: &top_host_api::TraceEntry,
    ) -> Option<alloc::string::String> {
        trace::format_entry(entry, &self.staging.debug.symbols)
    }

    /// # Errors
    /// An unknown or ambiguous name, a closed integrity gate, or exhausted IDs.
    pub fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        let (cpu, pc) = self
            .staging
            .debug
            .symbols
            .lookup(name)
            .ok_or(DebugError::InvalidTarget)?;
        let source = match cpu {
            Cpu::M68k => M68K,
            Cpu::Z80 => Z80,
            Cpu::M65sc02 => return Err(DebugError::InvalidTarget),
        };
        self.set_rule(Rule {
            source,
            selector: RuleSelector::Instruction { pc },
        })
    }

    /// # Errors
    /// Returns Refused if debugger control is gated.
    pub fn pause_handle(&mut self) -> Result<PauseHandle, DebugError> {
        self.admit_debug()?;
        Ok(self
            .staging
            .debug
            .pause
            .get_or_insert_with(PauseHandle::default)
            .clone())
    }
    fn install_rule(&mut self, mut rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        if matches!(rule.selector, RuleSelector::SourceLine { .. }) && self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let native_md = !self.is_pbc();
        let state = &mut self.staging.debug;
        if old.is_some_and(|id| !state.rules.contains_key(&id)) {
            return Err(DebugError::UnknownRule);
        }
        let id = match rule.selector {
            _ if rule.source == MD_SSP1601.source => {
                self.system.debug_svp().ok_or(DebugError::Unsupported)?;
                svp::validate(&rule)?;
                state.allocate()?
            }
            RuleSelector::Instruction { pc } => {
                let master = slot(rule.source)?;
                let max_pc = if master == MasterSlot::M68000 {
                    0xff_ffff
                } else {
                    0xffff
                };
                if pc > max_pc {
                    return Err(DebugError::InvalidTarget);
                }
                let id = state.allocate()?;
                state.exec.break_on_pc(id, master, pc);
                id
            }
            RuleSelector::SourceLine { .. } => {
                let (id, new) = source::install_rule(state, &mut rule, old)?;
                if !new {
                    return Ok(id);
                }
                id
            }
            RuleSelector::Access { .. } => state.install_access(&rule, native_md)?,
            RuleSelector::Conditional {
                trigger,
                ref options,
            } => {
                if state.conditional.full()
                    && old.is_none_or(|id| {
                        !matches!(state.rules[&id].selector, RuleSelector::Conditional { .. })
                    })
                {
                    return Err(DebugError::QueueFull);
                }
                let source = if rule.source == top_host_api::ANY_EVENT_SOURCE {
                    None
                } else {
                    Some(u16::try_from(rule.source.0).map_err(|_| DebugError::InvalidTarget)?)
                };
                let compiled = Subscription::compile(
                    source,
                    trigger,
                    options.condition.as_deref(),
                    options.action,
                    options.every,
                    options.once,
                    &state.symbols,
                )
                .map_err(|err| match err {
                    Admission::InvalidTarget => DebugError::InvalidTarget,
                    Admission::InvalidCondition { offset } => {
                        DebugError::InvalidCondition { offset }
                    }
                })?;
                let id = state.allocate()?;
                if let top_host_api::RuleTrigger::Pc(pc) = trigger {
                    state.exec.break_on_pc(id, slot(rule.source)?, pc);
                }
                if let Some(old) = old {
                    state.conditional.remove(old);
                }
                let installed = state.conditional.insert(id, compiled);
                debug_assert!(installed);
                id
            }
            RuleSelector::Field { .. } if rule.source == VDP => state.allocate()?,
            RuleSelector::Field { .. }
            | RuleSelector::ConditionalAccess { .. }
            | RuleSelector::GbaWatch(_) => {
                return Err(DebugError::Unsupported);
            }
        };
        if let Some(old) = old {
            state.remove_rule(old);
        }
        state.rules.insert(id, rule);
        self.rebuild_reset_mirror();
        Ok(id)
    }
    fn admit_debug(&self) -> Result<(), DebugError> {
        self.integrity_gate.check().map_err(|_| DebugError::Refused)
    }

    fn physical_storage(&self, space: AddressSpace) -> Result<&[u8], DebugError> {
        physical_storage(&self.system, space)
    }

    fn md_pins(&self) -> Result<&md_overlays::Pins, DebugError> {
        self.cartridge_evidence()?
            .pins(&self.system, self.staging.debug.cdl_epoch)
    }
    fn cartridge_evidence(&self) -> Result<&md_evidence::Log, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        self.staging
            .debug
            .cdl
            .as_ref()
            .map(|log| &log.physical)
            .ok_or(DebugError::Unavailable)
    }
}

fn physical_storage(system: &System<Md>, space: AddressSpace) -> Result<&[u8], DebugError> {
    if system.is_pbc() {
        return Err(DebugError::Unsupported);
    }
    Ok(match space {
        ROM => system.debug_cart_rom().ok_or(DebugError::Unavailable)?,
        WORK_RAM => system.work_ram(),
        Z80_RAM => system.sound_ram(),
        VRAM => system.debug_vdp().vram,
        // Both are big-endian: byte 2*n is the high byte of word n.
        CRAM => system.debug_vdp().cram,
        VSRAM => system.debug_vdp().vsram,
        SRAM => system.debug_cart_sram().ok_or(DebugError::Unavailable)?,
        _ => return Err(DebugError::Unsupported),
    })
}

impl top_host_api::evidence::PhysicalEvidence for DebugSession {
    fn read(&self) -> Result<top_host_api::evidence::EvidenceView<'_>, DebugError> {
        self.cartridge_evidence()?.view()
    }

    fn freeze(&self) -> Result<top_host_api::evidence::EvidenceCut<'_>, DebugError> {
        let pins = self.md_pins()?;
        let access = self
            .staging
            .debug
            .cdl_access
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        Ok(top_host_api::evidence::EvidenceCut {
            view: self.cartridge_evidence()?.view()?,
            cut: self.system.cut(),
            mapping_revision: self.system.cut().edge,
            symbol_revision: 0,
            images: &pins.images,
            origins: &pins.origins,
            access: Arc::downgrade(access),
        })
    }
}

pub(crate) fn svp_view(
    cut: Time,
    chip: Option<top_core::SvpInspection<'_>>,
) -> Result<top_host_api::MdSvp<'_>, DebugError> {
    let chip = chip.ok_or(DebugError::Unsupported)?;
    let s = chip.registers;
    Ok(top_host_api::MdSvp {
        cut,
        registers: top_host_api::MdSvpRegisters {
            instruction_pc: chip.instruction_pc,
            pc: s.pc,
            x: s.x,
            y: s.y,
            a: s.a,
            p: chip.product,
            st: s.st,
            pointers: s.pointers,
            stack: s.stack,
            depth: s.depth,
            pipeline: chip.pipeline,
            opcode: chip.opcode,
            reads: chip.reads,
            writes: chip.writes,
            pmc_phase: chip.pmc_phase,
            pmc_address: chip.pmc_address,
            pmc_mode: chip.pmc_mode,
            displacement: chip.displacement,
            xst: chip.xst,
            status: chip.status,
            halted: chip.halted,
            inputs: chip.inputs,
            pending: chip.pending,
        },
        data: chip.data,
        iram: chip.iram,
        dram: chip.dram,
        irom: chip.irom,
        cart: chip.cart,
    })
}

pub(crate) fn save_window(save: top_core::cartridge::ParallelSave) -> top_host_api::MdSaveWindow {
    top_host_api::MdSaveWindow {
        start: save.start,
        end_inclusive: save.end,
        stride: if save.lane == top_core::cartridge::Lane::Both {
            1
        } else {
            2
        },
    }
}

// The expansion probes expose the same base VDP storage as native MD.
pub(crate) fn vdp_store_len(id: top_host_api::evidence::StoreId) -> Option<u64> {
    Some(match AddressSpace(u32::from(id.0)) {
        VRAM => writers::VRAM_BYTES,
        CRAM => writers::CRAM_BYTES,
        VSRAM => writers::VSRAM_BYTES,
        _ => return None,
    } as u64)
}

pub(crate) fn svp_store_len(
    svp: &top_host_api::MdSvp<'_>,
    id: top_host_api::evidence::StoreId,
) -> Option<u64> {
    use top_probe::mlb::md;
    Some(match id {
        md::IRAM => svp.iram.len(),
        md::IROM => svp.irom?.len(),
        md::RAM0 | md::RAM1 => svp.data.len() / 2,
        md::DRAM => svp.dram.len(),
        _ => return None,
    } as u64)
}

impl top_host_api::MdProbeExt for DebugSession {
    fn md_set_transfer_chains(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let cut = self.cut();
        let debug = &mut self.staging.debug;
        if enabled {
            debug
                .dma_fifo
                .get_or_insert_with(|| dma_fifo::DmaFifoLog::new(false));
            debug.chains.start(cut, false);
            return Ok(());
        }
        debug.chains.stop();
        let idle = |log: &dma_fifo::DmaFifoLog| !log.view_enabled() && log.provenance.is_none();
        if debug.writers.is_none() && debug.dma_fifo.as_ref().is_some_and(idle) {
            debug.dma_fifo = None;
        }
        Ok(())
    }

    fn md_transfer_chains(
        &self,
        query: &top_host_api::MdChainQuery,
    ) -> Result<top_host_api::MdTransferChains, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        self.staging.debug.chains.view(self.cut(), query)
    }

    fn md_overlays(&self) -> Result<top_host_api::MdOverlays, DebugError> {
        Ok(self.md_pins()?.overlays.clone())
    }

    fn md_symbol_scope(
        &self,
        source: SourceId,
        pc: u32,
    ) -> Result<top_host_api::evidence::LocationScope, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        crate::debug::md_symbols::scope(
            self,
            top_probe::md::Board {
                cd: false,
                mars: false,
            },
            source,
            pc,
            |master, at| self.system.debug_symbol_byte(master, at),
        )
    }

    fn md_segments(&self, source: SourceId) -> Result<top_host_api::MdSegments, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        crate::debug::md_segments::map(
            self,
            top_probe::md::Board {
                cd: false,
                mars: false,
            },
            source,
            self.system.cartridge_board().ok().map(|board| board.mapper),
            |master, at| self.system.debug_symbol_byte(master, at),
        )
    }

    fn md_trace_byte(&self, seq: u64) -> Option<top_host_api::MdTraceByte> {
        self.admit_debug().ok()?;
        self.staging.debug.trace.as_ref()?.ring.md_byte(
            seq,
            top_probe::md::Board {
                cd: false,
                mars: false,
            },
        )
    }

    fn md_start_edges(&mut self, config: top_host_api::CdlConfig) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        if !config.cpus.is_valid_for(self.trace_cpus()) {
            return Err(DebugError::InvalidTarget);
        }
        let state = &mut self.staging.debug;
        let epoch = state
            .cdl_epoch
            .checked_add(1)
            .ok_or(DebugError::QueueFull)?;
        state.cdl = Some(cdl::CdlLog::new(&self.system, config, epoch, true)?);
        state.cdl_epoch = epoch;
        state.cdl_access = Some(Arc::new(()));
        Ok(())
    }

    fn md_edge_cut(&self) -> Result<top_host_api::MdEdgeCut<'_>, DebugError> {
        self.admit_debug()?;
        let state = &self.staging.debug;
        let log = state.cdl.as_ref().ok_or(DebugError::Unsupported)?;
        let access = state.cdl_access.as_ref().ok_or(DebugError::Unavailable)?;
        if self.system.debug_svp().is_some() {
            let mut cut = log.physical.freeze_svp(
                &self.md_svp()?,
                access,
                &state.symbols,
                self.md_pins()?,
            )?;
            if let Some(edges) = &log.edges {
                edges.extend_svp(&mut cut)?;
            }
            return Ok(cut);
        }
        let edges = log.edges.as_ref().ok_or(DebugError::Unsupported)?;
        edges.freeze(
            &self.system,
            log.physical.view()?,
            access,
            &state.symbols,
            self.md_pins()?,
        )
    }

    fn md_store_len(&self, id: top_host_api::evidence::StoreId) -> Option<u64> {
        if (2..=8).contains(&id.0) {
            return self.memory_len(AddressSpace(u32::from(id.0)));
        }
        svp_store_len(&self.md_svp().ok()?, id)
    }

    fn md_save_window(&self) -> Option<top_host_api::MdSaveWindow> {
        self.admit_debug().ok()?;
        match self.system.cartridge_board().ok()?.save {
            top_core::cartridge::Save::Parallel(save) => Some(save_window(save)),
            _ => None,
        }
    }

    fn md_cdl_cut(&self) -> Result<top_host_api::MdCdlCut<'_>, DebugError> {
        let cartridge = self.cartridge_evidence()?.view()?;
        let debug = &self.staging.debug;
        let log = debug.cdl.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(top_host_api::MdCdlCut {
            since: log.since,
            cartridge_discontinuities: log.cartridge_discontinuities,
            cut: self.cut(),
            cartridge,
            planes: log.planes(),
            access: Arc::downgrade(debug.cdl_access.as_ref().ok_or(DebugError::Unavailable)?),
        })
    }

    fn md_dma_provenance(&self) -> Result<top_host_api::MdDmaProvenance, DebugError> {
        self.dma_history()
    }

    fn md_detect_compression(&self) -> Result<top_host_api::MdCompressionReport, DebugError> {
        let cut = self.md_edge_cut()?;
        let history = match self.md_dma_provenance() {
            Ok(dma) => Some((
                dma,
                top_host_api::provenance::TransferProvenance::view(self)?,
            )),
            Err(DebugError::Unavailable) => None,
            Err(error) => return Err(error),
        };
        Ok(top_probe::analyze::md_compression::detect(
            &cut,
            md_evidence::MAIN,
            history.as_ref(),
        ))
    }

    fn md_svp(&self) -> Result<top_host_api::MdSvp<'_>, DebugError> {
        self.admit_debug()?;
        svp_view(self.cut(), self.system.debug_svp())
    }

    fn md_sound_ram(&self) -> Result<(Time, &[u8]), DebugError> {
        self.admit_debug()?;
        Ok((self.cut(), self.physical_storage(Z80_RAM)?))
    }

    fn md_cartridge_cdl(
        &self,
        store: top_host_api::evidence::StoreId,
        producer: Option<top_host_api::evidence::ProducerId>,
        offset: u64,
        out: &mut [top_host_api::CdlFlags],
    ) -> Result<(), DebugError> {
        self.cartridge_evidence()?
            .sparse
            .read(store, producer, offset, out)
    }

    fn md_raster_line(&self) -> Option<u16> {
        // The Power Base Converter raster is a different machine's.
        let [_, line] = Probe::vdp(self).filter(|_| !self.is_pbc())?.raster;
        Some(line)
    }

    fn md_read_watch_note(&self, _: SourceId) -> Option<&'static str> {
        None
    }
}

impl Probe for DebugSession {
    fn transfer_provenance(&self) -> Option<&dyn top_host_api::provenance::TransferProvenance> {
        (!self.is_pbc()).then_some(self)
    }

    fn transfer_provenance_mut(
        &mut self,
    ) -> Option<&mut dyn top_host_api::provenance::TransferProvenance> {
        (!self.is_pbc()).then_some(self)
    }

    fn physical_evidence(&self) -> Option<&dyn top_host_api::evidence::PhysicalEvidence> {
        (!self.is_pbc()).then_some(self)
    }

    fn md_ext(&self) -> Option<&dyn top_host_api::MdProbeExt> {
        Some(self)
    }

    fn md_ext_mut(&mut self) -> Option<&mut dyn top_host_api::MdProbeExt> {
        Some(self)
    }

    fn register_flags(&self, master: SourceId, register: &str) -> &'static [RegisterFlag] {
        register_flags(master, register)
    }

    fn md_audio_view(&self) -> Result<top_host_api::MdAudioDebug, DebugError> {
        audio::view(self)
    }

    fn kdebug_console(&self) -> Option<top_host_api::ConsoleView> {
        self.admit_debug().ok()?;
        (!self.is_pbc()).then(|| {
            self.staging
                .debug
                .console
                .as_ref()
                .map_or_else(Default::default, kdebug::Console::view)
        })
    }

    fn set_kdebug_console(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let console = &mut self.staging.debug.console;
        if enabled {
            console.get_or_insert_with(Default::default);
        } else {
            *console = None;
        }
        Ok(())
    }

    fn clear_kdebug_console(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.staging
            .debug
            .console
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .clear();
        Ok(())
    }

    fn call_history(&self, master: SourceId) -> Option<top_host_api::CallHistory> {
        self.admit_debug().ok()?;
        let master = slot(master).ok()?;
        if self.is_pbc() {
            return None;
        }
        let debug = &self.staging.debug;
        if debug.observed_until != Some(self.cut()) {
            return Some(top_host_api::CallHistory::default());
        }
        let journal = debug.exec.obs.stack(master);
        Some(top_host_api::CallHistory {
            events: journal
                .events
                .iter()
                .copied()
                .filter(|(b, _)| b.at <= self.cut().edge)
                .collect(),
            approximate: journal
                .approximate_since
                .is_some_and(|at| at <= self.cut().edge),
        })
    }

    fn ram_write_watch(&self, master: SourceId) -> Option<(core::ops::RangeInclusive<u64>, u8)> {
        ram_watch(master).map(|(_, addresses, lanes)| (addresses, lanes))
    }

    fn palette_pixels(&self) -> Option<&top_host_api::PalettePixels> {
        self.admit_debug().ok()?;
        self.palette.as_ref()?.latest.as_deref()
    }
    fn vdp_palette_locks(&self) -> [Option<u16>; 64] {
        self.staging.debug.palette_locks
    }

    fn vdp(&self) -> Option<top_host_api::VdpDebug<'_>> {
        self.admit_debug().ok()?;
        let v = self.system.debug_vdp();
        Some(top_host_api::VdpDebug {
            vram: v.vram,
            cram: v.cram,
            vsram: v.vsram,
            registers: v.registers,
            sat_cache: v.sat_cache,
            raster: v.raster,
            sprite_line: v.sprite_line,
            sprite_selected: v.sprite_selected,
            sprite_masked: v.sprite_masked,
            sprite_flags: v.sprite_flags,
        })
    }

    fn cpus(&self) -> &[DebugCpu] {
        const CPUS: [DebugCpu; 3] = [
            DebugCpu {
                source: M68K,
                name: "68000",
                address_digits: 6,
                space: M68K_SPACE,
                ram_start: 0x00ff_0000,
            },
            DebugCpu {
                source: Z80,
                name: "Z80",
                address_digits: 4,
                space: Z80_SPACE,
                ram_start: 0,
            },
            MD_SSP1601,
        ];
        if self.admit_debug().is_ok() && self.system.debug_svp().is_some() {
            &CPUS
        } else {
            &CPUS[..2]
        }
    }
    fn symbol_at(&self, master: SourceId, pc: u32, bank: Option<u16>) -> Option<(String, u32)> {
        self.admit_debug().ok()?;
        if self.is_pbc() || bank.is_some() {
            return None;
        }
        let cpu = match master {
            M68K => Cpu::M68k,
            Z80 => Cpu::Z80,
            _ => return None,
        };
        self.staging
            .debug
            .symbols
            .resolve(cpu, pc)
            .map(|(name, offset)| (name.into(), offset))
    }

    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        Self::break_at_label(self, name)
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.staging
            .debug
            .rules
            .iter()
            .map(|(id, r)| (*id, r.clone()))
            .collect()
    }
    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit_debug()?;
        if master == MD_SSP1601.source {
            return svp::location(&self.md_svp()?);
        }
        let source = slot(master)?;
        let pc = self
            .system
            .debug_location(source)
            .ok_or(DebugError::Unavailable)?;
        Ok(self.staging.debug.location(
            &self.system,
            if master == M68K { Cpu::M68k } else { Cpu::Z80 },
            source,
            pc,
        ))
    }
    fn listing(
        &self,
        master: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_debug()?;
        if master == MD_SSP1601.source {
            return svp::listing(&self.md_svp()?, pc, rows);
        }
        let source = slot(master)?;
        let (cpu, mask) = if master == M68K {
            (Cpu::M68k, 0x00ff_ffff)
        } else {
            (Cpu::Z80, 0xffff)
        };
        let symbols = &self.staging.debug.symbols;
        let label = |pc| {
            symbols
                .resolve(cpu, pc)
                .map(|(name, off)| (name.into(), off))
        };
        let mut lines = Vec::new();
        for _ in 0..rows {
            let location = self.staging.debug.location(&self.system, cpu, source, pc);
            // Every 68000 word decodes, an unassigned one as `DC.W`, and so
            // does every Z80 opcode. A failure means the storage ended, or
            // a Z80 prefix train that never reaches an opcode.
            let Some(row) = listing::decode(cpu, pc, &location.bytes) else {
                break;
            };
            let (text, target) = (row.instruction, row.relative_target.and_then(label));
            let bytes = location.bytes;
            pc = location.pc;
            let next = pc.wrapping_add(u32::try_from(bytes.len()).unwrap()) & mask;
            lines.push(ListingLine {
                pc,
                bytes,
                label: location.label,
                text,
                target,
            });
            pc = next;
        }
        Ok(lines)
    }
    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<top_host_api::SourceView> {
        self.admit_debug().ok()?;
        if self.is_pbc() {
            return None;
        }
        source::view(self, master, pc, interleaved)
    }
    fn rule_status(&self, id: RuleId) -> Option<top_host_api::RuleStatus> {
        self.staging.debug.conditional.status(id)
    }
    fn rule_hits(&self) -> Vec<top_host_api::RuleHit> {
        self.staging.debug.conditional.hits()
    }
    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.staging.debug.armed()
            || !self.staging.debug.freezes.is_empty()
            || self.staging.debug.palette_locks.iter().any(Option::is_some)
    }

    fn field(&self) -> Option<Field<'_>> {
        self.admit_debug().ok()?;
        self.capture.field()
    }
    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(VDP, "VDP"), (M68K, "68000"), (Z80, "Z80")]
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        if self.is_pbc() {
            &SPACES[..2]
        } else if self.system.debug_cart_sram().is_none() {
            &SPACES[..SPACES.len() - 1]
        } else {
            SPACES
        }
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.admit_debug().ok()?;
        Some(self.physical_storage(space).ok()?.len() as u64)
    }
    fn editable_spaces(&self) -> Vec<AddressSpace> {
        if self.is_pbc() {
            return Vec::new();
        }
        [WORK_RAM, Z80_RAM, VRAM, CRAM, VSRAM, SRAM]
            .into_iter()
            .filter(|&space| self.memory_len(space).is_some())
            .collect()
    }
    fn memory_search_start(
        &mut self,
        request: top_host_api::MemorySearchRequest,
    ) -> Result<top_host_api::MemorySearchSummary, DebugError> {
        self.memory_search_start_inner(request)
    }
    fn memory_search_refine(
        &mut self,
        refinement: top_host_api::MemorySearchRefinement,
    ) -> Result<top_host_api::MemorySearchSummary, DebugError> {
        self.memory_search_refine_inner(refinement)
    }
    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<top_host_api::MemorySearchPage, DebugError> {
        self.memory_search_page_inner(offset, limit)
    }
    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.memory_search_clear_inner()
    }
    fn freeze_memory_search_result(
        &mut self,
        revision: &top_host_api::MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.freeze_memory_search_result_inner(revision, address)
    }
    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        self.admit_debug()?;
        let (cpu, prefix, end) = match space {
            M68K_SPACE if !self.is_pbc() => (Cpu::M68k, "m68k", 0xff_ffff),
            Z80_SPACE if !self.is_pbc() => (Cpu::Z80, "z80", 0xffff),
            _ => return Err(DebugError::Unsupported),
        };
        let text = text.trim();
        let symbols = &self.staging.debug.symbols;
        let name = if text.contains(':') {
            text.into()
        } else {
            alloc::format!("{prefix}:{text}")
        };
        if let Some((owner, address)) = symbols.lookup(&name) {
            return (owner == cpu)
                .then_some(u64::from(address))
                .ok_or(DebugError::InvalidTarget);
        }
        let expression =
            Expression::compile_for(text, Selector::Cpu(cpu), Some(symbols)).map_err(|error| {
                DebugError::InvalidCondition {
                    offset: error.offset,
                }
            })?;
        let address = expression
            .evaluate(&Context::Stop {
                system: &self.system,
                cpu,
            })
            .map_err(|_| DebugError::Unavailable)?;
        u64::try_from(address)
            .ok()
            .filter(|&address| address <= end)
            .ok_or(DebugError::InvalidTarget)
    }
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_rule(rule, None)
    }
    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_rule(rule, Some(id))
    }
    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_debug()?;
        let state = &mut self.staging.debug;
        if state.step.is_some_and(|(step, _)| step == id) {
            state.cancel_step();
        } else if state.remove_rule(id) {
            self.rebuild_reset_mirror();
        } else {
            return Err(DebugError::UnknownRule);
        }
        Ok(())
    }
    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        use top_probe::stack::Goal;
        self.admit_debug()?;
        let cut = self.cut();
        let master = match unit {
            svp::STEP => {
                self.md_svp()?;
                None
            }
            StepUnit::Instruction { master } => Some(slot(master)?),
            StepUnit::Field => None,
            StepUnit::Line
            | StepUnit::Beam(_)
            | StepUnit::Source { .. }
            | StepUnit::MariaZone
            | StepUnit::MariaDli
            | StepUnit::BranchAndDelaySlot { .. } => {
                return Err(DebugError::Unsupported);
            }
            _ if self.is_pbc() => return Err(DebugError::Unsupported),
            StepUnit::Over { master } | StepUnit::Out { master } => Some(slot(master)?),
            StepUnit::RunTo { master, pc } => {
                let cpu = slot(master)?;
                if pc > if master == M68K { 0xff_ffff } else { 0xffff } {
                    return Err(DebugError::InvalidTarget);
                }
                Some(cpu)
            }
        };
        let state = &mut self.staging.debug;
        let id = state.allocate()?;
        state.cancel_step();
        state.observe_from(&self.system);
        if let Some(master) = master {
            if let StepUnit::RunTo { pc, .. } = unit {
                state.exec.break_on_pc(id, master, pc);
                state.remaining = STEP_FIELDS;
            } else {
                state.exec.step_instruction(id, master);
                let goal = match unit {
                    StepUnit::Over { .. } => Goal::Over,
                    StepUnit::Out { .. } => Goal::Out(stack_level(&self.system, master)),
                    _ => Goal::Instruction,
                };
                if !matches!(goal, Goal::Instruction) {
                    state.remaining = STEP_FIELDS;
                    state.exec.obs.set_goal(master, goal, cut.edge);
                }
            }
        }
        state.step = Some((id, unit));
        Ok(id)
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_debug()?;
        // The session is between runs, so this is the cut a request made
        // through a handle asked for. Left set, it would stop the next
        // continue before it moved (frontend plan 8.1, Q52).
        self.staging.debug.cancel_navigation();
        self.staging.debug.take_pause();
        self.staging.debug.take_field_pause();
        Ok(self.cut())
    }
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_debug()?;
        let master = match space {
            M68K_SPACE => MasterSlot::M68000,
            Z80_SPACE => MasterSlot::Z80,
            _ => {
                let bytes = self.physical_storage(space)?;
                let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                let end = start
                    .checked_add(out.len())
                    .ok_or(DebugError::InvalidTarget)?;
                out.copy_from_slice(bytes.get(start..end).ok_or(DebugError::Unavailable)?);
                return Ok(());
            }
        };
        let address = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let bytes: Option<Vec<_>> = (0..out.len())
            .map(|i| {
                self.system
                    .debug_byte(master, address.checked_add(u32::try_from(i).ok()?)?)
            })
            .collect();
        out.copy_from_slice(&bytes.ok_or(DebugError::Unavailable)?);
        Ok(())
    }
    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_debug()?;
        match master {
            _ if master == MD_SSP1601.source => Ok(svp::registers(&self.md_svp()?)),
            M68K => Ok(m68k_registers(
                self.system.main_registers(),
                self.system
                    .debug_location(MasterSlot::M68000)
                    .map(|_| self.system.main_debug_pc()),
            )),
            Z80 => Ok(z80_registers(self.system.sound_registers())),
            _ => Err(DebugError::Unsupported),
        }
    }
    fn last_writer_tracking(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        (!self.is_pbc()).then(|| self.staging.debug.tracking_writers())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let cut = self.cut();
        if enabled {
            self.staging
                .debug
                .writers
                .get_or_insert_with(|| Writers::new(cut));
            // VDP attribution rides the DMA/FIFO shadow (M4-1).
            self.staging
                .debug
                .dma_fifo
                .get_or_insert_with(|| dma_fifo::DmaFifoLog::new(false));
        } else {
            self.staging.debug.writers = None;
            if self
                .staging
                .debug
                .dma_fifo
                .as_ref()
                .is_none_or(|log| !log.view_enabled() && log.provenance.is_none())
                && !self.staging.debug.chains.running()
            {
                self.staging.debug.dma_fifo = None;
            }
        }
        Ok(())
    }

    fn dma_fifo_tracking(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        (!self.is_pbc()).then(|| {
            self.staging
                .debug
                .dma_fifo
                .as_ref()
                .is_some_and(dma_fifo::DmaFifoLog::view_enabled)
        })
    }

    fn set_dma_fifo_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let debug = &mut self.staging.debug;
        if enabled {
            debug.dma_fifo_epoch = debug.dma_fifo_epoch.wrapping_add(1);
            let epoch = debug.dma_fifo_epoch;
            debug
                .dma_fifo
                .get_or_insert_with(|| dma_fifo::DmaFifoLog::new(true));
            if let Some(log) = &mut debug.dma_fifo {
                log.set_view_enabled(true);
                log.clear(epoch);
            }
        } else if let Some(log) = &mut debug.dma_fifo {
            debug.dma_fifo_epoch = debug.dma_fifo_epoch.wrapping_add(1);
            log.set_view_enabled(false);
            log.clear(debug.dma_fifo_epoch);
            if debug.writers.is_none() && log.provenance.is_none() && !debug.chains.running() {
                debug.dma_fifo = None;
            }
        }
        Ok(())
    }

    fn dma_fifo_view(&self) -> Result<top_host_api::DmaFifoView, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let log = self
            .staging
            .debug
            .dma_fifo
            .as_ref()
            .filter(|log| log.view_enabled())
            .ok_or(DebugError::Unavailable)?;
        Ok(log.view(
            self.cut(),
            &self.system.debug_fifo_view(),
            self.staging.debug.observed_until == Some(self.cut()),
        ))
    }

    fn clear_dma_fifo_history(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let debug = &mut self.staging.debug;
        let log = debug
            .dma_fifo
            .as_mut()
            .filter(|log| log.view_enabled())
            .ok_or(DebugError::Unavailable)?;
        debug.dma_fifo_epoch = debug.dma_fifo_epoch.wrapping_add(1);
        let epoch = debug.dma_fifo_epoch;
        log.clear(epoch);
        Ok(())
    }

    fn bus_irq_telemetry(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        (!self.is_pbc()).then_some(self.staging.debug.bus_irq.is_some())
    }

    fn set_bus_irq_telemetry(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let debug = &mut self.staging.debug;
        if enabled {
            debug.bus_irq_epoch = debug.bus_irq_epoch.wrapping_add(1);
            let epoch = debug.bus_irq_epoch;
            debug.bus_irq.get_or_insert_with(bus_irq::BusIrqLog::new);
            if let Some(log) = &mut debug.bus_irq {
                log.clear(epoch);
            }
        } else if debug.bus_irq.take().is_some() {
            debug.bus_irq_epoch = debug.bus_irq_epoch.wrapping_add(1);
        }
        Ok(())
    }

    fn bus_irq_view(&self) -> Result<top_host_api::BusIrqView, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let log = self
            .staging
            .debug
            .bus_irq
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        let mut view = log.view();
        if self.staging.debug.observed_until != Some(self.cut()) {
            view.snapshot = top_host_api::BusIrqSnapshot::default();
        }
        Ok(view)
    }

    fn clear_bus_irq_history(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let debug = &mut self.staging.debug;
        let log = debug.bus_irq.as_mut().ok_or(DebugError::Unavailable)?;
        debug.bus_irq_epoch = debug.bus_irq_epoch.wrapping_add(1);
        let epoch = debug.bus_irq_epoch;
        log.clear(epoch);
        Ok(())
    }

    fn vdp_raster_tracking(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        (!self.is_pbc()).then_some(self.staging.debug.vdp_raster_active())
    }

    fn set_vdp_raster_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let debug = &mut self.staging.debug;
        if enabled != debug.vdp_raster_active() {
            debug.vdp_raster_epoch = debug.vdp_raster_epoch.wrapping_add(1);
            debug.vdp_raster = enabled.then(|| vdp_raster::Log::new(debug.vdp_raster_epoch));
        }
        Ok(())
    }

    fn vdp_raster_view(&self) -> Result<top_host_api::VdpRasterView, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let log = self
            .staging
            .debug
            .vdp_raster
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        Ok(log.view(self.cut()))
    }

    fn clear_vdp_raster_history(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let debug = &mut self.staging.debug;
        let log = debug.vdp_raster.as_mut().ok_or(DebugError::Unavailable)?;
        debug.vdp_raster_epoch = debug.vdp_raster_epoch.wrapping_add(1);
        *log = vdp_raster::Log::new(debug.vdp_raster_epoch);
        Ok(())
    }

    fn md_profiler_enabled(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        (!self.is_pbc()).then_some(self.staging.debug.profiler.is_some())
    }

    fn set_md_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let cut = self.cut();
        let debug = &mut self.staging.debug;
        if enabled != debug.profiler.is_some() {
            debug.profiler_epoch = debug.profiler_epoch.wrapping_add(1);
            debug.profiler = enabled.then(|| {
                let mut log = profiler::Log::new(debug.profiler_epoch);
                log.sync(cut, self.system.debug_epoch());
                Box::new(log)
            });
        }
        Ok(())
    }

    fn md_profiler_view(&self) -> Result<top_host_api::MdProfilerView, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let debug = &self.staging.debug;
        let log = debug.profiler.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(log.view(&debug.symbols))
    }

    fn clear_md_profiler(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let cut = self.cut();
        let debug = &mut self.staging.debug;
        let log = debug
            .profiler
            .as_deref_mut()
            .ok_or(DebugError::Unavailable)?;
        debug.profiler_epoch = debug.profiler_epoch.wrapping_add(1);
        *log = profiler::Log::new(debug.profiler_epoch);
        log.sync(cut, self.system.debug_epoch());
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        self.last_writer_tracking()?;
        let master = match space {
            M68K_SPACE => MasterSlot::M68000,
            Z80_SPACE => MasterSlot::Z80,
            WORK_RAM | Z80_RAM | VRAM | CRAM | VSRAM => {
                return (address < self.memory_len(space)?).then_some((space, address));
            }
            _ => return None,
        };
        let (ram, offset) = self
            .system
            .debug_ram_offset(master, u32::try_from(address).ok()?)?;
        Some((
            match ram {
                top_core::MdRam::Work => WORK_RAM,
                top_core::MdRam::Sound => Z80_RAM,
            },
            u64::from(offset),
        ))
    }

    fn last_writer(&self, storage: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() || !matches!(storage, WORK_RAM | Z80_RAM | VRAM | CRAM | VSRAM) {
            return Err(DebugError::Unsupported);
        }
        let writers = self
            .staging
            .debug
            .writers
            .as_ref()
            .ok_or(DebugError::Unavailable);
        match storage {
            VRAM | CRAM | VSRAM => {
                let (space, len) = match storage {
                    VRAM => (top_core::VdpSpace::Vram, 0x1_0000),
                    CRAM => (top_core::VdpSpace::Cram, 0x80),
                    _ => (top_core::VdpSpace::Vsram, 0x50),
                };
                if offset >= len {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(writers?
                    .last_writer_vdp(space, u32::try_from(offset).expect("physical VDP offset")))
            }
            WORK_RAM | Z80_RAM => {
                let (ram, len) = if storage == WORK_RAM {
                    (top_core::MdRam::Work, 0x1_0000)
                } else {
                    (top_core::MdRam::Sound, 0x2000)
                };
                if offset >= len {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(writers?.last_writer(ram, u16::try_from(offset).expect("physical RAM offset")))
            }
            _ => unreachable!("guarded above"),
        }
    }
    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.gdb_write_inner(space, address, lanes, value, at)
    }
    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.gdb_write_bytes_inner(space, address, bytes, at)
    }
    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.edit_memory_inner(
            space,
            address,
            bytes,
            top_host_api::MutationOrigin::UserEdit,
        )
    }
    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_redo_inner(true)
    }
    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_redo_inner(false)
    }
    fn mutation_transcript(&self) -> Option<top_host_api::TranscriptView> {
        Some(
            self.staging
                .debug
                .mutations
                .view(self.cut(), self.system.debug_epoch()),
        )
    }
    fn poke_registers(&mut self, pokes: &[top_host_api::RegisterPoke]) -> Result<(), DebugError> {
        self.poke_registers_inner(pokes)
    }
    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.add_freeze_inner(space, address, len)
    }
    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.remove_freeze_inner(id)
    }
    fn freezes(&self) -> Vec<top_host_api::FreezeEntry> {
        self.staging.debug.freezes.clone()
    }
    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.clear_freezes_inner()
    }
    fn trace_cpus(&self) -> top_host_api::TraceCpuMask {
        // Agree with `set_trace_logging`: a refused session offers nothing to trace.
        if self.is_pbc() || self.admit_debug().is_err() {
            top_host_api::TraceCpuMask::NONE
        } else {
            svp::supported(
                top_host_api::TraceCpuMask::BOTH,
                self.system.debug_svp().is_some(),
            )
        }
    }

    fn trace_cpu_choices(&self) -> Vec<(top_host_api::TraceCpuMask, &'static str)> {
        let supported = self.trace_cpus();
        [
            (top_host_api::TraceCpuMask::M68K, "68000"),
            (top_host_api::TraceCpuMask::Z80, "Z80"),
            (top_host_api::MD_SSP1601_TRACE, MD_SSP1601.name),
        ]
        .into_iter()
        .filter(|(mask, _)| supported.contains(*mask))
        .collect()
    }

    fn disassemble_trace(&self, entry: &top_host_api::TraceEntry) -> Option<alloc::string::String> {
        svp::decode(entry)
    }

    fn trace_config(&self) -> Option<top_host_api::TraceConfig> {
        self.admit_debug().ok()?;
        if self.is_pbc() {
            return None;
        }
        self.staging
            .debug
            .trace
            .as_ref()
            .map(trace::TraceLog::config)
    }
    fn set_trace_logging(
        &mut self,
        config: Option<top_host_api::TraceConfig>,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let supported = self.trace_cpus();
        let state = &mut self.staging.debug;
        match config {
            None => {
                if let Some(old) = state.trace.take() {
                    state.trace_next_seq = old.next_seq();
                    state.trace_epoch = state.trace_epoch.wrapping_add(1);
                }
                Ok(())
            }
            Some(cfg) => {
                if !cfg.is_valid_for(supported) {
                    return Err(DebugError::InvalidTarget);
                }
                if let Some(existing) = &mut state.trace {
                    let next_epoch = state.trace_epoch.wrapping_add(1);
                    if existing.reconfigure(cfg, next_epoch) {
                        state.trace_epoch = next_epoch;
                    }
                } else {
                    state.trace = Some(trace::TraceLog::new(
                        cfg,
                        state.trace_epoch,
                        state.trace_next_seq,
                    ));
                }
                Ok(())
            }
        }
    }
    fn trace_log(&self) -> Result<top_host_api::TraceLogView, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        if let Some(ring) = self
            .staging
            .debug
            .trace
            .as_ref()
            .map(|log| &log.ring)
            .filter(|ring| !ring.entries.is_empty())
        {
            if let Ok(pins) = self.md_pins() {
                let view = top_host_api::evidence::PhysicalEvidence::read(self)?;
                ring.bind_md(pins, view, |t| t);
            }
        }
        Ok(self.staging.debug.trace.as_ref().map_or_else(
            || top_host_api::TraceLogView {
                contexts: top_host_api::evidence::ContextDictionary::default(),
                config: None,
                entries: Vec::new(),
                total_recorded: 0,
                dropped: 0,
                epoch: self.staging.debug.trace_epoch,
            },
            trace::TraceLog::view,
        ))
    }
    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let state = &mut self.staging.debug;
        let log = state.trace.as_mut().ok_or(DebugError::Unavailable)?;
        state.trace_epoch = state.trace_epoch.wrapping_add(1);
        log.clear(state.trace_epoch);
        Ok(())
    }
    fn cdl_config(&self) -> Option<top_host_api::CdlConfig> {
        self.admit_debug().ok()?;
        if self.is_pbc() {
            return None;
        }
        self.staging.debug.cdl.as_ref().map(cdl::CdlLog::config)
    }
    fn set_cdl_logging(
        &mut self,
        config: Option<top_host_api::CdlConfig>,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let supported = self.trace_cpus();
        let system = &self.system;
        let state = &mut self.staging.debug;
        match config {
            None => {
                if state.cdl.take().is_some() {
                    state.cdl_epoch = state.cdl_epoch.wrapping_add(1);
                }
                Ok(())
            }
            Some(cfg) => {
                if !cfg.cpus.is_valid_for(supported) {
                    return Err(DebugError::InvalidTarget);
                }
                if state.cdl.as_ref().is_some_and(|log| log.edges.is_some()) {
                    let epoch = state.cdl_epoch.wrapping_add(1);
                    state.cdl = Some(cdl::CdlLog::new(system, cfg, epoch, false)?);
                    state.cdl_epoch = epoch;
                } else if let Some(existing) = &mut state.cdl {
                    let next_epoch = state.cdl_epoch.wrapping_add(1);
                    if !existing.reconfigure(cfg, next_epoch) {
                        return Ok(());
                    }
                    existing.since = system.cut().edge;
                    state.cdl_epoch = next_epoch;
                } else {
                    state.cdl = Some(cdl::CdlLog::new(system, cfg, state.cdl_epoch, false)?);
                }
                state.cdl_access = Some(Arc::new(()));
                Ok(())
            }
        }
    }
    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<top_host_api::CdlFlags>, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let log = self
            .staging
            .debug
            .cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        log.read(space, offset, len)
    }
    fn cdl_summary(&self) -> Result<top_host_api::CdlSummary, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        Ok(self.staging.debug.cdl.as_ref().map_or_else(
            || top_host_api::CdlSummary {
                config: None,
                epoch: self.staging.debug.cdl_epoch,
                ram_code_writes: 0,
                spaces: Vec::new(),
            },
            cdl::CdlLog::summary,
        ))
    }
    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let state = &mut self.staging.debug;
        let log = state.cdl.as_mut().ok_or(DebugError::Unavailable)?;
        state.cdl_epoch = state.cdl_epoch.wrapping_add(1);
        log.clear(state.cdl_epoch);
        state.cdl_access = Some(Arc::new(()));
        log.since = self.system.cut().edge;
        Ok(())
    }
}

pub(crate) mod sms;
mod sms_faults;

const M68K_SR: &[RegisterFlag] = &[
    flag("T", 15),
    flag("S", 13),
    flag("I2", 10),
    flag("I1", 9),
    flag("I0", 8),
    flag("X", 4),
    flag("N", 3),
    flag("Z", 2),
    flag("V", 1),
    flag("C", 0),
];
/// Y and X are the undocumented copies of bits 5 and 3.
const Z80_F: &[RegisterFlag] = &[
    flag("S", 7),
    flag("Z", 6),
    flag("Y", 5),
    flag("H", 4),
    flag("X", 3),
    flag("P/V", 2),
    flag("N", 1),
    flag("C", 0),
];

const fn flag(name: &'static str, bit: u8) -> RegisterFlag {
    RegisterFlag { name, bit }
}

/// The named bits of SR and F on the 68000s and the Z80 of this family.
pub(crate) fn register_flags(master: SourceId, register: &str) -> &'static [RegisterFlag] {
    match (master, register) {
        (M68K | crate::SUB_68K, "SR") => M68K_SR,
        (Z80, "F") => Z80_F,
        _ => &[],
    }
}

pub(crate) fn m68k_registers(r: top_core::M68kRegisters, pc: Option<u32>) -> Vec<Register> {
    let mut regs = Vec::new();
    let mut add = |name, bits, value| regs.push(Register { name, bits, value });
    for (n, v) in ["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7"]
        .into_iter()
        .zip(r.d)
        .chain(A.into_iter().zip(r.a))
        .chain([
            ("USP", r.usp),
            ("SSP", r.ssp),
            ("A7", if r.sr & 0x2000 != 0 { r.ssp } else { r.usp }),
            ("AU", r.au),
        ])
    {
        add(n, 32, v.into());
    }
    for (n, v) in [("SR", r.sr), ("IRD", r.ird), ("IRC", r.irc)] {
        add(n, 16, v.into());
    }
    if let Some(pc) = pc {
        add("PC", 24, pc.into());
    }
    regs
}

pub(crate) fn z80_registers(r: top_core::Z80Registers) -> Vec<Register> {
    let mut regs = Vec::new();
    let mut add = |name, bits, value| regs.push(Register { name, bits, value });
    for (n, v) in [("A", r.a), ("F", r.f), ("I", r.i), ("R", r.r), ("IM", r.im)] {
        add(n, 8, v.into());
    }
    for (n, v) in [
        ("BC", r.bc),
        ("DE", r.de),
        ("HL", r.hl),
        ("IX", r.ix),
        ("IY", r.iy),
        ("PC", r.pc),
        ("SP", r.sp),
        ("WZ", r.wz),
        ("AF'", r.af_alt),
        ("BC'", r.bc_alt),
        ("DE'", r.de_alt),
        ("HL'", r.hl_alt),
    ] {
        add(n, 16, v.into());
    }
    add("IFF1", 1, r.iff1.into());
    add("IFF2", 1, r.iff2.into());
    regs
}

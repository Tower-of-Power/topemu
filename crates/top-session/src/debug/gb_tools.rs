// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color memory and mapper debugger tools (`#832`).
//!
//! Coordinates physical memory search, last-writer tracking, bounded SM83
//! instruction trace logging, per-bank CDL, per-function/per-bank profiling,
//! banked memory helpers, and the capability-gated cartridge mapper view via
//! [`CartInspect`].

use alloc::{boxed::Box, vec, vec::Vec};
use top_core::{
    System, Time,
    gb::{
        CartInspect, Gb, GbBankedAddress, GbCollectorFlags, GbDebugExt, GbExt, GbMemoryRegion,
        GbObservedEvent, MapperKind, Sm83CycleKind, Sm83CycleRole,
        cart::{CartEepromInspect, CartRtcInspect, CartSensorInspect},
    },
};
use top_host_api::{
    AddressSpace, AppliedWrite, CdlConfig, CdlFlags, CdlSpaceSummary, CdlSummary, DebugError,
    GB_SM83_MASK, GbMapperDebug, GbMapperEepromDebug, GbMapperFeaturesDebug, GbMapperMbc6Debug,
    GbMapperRtcDebug, GbMapperSensorDebug, LastWriter, MAX_TRACE_BYTES, MemorySearchPage,
    MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision, MemorySearchSummary,
    ProfileCost, ProfilerView, TraceConfig, TraceEntry, TraceLogView, TraceRegisters, WriterOrigin,
};
use top_probe::gb as probe_gb;

use super::{
    gb::{BUS, HRAM, IE, IO, OAM, SM83, SRAM, VRAM, WRAM, physical_len},
    gb_cdl::{GbCdl, bank_byte_len, has_flat_sram, resolve_cdl_offset},
    gb_profiler::{GbProfiler, profile_bank},
    memory_search::Search,
    trace::TraceBuffer,
    writers::PhysicalWriters,
};

/// Maximum `GbTimebase` ticks per chunk when DBG-5 event-driven tools are active,
/// keeping `GbSharedObserver::events` well below `MAX_OBSERVED_EVENTS` (`16_384`)
/// even in CGB double-speed mode (`4_096` M-cycles per chunk).
pub(crate) const TOOL_CHUNK_TICKS: u64 = 32_768;

const OAM_LEN: usize = 160;
const HRAM_LEN: usize = 127;
const IO_LEN: usize = 128;
const IE_LEN: usize = 1;
const EEPROM_PREVIEW_BYTES: usize = 32;

#[derive(Clone, Copy, Debug)]
struct ActiveTrace {
    seq: u64,
    banked: GbBankedAddress,
    fetched_len: u8,
    expected: Option<u8>,
}

/// Opt-in bounded SM83 instruction trace logger built on [`TraceBuffer`].
pub(crate) struct GbTrace {
    ring: TraceBuffer,
    active: Option<ActiveTrace>,
}

impl GbTrace {
    #[must_use]
    pub(crate) fn new(config: TraceConfig, epoch: u64, next_seq: u64) -> Self {
        Self {
            ring: TraceBuffer::new(config, epoch, next_seq),
            active: None,
        }
    }

    #[must_use]
    pub(crate) const fn config(&self) -> TraceConfig {
        self.ring.config()
    }

    #[must_use]
    pub(crate) const fn next_seq(&self) -> u64 {
        self.ring.next_seq()
    }

    pub(crate) fn reconfigure(&mut self, config: TraceConfig, epoch: u64) -> bool {
        let changed = self.ring.reconfigure(config, epoch);
        if changed {
            self.active = None;
        }
        changed
    }

    pub(crate) fn clear(&mut self, epoch: u64) {
        self.ring.clear(epoch);
        self.active = None;
    }

    #[must_use]
    pub(crate) fn view(&self) -> TraceLogView {
        self.ring.view()
    }

    fn entry_mut(&mut self, seq: u64) -> Option<&mut TraceEntry> {
        let oldest = self.ring.entries.front()?.seq;
        let index = usize::try_from(seq.checked_sub(oldest)?).ok()?;
        let entry = self.ring.entries.get_mut(index)?;
        (entry.seq == seq).then_some(entry)
    }

    pub(crate) fn record_events(&mut self, events: &[GbObservedEvent]) {
        let capture_regs = self.ring.config().capture_registers;
        for &event in events {
            match event {
                GbObservedEvent::Insn {
                    at,
                    banked,
                    a,
                    f,
                    sp,
                } => {
                    let seq = self.ring.next_seq();
                    // SM83 shares `AF` and `SP` with Z80; compact `GbObservedEvent::Insn`
                    // captures `(a, f, sp)` without adding a cross-crate `TraceRegisters` variant.
                    let registers = capture_regs.then_some(TraceRegisters::Z80 {
                        af: u16::from_be_bytes([a, f]),
                        bc: 0,
                        de: 0,
                        hl: 0,
                        ix: 0,
                        iy: 0,
                        sp,
                        i: 0,
                        r: 0,
                        iff1: false,
                        iff2: false,
                        im: 0,
                    });
                    self.ring.record(TraceEntry {
                        context: None,
                        seq,
                        cut: Time::gb(at),
                        source: SM83,
                        pc: u32::from(banked.addr),
                        bank: profile_bank(banked),
                        bytes: [0; MAX_TRACE_BYTES],
                        len: 0,
                        registers,
                        snes: None,
                    });
                    self.active = Some(ActiveTrace {
                        seq,
                        banked,
                        fetched_len: 0,
                        expected: None,
                    });
                }
                GbObservedEvent::BusAccess {
                    banked,
                    kind,
                    role,
                    data,
                    ..
                } => {
                    let is_fetch = matches!(
                        (kind, role),
                        (Sm83CycleKind::Fetch, Sm83CycleRole::Opcode)
                            | (
                                Sm83CycleKind::Fetch | Sm83CycleKind::Read,
                                Sm83CycleRole::Operand
                            )
                    );
                    if !is_fetch {
                        continue;
                    }
                    let Some(mut active) = self.active else {
                        continue;
                    };
                    let cap = active.expected.unwrap_or(3).min(3);
                    let expected_addr = active
                        .banked
                        .addr
                        .wrapping_add(u16::from(active.fetched_len));
                    if active.fetched_len >= cap || banked.addr != expected_addr {
                        continue;
                    }
                    if let Some(entry) = self.entry_mut(active.seq) {
                        let idx = usize::from(active.fetched_len);
                        entry.bytes[idx] = data;
                        if active.fetched_len == 0 {
                            active.expected = Some(probe_gb::instruction_len(data));
                        }
                        active.fetched_len += 1;
                        entry.len = entry.len.max(active.fetched_len);
                    }
                    self.active = Some(active);
                }
                GbObservedEvent::Interrupt { .. } | GbObservedEvent::PpuLine { .. } => {}
            }
        }
    }

    /// Top up an in-flight instruction at a stop cut side-effect-free so its
    /// captured bytes always disassemble cleanly.
    pub(crate) fn top_up_active(&mut self, system: &System<Gb>) {
        let Some(active) = self.active else {
            return;
        };
        let mut expected = active.expected;
        let fetched_len = active.fetched_len;
        let Some(entry) = self.entry_mut(active.seq) else {
            return;
        };
        if fetched_len == 0 {
            let b0 = peek_trace_byte(system, active.banked, 0);
            entry.bytes[0] = b0;
            expected = Some(probe_gb::instruction_len(b0));
        }
        let target = expected.unwrap_or(1).min(3);
        let start = fetched_len.max(1);
        for i in start..target {
            entry.bytes[usize::from(i)] = peek_trace_byte(system, active.banked, u16::from(i));
        }
        entry.len = target;
        entry.bytes[usize::from(target)..].fill(0);
    }
}

fn peek_trace_byte(system: &System<Gb>, banked: GbBankedAddress, offset: u16) -> u8 {
    let addr = banked.addr.wrapping_add(offset);
    system
        .gb_peek_banked(banked.region, banked.bank, addr)
        .unwrap_or_else(|| system.gb_peek(addr))
}

/// Complete DBG-5 tool state owned by [`super::gb::GbDebugger`].
#[derive(Default)]
pub(crate) struct GbTools {
    search: Option<Box<Search>>,
    writers: Option<PhysicalWriters>,
    writers_dirty: bool,
    writer_pc: Option<u32>,
    trace: Option<Box<GbTrace>>,
    trace_epoch: u64,
    trace_next_seq: u64,
    cdl: Option<Box<GbCdl>>,
    cdl_epoch: u64,
    profiler: Option<Box<GbProfiler>>,
    profiler_epoch: u64,
    profiler_needs_sync: bool,
}

impl GbTools {
    /// Minimum [`GbCollectorFlags`] required by currently enabled DBG-5 tools.
    #[must_use]
    pub(crate) const fn required_collectors(&self) -> GbCollectorFlags {
        let mut flags = GbCollectorFlags::NONE;
        if self.writers.is_some() || self.trace.is_some() || self.cdl.is_some() {
            flags = flags
                .union(GbCollectorFlags::INSTRUCTIONS)
                .union(GbCollectorFlags::BUS_ACCESSES);
        }
        if self.profiler.is_some() {
            flags = flags
                .union(GbCollectorFlags::INSTRUCTIONS)
                .union(GbCollectorFlags::BUS_ACCESSES)
                .union(GbCollectorFlags::INTERRUPTS);
        }
        flags
    }

    #[must_use]
    pub(crate) const fn needs_events(&self) -> bool {
        !self.required_collectors().is_empty()
    }

    pub(crate) fn detach(&mut self) {
        self.search = None;
        self.writers = None;
        self.writers_dirty = false;
        self.writer_pc = None;
        if let Some(trace) = self.trace.take() {
            self.trace_next_seq = trace.next_seq();
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
        }
        if self.cdl.take().is_some() {
            self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
        }
        if self.profiler.take().is_some() {
            self.profiler_epoch = self.profiler_epoch.wrapping_add(1);
        }
        self.profiler_needs_sync = false;
    }

    pub(crate) fn timeline_changed(&mut self) {
        self.search = None;
        self.writer_pc = None;
        if self.writers.is_some() {
            self.writers_dirty = true;
        }
        if let Some(trace) = &mut self.trace {
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
            trace.clear(self.trace_epoch);
        }
        if let Some(cdl) = &mut self.cdl {
            self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
            cdl.clear(self.cdl_epoch);
        }
        if let Some(profiler) = &mut self.profiler {
            self.profiler_epoch = self.profiler_epoch.wrapping_add(1);
            profiler.clear(self.profiler_epoch, 0);
            self.profiler_needs_sync = true;
        }
    }

    /// Consume retained observer events from one completed pass `[from, system.cut())`.
    pub(crate) fn consume_events(
        &mut self,
        system: &System<Gb>,
        from: Time,
        events: &[GbObservedEvent],
    ) {
        let cut = system.cut();
        if let Some(writers) = &mut self.writers {
            if self.writers_dirty {
                writers.reset(from);
                self.writers_dirty = false;
            }
            record_writer_events(writers, &mut self.writer_pc, system, events);
            writers.retain(cut);
        }
        if let Some(trace) = &mut self.trace {
            trace.record_events(events);
            trace.top_up_active(system);
        }
        if let Some(cdl) = &mut self.cdl {
            cdl.record_events(events);
        }
        if let Some(profiler) = &mut self.profiler {
            if self.profiler_needs_sync {
                profiler.clear(self.profiler_epoch, system.gb_debug_epoch());
                self.profiler_needs_sync = false;
            } else {
                profiler.sync(from, system.gb_debug_epoch());
            }
            profiler.record_events(events, cut);
        }
    }

    /// Record an admitted debugger edit or freeze in last-writer coverage.
    pub(crate) fn record_debug_write(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) {
        let Some(writers) = &mut self.writers else {
            return;
        };
        if self.writers_dirty {
            writers.reset(at);
            self.writers_dirty = false;
        }
        writers.record_bytes(
            space,
            address,
            bytes,
            AppliedWrite {
                origin: WriterOrigin::DebugMutation,
                source: SM83,
                lanes: 1,
                value: 0,
                at,
            },
        );
        writers.retain(at);
    }

    // -----------------------------------------------------------------------
    // Memory search
    // -----------------------------------------------------------------------

    /// Start a bounded memory search over a writable physical GB space.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] or [`DebugError::Unavailable`] on invalid space/range.
    pub(crate) fn search_start(
        &mut self,
        system: &System<Gb>,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        let cut = system.cut();
        let search = with_search_storage(system, request.space, |storage| {
            Search::start(request, cut, storage)
        })?;
        let summary = search.summary();
        self.search = Some(Box::new(search));
        Ok(summary)
    }

    /// Refine retained search candidates against the current cut.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] without an active search, or [`DebugError::InvalidTarget`].
    pub(crate) fn search_refine(
        &mut self,
        system: &System<Gb>,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        let cut = system.cut();
        let search = self.search.as_mut().ok_or(DebugError::Unavailable)?;
        let space = search.space();
        with_search_storage(system, space, |storage| {
            search.refine(refinement, cut, storage)
        })
    }

    /// Read one page of retained search results.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] without an active search, or [`DebugError::InvalidTarget`].
    pub(crate) fn search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    pub(crate) fn search_clear(&mut self) {
        self.search = None;
    }

    /// Verify a search result before freezing it, returning `(space, width_bytes)`.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] on stale revision/cut/bytes, or [`DebugError::InvalidTarget`].
    pub(crate) fn verify_search_freeze(
        &self,
        system: &System<Gb>,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<(AddressSpace, u64), DebugError> {
        let cut = system.cut();
        let search = self.search.as_ref().ok_or(DebugError::Unavailable)?;
        let space = search.space();
        let width = with_search_storage(system, space, |storage| {
            search.verify_freeze(revision, cut, address, storage)
        })?;
        Ok((space, width))
    }

    // -----------------------------------------------------------------------
    // Last writer
    // -----------------------------------------------------------------------

    #[must_use]
    pub(crate) const fn last_writer_tracking(&self) -> bool {
        self.writers.is_some()
    }

    pub(crate) fn set_last_writer_tracking(&mut self, system: &System<Gb>, enabled: bool) {
        if enabled {
            if self.writers.is_none() {
                self.writers = Some(new_gb_writers(system));
                self.writers_dirty = false;
                self.writer_pc = None;
            }
        } else {
            self.writers = None;
            self.writers_dirty = false;
            self.writer_pc = None;
        }
    }

    #[must_use]
    pub(crate) fn last_writer_storage(
        system: &System<Gb>,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        if space == BUS {
            let addr = u16::try_from(address).ok()?;
            return resolve_writer_offset(system, system.gb_banked_address(addr));
        }
        if matches!(space, WRAM | VRAM | SRAM | OAM | HRAM | IE | IO) {
            let len = physical_len(system, space)?;
            if space == SRAM && !has_flat_sram(system) {
                return None;
            }
            let max = u64::try_from(len).ok()?;
            return (address < max).then_some((space, address));
        }
        None
    }

    /// Query the last writer for one byte of physical GB storage.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when tracking is off or [`DebugError::InvalidTarget`] on bad space/offset.
    pub(crate) fn last_writer(
        &self,
        system: &System<Gb>,
        storage: AddressSpace,
        offset: u64,
    ) -> Result<LastWriter, DebugError> {
        let writers = self.writers.as_ref().ok_or(DebugError::Unavailable)?;
        let result = writers.last_writer(storage, offset)?;
        if self.writers_dirty {
            let cut = system.cut();
            return Ok(LastWriter::UnknownBeforeCoverage {
                from: cut,
                through: cut,
            });
        }
        Ok(result)
    }

    // -----------------------------------------------------------------------
    // Instruction trace
    // -----------------------------------------------------------------------

    #[must_use]
    pub(crate) fn trace_config(&self) -> Option<TraceConfig> {
        self.trace.as_deref().map(GbTrace::config)
    }

    /// Enable, reconfigure, or disable bounded SM83 instruction trace logging.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when capacity or CPU mask is invalid.
    pub(crate) fn set_trace_logging(
        &mut self,
        config: Option<TraceConfig>,
    ) -> Result<(), DebugError> {
        let Some(config) = config else {
            if let Some(trace) = self.trace.take() {
                self.trace_next_seq = trace.next_seq();
                self.trace_epoch = self.trace_epoch.wrapping_add(1);
            }
            return Ok(());
        };
        if !config.is_valid_for(GB_SM83_MASK) {
            return Err(DebugError::InvalidTarget);
        }
        if let Some(trace) = &mut self.trace {
            if trace.config() != config {
                self.trace_epoch = self.trace_epoch.wrapping_add(1);
                let _ = trace.reconfigure(config, self.trace_epoch);
            }
        } else {
            self.trace_epoch = self.trace_epoch.wrapping_add(1);
            self.trace = Some(Box::new(GbTrace::new(
                config,
                self.trace_epoch,
                self.trace_next_seq,
            )));
        }
        Ok(())
    }

    #[must_use]
    pub(crate) fn trace_log(&self) -> TraceLogView {
        self.trace.as_deref().map_or_else(
            || TraceLogView {
                contexts: top_host_api::evidence::ContextDictionary::default(),
                config: None,
                entries: Vec::new(),
                total_recorded: 0,
                dropped: 0,
                epoch: self.trace_epoch,
            },
            GbTrace::view,
        )
    }

    /// Clear retained trace entries without disabling logging.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when trace logging is disabled.
    pub(crate) fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        let trace = self.trace.as_mut().ok_or(DebugError::Unavailable)?;
        self.trace_epoch = self.trace_epoch.wrapping_add(1);
        trace.clear(self.trace_epoch);
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Code / data logger (CDL)
    // -----------------------------------------------------------------------

    #[must_use]
    pub(crate) fn cdl_config(&self) -> Option<CdlConfig> {
        self.cdl.as_deref().map(GbCdl::config)
    }

    /// Enable, reconfigure, or disable per-bank GB CDL.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when the CPU mask is invalid.
    pub(crate) fn set_cdl_logging(
        &mut self,
        system: &System<Gb>,
        config: Option<CdlConfig>,
    ) -> Result<(), DebugError> {
        let Some(config) = config else {
            if self.cdl.take().is_some() {
                self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
            }
            return Ok(());
        };
        if !GbCdl::valid(config) {
            return Err(DebugError::InvalidTarget);
        }
        if let Some(cdl) = &mut self.cdl {
            if cdl.config() != config {
                self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
                let _ = cdl.reconfigure(config, self.cdl_epoch);
            }
        } else {
            self.cdl_epoch = self.cdl_epoch.wrapping_add(1);
            self.cdl = Some(Box::new(GbCdl::new(system, config, self.cdl_epoch)));
        }
        Ok(())
    }

    /// Read recorded CDL flags from a physical GB space.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when CDL is disabled or [`DebugError::InvalidTarget`].
    pub(crate) fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .read(space, offset, len)
    }

    /// Read recorded CDL flags from one bank of `ROM`, `VRAM`, `SRAM`, or `WRAM`.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when CDL is disabled or [`DebugError::InvalidTarget`].
    pub(crate) fn cdl_read_bank(
        &self,
        space: AddressSpace,
        bank: u16,
        offset_in_bank: usize,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.cdl.as_ref().ok_or(DebugError::Unavailable)?.read_bank(
            space,
            bank,
            offset_in_bank,
            len,
        )
    }

    /// Summarize CDL flags for one bank of `ROM`, `VRAM`, `SRAM`, or `WRAM`.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when CDL is disabled or [`DebugError::InvalidTarget`].
    pub(crate) fn cdl_bank_summary(
        &self,
        space: AddressSpace,
        bank: u16,
    ) -> Result<CdlSpaceSummary, DebugError> {
        self.cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .bank_summary(space, bank)
    }

    #[must_use]
    pub(crate) fn cdl_summary(&self) -> CdlSummary {
        self.cdl.as_deref().map_or_else(
            || CdlSummary {
                config: None,
                epoch: self.cdl_epoch,
                ram_code_writes: 0,
                spaces: Vec::new(),
            },
            GbCdl::summary,
        )
    }

    /// Clear retained CDL flags without disabling logging.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when CDL is disabled.
    pub(crate) fn clear_cdl(&mut self) -> Result<(), DebugError> {
        let cdl = self.cdl.as_mut().ok_or(DebugError::Unavailable)?;
        self.cdl_epoch = cdl.epoch().wrapping_add(1);
        cdl.clear(self.cdl_epoch);
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Profiler
    // -----------------------------------------------------------------------

    #[must_use]
    pub(crate) const fn profiler_enabled(&self) -> bool {
        self.profiler.is_some()
    }

    pub(crate) fn set_profiler(&mut self, system: &System<Gb>, enabled: bool) {
        if enabled {
            if self.profiler.is_none() {
                self.profiler_epoch = self.profiler_epoch.wrapping_add(1);
                self.profiler = Some(Box::new(GbProfiler::new(
                    self.profiler_epoch,
                    system.gb_debug_epoch(),
                )));
                self.profiler_needs_sync = false;
            }
        } else if self.profiler.take().is_some() {
            self.profiler_epoch = self.profiler_epoch.wrapping_add(1);
            self.profiler_needs_sync = false;
        }
    }

    /// Build an owned [`ProfilerView`] snapshot.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when profiling is disabled.
    pub(crate) fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        Ok(self
            .profiler
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .view())
    }

    /// Aggregated profile totals grouped by bank identity (`None` for unbanked regions).
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when profiling is disabled.
    pub(crate) fn profiler_bank_totals(
        &self,
    ) -> Result<Vec<(Option<u16>, ProfileCost)>, DebugError> {
        Ok(self
            .profiler
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .bank_totals())
    }

    /// Clear profiler totals and start a new epoch without disabling profiling.
    ///
    /// # Errors
    /// Returns [`DebugError::Unavailable`] when profiling is disabled.
    pub(crate) fn clear_profiler(&mut self, system: &System<Gb>) -> Result<(), DebugError> {
        let profiler = self.profiler.as_mut().ok_or(DebugError::Unavailable)?;
        self.profiler_epoch = self.profiler_epoch.wrapping_add(1);
        profiler.clear(self.profiler_epoch, system.gb_debug_epoch());
        self.profiler_needs_sync = false;
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Search, writer, banked memory, and mapper-view helpers
// ---------------------------------------------------------------------------

fn with_search_storage<R>(
    system: &System<Gb>,
    space: AddressSpace,
    f: impl FnOnce(&[u8]) -> Result<R, DebugError>,
) -> Result<R, DebugError> {
    match space {
        WRAM => f(system.gb_wram()),
        VRAM => f(system.gb_vram()),
        OAM => f(system.gb_oam()),
        HRAM => f(system.gb_hram()),
        IE => {
            let byte = [system.gb_board().ie_reg];
            f(&byte)
        }
        SRAM => {
            if !has_flat_sram(system) {
                return Err(DebugError::Unavailable);
            }
            let bytes = system.gb_cart().ram_bytes();
            if bytes.is_empty() {
                return Err(DebugError::Unavailable);
            }
            f(bytes)
        }
        _ => Err(DebugError::InvalidTarget),
    }
}

fn new_gb_writers(system: &System<Gb>) -> PhysicalWriters {
    let mut spaces = vec![
        (WRAM, system.gb_wram_len()),
        (VRAM, system.gb_vram_len()),
        (OAM, OAM_LEN),
        (HRAM, HRAM_LEN),
        (IE, IE_LEN),
        (IO, IO_LEN),
    ];
    if has_flat_sram(system) {
        let sram_len = system.gb_cart().ram_bytes().len();
        if sram_len != 0 {
            spaces.push((SRAM, sram_len));
        }
    }
    PhysicalWriters::new(system.cut(), &spaces)
}

fn resolve_writer_offset(
    system: &System<Gb>,
    banked: GbBankedAddress,
) -> Option<(AddressSpace, u64)> {
    match banked.region {
        GbMemoryRegion::Ie => (banked.addr == 0xffff).then_some((IE, 0)),
        GbMemoryRegion::Io => {
            let offset = usize::from(banked.addr.checked_sub(0xff00)?);
            (offset < IO_LEN).then_some((IO, u64::try_from(offset).ok()?))
        }
        GbMemoryRegion::Rom0 | GbMemoryRegion::RomX => None,
        _ => {
            let sram_len = if has_flat_sram(system) {
                system.gb_cart().ram_bytes().len()
            } else {
                0
            };
            resolve_cdl_offset(
                banked,
                0,
                system.gb_vram_len(),
                sram_len,
                system.gb_wram_len(),
            )
        }
    }
}

fn record_writer_events(
    writers: &mut PhysicalWriters,
    current_pc: &mut Option<u32>,
    system: &System<Gb>,
    events: &[GbObservedEvent],
) {
    for &event in events {
        match event {
            GbObservedEvent::Insn { banked, .. } => {
                *current_pc = Some(u32::from(banked.addr));
            }
            GbObservedEvent::BusAccess {
                at,
                banked,
                kind: Sm83CycleKind::Write,
                data,
                ..
            } => {
                if let Some((space, offset)) = resolve_writer_offset(system, banked) {
                    let origin = current_pc
                        .map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction { pc });
                    writers.record_byte(
                        space,
                        offset,
                        AppliedWrite {
                            origin,
                            source: SM83,
                            lanes: 1,
                            value: u64::from(data),
                            at: Time::gb(at),
                        },
                    );
                }
            }
            _ => {}
        }
    }
}

/// Side-effect-free peek of a slice from a specific `(region, bank)` at `addr`.
///
/// # Errors
/// Returns [`DebugError::InvalidTarget`] when any byte in `addr..addr+out.len()`
/// is out of range for `(region, bank)`.
pub(crate) fn gb_peek_banked_slice(
    system: &System<Gb>,
    region: GbMemoryRegion,
    bank: u16,
    addr: u16,
    out: &mut [u8],
) -> Result<(), DebugError> {
    let mut staged = Vec::with_capacity(out.len());
    for i in 0..out.len() {
        let offset = u16::try_from(i).map_err(|_| DebugError::InvalidTarget)?;
        let target = addr.checked_add(offset).ok_or(DebugError::InvalidTarget)?;
        let byte = system
            .gb_peek_banked(region, bank, target)
            .ok_or(DebugError::InvalidTarget)?;
        staged.push(byte);
    }
    out.copy_from_slice(&staged);
    Ok(())
}

/// Number of banks in a banked Game Boy physical space (`ROM`, `VRAM`, `SRAM`, `WRAM`).
#[must_use]
pub(crate) fn gb_bank_count(system: &System<Gb>, space: AddressSpace) -> Option<u16> {
    if space == SRAM && !has_flat_sram(system) {
        return None;
    }
    let width = bank_byte_len(space)?;
    let len = physical_len(system, space)?;
    let count = len.div_ceil(width).max(1);
    u16::try_from(count).ok()
}

/// Build the capability-gated cartridge mapper snapshot via [`CartInspect`].
#[must_use]
pub(crate) fn gb_mapper_view(system: &System<Gb>) -> GbMapperDebug {
    let cart = system.gb_cart();
    let config = cart.config();
    let features = cart.cartridge_features();
    let is_color = system.gb_profile().is_color();
    let rtc = features
        .rtc
        .then(|| cart.rtc_inspect())
        .flatten()
        .map(project_rtc);
    let eeprom = (features.eeprom_bytes != 0)
        .then(|| cart.eeprom_inspect())
        .flatten()
        .map(|info| project_eeprom(info, cart.ram_bytes()));
    let sensor = cart.sensor_inspect().map(project_sensor);
    let mbc6 = cart
        .mbc6_split_banks()
        .map(
            |(rom_banks, ram_banks, sector_zero_protected)| GbMapperMbc6Debug {
                rom_banks,
                ram_banks,
                flash_bytes: features.flash_bytes,
                sector_zero_protected,
            },
        );

    GbMapperDebug {
        cut: system.cut(),
        mapper_name: mapper_name(config.mapper),
        rom_bank_count: config.rom_banks,
        active_rom_banks: cart.active_rom_banks(),
        sram_bytes: features.sram_bytes,
        active_ram_bank: cart.active_ram_bank(),
        ram_enabled: cart.ram_enabled(),
        vram_bank: if is_color {
            system.gb_ppu().cgb.vbk & 1
        } else {
            0
        },
        vram_bank_count: if is_color { 2 } else { 1 },
        wram_bank: if is_color {
            system.gb_board().effective_wram_bank()
        } else {
            1
        },
        wram_bank_count: if is_color { 8 } else { 2 },
        features: GbMapperFeaturesDebug {
            battery: features.battery,
            sram_bytes: features.sram_bytes,
            rtc: features.rtc,
            rumble: features.rumble,
            eeprom_bytes: features.eeprom_bytes,
            tilt: features.tilt,
            camera: features.camera,
            flash_bytes: features.flash_bytes,
            infrared: features.infrared,
            speaker: features.speaker,
        },
        rtc,
        eeprom,
        sensor,
        mbc6,
        rumble_active: cart.rumble_active(),
    }
}

const fn project_rtc(rtc: CartRtcInspect) -> GbMapperRtcDebug {
    match rtc {
        CartRtcInspect::Mbc3(snap) => GbMapperRtcDebug::Mbc3 {
            live: snap.live,
            latched: snap.latched,
            phase: snap.phase,
        },
        CartRtcInspect::Huc3 {
            live_minutes,
            live_days,
            latched_minutes,
            latched_days,
            mode,
        } => GbMapperRtcDebug::Huc3 {
            live_minutes,
            live_days,
            latched_minutes,
            latched_days,
            mode,
        },
        CartRtcInspect::Tama5 {
            second,
            minute,
            hour,
            day,
            month,
            year,
            weekday,
            timer_enabled,
            hour_24,
        } => GbMapperRtcDebug::Tama5 {
            second,
            minute,
            hour,
            day,
            month,
            year,
            weekday,
            timer_enabled,
            hour_24,
        },
    }
}

fn project_eeprom(info: CartEepromInspect, raw: &[u8]) -> GbMapperEepromDebug {
    let preview_len = raw.len().min(EEPROM_PREVIEW_BYTES);
    GbMapperEepromDebug {
        capacity_bytes: info.capacity_bytes,
        enabled: info.enabled,
        pins_raw: info.pins_raw,
        preview: raw[..preview_len].to_vec(),
    }
}

const fn project_sensor(sensor: CartSensorInspect) -> GbMapperSensorDebug {
    match sensor {
        CartSensorInspect::Accelerometer {
            tilt_x,
            tilt_y,
            latched_x,
            latched_y,
        } => GbMapperSensorDebug::Accelerometer {
            tilt_x,
            tilt_y,
            latched_x,
            latched_y,
        },
        CartSensorInspect::Camera {
            regs_mapped,
            capturing,
            capture_m_cycles,
            has_host_frame,
            capture_reg,
            gain_edge,
            exposure,
            edge_inv,
            zero_cal,
        } => GbMapperSensorDebug::Camera {
            regs_mapped,
            capturing,
            capture_m_cycles,
            has_host_frame,
            capture_reg,
            gain_edge,
            exposure,
            edge_inv,
            zero_cal,
        },
        CartSensorInspect::Infrared {
            mode,
            ir_out,
            ir_in,
            speaker_capable,
        } => GbMapperSensorDebug::Infrared {
            mode,
            ir_out,
            ir_in,
            speaker_capable,
        },
    }
}

#[must_use]
const fn mapper_name(mapper: MapperKind) -> &'static str {
    match mapper {
        MapperKind::RomOnly => "ROM ONLY",
        MapperKind::RomRam => "ROM+RAM",
        MapperKind::Mbc1 => "MBC1",
        MapperKind::Mbc1m => "MBC1M",
        MapperKind::Mbc2 => "MBC2",
        MapperKind::Mbc3 => "MBC3",
        MapperKind::Mbc3Rtc => "MBC3+RTC",
        MapperKind::Mbc30 => "MBC30",
        MapperKind::Mbc30Rtc => "MBC30+RTC",
        MapperKind::Mbc5 => "MBC5",
        MapperKind::Mbc5Rumble => "MBC5+Rumble",
        MapperKind::Mbc6 => "MBC6",
        MapperKind::Mbc7 => "MBC7 (93LC56)",
        MapperKind::Mbc7Wide => "MBC7 (93LC66)",
        MapperKind::Camera => "Pocket Camera (MAC-GBD)",
        MapperKind::Huc1 => "HuC1",
        MapperKind::Huc3 => "HuC3",
        MapperKind::Tama5 => "Bandai TAMA5",
        MapperKind::Mmm01 => "MMM01",
        MapperKind::WisdomTree => "Wisdom Tree",
        MapperKind::SachenMmc1 => "Sachen MMC1",
        MapperKind::SachenMmc2 => "Sachen MMC2",
        MapperKind::LiCheng => "Li Cheng",
        MapperKind::Bbd => "BBD",
        MapperKind::Hitek => "Hitek",
        MapperKind::NtOld1 => "NT Old 1",
        MapperKind::NtOld2 => "NT Old 2",
        MapperKind::NtNew => "NT New",
        MapperKind::Sintax => "Sintax",
        MapperKind::M161 => "M161",
        _ => "Unsupported",
    }
}

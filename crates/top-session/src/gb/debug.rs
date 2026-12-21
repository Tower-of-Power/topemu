// SPDX-License-Identifier: MPL-2.0
//! Game Boy session debugger integration, claim-exit gate, separate mutation
//! and freeze gates, ADR-0013 stop-and-replay frame execution, and [`Probe`]
//! implementation (`#819`).

use alloc::{string::String, vec::Vec};
use top_core::{
    av::{FieldPrefix, FieldWriter, FrameSink, PcmBatch, PixelCode, Span},
    gb::{
        GbCollectorFlags, GbDebugOutcome, GbFrameWorkspace, GbMemoryRegion, GbObservedEvent,
        GbRetain,
    },
};
use top_host_api::{
    AddressSpace, BeamPosition, CdlConfig, CdlFlags, CdlSpaceSummary, CdlSummary, ConsoleView,
    DebugCpu, DebugError, ExecutionPhase, FrameOutputs, FreezeEntry, GB_SM83_MASK, GbConsoleConfig,
    GbEventsView, GbMapperDebug, LastWriter, ListingLine, Location, MemorySearchPage,
    MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision, MemorySearchSummary,
    MutationOrigin, Probe, ProfileCost, ProfilerView, Register, RegisterPoke, Rule, RuleHit,
    RuleId, RuleStatus, RunControl, RunOutcome, SourceId, SourceView, StepUnit, StopReason, Time,
    TraceConfig, TraceCpuMask, TraceLogView, TranscriptView, VideoOut,
};
use top_probe::{
    gb::{self as probe_gb, GbDisassembled},
    gb_symbols::{GbSymbols, ImportError, ImportReport, SourceResolver},
};

use super::{GbSession, apply_cheats, panel_x, state};
use crate::{
    IntegrityClaim, PauseHandle,
    debug::gb_apu::ApuTap,
    debug::gb_symbols,
    debug::{
        gb::{
            BUS, CPUS, GbBankedRule, HRAM, IE, OAM, SM83, SOURCES, SPACES, SRAM, VRAM, WRAM,
            evaluate_gb_expression, gb_beam_position, gb_listing, gb_location, gb_registers,
            peek_physical_byte, physical_len,
        },
        gb_cdl::has_flat_sram,
        gb_tools::{GbTools, gb_bank_count, gb_mapper_view, gb_peek_banked_slice},
    },
    system::stopped,
};

/// Rewindable A/V staging adapter bridging [`Capture::with_sink`] to
/// [`top_core::System::gb_run_frame_debug`] so tentative ADR-0013 pass
/// rollbacks rewind both video spans and PCM samples cleanly.
struct StagedAv<'a, 'b> {
    video: &'a mut FieldWriter<'b>,
    pcm: Vec<[i16; 2]>,
    first_pcm: Option<u64>,
    pcm_rate: Option<u32>,
    discontinuous: bool,
}

impl<'a, 'b> StagedAv<'a, 'b> {
    const fn new(video: &'a mut FieldWriter<'b>) -> Self {
        Self {
            video,
            pcm: Vec::new(),
            first_pcm: None,
            pcm_rate: None,
            discontinuous: false,
        }
    }

    fn flush_pcm(self, audio: &mut impl top_core::av::AudioSink) {
        if let (Some(first), Some(rate)) = (self.first_pcm, self.pcm_rate)
            && !self.pcm.is_empty()
        {
            audio.push(PcmBatch {
                first,
                rate,
                frames: &self.pcm,
            });
        }
    }
}

impl FrameSink for StagedAv<'_, '_> {
    fn wants_palette(&self) -> bool {
        self.video.wants_palette()
    }

    fn palette_span(&mut self, codes: &[PixelCode]) {
        self.video.palette_span(codes);
    }

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.video.span(span, codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        if batch.frames.is_empty() {
            return;
        }
        if let Some(first) = self.first_pcm {
            let count = u64::try_from(self.pcm.len()).unwrap_or(u64::MAX);
            if first + count != batch.first {
                self.discontinuous = true;
            }
        } else {
            self.first_pcm = Some(batch.first);
            self.pcm_rate = Some(batch.rate);
        }
        self.pcm.extend_from_slice(batch.frames);
    }
}

impl GbRetain for StagedAv<'_, '_> {
    type Mark = (FieldPrefix, usize, Option<u64>, Option<u32>, bool);

    fn mark(&self) -> Self::Mark {
        (
            self.video.prefix(),
            self.pcm.len(),
            self.first_pcm,
            self.pcm_rate,
            self.discontinuous,
        )
    }

    fn resume(&mut self, (prefix, pcm_len, first, rate, disc): Self::Mark) {
        self.video.resume(prefix);
        self.pcm.truncate(pcm_len);
        self.first_pcm = first;
        self.pcm_rate = rate;
        self.discontinuous = disc;
    }
}

impl GbSession {
    /// Cartridge symbols and source metadata available to the debugger.
    #[must_use]
    pub const fn symbols(&self) -> &GbSymbols {
        &self.debug.symbols
    }

    /// Replace the cartridge's debugger metadata.
    pub fn set_symbols(&mut self, symbols: GbSymbols) {
        self.debug.cancel_source_step();
        self.debug.symbols = symbols;
    }

    /// Import a cartridge sidecar into the debugger's symbol tables.
    ///
    /// # Errors
    /// Invalid or unsupported sidecars, and data exceeding debugger limits,
    /// return an import error.
    pub fn add_symbol_sidecar(
        &mut self,
        origin: &str,
        text: &str,
    ) -> Result<ImportReport, ImportError> {
        let report = self.debug.symbols.add_sidecar(origin, text)?;
        if report.source_rows != 0 {
            self.debug.cancel_source_step();
        }
        Ok(report)
    }

    /// Resolve referenced source files and return unavailable paths.
    #[must_use]
    pub fn load_symbol_sources(&mut self, resolver: &mut dyn SourceResolver) -> Vec<String> {
        self.debug.symbols.load_sources(resolver)
    }

    /// Attach the debugger to this session.
    ///
    /// Requires an explicit claim exit first: while an integrity claim or
    /// integrity mode is active, attach is refused without altering emulation
    /// state or dropping the active claim.
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] while an integrity claim or integrity
    /// mode is active.
    pub fn attach_debugger(&mut self) -> Result<(), DebugError> {
        if self.gate.forced || self.gate.active_claim().is_some() {
            return Err(DebugError::Refused);
        }
        self.debug.set_attached(true);
        self.gate.invalidate_cold_boot();
        Ok(())
    }

    /// Explicitly exit any active integrity claim and integrity mode so that
    /// [`Self::attach_debugger`] can be admitted. Returns the exited claim, if any.
    pub fn exit_integrity_claim(&mut self) -> Option<IntegrityClaim> {
        let exited = self.gate.active_claim();
        self.gate.leave();
        exited
    }

    /// Detach the debugger, clearing rules, steps, collectors, and freezes and
    /// restoring the zero-cost `Play` path.
    pub fn detach_debugger(&mut self) {
        self.debug.detach();
    }

    /// Whether the debugger is currently attached.
    #[must_use]
    pub const fn debugger_attached(&self) -> bool {
        self.debug.attached()
    }

    /// Open or close the separate mutation gate (memory edits and register pokes).
    /// Passive inspection works with this gate closed.
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] if the debugger is not attached or an
    /// integrity claim is active.
    pub fn set_mutation_allowed(&mut self, allowed: bool) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.set_mutation_allowed(allowed);
        Ok(())
    }

    /// Whether debugger memory edits and register pokes are currently permitted.
    #[must_use]
    pub const fn mutation_allowed(&self) -> bool {
        self.debug.mutation_allowed()
    }

    /// Open or close the separate freeze gate. Freezes are gated independently
    /// of both passive inspection and one-shot memory/register mutations.
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] if the debugger is not attached or an
    /// integrity claim is active.
    pub fn set_freeze_allowed(&mut self, allowed: bool) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.set_freeze_allowed(allowed);
        Ok(())
    }

    /// Whether debugger memory freezes are currently permitted.
    #[must_use]
    pub const fn freeze_allowed(&self) -> bool {
        self.debug.freeze_allowed()
    }

    /// Asynchronous pause handle for interrupting a running debug frame.
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] when the debugger is not attached or
    /// under an integrity claim.
    pub fn pause_handle(&self) -> Result<PauseHandle, DebugError> {
        self.admit_probe()?;
        Ok(self.debug.pause_handle())
    }

    /// User-configured opt-in collector mask on [`top_core::gb::GbSharedObserver`]
    /// (excluding internal collectors enabled automatically by active DBG-5 tools).
    #[must_use]
    pub const fn collector_flags(&self) -> GbCollectorFlags {
        self.debug.collectors()
    }

    /// Enable or disable opt-in collectors on [`top_core::gb::GbSharedObserver`].
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] if the debugger is not attached or an
    /// integrity claim is active.
    pub fn set_collector_flags(&mut self, flags: GbCollectorFlags) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.set_collectors(flags);
        Ok(())
    }

    /// Events captured by opt-in collectors since the last clear or timeline change.
    #[must_use]
    pub fn observed_events(&self) -> &[GbObservedEvent] {
        self.debug.observed_events()
    }

    /// Clear retained collector events without disabling collectors.
    pub fn clear_observed_events(&mut self) {
        self.debug.clear_observed_events();
    }

    /// Number of outside mutation/freeze writes admitted by this debugger.
    #[must_use]
    pub const fn debug_outside_writes(&self) -> u64 {
        self.debug.outside_writes()
    }

    /// Install a bank-aware Game Boy breakpoint or watchpoint (`BB:AAAA`).
    ///
    /// # Errors
    /// Refuses detached/claimed sessions, empty ranges, or invalid condition syntax.
    pub fn set_banked_rule(&mut self, rule: GbBankedRule) -> Result<RuleId, DebugError> {
        self.admit_probe()?;
        self.debug.install_banked_rule(rule)
    }

    /// Arm a run-to-next-interrupt step stopping on interrupt dispatch entry.
    ///
    /// # Errors
    /// Refuses detached/claimed sessions or an exhausted rule-ID queue.
    pub fn step_next_interrupt(&mut self) -> Result<RuleId, DebugError> {
        self.admit_probe()?;
        self.debug.arm_next_interrupt(&self.system)
    }

    /// Arm a run-to-beam step stopping at `(line, dot)` before that dot executes.
    ///
    /// # Errors
    /// Refuses detached/claimed sessions or out-of-range coordinates (`line >= 154` or `dot >= 456`).
    pub fn run_to_beam(&mut self, line: u16, dot: u16) -> Result<RuleId, DebugError> {
        self.admit_probe()?;
        self.debug.arm_step(
            &self.system,
            StepUnit::Beam(top_host_api::BeamTarget::Position { line, clock: dot }),
        )
    }

    /// Arm a bank-aware run-to-address step (`BB:AAAA`).
    ///
    /// # Errors
    /// Refuses detached/claimed sessions or an exhausted rule-ID queue.
    pub fn run_to_banked(&mut self, bank: Option<u16>, pc: u16) -> Result<RuleId, DebugError> {
        self.admit_probe()?;
        self.debug.arm_run_to_banked(&self.system, bank, pc)
    }

    /// Bank-aware SM83 disassembly starting at `pc` in the active bus mapping.
    ///
    /// # Errors
    /// Refuses detached/claimed sessions.
    pub fn disassemble_at(&self, pc: u16, rows: usize) -> Result<Vec<GbDisassembled>, DebugError> {
        self.admit_probe()?;
        Ok(probe_gb::disassemble_range(&self.system, pc, rows))
    }

    /// Bank-aware SM83 disassembly directly from `(region, bank)` without
    /// mutating active bank registers.
    ///
    /// # Errors
    /// Refuses detached/claimed sessions.
    pub fn disassemble_bank(
        &self,
        region: GbMemoryRegion,
        bank: u16,
        start_pc: u16,
        rows: usize,
    ) -> Result<Vec<GbDisassembled>, DebugError> {
        self.admit_probe()?;
        Ok(probe_gb::disassemble_in_bank(
            &self.system,
            region,
            bank,
            start_pc,
            rows,
        ))
    }

    /// Evaluate a Game Boy expression side-effect-free against the current cut.
    ///
    /// # Errors
    /// Refuses detached/claimed sessions or invalid/unavailable expressions.
    pub fn evaluate_gb_expression(&self, source: &str) -> Result<i64, DebugError> {
        self.admit_probe()?;
        evaluate_gb_expression(&self.system, source)
    }

    /// Side-effect-free banked memory read directly from `(region, bank)` at `addr` (`#832`).
    ///
    /// # Errors
    /// Refuses detached/claimed sessions or out-of-range `(region, bank, addr)`.
    pub fn peek_banked(
        &self,
        region: GbMemoryRegion,
        bank: u16,
        addr: u16,
        out: &mut [u8],
    ) -> Result<(), DebugError> {
        self.admit_probe()?;
        gb_peek_banked_slice(&self.system, region, bank, addr, out)
    }

    /// Number of banks in a banked physical space (`ROM`, `VRAM`, `SRAM`, `WRAM`) (`#832`).
    #[must_use]
    pub fn bank_count(&self, space: AddressSpace) -> Option<u16> {
        gb_bank_count(&self.system, space)
    }

    /// Read recorded CDL flags for a specific bank of `ROM`, `VRAM`, `SRAM`, or `WRAM` (`#832`).
    ///
    /// # Errors
    /// Refuses detached/claimed sessions, disabled CDL, or invalid bank/range.
    pub fn cdl_read_bank(
        &self,
        space: AddressSpace,
        bank: u16,
        offset_in_bank: usize,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.admit_probe()?;
        self.debug
            .tools
            .cdl_read_bank(space, bank, offset_in_bank, len)
    }

    /// Summarize CDL flags for a single bank of `ROM`, `VRAM`, `SRAM`, or `WRAM` (`#832`).
    ///
    /// # Errors
    /// Refuses detached/claimed sessions, disabled CDL, or invalid bank/space.
    pub fn cdl_bank_summary(
        &self,
        space: AddressSpace,
        bank: u16,
    ) -> Result<CdlSpaceSummary, DebugError> {
        self.admit_probe()?;
        self.debug.tools.cdl_bank_summary(space, bank)
    }

    /// Aggregated SM83 profiler totals grouped by bank identity (`#832`).
    ///
    /// # Errors
    /// Refuses detached/claimed sessions or disabled profiler.
    pub fn profiler_bank_totals(&self) -> Result<Vec<(Option<u16>, ProfileCost)>, DebugError> {
        self.admit_probe()?;
        self.debug.tools.profiler_bank_totals()
    }

    /// Run one logical frame with ADR-0013 stop-and-replay support, retaining
    /// canonical A/V prefixes across mid-frame stops.
    ///
    /// When no rules, steps, collectors, or freezes are active, delegates to
    /// the zero-cost `Play` path.
    #[allow(clippy::too_many_lines)]
    pub fn run_frame_debug<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let target = state::horizon(self.cut());
        if !self.debug.armed() && !self.debug.has_freezes() {
            if !matches!(self.advance(target, ctl.phase, ctl.video), Ok(Some(_))) {
                return RunOutcome::Stopped(stopped(self.cut(), target));
            }
            if ctl.audio && ctl.phase != ExecutionPhase::Speculative {
                self.deliver_audio(out.audio);
            }
            self.debug.apu.frame_done();
            self.capture.reset(self.system.gb_video_start());
            if ctl.video {
                self.present_debug_frame(ctl.phase);
                out.video = self
                    .retained_picture()
                    .map_or(VideoOut::None, VideoOut::Software);
            } else {
                self.display.invalidate();
            }
            return RunOutcome::FrameDone;
        }

        if ctl.phase != ExecutionPhase::Retained && self.gate.forced {
            return RunOutcome::Stopped(stopped(self.cut(), target));
        }
        self.unconfirmed |= ctl.phase == ExecutionPhase::Speculative;

        loop {
            if self.debug.take_pause() {
                return RunOutcome::Stopped(StopReason {
                    step_pending: self.debug.step_pending(),
                    ..stopped(self.cut(), target)
                });
            }
            self.prepare_frame_open(ctl.phase, target);
            let run = self.run_debug_pass(target, ctl.phase);
            let mut stops = Vec::new();
            match run.outcome {
                GbDebugOutcome::Reached(_) => {}
                GbDebugOutcome::Stopped { stops: raw, .. } => {
                    self.debug.project_hits(&self.system, raw, &mut stops);
                }
                GbDebugOutcome::InvalidTarget | GbDebugOutcome::StateError(_) => {
                    return RunOutcome::Stopped(StopReason {
                        step_pending: self.debug.step_pending(),
                        ..stopped(self.cut(), target)
                    });
                }
            }
            if let Some(boundary) = run.boundary {
                self.seal_debug_frame(ctl, boundary, out.audio);
                if ctl.phase != ExecutionPhase::Speculative {
                    self.debug
                        .finish_events_frame(boundary.sequence, self.cut());
                }
                self.debug
                    .field_done(self.cut(), boundary.sequence, &mut stops);
                let field_pause = self.debug.take_field_pause();
                let cut = self.cut();
                let step_pending = self.debug.step_pending();
                if ctl.video {
                    out.video = self
                        .retained_picture()
                        .map_or(VideoOut::None, VideoOut::Software);
                }
                if stops.is_empty() && !field_pause {
                    return RunOutcome::FrameDone;
                }
                return RunOutcome::Stopped(StopReason {
                    cut,
                    stops,
                    device_errors: Vec::new(),
                    step_pending,
                    field_target: target,
                    field_finalized: true,
                });
            }
            if !stops.is_empty() || self.cut().edge >= target.edge {
                return RunOutcome::Stopped(StopReason {
                    cut: self.cut(),
                    stops,
                    device_errors: Vec::new(),
                    step_pending: self.debug.step_pending(),
                    field_target: target,
                    field_finalized: false,
                });
            }
        }
    }

    /// Run headless up to `horizon` (possibly spanning multiple logical frames),
    /// returning the first matching [`StopReason`] or `None` when `horizon` is reached.
    ///
    /// # Errors
    /// Refuses foreign/backward targets or detached/claimed sessions.
    pub fn debug_run_until(&mut self, horizon: Time) -> Result<Option<StopReason>, DebugError> {
        self.admit_probe()?;
        let cut = self.cut();
        if horizon.domain != cut.domain || horizon.edge < cut.edge || horizon.edge == u64::MAX {
            return Err(DebugError::InvalidTarget);
        }
        if horizon == cut {
            return Ok(None);
        }
        loop {
            if self.debug.take_pause() {
                return Ok(Some(StopReason {
                    step_pending: self.debug.step_pending(),
                    ..stopped(self.cut(), horizon)
                }));
            }
            self.prepare_frame_open(ExecutionPhase::Retained, horizon);
            let run = self.run_debug_pass(horizon, ExecutionPhase::Retained);
            let mut stops = Vec::new();
            match run.outcome {
                GbDebugOutcome::Reached(_) => {}
                GbDebugOutcome::Stopped { stops: raw, .. } => {
                    self.debug.project_hits(&self.system, raw, &mut stops);
                }
                GbDebugOutcome::InvalidTarget => return Err(DebugError::InvalidTarget),
                GbDebugOutcome::StateError(_) => return Err(DebugError::Unavailable),
            }
            let finalized = if let Some(boundary) = run.boundary {
                self.digests = self.capture.seal(&self.system, boundary, None, true);
                self.states.opening_x = panel_x(&self.system);
                self.cadence = Some((
                    boundary.at - self.capture.start.start_edge(),
                    boundary.aligned,
                ));
                if !self.unconfirmed {
                    self.confirm_save();
                    self.checkpoint_rewind();
                    self.refresh_levels(true);
                }
                self.debug.apu.frame_done();
                self.capture.reset(self.system.gb_video_start());
                self.display.invalidate();
                self.debug
                    .finish_events_frame(boundary.sequence, self.cut());
                self.debug
                    .field_done(self.cut(), boundary.sequence, &mut stops);
                true
            } else {
                false
            };
            if !stops.is_empty() {
                return Ok(Some(StopReason {
                    cut: self.cut(),
                    stops,
                    device_errors: Vec::new(),
                    step_pending: self.debug.step_pending(),
                    field_target: horizon,
                    field_finalized: finalized,
                }));
            }
            if self.cut().edge >= horizon.edge {
                return Ok(None);
            }
        }
    }

    pub(super) fn reassert_debug_freezes(&mut self) {
        if self.debug.freeze_allowed()
            && !self.gate.forced
            && self.debug.has_freezes()
            && self.debug.reassert_freezes(&mut self.system)
        {
            self.rewind = None;
            self.movie = None;
            self.gate.record_outside_write();
        }
    }

    fn prepare_frame_open(&mut self, phase: ExecutionPhase, target: Time) {
        if self.capture.start.is_complete() && self.capture.start.start_edge() == self.cut().edge {
            if phase == ExecutionPhase::Retained {
                self.checkpoint_rewind();
            }
            if target.domain == self.cut().domain && target.edge > self.cut().edge {
                apply_cheats(&mut self.system, &self.cheats);
                self.reassert_debug_freezes();
            }
        }
    }

    fn run_debug_pass(&mut self, horizon: Time, phase: ExecutionPhase) -> top_core::gb::GbDebugRun {
        let from = self.cut();
        let pass_horizon = if phase == ExecutionPhase::Speculative {
            horizon
        } else {
            self.debug.tool_chunk_horizon(from, horizon)
        };
        let mut workspace = GbFrameWorkspace {
            recovery: &mut self.states.recovery,
            equality: &mut self.states.equality,
        };
        let system = &mut self.system;
        let observer = &mut self.debug.observer;
        let apu = &mut self.debug.apu;
        let sample_start = apu.pending_len();
        let run = self.capture.with_sink(|sink| {
            let mut staged = StagedAv::new(sink.video);
            let mut tap = ApuTap::new(
                &mut staged,
                apu.capture(phase != ExecutionPhase::Speculative),
            );
            observer.suspend_faults(phase == ExecutionPhase::Speculative);
            let run =
                system.gb_run_frame_debug(observer, pass_horizon, &mut workspace, Some(&mut tap));
            observer.suspend_faults(false);
            staged.flush_pcm(sink.audio);
            run
        });
        apu.retain_scope(sample_start);
        if phase != ExecutionPhase::Speculative {
            let cut = self.system.cut();
            self.debug.retain_events_pass(from, cut);
            if matches!(
                run.outcome,
                GbDebugOutcome::Reached(_) | GbDebugOutcome::Stopped { .. }
            ) {
                self.debug.consume_pass_events(&self.system, from);
            }
        } else {
            let _ = self.debug.observer.take_frame_events();
            if self.debug.collectors().is_empty() && self.debug.tools.needs_events() {
                self.debug.clear_observed_events();
            }
        }
        run
    }

    fn seal_debug_frame(
        &mut self,
        ctl: RunControl,
        boundary: top_core::gb::GbFrameBoundary,
        audio: &mut dyn top_host_api::AudioSink,
    ) {
        self.digests = self.capture.seal(
            &self.system,
            boundary,
            ctl.video
                .then_some((&mut self.picture, self.states.opening_x)),
            ctl.phase != ExecutionPhase::Speculative,
        );
        self.states.opening_x = panel_x(&self.system);
        if ctl.phase == ExecutionPhase::Retained {
            self.cadence = Some((
                boundary.at - self.capture.start.start_edge(),
                boundary.aligned,
            ));
            if !self.unconfirmed {
                self.confirm_save();
                self.checkpoint_rewind();
                self.refresh_levels(true);
            }
        }
        if ctl.audio && ctl.phase != ExecutionPhase::Speculative {
            self.deliver_audio(audio);
        }
        self.debug.apu.frame_done();
        self.capture.reset(self.system.gb_video_start());
        if ctl.video {
            self.present_debug_frame(ctl.phase);
        } else {
            self.display.invalidate();
        }
    }

    fn present_debug_frame(&mut self, phase: ExecutionPhase) {
        let predicted = phase == ExecutionPhase::Retained
            && self
                .run_ahead
                .is_some_and(|depth| self.predict(depth).unwrap_or(false));
        let picture = self
            .prediction
            .as_ref()
            .filter(|_| predicted)
            .map_or(&self.picture, |prediction| &prediction.picture);
        let remember = phase == ExecutionPhase::Retained && self.run_ahead.is_none();
        if !remember {
            self.display.invalidate();
        }
        self.display.compose(picture, self.presentation, remember);
    }

    fn admit_probe(&self) -> Result<(), DebugError> {
        if self.gate.forced || self.gate.active_claim().is_some() || !self.debug.attached() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn admit_mutation(&self) -> Result<(), DebugError> {
        self.admit_probe()?;
        if !self.debug.mutation_allowed() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn admit_freeze(&self) -> Result<(), DebugError> {
        self.admit_probe()?;
        if !self.debug.freeze_allowed() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn record_mutation(&mut self) {
        self.rewind = None;
        self.movie = None;
        self.display.invalidate();
        self.gate.record_outside_write();
    }
}

impl Probe for GbSession {
    fn gb_faults_tracking(&self) -> Option<bool> {
        self.admit_probe().ok()?;
        Some(self.debug.faults_enabled())
    }

    fn set_gb_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.set_faults(&self.system, enabled);
        Ok(())
    }

    fn gb_faults_view(&self) -> Result<top_host_api::GbFaultsView, DebugError> {
        self.admit_probe()?;
        self.debug.faults_view()
    }

    fn clear_gb_faults(&mut self) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.clear_faults()
    }

    fn gb_apu_supported(&self) -> bool {
        true
    }

    fn gb_apu_view(&self) -> Result<top_host_api::GbApuView, DebugError> {
        self.apu_debug_allowed()
            .then(|| self.debug.apu.view(self.system.gb_apu_inspect()))
            .ok_or(DebugError::Refused)
    }

    fn set_gb_apu_mix(&mut self, mix: top_host_api::GbApuMix) -> Result<(), DebugError> {
        if !self.apu_debug_allowed() {
            return Err(DebugError::Refused);
        }
        self.debug.apu.set_mix(mix);
        Ok(())
    }

    fn set_gb_apu_scope(&mut self, enabled: bool) -> Result<(), DebugError> {
        if !self.apu_debug_allowed() {
            return Err(DebugError::Refused);
        }
        self.debug.apu.set_scope(enabled);
        Ok(())
    }

    fn gb_ppu_supported(&self) -> bool {
        true
    }

    fn gb_ppu_view(&self) -> Result<top_host_api::GbPpuView, DebugError> {
        self.admit_probe()?;
        Ok(crate::debug::gb_ppu::snapshot(&self.system))
    }

    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &SPACES
    }

    fn beam(&self) -> Option<BeamPosition> {
        self.admit_probe()
            .ok()
            .map(|()| gb_beam_position(&self.system))
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        physical_len(&self.system, space).and_then(|len| u64::try_from(len).ok())
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        [WRAM, VRAM, OAM, HRAM, IE, SRAM]
            .into_iter()
            .filter(|&space| {
                if space == SRAM {
                    has_flat_sram(&self.system) && self.memory_len(space).is_some()
                } else {
                    self.memory_len(space).is_some()
                }
            })
            .collect()
    }

    fn armed(&self) -> bool {
        self.debug.armed()
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        if self.admit_probe().is_ok() {
            self.debug.rules()
        } else {
            Vec::new()
        }
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.admit_probe().ok()?;
        self.debug.rule_status(id)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        if self.admit_probe().is_ok() {
            self.debug.rule_hits()
        } else {
            Vec::new()
        }
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_probe()?;
        self.debug.install_rule(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_probe()?;
        self.debug.install_rule(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_probe()?;
        if self.debug.drop_rule(id) {
            Ok(())
        } else {
            Err(DebugError::UnknownRule)
        }
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_probe()?;
        self.debug.arm_step(&self.system, unit)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_probe()?;
        self.debug.take_pause();
        self.debug.take_field_pause();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_probe()?;
        let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = start
            .checked_add(out.len())
            .ok_or(DebugError::InvalidTarget)?;
        let len = physical_len(&self.system, space).ok_or(DebugError::Unavailable)?;
        if end > len {
            return Err(DebugError::InvalidTarget);
        }
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = peek_physical_byte(&self.system, space, start + i)
                .ok_or(DebugError::Unavailable)?;
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_probe()?;
        if master != SM83 {
            return Err(DebugError::InvalidTarget);
        }
        Ok(gb_registers(&self.system))
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit_probe()?;
        if master != SM83 {
            return Err(DebugError::InvalidTarget);
        }
        Ok(gb_location(
            &self.system,
            self.symbols(),
            self.system.gb_registers().pc,
        ))
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_probe()?;
        if master != SM83 {
            return Err(DebugError::InvalidTarget);
        }
        let start = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
        Ok(gb_listing(&self.system, self.symbols(), start, rows))
    }

    fn symbol_at(&self, master: SourceId, pc: u32, bank: Option<u16>) -> Option<(String, u32)> {
        self.admit_probe().ok()?;
        if master != SM83 {
            return None;
        }
        gb_symbols::bus_symbol(&self.system, self.symbols(), u16::try_from(pc).ok()?, bank)
    }

    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<SourceView> {
        self.admit_probe().ok()?;
        if master != SM83 {
            return None;
        }
        let pc = pc.map_or(Some(self.system.gb_registers().pc), |pc| {
            u16::try_from(pc).ok()
        })?;
        gb_symbols::source_view(&self.system, self.symbols(), pc, interleaved)
    }

    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        self.admit_probe()?;
        let label = self
            .symbols()
            .lookup(name)
            .ok_or(DebugError::InvalidTarget)?;
        self.set_banked_rule(gb_symbols::label_rule(&self.system, label))
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        if master != SM83 {
            return None;
        }
        let pc = u16::try_from(pc).ok()?;
        probe_gb::decode_bytes(pc, bytes).map(|decoded| decoded.text)
    }

    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        self.admit_probe()?;
        if space != BUS {
            return Err(DebugError::Unsupported);
        }
        if text.contains(':')
            && let Some((_, addr)) = probe_gb::parse_banked_address(text)
        {
            return Ok(u64::from(addr));
        }
        if let Ok(value) = evaluate_gb_expression(&self.system, text) {
            return u16::try_from(value)
                .map(u64::from)
                .map_err(|_| DebugError::InvalidTarget);
        }
        probe_gb::parse_banked_address(text)
            .map(|(_, addr)| u64::from(addr))
            .or_else(|| {
                self.symbols()
                    .lookup(text)
                    .map(|label| u64::from(label.addr))
            })
            .ok_or(DebugError::InvalidTarget)
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        self.admit_probe()
            .ok()
            .map(|()| self.debug.tools.last_writer_tracking())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug
            .tools
            .set_last_writer_tracking(&self.system, enabled);
        self.debug.sync_collectors();
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        self.admit_probe().ok()?;
        GbTools::last_writer_storage(&self.system, space, address)
    }

    fn last_writer(&self, storage: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.admit_probe()?;
        self.debug.tools.last_writer(&self.system, storage, offset)
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        if !matches!(lanes, 0 | 1) {
            return Err(DebugError::InvalidTarget);
        }
        let byte = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
        if self.debug.edit_memory(
            &mut self.system,
            space,
            address,
            &[byte],
            MutationOrigin::UserEdit,
        )? {
            self.record_mutation();
        }
        Ok(())
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        if self.debug.edit_memory(
            &mut self.system,
            space,
            address,
            bytes,
            MutationOrigin::GdbWrite,
        )? {
            self.record_mutation();
        }
        Ok(())
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        if self.debug.edit_memory(
            &mut self.system,
            space,
            address,
            bytes,
            MutationOrigin::UserEdit,
        )? {
            self.record_mutation();
        }
        Ok(())
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.admit_mutation()?;
        self.debug.undo_redo(&mut self.system, true)?;
        self.record_mutation();
        Ok(())
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.admit_mutation()?;
        self.debug.undo_redo(&mut self.system, false)?;
        self.record_mutation();
        Ok(())
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        self.admit_probe()
            .ok()
            .map(|()| self.debug.transcript(&self.system))
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.admit_mutation()?;
        if self.debug.poke_registers(&mut self.system, pokes)? {
            self.record_mutation();
        }
        Ok(())
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.admit_freeze()?;
        self.debug.add_freeze(&self.system, space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.admit_freeze()?;
        self.debug.remove_freeze(id)
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        if self.admit_probe().is_ok() {
            self.debug.freezes()
        } else {
            Vec::new()
        }
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.admit_freeze()?;
        self.debug.clear_freezes();
        Ok(())
    }

    // -----------------------------------------------------------------------
    // DBG-5: memory search, trace, per-bank CDL, profiler, and mapper panel
    // -----------------------------------------------------------------------

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_probe()?;
        self.debug.tools.search_start(&self.system, request)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_probe()?;
        self.debug.tools.search_refine(&self.system, refinement)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_probe()?;
        self.debug.tools.search_page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.tools.search_clear();
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.admit_freeze()?;
        let (space, width) =
            self.debug
                .tools
                .verify_search_freeze(&self.system, revision, address)?;
        self.debug.add_freeze(&self.system, space, address, width)
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        if self.admit_probe().is_ok() {
            GB_SM83_MASK
        } else {
            TraceCpuMask::NONE
        }
    }

    fn trace_cpu_choices(&self) -> Vec<(TraceCpuMask, &'static str)> {
        if self.admit_probe().is_ok() {
            alloc::vec![(GB_SM83_MASK, "SM83")]
        } else {
            Vec::new()
        }
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.admit_probe()
            .ok()
            .and_then(|()| self.debug.tools.trace_config())
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.tools.set_trace_logging(config)?;
        self.debug.sync_collectors();
        Ok(())
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.admit_probe()?;
        Ok(self.debug.tools.trace_log())
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.tools.clear_trace_log()
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.admit_probe()
            .ok()
            .and_then(|()| self.debug.tools.cdl_config())
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.tools.set_cdl_logging(&self.system, config)?;
        self.debug.sync_collectors();
        Ok(())
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.admit_probe()?;
        self.debug.tools.cdl_read(space, offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        self.admit_probe()?;
        Ok(self.debug.tools.cdl_summary())
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.tools.clear_cdl()
    }

    fn cdl_export_source(&self) -> Result<String, DebugError> {
        self.admit_probe()?;
        crate::debug::gb_export::export_source(&self.system, &self.debug.tools, &self.debug.symbols)
    }

    fn profiler_enabled(&self) -> Option<bool> {
        self.admit_probe()
            .ok()
            .map(|()| self.debug.tools.profiler_enabled())
    }

    fn set_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.tools.set_profiler(&self.system, enabled);
        self.debug.sync_collectors();
        Ok(())
    }

    fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        self.admit_probe()?;
        self.debug.tools.profiler_view()
    }

    fn clear_profiler(&mut self) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.tools.clear_profiler(&self.system)
    }

    fn gb_mapper_supported(&self) -> bool {
        self.admit_probe().is_ok()
    }

    fn gb_mapper_view(&self) -> Result<GbMapperDebug, DebugError> {
        self.admit_probe()?;
        Ok(gb_mapper_view(&self.system))
    }

    fn gb_events_tracking(&self) -> Option<bool> {
        self.admit_probe().ok().map(|()| self.debug.gb_events_on())
    }

    fn set_gb_events(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.set_gb_events(enabled, self.cut());
        Ok(())
    }

    fn gb_events_view(&self) -> Result<GbEventsView, DebugError> {
        self.admit_probe()?;
        self.debug.gb_events_view(self.cut())
    }

    fn clear_gb_events(&mut self) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.clear_gb_events(self.cut())
    }

    fn kdebug_console(&self) -> Option<ConsoleView> {
        self.admit_probe().ok()?;
        Some(self.debug.console_view())
    }

    fn set_kdebug_console(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.set_console_config(if enabled {
            GbConsoleConfig::ALL
        } else {
            GbConsoleConfig::OFF
        });
        Ok(())
    }

    fn clear_kdebug_console(&mut self) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.clear_console()
    }

    fn gb_console_config(&self) -> Option<GbConsoleConfig> {
        self.admit_probe().ok()?;
        Some(self.debug.console_config())
    }

    fn set_gb_console(&mut self, config: GbConsoleConfig) -> Result<(), DebugError> {
        self.admit_probe()?;
        self.debug.set_console_config(config);
        Ok(())
    }
}

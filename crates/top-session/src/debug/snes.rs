// SPDX-License-Identifier: MPL-2.0
//! Native SNES debugger for the S-CPU, SPC700, cartridge SA-1 and Super FX.
//!
//! Tools are opt-in. When no rule, step, observation-based tool, or guest-fault
//! collector is active, `run_until` runs with the no-op `()`
//! observer. Armed runs route through the shared non-generic [`SharedObserver`]
//! path with zero new generic scheduler instantiations. Logical CPU watches stay
//! strictly separate from physical DMA/HDMA beats, peeks are side-effect-free,
//! and mutations follow `docs/debug-mutation.md`.
//!
//! The played session owns one of these debuggers and advances each field
//! through [`SnesDebugSession::run_field`]. With nothing armed that run takes
//! the no-op observer and an empty request, so Play keeps its fast scheduler.

use alloc::{
    boxed::Box,
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};
use top_core::{
    ProbeEvent, System, Time, profile,
    snes::{
        BusBeat, CX4_MAX_LOGICAL_PC, CpuCycleKind, CpuCycleProposal, CpuDormant, CpuRegisters,
        CpuWidthFlags, DebugObserver, DebugRequest, DebugStop as CoreStop, DmaChannel, FaultEvent,
        FaultProbe, Memory, Resume, Snes, SnesAddressMap, SnesAvStage, SnesDebugExt,
        SnesPresentBuffer, SnesPresentationInfo, SnesRunExt, SpcCycle, SpcCycleRole, SpcHalt,
        SpcRegisters, StopOutcome, SufamiSlotId, logical_access, spc_disassemble,
    },
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, AppliedWrite, BeamPosition, CallHistory,
    CdlConfig, CdlFlags, CdlSummary, CpuActivity, DebugCpu, DebugError, DebugStop, FreezeEntry,
    LastWriter, ListingLine, Location, MemorySearchPage, MemorySearchRefinement,
    MemorySearchRequest, MemorySearchRevision, MemorySearchSummary, MutationOrigin, Probe,
    ProfilerView, Register, RegisterPoke, Rule, RuleAction, RuleId, RuleSelector, SnesPpuLayerMask,
    SnesPpuView, SourceId, SourceView, StepUnit, StopDetail, StopReason, TraceConfig, TraceCpuMask,
    TraceEntry, TraceLogView, TraceRegisters, TranscriptView, WriterOrigin,
    snes::{
        ARAM, BSX_FLASH, BSX_PSRAM, CGRAM, CPU, CPU_MASK, CX4, CX4_DATA_ROM, CX4_PRAM, CX4_RAM,
        DEBUGGER, DSP, GSU, GSU_CACHE, GSU_LOGICAL, GSU_RAM, HDMA_CHANNELS, LOGICAL, MDMA_CHANNELS,
        NEC_DATA_ROM, NEC_DRAM, NEC_DSP, NEC_PRAM, OAM, PPU_PORTS, ROM, SA1, SA1_BWRAM, SA1_IRAM,
        SA1_LOGICAL, SA1_MASK, SDSP, SGB, SGB_CART_RAM, SGB_HRAM, SGB_LOGICAL, SGB_OAM, SGB_ROM,
        SGB_VRAM, SGB_WRAM, SMP, SMP_LOGICAL, SMP_MASK, SRAM, ST_SLOT_A_ROM, ST_SLOT_A_SRAM,
        ST_SLOT_B_ROM, ST_SLOT_B_SRAM, ST018, ST018_DATA_ROM, ST018_LOGICAL, ST018_PROG_ROM,
        ST018_RAM, VRAM, WRAM, XBAND_ROM, XBAND_SRAM,
    },
};
use top_probe::snes::{
    BusObserver, Decoded, decode_cx4, decode_nec, decode_sa1, decode_spc, decode_st018,
    decode_with_flags, matches_access, matches_execute, matches_spc_access,
};
use top_probe::snes_symbols::SnesSymbols;

use super::access_observer::SharedObserver;
use super::memory_search::Search;
use super::mutation::EntryKind;
use super::snes_capture::{SnesProfiler, SnesTrace, trace_entry};
use super::snes_cdl::{SnesCdl, SnesWidthHint};
use super::snes_events::SnesEventsLog;
use super::snes_faults::{Collector as FaultCollector, Faults};
use super::snes_hw::{self, AudioTools, HardwareObserver};
use super::snes_mutation::{SnesMutations, region_for, space_for};
use super::snes_ppu;
use super::snes_stack::{
    SnesCallFrame, SnesCallKind, SnesCallStack, stack_above_cpu, stack_above_spc,
};
use super::snes_tools::{EDITABLE, SnesTools, physical_writer_space, record_bus};
use super::writers::PhysicalWriters;

#[derive(Clone, Copy)]
pub(super) struct Step {
    unit: StepUnit,
    kind: StepKind,
}

impl Step {
    const fn master(self) -> SourceId {
        match self.kind {
            StepKind::Into(master)
            | StepKind::RunTo(master, _)
            | StepKind::Over { master, .. }
            | StepKind::Out { master, .. } => master,
        }
    }
}

#[derive(Clone, Copy)]
enum StepKind {
    Into(SourceId),
    RunTo(SourceId, u32),
    Over {
        master: SourceId,
        return_pc: u32,
        caller_sp: u16,
    },
    Out {
        master: SourceId,
        caller_sp: u16,
        emulation: bool,
    },
}

#[derive(Clone, Copy)]
struct CpuFetch {
    pc: u32,
    opcode: u8,
    caller_sp: u16,
    flags: CpuWidthFlags,
    at: Time,
    profile_epoch: Option<u64>,
}

#[derive(Clone, Copy)]
struct SpcFetch {
    pc: u16,
    opcode: u8,
    caller_sp: u8,
    at: Time,
    profile_epoch: Option<u64>,
}

pub struct SnesDebugSession {
    pub(crate) system: System<Snes>,
    rules: BTreeMap<RuleId, Rule>,
    pub(super) step: Option<(RuleId, Step)>,
    /// A step to the end of the played field. It never coexists with `step`.
    field_step: Option<RuleId>,
    pub(super) resume: Option<Resume>,
    next_id: RuleId,
    call_stack_enabled: bool,
    /// The played session records calls while a rule or a step is armed.
    calls_tracked: bool,
    /// Runs are fields of a played session, not free cuts.
    played: bool,
    cpu_stack: SnesCallStack,
    smp_stack: SnesCallStack,
    cdl: Option<SnesCdl>,
    cdl_epoch: u64,
    pub(super) symbols: SnesSymbols,
    pub(super) mutations: SnesMutations,
    pub(super) tools: SnesTools,
    pub(super) faults: Option<Box<Faults>>,
    /// The debug epoch at which the machine was handed over. Fitting the
    /// controllers of a played session already moves it from zero.
    pub(super) boot_epoch: u64,
    pub(crate) events: Option<Box<SnesEventsLog>>,
    cpu_pending_fetch: Option<CpuFetch>,
    cpu_pending_hw_irq: Option<(u32, u16)>,
    smp_pending_fetch: Option<SpcFetch>,
    pub(crate) ppu_layer_mask: SnesPpuLayerMask,
    pub(crate) audio_tools: AudioTools,
}

impl SnesDebugSession {
    #[must_use]
    pub fn new(system: System<Snes>) -> Self {
        Self {
            system,
            rules: BTreeMap::new(),
            step: None,
            field_step: None,
            resume: None,
            next_id: 1,
            call_stack_enabled: false,
            calls_tracked: false,
            played: false,
            cpu_stack: SnesCallStack::new(true),
            smp_stack: SnesCallStack::new(false),
            cdl: None,
            cdl_epoch: 0,
            symbols: SnesSymbols::default(),
            mutations: SnesMutations::default(),
            tools: SnesTools::default(),
            faults: None,
            boot_epoch: 0,
            events: None,
            cpu_pending_fetch: None,
            cpu_pending_hw_irq: None,
            smp_pending_fetch: None,
            ppu_layer_mask: SnesPpuLayerMask::ALL,
            audio_tools: AudioTools::default(),
        }
    }

    /// The debugger of a played session, which advances by whole fields
    /// through [`Self::run_field`].
    #[must_use]
    pub(crate) fn for_play(system: System<Snes>) -> Self {
        let boot_epoch = system.snes_debug_epoch();
        Self {
            played: true,
            boot_epoch,
            ..Self::new(system)
        }
    }

    /// Drop every rule, step, log and presentation tool, as an integrity claim
    /// requires.
    pub(crate) fn disarm(&mut self) {
        self.rules.clear();
        self.step = None;
        self.field_step = None;
        self.resume = None;
        self.call_stack_enabled = false;
        self.calls_tracked = false;
        if let Some(cdl) = self.cdl.take() {
            self.cdl_epoch = cdl.epoch().wrapping_add(1);
        }
        self.tools.disarm();
        self.faults = None;
        self.events = None;
        self.audio_tools = AudioTools::default();
        self.ppu_layer_mask = SnesPpuLayerMask::ALL;
        self.invalidate_cpu_context(true, true);
    }

    /// Forget what belongs to the timeline a load or a rewind just replaced.
    /// Rules and logs stay armed.
    pub(crate) fn note_timeline_changed(&mut self) {
        self.step = None;
        self.field_step = None;
        self.resume = None;
        self.audio_tools.clear_capture();
        if let Some(events) = &mut self.events {
            events.clear();
        }
        self.lose_coverage();
        self.sync_guest_diagnostics();
    }

    /// The machine moved without the observer, so partial instructions, call
    /// frames and last writers no longer describe it.
    fn lose_coverage(&mut self) {
        self.invalidate_cpu_context(true, true);
        self.lose_initialisation();
        let cut = self.system.cut();
        if let Some(writers) = &mut self.tools.writers {
            writers.reset(cut);
        }
    }

    /// Advance the played field staged in `stage` to `target`, its end.
    ///
    /// `observe` is false for fields the player never sees retained. They run
    /// without rules or logs. A returned stop has `field_finalized` set when it
    /// stands on the field's last cut, so the caller still publishes the field.
    ///
    /// # Errors
    /// Returns the cut where a media fault or a refused run left the machine.
    pub(crate) fn run_field(
        &mut self,
        stage: &mut SnesAvStage,
        target: Time,
        mut monitor: Option<&mut Vec<[i16; 2]>>,
        profiling: Option<profile::Callbacks>,
        observe: bool,
    ) -> Result<Option<StopReason>, Time> {
        let start = self.system.cut();
        self.track_calls(observe && (self.step.is_some() || !self.rules.is_empty()));
        let observing = observe && (monitor.is_some() || self.is_observing());
        let outcome = loop {
            let outcome = if observing {
                self.observed(
                    monitor.as_deref_mut(),
                    |system, request, observer, probe| {
                        advance_stage(stage, system, request, observer, probe, profiling)
                    },
                )
            } else {
                self.resume = None;
                let request = DebugRequest::default();
                advance_stage(stage, &mut self.system, request, &mut (), None, profiling)
            };
            // Host input or a cheat between two runs invalidates the key. The
            // same stop may then be reported again, but the game never sticks.
            if outcome != StopOutcome::InvalidResume || self.resume.take().is_none() {
                break outcome;
            }
        };
        let Ok(mut report) = self.settle(start, target, outcome) else {
            return Err(self.system.cut());
        };
        if !observe && self.is_observing() {
            self.lose_coverage();
        }
        let cut = self.system.cut();
        let completed = report.is_none() || cut == target;
        if let Some(report) = &mut report {
            if completed {
                // Sound and coprocessors still owe the work up to this cut.
                self.lose_initialisation();
                let request = DebugRequest {
                    resume: self.resume,
                    ..DebugRequest::default()
                };
                let tail = advance_stage(stage, &mut self.system, request, &mut (), None, None);
                if !matches!(tail, StopOutcome::Reached(_)) {
                    return Err(cut);
                }
            }
            report.field_finalized = completed;
            report.step_pending |= !completed && self.field_step.is_some();
        }
        if observe
            && completed
            && let Some(rule_id) = self.field_step.take()
        {
            let report = report.get_or_insert_with(|| StopReason {
                cut,
                stops: Vec::new(),
                device_errors: Vec::new(),
                step_pending: false,
                field_target: target,
                field_finalized: true,
            });
            report.stops.push(DebugStop {
                source: CPU,
                at: cut,
                occurrence: 0,
                rule_id,
                pending: false,
                detail: StopDetail::Step(StepUnit::Field),
                location: None,
                activity: None,
            });
        }
        Ok(report)
    }

    fn track_calls(&mut self, tracked: bool) {
        if self.calls_tracked == tracked {
            return;
        }
        self.calls_tracked = tracked;
        if !self.call_stack_enabled && self.tools.profiler.is_none() {
            self.cpu_stack.clear();
            self.smp_stack.clear();
        }
    }

    /// Present a finalized VID2 field into `buffer` using the session's active
    /// presentation-only layer visibility mask.
    ///
    /// When all layers are visible (`SnesPpuLayerMask::ALL`), takes the
    /// zero-overhead unmodified [`SnesPresentBuffer::present_field`] fast path.
    /// Never alters emulation state, savestates, or canonical `VID2` digests.
    #[must_use]
    pub fn present_with_layer_mask(
        &self,
        buffer: &mut SnesPresentBuffer,
        field: &top_core::av::Field<'_>,
        overscan: bool,
    ) -> SnesPresentationInfo {
        buffer.present_field_with_layer_mask(
            field,
            overscan,
            snes_ppu::to_core_layer_mask(self.ppu_layer_mask),
            &self.system,
        )
    }

    #[must_use]
    pub fn system(&self) -> &System<Snes> {
        &self.system
    }

    #[must_use]
    pub fn into_system(self) -> System<Snes> {
        self.system
    }

    /// Whether the next run needs the shared debugger observer.
    #[must_use]
    pub fn is_observing(&self) -> bool {
        self.step.is_some()
            || !self.rules.is_empty()
            || self.call_stack_enabled
            || self.cdl.is_some()
            || self.tools.writers.is_some()
            || self.tools.trace.is_some()
            || self.tools.profiler.is_some()
            || self.faults.is_some()
            || self.events.is_some()
            || self.audio_tools.armed()
    }

    /// Whether opt-in observed call-stack tracking is currently enabled.
    #[must_use]
    pub const fn call_stack_tracking(&self) -> bool {
        self.call_stack_enabled
    }

    /// Enable or disable opt-in observed call-stack tracking for both CPUs.
    /// Disabling discards retained frames and restores zero-cost execution.
    pub fn set_call_stack_tracking(&mut self, enabled: bool) {
        if self.call_stack_enabled == enabled {
            return;
        }
        self.call_stack_enabled = enabled;
        if self.tools.profiler.is_none() {
            self.clear_call_stack();
        }
    }

    /// Clear retained call-stack frames and history without changing the enabled state.
    pub fn clear_call_stack(&mut self) {
        self.cpu_stack.clear();
        self.smp_stack.clear();
        if let Some(profiler) = &mut self.tools.profiler {
            profiler.cpus[0].discontinuity();
            profiler.cpus[1].discontinuity();
        }
    }

    /// Active observed call-stack frames (outermost caller first) for `CPU` or `SMP`,
    /// or `None` when call-stack tracking is off or `master` is unknown.
    #[must_use]
    pub fn call_stack(&self, master: SourceId) -> Option<&[SnesCallFrame]> {
        if !self.call_stack_enabled {
            return None;
        }
        match master {
            CPU => Some(self.cpu_stack.frames()),
            SMP => Some(self.smp_stack.frames()),
            _ => None,
        }
    }

    pub(super) fn invalidate_cpu_context(&mut self, cpu: bool, smp: bool) {
        if cpu {
            self.cpu_pending_fetch = None;
            self.cpu_pending_hw_irq = None;
            self.cpu_stack.clear();
        }
        if smp {
            self.smp_pending_fetch = None;
            self.smp_stack.clear();
        }
        for (index, affected) in [cpu, smp].into_iter().enumerate() {
            if affected {
                if let Some(trace) = &mut self.tools.trace {
                    trace.abandon(index);
                }
                if let Some(profiler) = &mut self.tools.profiler
                    && let Some(profile) = profiler.cpus.get_mut(index)
                {
                    profile.discontinuity();
                }
            }
        }
    }

    /// CDL-recorded 65C816 `(E, M, X)` width hint at a 24-bit S-CPU address, when
    /// CDL is enabled and that physical byte has been executed.
    #[must_use]
    pub fn cdl_width_hint(&self, address: u32) -> Option<SnesWidthHint> {
        let cdl = self.cdl.as_ref()?;
        let backing = self.system.snes_backing(address)?;
        cdl.width_hint(backing)
    }

    /// Observed S-CPU E/M/X states for a physical opcode, operand or data byte.
    /// ARAM has fixed-width SPC700 instructions and carries no 65C816 flags.
    #[must_use]
    pub fn cdl_access_width_hint(&self, space: AddressSpace, offset: u64) -> Option<SnesWidthHint> {
        let region = memory(space)?;
        let offset = usize::try_from(offset).ok()?;
        self.cdl.as_ref()?.access_width_hint((region, offset))
    }

    /// Effective 65C816 width flags used to disassemble `address`: live CPU flags
    /// at the current PC, or CDL-assisted flags when an unambiguous hint exists
    /// for an off-PC address.
    #[must_use]
    pub fn effective_width_flags(&self, address: u32) -> CpuWidthFlags {
        let live = CpuWidthFlags::from_registers(self.system.snes_registers());
        if address == self.system.snes_pc() {
            return live;
        }
        self.cdl_width_hint(address)
            .map_or(live, |hint| hint.resolve(live))
    }

    /// Run the native probe to an exact master or resonator cut. A stop
    /// uses the shared host debugger wire types.
    ///
    /// # Errors
    /// Refuses a foreign or backward target or an unavailable continuation.
    pub fn run_until(&mut self, target: Time) -> Result<Option<StopReason>, DebugError> {
        self.run(target, None)
    }

    /// Run with a physical bus tap carrying PPU writes and DMA channel state.
    ///
    /// # Errors
    /// Refuses a foreign or backward target or an unavailable continuation.
    pub fn run_until_observed(
        &mut self,
        target: Time,
        strobe: &mut dyn FnMut(BusBeat),
    ) -> Result<Option<StopReason>, DebugError> {
        self.run(target, Some(strobe))
    }

    #[must_use]
    pub fn dma_channel(&self, channel: usize) -> Option<DmaChannel> {
        self.system.snes_dma_channel(channel)
    }

    fn run(
        &mut self,
        target: Time,
        strobe: Option<&mut dyn FnMut(BusBeat)>,
    ) -> Result<Option<StopReason>, DebugError> {
        self.sync_guest_diagnostics();
        if self.tools.freezes.is_empty() {
            return self.run_once(target, strobe, false);
        }
        let mut strobe = strobe;
        let order = self
            .system
            .snes_compare_cuts(self.system.cut(), target)
            .ok_or(DebugError::InvalidTarget)?;
        if order.is_lt() && self.resume.is_none() && self.system.snes_at_field_boundary() {
            self.apply_freezes()?;
        }
        loop {
            let start = self.system.cut();
            let stop = match strobe.as_mut() {
                Some(tap) => self.run_once(target, Some(&mut **tap), true)?,
                None => self.run_once(target, None, true)?,
            };
            let field_completed =
                self.system.cut() != start && self.system.snes_at_field_boundary();
            if field_completed {
                self.apply_freezes()?;
            }
            if stop.is_some()
                || !field_completed
                || self
                    .system
                    .snes_compare_cuts(self.system.cut(), target)
                    .is_none_or(|order| !order.is_lt())
            {
                return Ok(stop);
            }
        }
    }

    fn run_once(
        &mut self,
        target: Time,
        strobe: Option<&mut dyn FnMut(BusBeat)>,
        field_end: bool,
    ) -> Result<Option<StopReason>, DebugError> {
        let start_cut = self.system.cut();
        let run = if field_end {
            System::<Snes>::run_snes_to_field_end
        } else {
            System::<Snes>::run_snes
        };
        let outcome = if self.is_observing() {
            self.observed(None, |system, request, debugger, probe| {
                let run = if field_end {
                    System::<Snes>::run_snes_to_field_end_with_fault_probe
                } else {
                    System::<Snes>::run_snes_with_fault_probe
                };
                if let Some(strobe) = strobe {
                    let mut tapped = BusObserver { debugger, strobe };
                    run(system, target, request, &mut tapped, probe)
                } else {
                    run(system, target, request, debugger, probe)
                }
            })
        } else {
            let request = DebugRequest {
                resume: self.resume,
                ..DebugRequest::default()
            };
            if let Some(strobe) = strobe {
                let mut idle = ();
                run(
                    &mut self.system,
                    target,
                    request,
                    &mut BusObserver {
                        debugger: &mut idle,
                        strobe,
                    },
                )
            } else {
                run(&mut self.system, target, request, &mut ())
            }
        };
        self.settle(start_cut, target, outcome)
    }

    /// Account for a finished run and turn its stop into a host report.
    #[allow(clippy::large_types_passed_by_value)]
    fn settle(
        &mut self,
        start_cut: Time,
        target: Time,
        outcome: StopOutcome,
    ) -> Result<Option<StopReason>, DebugError> {
        let cut = self.system.cut();
        if cut != start_cut {
            self.mutations.mark_historical();
            if let Some(writers) = &mut self.tools.writers {
                writers.retain(cut);
            }
            if let Some(profiler) = &mut self.tools.profiler {
                profiler.through = Some(cut);
            }
            if !self.is_observing() {
                self.cpu_pending_fetch = None;
                self.smp_pending_fetch = None;
                self.cpu_pending_hw_irq = None;
            }
        }
        match outcome {
            StopOutcome::Stopped(stop) => {
                self.resume = stop.resume;
                let report = self.stop_report(target, stop);
                if !report.step_pending {
                    self.step = None;
                }
                Ok(Some(report))
            }
            StopOutcome::Reached(_) => {
                self.resume = None;
                Ok(None)
            }
            StopOutcome::InvalidTarget => Err(DebugError::InvalidTarget),
            StopOutcome::InvalidResume
            | StopOutcome::StateError(_)
            | StopOutcome::MediaFault { .. } => Err(DebugError::Unavailable),
        }
    }

    // Assemble the observer and rule state for one exact scheduler run.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn observed(
        &mut self,
        monitor: Option<&mut Vec<[i16; 2]>>,
        run: impl FnOnce(
            &mut System<Snes>,
            DebugRequest<'_>,
            &mut dyn DebugObserver,
            Option<&mut FaultProbe>,
        ) -> StopOutcome,
    ) -> StopOutcome {
        let mut pcs: Vec<u32> = self
            .rules
            .values()
            .filter_map(|rule| match rule.selector {
                RuleSelector::Instruction { pc } if rule.source == CPU => Some(pc),
                _ => None,
            })
            .collect();
        if let Some((
            _,
            Step {
                kind: StepKind::RunTo(CPU, pc),
                ..
            },
        )) = self.step
        {
            pcs.push(pc);
        }
        let mut apu_pcs: Vec<u16> = self
            .rules
            .values()
            .filter_map(|rule| match rule.selector {
                RuleSelector::Instruction { pc } if rule.source == SMP => u16::try_from(pc).ok(),
                _ => None,
            })
            .collect();
        if let Some((
            _,
            Step {
                kind: StepKind::RunTo(SMP, pc),
                ..
            },
        )) = self.step
            && let Ok(pc) = u16::try_from(pc)
        {
            apu_pcs.push(pc);
        }
        let mut nec_pcs: Vec<u16> = self
            .rules
            .values()
            .filter_map(|rule| match rule.selector {
                RuleSelector::Instruction { pc } if rule.source == NEC_DSP => {
                    u16::try_from(pc).ok()
                }
                _ => None,
            })
            .collect();
        if let Some((
            _,
            Step {
                kind: StepKind::RunTo(NEC_DSP, pc),
                ..
            },
        )) = self.step
            && let Ok(pc) = u16::try_from(pc)
        {
            nec_pcs.push(pc);
        }
        let cx4_pcs = self.coprocessor_breakpoints(CX4);
        let st018_pcs = self.coprocessor_breakpoints(ST018);
        let has_smp_data_watch = self.rules.values().any(|rule| {
            rule.source == SMP
                && matches!(
                    rule.selector,
                    RuleSelector::Access {
                        kind: AccessKind::Read | AccessKind::Write,
                        ..
                    }
                )
        });
        let address_map = self.system.snes_address_map();
        let request = DebugRequest {
            pcs: &pcs,
            step: self
                .step
                .is_some_and(|(_, step)| matches!(step.kind, StepKind::Into(CPU))),
            apu_pcs: &apu_pcs,
            apu_step: self
                .step
                .is_some_and(|(_, step)| matches!(step.kind, StepKind::Into(SMP))),
            nec_pcs: &nec_pcs,
            nec_step: self
                .step
                .is_some_and(|(_, step)| matches!(step.kind, StepKind::Into(NEC_DSP))),
            cx4_pcs: &cx4_pcs,
            cx4_step: self
                .step
                .is_some_and(|(_, step)| matches!(step.kind, StepKind::Into(CX4))),
            st018_pcs: &st018_pcs,
            st018_step: self
                .step
                .is_some_and(|(_, step)| matches!(step.kind, StepKind::Into(ST018))),
            resume: self.resume,
            ..DebugRequest::default()
        };
        let (probe, faults) = self.faults.as_deref_mut().map_or((None, None), |faults| {
            (Some(&mut faults.probe), Some(&mut faults.collector))
        });
        let mut observer = SnesObserver {
            rules: &self.rules,
            step: self.step.map(|(_, step)| step),
            address_map,
            call_stack_enabled: self.call_stack_enabled
                || self.calls_tracked
                || self.tools.profiler.is_some(),
            trace: self.tools.trace.as_deref_mut(),
            profile: self.tools.profiler.as_deref_mut(),
            profile_epoch: self.tools.profile_epoch,
            writers: self.tools.writers.as_mut(),
            wram_port: self.system.snes_wram_port_offset(),
            cpu_stack: &mut self.cpu_stack,
            smp_stack: &mut self.smp_stack,
            cdl: self.cdl.as_mut(),
            cpu_pending_fetch: &mut self.cpu_pending_fetch,
            cpu_pending_hw_irq: &mut self.cpu_pending_hw_irq,
            smp_pending_fetch: &mut self.smp_pending_fetch,
            has_smp_data_watch,
            faults,
            hardware: HardwareObserver {
                tools: &mut self.audio_tools,
                events: self.events.as_deref_mut(),
                monitor,
            },
        };
        if !observer.wants_trace() {
            *observer.cpu_pending_fetch = None;
            *observer.cpu_pending_hw_irq = None;
            *observer.smp_pending_fetch = None;
        }
        let mut debugger = SharedObserver::snes(&mut observer);
        run(&mut self.system, request, &mut debugger, probe)
    }

    // Convert the shared cut and all coincident CPU, coprocessor and access stops into one report.
    #[allow(clippy::too_many_lines, clippy::large_types_passed_by_value)]
    fn stop_report(&self, field_target: Time, stop: CoreStop) -> StopReason {
        let mut stops = Vec::new();
        let mut push_stop =
            |source, rule_id, at, pending, detail, activity: Option<CpuActivity>| {
                stops.push(DebugStop {
                    source,
                    at,
                    occurrence: 0,
                    rule_id,
                    pending,
                    detail,
                    location: self.location(source).ok(),
                    activity,
                });
            };

        if let Some(beat) = stop.reasons.access
            && let Some(event) = logical_access(beat)
        {
            for (&id, rule) in &self.rules {
                if cpu_watch_matches(rule, &event) {
                    let kind = if beat.write {
                        AccessKind::Write
                    } else {
                        AccessKind::Read
                    };
                    push_stop(
                        CPU,
                        id,
                        beat.at,
                        false,
                        StopDetail::Access {
                            space: AccessSpace::Architectural(LOGICAL),
                            address: u64::from(beat.address),
                            kind,
                            lanes: 1,
                            phase: AccessPhase::Post,
                            value: Some(u64::from(beat.data)),
                            status: None,
                        },
                        None,
                    );
                }
            }
        }

        if let Some((at, cycle)) = stop.reasons.apu_access {
            let (kind, role, addr, data) = match cycle {
                SpcCycle::Read(addr, data) => {
                    (AccessKind::Read, SpcCycleRole::DataRead, addr, data)
                }
                SpcCycle::Write(addr, data) => {
                    (AccessKind::Write, SpcCycleRole::DataWrite, addr, data)
                }
                SpcCycle::Internal => (AccessKind::Read, SpcCycleRole::Internal, 0, 0),
            };
            for (&id, rule) in &self.rules {
                if smp_watch_matches(rule, cycle, role) {
                    push_stop(
                        SMP,
                        id,
                        at,
                        false,
                        StopDetail::Access {
                            space: AccessSpace::Architectural(SMP_LOGICAL),
                            address: u64::from(addr),
                            kind,
                            lanes: 1,
                            phase: AccessPhase::Post,
                            value: Some(u64::from(data)),
                            status: None,
                        },
                        None,
                    );
                }
            }
        }

        for (source, pc, retired) in [
            (CPU, stop.reasons.pc, stop.reasons.instruction_retired),
            (SA1, stop.reasons.sa1_pc, None),
            (GSU, stop.reasons.gsu_pc, None),
            (
                SMP,
                stop.reasons.apu_pc.map(u32::from),
                stop.reasons.apu_instruction_retired,
            ),
            (
                NEC_DSP,
                stop.reasons.nec_pc.map(u32::from),
                stop.reasons.nec_instruction_retired,
            ),
            (
                CX4,
                stop.reasons.cx4_pc,
                stop.reasons.cx4_instruction_retired,
            ),
            (
                ST018,
                stop.reasons.st018_pc,
                stop.reasons.st018_instruction_retired,
            ),
        ] {
            if let Some(pc) = pc {
                for (&id, rule) in &self.rules {
                    if rule.source != source {
                        continue;
                    }
                    match &rule.selector {
                        RuleSelector::Instruction { pc: address } if *address == pc => {
                            push_stop(
                                source,
                                id,
                                stop.cut,
                                true,
                                StopDetail::Instruction { pc },
                                None,
                            );
                        }
                        RuleSelector::Access {
                            space,
                            addresses,
                            kind: AccessKind::Execute,
                            ..
                        } if matches_execute(pc, addresses) => {
                            push_stop(
                                source,
                                id,
                                stop.cut,
                                true,
                                StopDetail::Access {
                                    space: *space,
                                    address: u64::from(pc),
                                    kind: AccessKind::Execute,
                                    lanes: 0,
                                    phase: AccessPhase::Post,
                                    value: None,
                                    status: None,
                                },
                                None,
                            );
                        }
                        _ => {}
                    }
                }
                if let Some((
                    id,
                    Step {
                        unit,
                        kind: StepKind::RunTo(master, target),
                    },
                )) = self.step
                    && source == master
                    && pc == target
                {
                    push_stop(source, id, stop.cut, true, StopDetail::Step(unit), None);
                }
            }
            if let Some(at) = retired
                && let Some((id, step)) = self.step
                && step.master() == source
                && !matches!(step.kind, StepKind::RunTo(..))
            {
                push_stop(source, id, at, false, StopDetail::Step(step.unit), None);
            }
        }

        if let Some((at, vector, _handler_pc)) = stop.reasons.cpu_interrupt
            && let Some((id, step)) = self.step
            && matches!(step.kind, StepKind::Into(CPU))
        {
            push_stop(
                CPU,
                id,
                at,
                false,
                StopDetail::Step(step.unit),
                Some(CpuActivity {
                    access: None,
                    address_registers: Vec::new(),
                    exception_vector: Some(vector.to_le_bytes()[0]),
                    interrupt_accepted: true,
                }),
            );
        }

        if let Some(at) = stop.reasons.cpu_wake
            && let Some((id, step)) = self.step
            && matches!(step.kind, StepKind::Into(CPU))
        {
            push_stop(CPU, id, at, false, StopDetail::Step(step.unit), None);
        }

        let step_pending = self
            .step
            .is_some_and(|(id, _)| stops.iter().all(|hit| hit.rule_id != id));
        StopReason {
            cut: stop.cut,
            stops,
            device_errors: Vec::new(),
            step_pending,
            field_target,
            field_finalized: false,
        }
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn coprocessor_breakpoints(&self, source: SourceId) -> Vec<u32> {
        let run_to = self.step.and_then(|(_, step)| match step.kind {
            StepKind::RunTo(master, pc) if master == source => Some(pc),
            _ => None,
        });
        self.rules
            .values()
            .filter_map(|rule| match rule.selector {
                RuleSelector::Instruction { pc } if rule.source == source => Some(pc),
                _ => None,
            })
            .chain(run_to)
            .collect()
    }

    fn decode_source(&self, master: SourceId, pc: u32) -> Option<Decoded> {
        match master {
            CPU => decode_with_flags(&self.system, pc, self.effective_width_flags(pc)),
            SMP => decode_spc(&self.system, pc),
            NEC_DSP => decode_nec(&self.system, pc),
            CX4 => decode_cx4(&self.system, pc),
            ST018 => decode_st018(&self.system, pc),
            SGB => {
                let pc16 = u16::try_from(pc).ok()?;
                let bytes =
                    [0u16, 1, 2].map(|off| self.system.snes_sgb_peek_bus(pc16.wrapping_add(off)));
                let raw = [bytes[0]?, bytes[1]?, bytes[2]?];
                let decoded = top_probe::gb::decode_bytes(pc16, &raw)?;
                Some(Decoded {
                    pc,
                    next: u32::from(decoded.next_pc),
                    bytes: decoded.bytes,
                    text: decoded.text,
                    target: decoded.target.map(u32::from),
                })
            }
            SA1 => decode_sa1(&self.system, pc),
            GSU => {
                let (len, bytes, text) = self.system.snes_gsu_disassemble(pc)?;
                Some(Decoded {
                    pc,
                    next: (pc & 0x7f_0000) | (pc.wrapping_add(u32::from(len)) & 0xffff),
                    bytes: bytes[..usize::from(len)].to_vec(),
                    text,
                    target: None,
                })
            }
            _ => None,
        }
    }

    fn validate_nec_rule(&self, rule: &Rule) -> Result<(), DebugError> {
        let variant = self
            .system
            .snes_nec_variant()
            .ok_or(DebugError::InvalidTarget)?;
        let max_addr = u64::from(variant.prog_mask());
        let expected_space = AccessSpace::Architectural(NEC_PRAM);
        match &rule.selector {
            RuleSelector::Instruction { pc } => {
                if u64::from(*pc) > max_addr {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(())
            }
            RuleSelector::Access {
                space,
                addresses,
                kind: AccessKind::Execute,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            } => {
                if *space != expected_space {
                    return Err(DebugError::Unsupported);
                }
                if addresses.is_empty() || *addresses.end() > max_addr {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(())
            }
            _ => Err(DebugError::Unsupported),
        }
    }

    fn nec_registers(&self) -> Result<Vec<Register>, DebugError> {
        let reg = self
            .system
            .snes_nec_registers()
            .ok_or(DebugError::InvalidTarget)?;
        let variant = self
            .system
            .snes_nec_variant()
            .ok_or(DebugError::InvalidTarget)?;
        let sp_bits = if variant.stack_depth() == 8 { 3 } else { 2 };
        Ok([
            ("PC", u64::from(reg.pc), variant.pc_bits()),
            ("A", u64::from(reg.a), 16),
            ("B", u64::from(reg.b), 16),
            ("FA", u64::from(reg.flags_a.bits()), 6),
            ("FB", u64::from(reg.flags_b.bits()), 6),
            ("K", u64::from(reg.k), 16),
            ("L", u64::from(reg.l), 16),
            ("M", u64::from(reg.m), 16),
            ("N", u64::from(reg.n), 16),
            ("TR", u64::from(reg.tr), 16),
            ("TRB", u64::from(reg.trb), 16),
            ("DP", u64::from(reg.dp), 16),
            ("RP", u64::from(reg.rp), 16),
            ("DR", u64::from(reg.dr), 16),
            ("SR", u64::from(reg.sr), 16),
            ("SI", u64::from(reg.si), 16),
            ("SO", u64::from(reg.so), 16),
            ("SP", u64::from(reg.sp), sp_bits),
        ]
        .into_iter()
        .map(|(name, value, bits)| Register { name, value, bits })
        .collect())
    }

    fn peek_nec(
        &self,
        space: AddressSpace,
        address: usize,
        end: usize,
        out: &mut [u8],
    ) -> Result<(), DebugError> {
        let slice = match space {
            NEC_PRAM => self.system.snes_nec_prog_rom(),
            NEC_DRAM => self.system.snes_nec_dram(),
            NEC_DATA_ROM => self.system.snes_nec_data_rom(),
            _ => None,
        };
        let bytes = slice
            .and_then(|bytes| bytes.get(address..end))
            .ok_or(DebugError::InvalidTarget)?;
        out.copy_from_slice(bytes);
        Ok(())
    }

    fn validate_st018_rule(&self, selector: &RuleSelector) -> Result<(), DebugError> {
        if !self.system.snes_has_st018() {
            return Err(DebugError::InvalidTarget);
        }
        match selector {
            RuleSelector::Instruction { pc } if pc.trailing_zeros() >= 2 => Ok(()),
            RuleSelector::Instruction { .. } => Err(DebugError::InvalidTarget),
            RuleSelector::Access {
                space: AccessSpace::Architectural(ST018_LOGICAL),
                addresses,
                kind: AccessKind::Execute,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            } if !addresses.is_empty() && u32::try_from(*addresses.end()).is_ok() => Ok(()),
            _ => Err(DebugError::Unsupported),
        }
    }

    fn st018_registers(&self) -> Result<Vec<Register>, DebugError> {
        const NAMES: [&str; 15] = [
            "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13",
            "R14",
        ];
        let regs = self
            .system
            .snes_st018_registers()
            .ok_or(DebugError::InvalidTarget)?;
        let pc = self.system.snes_st018_pc().ok_or(DebugError::Unavailable)?;
        Ok(NAMES
            .into_iter()
            .zip(regs.r)
            .chain([("PC", pc), ("CPSR", regs.cpsr)])
            .map(|(name, value)| Register {
                name,
                value: u64::from(value),
                bits: 32,
            })
            .collect())
    }

    fn st018_memory(&self, space: AddressSpace) -> Option<&[u8]> {
        match space {
            ST018_PROG_ROM => self.system.snes_st018_program_rom(),
            ST018_DATA_ROM => self.system.snes_st018_data_rom(),
            ST018_RAM => self.system.snes_st018_ram(),
            _ => None,
        }
    }

    fn peek_st018_logical(&self, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let len = u64::try_from(out.len()).map_err(|_| DebugError::InvalidTarget)?;
        let end = address
            .checked_add(len)
            .filter(|&end| end <= 0x1_0000_0000)
            .ok_or(DebugError::InvalidTarget)?;
        if !self.system.snes_has_st018() {
            return Err(DebugError::InvalidTarget);
        }
        for (addr, byte) in (address..end).zip(out) {
            *byte = self
                .system
                .snes_st018_peek(u32::try_from(addr).map_err(|_| DebugError::InvalidTarget)?)
                .ok_or(DebugError::Unavailable)?;
        }
        Ok(())
    }

    fn validate_cx4_rule(&self, rule: &Rule) -> Result<(), DebugError> {
        if !self.system.snes_has_cx4() {
            return Err(DebugError::InvalidTarget);
        }
        let max_addr = u64::from(CX4_MAX_LOGICAL_PC);
        match &rule.selector {
            RuleSelector::Instruction { pc } => {
                if u64::from(*pc) > max_addr {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(())
            }
            RuleSelector::Access {
                space: AccessSpace::Architectural(CX4_PRAM),
                addresses,
                kind: AccessKind::Execute,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            } => {
                if addresses.is_empty() || *addresses.end() > max_addr {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(())
            }
            _ => Err(DebugError::Unsupported),
        }
    }

    fn cx4_registers(&self) -> Result<Vec<Register>, DebugError> {
        const GPR_NAMES: [&str; 16] = [
            "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13",
            "R14", "R15",
        ];
        let reg = self
            .system
            .snes_cx4_registers()
            .ok_or(DebugError::InvalidTarget)?;
        let mut out: Vec<Register> = [
            ("PC", u64::from(reg.pc), 23),
            ("PB", u64::from(reg.pb), 15),
            ("P", u64::from(reg.p), 15),
            ("A", u64::from(reg.a), 24),
            ("FLAGS", u64::from(reg.flags), 4),
            ("MULH", u64::from(reg.mul_hi), 24),
            ("MULL", u64::from(reg.mul_lo), 24),
            ("MDR", u64::from(reg.mdr), 24),
            ("ROM", u64::from(reg.rom_latch), 24),
            ("RAM", u64::from(reg.ram_latch), 24),
            ("MAR", u64::from(reg.bus_addr), 24),
            ("DPR", u64::from(reg.ram_dp), 24),
            ("SP", u64::from(reg.sp), 3),
            ("STATUS", u64::from(reg.status), 8),
        ]
        .into_iter()
        .map(|(name, value, bits)| Register { name, value, bits })
        .collect();
        out.extend(
            GPR_NAMES
                .into_iter()
                .zip(reg.r)
                .map(|(name, value)| Register {
                    name,
                    value: u64::from(value),
                    bits: 24,
                }),
        );
        Ok(out)
    }

    fn peek_cx4(
        &self,
        space: AddressSpace,
        address: usize,
        end: usize,
        out: &mut [u8],
    ) -> Result<(), DebugError> {
        let slice = match space {
            CX4_PRAM => self.system.snes_cx4_pram(),
            CX4_RAM => self.system.snes_cx4_ram(),
            CX4_DATA_ROM => self.system.snes_cx4_data_rom(),
            _ => None,
        };
        let bytes = slice
            .and_then(|bytes| bytes.get(address..end))
            .ok_or(DebugError::InvalidTarget)?;
        out.copy_from_slice(bytes);
        Ok(())
    }

    fn peek_bsx(
        &self,
        space: AddressSpace,
        address: usize,
        end: usize,
        out: &mut [u8],
    ) -> Result<(), DebugError> {
        let slice = if space == BSX_PSRAM {
            self.system.snes_bsx_psram()
        } else {
            self.system.snes_bsx_flash()
        }
        .ok_or(DebugError::Unavailable)?;
        let bytes = slice.get(address..end).ok_or(DebugError::InvalidTarget)?;
        out.copy_from_slice(bytes);
        Ok(())
    }

    fn peek_sufami_turbo(
        &self,
        space: AddressSpace,
        address: usize,
        end: usize,
        out: &mut [u8],
    ) -> Result<(), DebugError> {
        let slice = match space {
            ST_SLOT_A_ROM => self.system.snes_sufami_slot_rom(SufamiSlotId::SlotA),
            ST_SLOT_A_SRAM => self.system.snes_sufami_slot_sram(SufamiSlotId::SlotA),
            ST_SLOT_B_ROM => self.system.snes_sufami_slot_rom(SufamiSlotId::SlotB),
            ST_SLOT_B_SRAM => self.system.snes_sufami_slot_sram(SufamiSlotId::SlotB),
            _ => None,
        }
        .ok_or(DebugError::Unavailable)?;
        let bytes = slice.get(address..end).ok_or(DebugError::InvalidTarget)?;
        out.copy_from_slice(bytes);
        Ok(())
    }

    fn peek_xband(
        &self,
        space: AddressSpace,
        address: usize,
        end: usize,
        out: &mut [u8],
    ) -> Result<(), DebugError> {
        let slice = if space == XBAND_ROM {
            self.system.snes_xband_rom()
        } else {
            self.system.snes_xband_sram()
        }
        .ok_or(DebugError::Unavailable)?;
        let bytes = slice.get(address..end).ok_or(DebugError::InvalidTarget)?;
        out.copy_from_slice(bytes);
        Ok(())
    }

    fn sgb_registers(&self) -> Result<Vec<Register>, DebugError> {
        let reg = self
            .system
            .snes_sgb_sm83_registers()
            .ok_or(DebugError::InvalidTarget)?;
        let ime = self
            .system
            .snes_sgb_sm83_ime()
            .ok_or(DebugError::InvalidTarget)?;
        let af = u16::from_be_bytes([reg.a, reg.f]);
        let bc = u16::from_be_bytes([reg.b, reg.c]);
        let de = u16::from_be_bytes([reg.d, reg.e]);
        let hl = u16::from_be_bytes([reg.h, reg.l]);
        Ok([
            ("PC", u64::from(reg.pc), 16),
            ("SP", u64::from(reg.sp), 16),
            ("AF", u64::from(af), 16),
            ("BC", u64::from(bc), 16),
            ("DE", u64::from(de), 16),
            ("HL", u64::from(hl), 16),
            ("A", u64::from(reg.a), 8),
            ("F", u64::from(reg.f), 8),
            ("B", u64::from(reg.b), 8),
            ("C", u64::from(reg.c), 8),
            ("D", u64::from(reg.d), 8),
            ("E", u64::from(reg.e), 8),
            ("H", u64::from(reg.h), 8),
            ("L", u64::from(reg.l), 8),
            ("IME", u64::from(ime), 1),
        ]
        .into_iter()
        .map(|(name, value, bits)| Register { name, value, bits })
        .collect())
    }

    fn sgb_memory(&self, space: AddressSpace) -> Option<&[u8]> {
        match space {
            SGB_ROM => self.system.snes_sgb_rom(),
            SGB_WRAM => self.system.snes_sgb_wram(),
            SGB_HRAM => self.system.snes_sgb_hram(),
            SGB_VRAM => self.system.snes_sgb_vram(),
            SGB_OAM => self.system.snes_sgb_oam(),
            SGB_CART_RAM => self.system.snes_sgb_cart_ram(),
            _ => None,
        }
    }

    fn peek_sgb_logical(
        &self,
        address: usize,
        end: usize,
        out: &mut [u8],
    ) -> Result<(), DebugError> {
        if !self.system.snes_has_sgb() {
            return Err(DebugError::Unavailable);
        }
        if end > 0x1_0000 {
            return Err(DebugError::InvalidTarget);
        }
        for (addr, byte) in (address..end).zip(out) {
            let addr16 = u16::try_from(addr).map_err(|_| DebugError::InvalidTarget)?;
            *byte = self
                .system
                .snes_sgb_peek_bus(addr16)
                .ok_or(DebugError::Unavailable)?;
        }
        Ok(())
    }

    fn step_over(&self, master: SourceId) -> StepKind {
        if master == CPU {
            if self.system.snes_at_instruction_start()
                && self.system.snes_dormant() == CpuDormant::Running
            {
                let pc = self.system.snes_pc();
                if let Some((instr, _)) = self.system.snes_disassemble(pc)
                    && (instr.is_call() || instr.is_software_interrupt())
                {
                    let return_pc =
                        (pc & 0xff_0000) | (pc.wrapping_add(u32::from(instr.byte_len())) & 0xffff);
                    return StepKind::Over {
                        master: CPU,
                        return_pc,
                        caller_sp: self.system.snes_registers().s,
                    };
                }
            }
            return StepKind::Into(CPU);
        }
        if self.system.snes_spc_at_instruction_start() && self.system.snes_spc_halted().is_none() {
            let pc = self.system.snes_spc_pc();
            let opcode = self.system.snes_spc_peek(pc);
            if spc_disassemble::is_call(opcode) || spc_disassemble::is_software_interrupt(opcode) {
                let len = spc_disassemble::instruction_len(opcode);
                return StepKind::Over {
                    master: SMP,
                    return_pc: u32::from(pc.wrapping_add(u16::from(len))),
                    caller_sp: u16::from(self.system.snes_spc_registers().sp),
                };
            }
        }
        StepKind::Into(SMP)
    }
    fn validate_rule(&self, rule: &Rule) -> Result<(), DebugError> {
        if rule.source == NEC_DSP {
            return self.validate_nec_rule(rule);
        }
        if rule.source == ST018 {
            return self.validate_st018_rule(&rule.selector);
        }
        if rule.source == CX4 {
            return self.validate_cx4_rule(rule);
        }
        if rule.source == GSU {
            if self.system.snes_gsu().is_none() {
                return Err(DebugError::InvalidTarget);
            }
            return match &rule.selector {
                RuleSelector::Instruction { pc } if *pc <= 0x7f_ffff => Ok(()),
                RuleSelector::Access {
                    space: AccessSpace::Architectural(GSU_LOGICAL),
                    addresses,
                    kind: AccessKind::Execute,
                    lanes: 0,
                    phase: AccessPhase::Post,
                    value: None,
                    status: None,
                    action: RuleAction::Stop,
                } if !addresses.is_empty() && *addresses.end() <= 0x7f_ffff => Ok(()),
                _ => Err(DebugError::Unsupported),
            };
        }
        let (max_addr, space) = match rule.source {
            CPU => (0xff_ffff, LOGICAL),
            SMP => (0xffff, SMP_LOGICAL),
            SA1 if self.system.snes_sa1_registers().is_some() => (0xff_ffff, SA1_LOGICAL),
            _ => return Err(DebugError::InvalidTarget),
        };
        let expected_space = AccessSpace::Architectural(space);
        match &rule.selector {
            RuleSelector::Instruction { pc } => {
                if u64::from(*pc) > max_addr {
                    return Err(DebugError::InvalidTarget);
                }
                Ok(())
            }
            RuleSelector::Access {
                space,
                addresses,
                kind,
                lanes,
                phase: AccessPhase::Post,
                value,
                status: None,
                action: RuleAction::Stop,
            } => {
                if *space != expected_space || (rule.source == SA1 && *kind != AccessKind::Execute)
                {
                    return Err(DebugError::Unsupported);
                }
                if addresses.is_empty() || *addresses.end() > max_addr {
                    return Err(DebugError::InvalidTarget);
                }
                let ok = match kind {
                    AccessKind::Execute => *lanes == 0 && value.is_none(),
                    AccessKind::Read | AccessKind::Write => {
                        *lanes == 1 && value.is_none_or(|v| v <= 0xff)
                    }
                };
                if ok {
                    Ok(())
                } else {
                    Err(DebugError::InvalidTarget)
                }
            }
            _ => Err(DebugError::Unsupported),
        }
    }
}

/// Advance the staged field of a played session, under the host profiler when
/// one is sampling.
#[allow(clippy::large_types_passed_by_value)]
fn advance_stage(
    stage: &mut SnesAvStage,
    system: &mut System<Snes>,
    request: DebugRequest<'_>,
    observer: &mut dyn DebugObserver,
    probe: Option<&mut FaultProbe>,
    profiling: Option<profile::Callbacks>,
) -> StopOutcome {
    use profile::Hooks as _;

    let Some(hooks) = profiling else {
        return stage.run_field_with_fault_probe(system, request, observer, probe, ());
    };
    let _core = hooks.scope(profile::Stage::Scheduler);
    let Some(callbacks) = hooks.sampling else {
        return stage.run_field_with_fault_probe(system, request, observer, probe, hooks);
    };
    let sampled = profile::SampleState::new(callbacks);
    let outcome =
        stage.run_field_with_fault_probe(system, request, observer, probe, sampled.hooks());
    sampled.finish();
    outcome
}

struct SnesObserver<'a> {
    rules: &'a BTreeMap<RuleId, Rule>,
    step: Option<Step>,
    address_map: SnesAddressMap,
    call_stack_enabled: bool,
    cpu_stack: &'a mut SnesCallStack,
    smp_stack: &'a mut SnesCallStack,
    cdl: Option<&'a mut SnesCdl>,
    cpu_pending_fetch: &'a mut Option<CpuFetch>,
    cpu_pending_hw_irq: &'a mut Option<(u32, u16)>,
    smp_pending_fetch: &'a mut Option<SpcFetch>,
    has_smp_data_watch: bool,
    trace: Option<&'a mut SnesTrace>,
    profile: Option<&'a mut SnesProfiler>,
    profile_epoch: u64,
    writers: Option<&'a mut PhysicalWriters>,
    wram_port: u32,
    faults: Option<&'a mut FaultCollector>,
    hardware: HardwareObserver<'a>,
}

impl DebugObserver for SnesObserver<'_> {
    fn wants_raster_events(&self) -> bool {
        self.hardware.wants_raster_events()
    }

    fn raster_event(&mut self, event: top_core::snes::RasterEvent) {
        self.hardware.raster_event(event);
    }

    fn wants_spc_capture(&self) -> bool {
        self.hardware.wants_spc_capture()
    }

    fn spc_capture(&mut self, snapshot: top_core::snes::SpcSnapshot<'_>) {
        self.hardware.spc_capture(snapshot);
    }

    fn audio_voice_mask(&self) -> u8 {
        self.hardware.audio_voice_mask()
    }

    fn monitor_pcm(&mut self, sample: top_core::snes::SnesSample) {
        self.hardware.monitor_pcm(sample);
    }

    fn wants_trace(&self) -> bool {
        self.call_stack_enabled
            || self.cdl.is_some()
            || self.step.is_some()
            || self.has_smp_data_watch
            || self.trace.is_some()
            || self.profile.is_some()
            || self.writers.is_some()
            || self.faults.is_some()
    }

    fn cpu_execute(&self, pc: u32) -> bool {
        self.rules.values().any(|rule| {
            rule.source == CPU
                && matches!(
                    &rule.selector,
                    RuleSelector::Access {
                        addresses,
                        kind: AccessKind::Execute,
                        ..
                    } if matches_execute(pc, addresses)
                )
        })
    }

    fn sa1_execute(&self, pc: u32) -> bool {
        self.rules.values().any(|rule| {
            rule.source == SA1
                && match &rule.selector {
                    RuleSelector::Instruction { pc: address } => *address == pc,
                    RuleSelector::Access {
                        addresses,
                        kind: AccessKind::Execute,
                        ..
                    } => matches_execute(pc, addresses),
                    _ => false,
                }
        })
    }

    fn sa1_cycle(&mut self, at: Time, cycle: top_core::snes::Sa1Cycle) {
        let Some(trace) = self.trace.as_deref_mut() else {
            return;
        };
        let pins = cycle.pins;
        match pins.kind {
            CpuCycleKind::ValidProgramFetch => {
                let CpuRegisters {
                    a,
                    x,
                    y,
                    s,
                    d,
                    dbr,
                    p,
                    ..
                } = cycle.before;
                let entry = trace_entry(
                    SA1,
                    pins.addr,
                    at,
                    Some([pins.emulation, pins.m_flag, pins.x_flag]),
                    TraceRegisters::W65c816 {
                        a,
                        x,
                        y,
                        s,
                        d,
                        dbr,
                        p,
                    },
                );
                trace.start(2, SA1_MASK, entry, cycle.data);
            }
            CpuCycleKind::ValidProgramRead => trace.operand(2, pins.addr, cycle.data),
            CpuCycleKind::VectorPull => trace.abandon(2),
            CpuCycleKind::ValidDataRead
            | CpuCycleKind::ValidDataWrite
            | CpuCycleKind::DummyRead
            | CpuCycleKind::DummyWrite
            | CpuCycleKind::Internal => {}
        }
        if cycle.retired {
            trace.retire(2, at);
        }
    }

    fn apu_execute(&self, pc: u16) -> bool {
        self.rules.values().any(|rule| {
            rule.source == SMP
                && matches!(
                    &rule.selector,
                    RuleSelector::Access {
                        addresses,
                        kind: AccessKind::Execute,
                        ..
                    } if matches_execute(u32::from(pc), addresses)
                )
        })
    }

    fn nec_execute(&self, pc: u16) -> bool {
        self.rules.values().any(|rule| {
            rule.source == NEC_DSP
                && matches!(
                    &rule.selector,
                    RuleSelector::Access {
                        addresses,
                        kind: AccessKind::Execute,
                        ..
                    } if matches_execute(u32::from(pc), addresses)
                )
        })
    }

    fn st018_execute(&self, pc: u32) -> bool {
        self.rules.values().any(|rule| {
            rule.source == ST018
                && matches!(
                    &rule.selector,
                    RuleSelector::Access {
                        addresses,
                        kind: AccessKind::Execute,
                        ..
                    } if matches_execute(pc, addresses)
                )
        })
    }

    fn cx4_execute(&self, pc: u32) -> bool {
        self.rules.values().any(|rule| {
            rule.source == CX4
                && matches!(
                    &rule.selector,
                    RuleSelector::Access {
                        addresses,
                        kind: AccessKind::Execute,
                        ..
                    } if matches_execute(pc, addresses)
                )
        })
    }

    fn gsu_execute(&self, pc: u32) -> bool {
        self.step
            .is_some_and(|step| matches!(step.kind, StepKind::RunTo(GSU, target) if target == pc))
            || self.rules.values().any(|rule| {
                rule.source == GSU
                    && match &rule.selector {
                        RuleSelector::Instruction { pc: address } => *address == pc,
                        RuleSelector::Access {
                            addresses,
                            kind: AccessKind::Execute,
                            ..
                        } => matches_execute(pc, addresses),
                        _ => false,
                    }
            })
    }

    fn bus(&mut self, beat: BusBeat) {
        let instruction = *self.cpu_pending_fetch;
        if let Some(writers) = self.writers.as_deref_mut() {
            record_bus(
                writers,
                self.address_map,
                &mut self.wram_port,
                beat,
                instruction.map(|fetch| fetch.pc),
            );
        }
        if beat.dma {
            return;
        }
        if beat.kind == Some(CpuCycleKind::ValidProgramRead)
            && let Some(trace) = self.trace.as_deref_mut()
        {
            trace.operand(0, beat.address, beat.data);
        }
        let Some(cdl) = self.cdl.as_deref_mut() else {
            return;
        };
        let backing = self.address_map.backing(beat.address);
        let flags = instruction.map(|fetch| fetch.flags);
        match beat.kind {
            Some(CpuCycleKind::ValidProgramRead) => cdl.record_cpu_operand(backing, flags),
            Some(CpuCycleKind::ValidDataRead) => cdl.record_cpu_data(backing, false, flags),
            Some(CpuCycleKind::ValidDataWrite) => cdl.record_cpu_data(backing, true, flags),
            _ => {}
        }
    }

    fn fault(&mut self, event: FaultEvent) {
        if let Some(faults) = self.faults.as_deref_mut() {
            faults.board(event);
        }
    }

    fn wants_echo_writes(&self) -> bool {
        self.writers.is_some()
    }

    fn echo_write(&mut self, at: Time, address: u16, value: u8) {
        if let Some(writers) = self.writers.as_deref_mut() {
            writers.record_byte(
                ARAM,
                u64::from(address),
                AppliedWrite {
                    origin: WriterOrigin::Echo,
                    source: SDSP,
                    lanes: 1,
                    value: u64::from(value),
                    at,
                },
            );
        }
    }

    fn cpu_access(&mut self, beat: BusBeat) -> bool {
        let Some(event) = logical_access(beat) else {
            return false;
        };
        self.rules
            .values()
            .any(|rule| cpu_watch_matches(rule, &event))
    }

    fn cpu_fetch(
        &mut self,
        at: Time,
        pc: u32,
        opcode: u8,
        pins: CpuCycleProposal,
        pre_regs: CpuRegisters,
    ) {
        if let Some(faults) = self.faults.as_deref_mut() {
            faults.cpu_fetch(pc);
        }
        let flags = CpuWidthFlags {
            e: pins.emulation,
            m: pins.m_flag,
            x: pins.x_flag,
        };
        if let Some(cdl) = self.cdl.as_deref_mut() {
            cdl.record_cpu_fetch(self.address_map.backing(pc), flags);
        }
        if let Some(trace) = self.trace.as_deref_mut() {
            let CpuRegisters {
                a,
                x,
                y,
                s,
                d,
                dbr,
                p,
                ..
            } = pre_regs;
            let entry = trace_entry(
                CPU,
                pc,
                at,
                Some([flags.e, flags.m, flags.x]),
                TraceRegisters::W65c816 {
                    a,
                    x,
                    y,
                    s,
                    d,
                    dbr,
                    p,
                },
            );
            trace.start(0, CPU_MASK, entry, opcode);
        }
        *self.cpu_pending_fetch = Some(CpuFetch {
            pc,
            opcode,
            caller_sp: pre_regs.s,
            flags,
            at,
            profile_epoch: self.profile.as_ref().map(|_| self.profile_epoch),
        });
    }

    fn cpu_interrupt_start(&mut self, pre_pc: u32, pre_s: u16) {
        *self.cpu_pending_hw_irq = Some((pre_pc, pre_s));
    }

    fn cpu_retired(
        &mut self,
        at: Time,
        next_pc: u32,
        regs: CpuRegisters,
        _dormant: CpuDormant,
    ) -> bool {
        let fetched = self.cpu_pending_fetch.take();
        let empty_stack = self.cpu_stack.frames().is_empty();
        if let Some(trace) = self.trace.as_deref_mut() {
            trace.retire(0, at);
        }
        if let Some(profile) = self.profile.as_deref_mut() {
            let instruction = fetched
                .filter(|fetch| fetch.profile_epoch == Some(self.profile_epoch))
                .map(|fetch| (fetch.pc, fetch.at));
            profile.cpus[0].retire(
                instruction
                    .map(|(pc, start)| (pc, at.edge.saturating_sub(start.edge).saturating_add(1))),
                self.cpu_stack.frames().iter().map(|frame| frame.target_pc),
            );
        }
        if self.call_stack_enabled
            && let Some(fetch) = fetched
        {
            match fetch.opcode {
                0x20 | 0xfc => {
                    let return_pc = (fetch.pc & 0xff_0000) | (fetch.pc.wrapping_add(3) & 0xffff);
                    self.cpu_stack.push_call(SnesCallFrame {
                        kind: SnesCallKind::Call,
                        call_pc: fetch.pc,
                        target_pc: next_pc,
                        return_pc,
                        caller_sp: fetch.caller_sp,
                        entry_sp: regs.s,
                        at: at.edge,
                    });
                }
                0x22 => {
                    let return_pc = (fetch.pc & 0xff_0000) | (fetch.pc.wrapping_add(4) & 0xffff);
                    self.cpu_stack.push_call(SnesCallFrame {
                        kind: SnesCallKind::LongCall,
                        call_pc: fetch.pc,
                        target_pc: next_pc,
                        return_pc,
                        caller_sp: fetch.caller_sp,
                        entry_sp: regs.s,
                        at: at.edge,
                    });
                }
                0x00 | 0x02 => {
                    let return_pc = (fetch.pc & 0xff_0000) | (fetch.pc.wrapping_add(2) & 0xffff);
                    self.cpu_stack.push_call(SnesCallFrame {
                        kind: SnesCallKind::SoftwareInterrupt(fetch.opcode),
                        call_pc: fetch.pc,
                        target_pc: next_pc,
                        return_pc,
                        caller_sp: fetch.caller_sp,
                        entry_sp: regs.s,
                        at: at.edge,
                    });
                }
                0x40 | 0x60 | 0x6b => {
                    self.cpu_stack
                        .pop_return(at.edge, next_pc, regs.s, fetch.flags.e);
                }
                _ => {}
            }
        }
        if let Some(profile) = self.profile.as_deref_mut() {
            if let Some(frame) = self
                .cpu_stack
                .frames()
                .last()
                .filter(|frame| frame.at == at.edge)
            {
                profile.cpus[0].entered(frame.target_pc);
            } else if empty_stack
                && fetched.is_some_and(|fetch| matches!(fetch.opcode, 0x40 | 0x60 | 0x6b))
            {
                profile.cpus[0].discontinuity();
            }
        }
        match self.step.map(|step| step.kind) {
            Some(StepKind::Over {
                master: CPU,
                return_pc,
                caller_sp,
            }) => next_pc == return_pc && regs.s == caller_sp,
            Some(StepKind::Out {
                master: CPU,
                caller_sp,
                emulation,
            }) => {
                fetched.is_some_and(|fetch| matches!(fetch.opcode, 0x40 | 0x60 | 0x6b))
                    && stack_above_cpu(caller_sp, regs.s, emulation)
            }
            _ => false,
        }
    }

    fn cpu_interrupt(
        &mut self,
        at: Time,
        vector: u16,
        handler_pc: u32,
        regs: CpuRegisters,
    ) -> bool {
        let origin = self.cpu_pending_hw_irq.take();
        *self.cpu_pending_fetch = None;
        if let Some(trace) = self.trace.as_deref_mut() {
            trace.abandon(0);
        }
        if vector == 0xfffc {
            if let Some(profile) = self.profile.as_deref_mut() {
                profile.cpus[0].reset();
            }
            if self.call_stack_enabled {
                self.cpu_stack.clear();
            }
            return matches!(self.step.map(|step| step.kind), Some(StepKind::Into(CPU)));
        }
        if self.call_stack_enabled {
            let (call_pc, caller_sp) = origin.unwrap_or((handler_pc, regs.s));
            self.cpu_stack.push_call(SnesCallFrame {
                kind: SnesCallKind::HardwareInterrupt(vector.to_le_bytes()[0]),
                call_pc,
                target_pc: handler_pc,
                return_pc: call_pc,
                caller_sp,
                entry_sp: regs.s,
                at: at.edge,
            });
            if let Some(profile) = self.profile.as_deref_mut() {
                profile.cpus[0].entered(handler_pc);
            }
        }
        matches!(self.step.map(|step| step.kind), Some(StepKind::Into(CPU)))
    }

    fn cpu_wake(&mut self, _at: Time, _next_pc: u32, _regs: CpuRegisters) -> bool {
        matches!(self.step.map(|step| step.kind), Some(StepKind::Into(CPU)))
    }

    fn apu_access(
        &mut self,
        at: Time,
        cycle: SpcCycle,
        role: SpcCycleRole,
        ipl_enabled: bool,
        aram_writable: bool,
        pre_regs: SpcRegisters,
    ) -> bool {
        if let Some(cdl) = self.cdl.as_deref_mut() {
            cdl.record_spc_cycle(cycle, role, ipl_enabled, aram_writable);
        }
        if let Some(faults) = self.faults.as_deref_mut() {
            faults.spc(at, cycle, role, ipl_enabled, aram_writable);
        }
        match (role, cycle) {
            (SpcCycleRole::OpcodeFetch, SpcCycle::Read(pc, opcode)) => {
                if let Some(trace) = self.trace.as_deref_mut() {
                    let SpcRegisters {
                        a, x, y, sp, psw, ..
                    } = pre_regs;
                    let entry = trace_entry(
                        SMP,
                        u32::from(pc),
                        at,
                        None,
                        TraceRegisters::Spc700 { a, x, y, sp, psw },
                    );
                    trace.start(1, SMP_MASK, entry, opcode);
                }
                *self.smp_pending_fetch = Some(SpcFetch {
                    pc,
                    opcode,
                    caller_sp: pre_regs.sp,
                    at,
                    profile_epoch: self.profile.as_ref().map(|_| self.profile_epoch),
                });
            }
            (SpcCycleRole::OperandFetch, SpcCycle::Read(pc, byte)) => {
                if let Some(trace) = self.trace.as_deref_mut() {
                    trace.operand(1, u32::from(pc), byte);
                }
            }
            (_, SpcCycle::Write(addr, byte)) if aram_writable => {
                if let Some(writers) = self.writers.as_deref_mut() {
                    let origin = self
                        .smp_pending_fetch
                        .map_or(WriterOrigin::Unknown, |fetch| WriterOrigin::Instruction {
                            pc: u32::from(fetch.pc),
                        });
                    writers.record_byte(
                        ARAM,
                        u64::from(addr),
                        AppliedWrite {
                            origin,
                            source: SMP,
                            lanes: 1,
                            value: u64::from(byte),
                            at,
                        },
                    );
                }
            }
            _ => {}
        }
        self.has_smp_data_watch
            && self
                .rules
                .values()
                .any(|rule| smp_watch_matches(rule, cycle, role))
    }

    fn apu_retired(&mut self, at: Time, regs: SpcRegisters, _halted: Option<SpcHalt>) -> bool {
        let fetched = self.smp_pending_fetch.take();
        let empty_stack = self.smp_stack.frames().is_empty();
        if let Some(trace) = self.trace.as_deref_mut() {
            trace.retire(1, at);
        }
        if let Some(profile) = self.profile.as_deref_mut() {
            let instruction = fetched
                .filter(|fetch| fetch.profile_epoch == Some(self.profile_epoch))
                .map(|fetch| (u32::from(fetch.pc), fetch.at));
            profile.cpus[1].retire(
                instruction
                    .map(|(pc, start)| (pc, at.edge.saturating_sub(start.edge).saturating_add(1))),
                self.smp_stack.frames().iter().map(|frame| frame.target_pc),
            );
        }
        if self.call_stack_enabled
            && let Some(fetch) = fetched
        {
            let call = if fetch.opcode == 0x3f {
                Some((SnesCallKind::Call, 3u16))
            } else if fetch.opcode == 0x4f {
                Some((SnesCallKind::PageCall, 2u16))
            } else if fetch.opcode & 0x0f == 0x01 {
                Some((SnesCallKind::TableCall(fetch.opcode >> 4), 1u16))
            } else if fetch.opcode == 0x0f {
                Some((SnesCallKind::SoftwareInterrupt(0x0f), 1u16))
            } else {
                None
            };
            if let Some((kind, len)) = call {
                self.smp_stack.push_call(SnesCallFrame {
                    kind,
                    call_pc: u32::from(fetch.pc),
                    target_pc: u32::from(regs.pc),
                    return_pc: u32::from(fetch.pc.wrapping_add(len)),
                    caller_sp: u16::from(fetch.caller_sp),
                    entry_sp: u16::from(regs.sp),
                    at: at.edge,
                });
            } else if matches!(fetch.opcode, 0x6f | 0x7f) {
                self.smp_stack
                    .pop_return(at.edge, u32::from(regs.pc), u16::from(regs.sp), false);
            }
        }
        if let Some(profile) = self.profile.as_deref_mut() {
            if let Some(frame) = self
                .smp_stack
                .frames()
                .last()
                .filter(|frame| frame.at == at.edge)
            {
                profile.cpus[1].entered(frame.target_pc);
            } else if empty_stack
                && fetched.is_some_and(|fetch| matches!(fetch.opcode, 0x6f | 0x7f))
            {
                profile.cpus[1].discontinuity();
            }
        }
        match self.step.map(|step| step.kind) {
            Some(StepKind::Over {
                master: SMP,
                return_pc,
                caller_sp,
            }) => u32::from(regs.pc) == return_pc && u16::from(regs.sp) == caller_sp,
            Some(StepKind::Out {
                master: SMP,
                caller_sp,
                ..
            }) => {
                fetched.is_some_and(|fetch| matches!(fetch.opcode, 0x6f | 0x7f))
                    && stack_above_spc(caller_sp.to_le_bytes()[0], regs.sp)
            }
            _ => false,
        }
    }

    fn apu_reset(&mut self, _at: Time) {
        if let Some(faults) = self.faults.as_deref_mut() {
            faults.reset();
        }
        *self.cpu_pending_fetch = None;
        *self.cpu_pending_hw_irq = None;
        *self.smp_pending_fetch = None;
        self.cpu_stack.clear();
        if let Some(trace) = self.trace.as_deref_mut() {
            trace.abandon(0);
            trace.abandon(1);
        }
        if let Some(profile) = self.profile.as_deref_mut() {
            profile.cpus[0].reset();
            profile.cpus[1].reset();
        }
        if self.call_stack_enabled {
            self.smp_stack.clear();
        }
    }
}

fn cpu_watch_matches(rule: &Rule, event: &ProbeEvent) -> bool {
    if rule.source != CPU {
        return false;
    }
    if let RuleSelector::Access {
        addresses,
        kind: kind @ (AccessKind::Read | AccessKind::Write),
        value,
        ..
    } = &rule.selector
    {
        matches_access(event, addresses, *kind == AccessKind::Write, *value)
    } else {
        false
    }
}

#[allow(clippy::similar_names)]
fn smp_watch_matches(rule: &Rule, cycle: SpcCycle, role: SpcCycleRole) -> bool {
    if rule.source != SMP {
        return false;
    }
    if let RuleSelector::Access {
        addresses,
        kind: kind @ (AccessKind::Read | AccessKind::Write),
        value,
        ..
    } = &rule.selector
    {
        matches_spc_access(cycle, role, addresses, *kind == AccessKind::Write, *value)
    } else {
        false
    }
}

fn memory(space: AddressSpace) -> Option<Memory> {
    match space {
        WRAM => Some(Memory::Wram),
        SRAM => Some(Memory::Sram),
        ROM => Some(Memory::Rom),
        _ => region_for(space),
    }
}

pub(crate) static SA1_CPUS: [DebugCpu; 3] = [
    DebugCpu {
        source: CPU,
        name: "S-CPU",
        address_digits: 6,
        space: LOGICAL,
        ram_start: 0x7e_0000,
    },
    DebugCpu {
        source: SMP,
        name: "SPC700",
        address_digits: 4,
        space: SMP_LOGICAL,
        ram_start: 0,
    },
    DebugCpu {
        source: SA1,
        name: "SA-1",
        address_digits: 6,
        space: SA1_LOGICAL,
        ram_start: 0,
    },
];

static NEC_CPUS: [DebugCpu; 3] = [
    DebugCpu {
        source: CPU,
        name: "S-CPU",
        address_digits: 6,
        space: LOGICAL,
        ram_start: 0x7e_0000,
    },
    DebugCpu {
        source: SMP,
        name: "SPC700",
        address_digits: 4,
        space: SMP_LOGICAL,
        ram_start: 0,
    },
    DebugCpu {
        source: NEC_DSP,
        name: "NEC DSP",
        address_digits: 4,
        space: NEC_PRAM,
        ram_start: 0,
    },
];

static GSU_CPUS: [DebugCpu; 3] = [
    DebugCpu {
        source: CPU,
        name: "S-CPU",
        address_digits: 6,
        space: LOGICAL,
        ram_start: 0x7e_0000,
    },
    DebugCpu {
        source: SMP,
        name: "SPC700",
        address_digits: 4,
        space: SMP_LOGICAL,
        ram_start: 0,
    },
    DebugCpu {
        source: GSU,
        name: "Super FX",
        address_digits: 6,
        space: GSU_LOGICAL,
        ram_start: 0x70_0000,
    },
];

static CX4_CPUS: [DebugCpu; 3] = [
    DebugCpu {
        source: CPU,
        name: "S-CPU",
        address_digits: 6,
        space: LOGICAL,
        ram_start: 0x7e_0000,
    },
    DebugCpu {
        source: SMP,
        name: "SPC700",
        address_digits: 4,
        space: SMP_LOGICAL,
        ram_start: 0,
    },
    DebugCpu {
        source: CX4,
        name: "Cx4",
        address_digits: 6,
        space: CX4_PRAM,
        ram_start: 0,
    },
];

static ST018_CPUS: [DebugCpu; 3] = [
    DebugCpu {
        source: CPU,
        name: "S-CPU",
        address_digits: 6,
        space: LOGICAL,
        ram_start: 0x7e_0000,
    },
    DebugCpu {
        source: SMP,
        name: "SPC700",
        address_digits: 4,
        space: SMP_LOGICAL,
        ram_start: 0,
    },
    DebugCpu {
        source: ST018,
        name: "ST018",
        address_digits: 8,
        space: ST018_LOGICAL,
        ram_start: 0xe000_0000,
    },
];

static SGB_CPUS: [DebugCpu; 3] = [
    DebugCpu {
        source: CPU,
        name: "S-CPU",
        address_digits: 6,
        space: LOGICAL,
        ram_start: 0x7e_0000,
    },
    DebugCpu {
        source: SMP,
        name: "SPC700",
        address_digits: 4,
        space: SMP_LOGICAL,
        ram_start: 0,
    },
    DebugCpu {
        source: SGB,
        name: "SGB SM83",
        address_digits: 4,
        space: SGB_LOGICAL,
        ram_start: 0xc000,
    },
];

const SA1_SOURCES: &[(SourceId, &str)] = &[
    (CPU, "S-CPU"),
    (SMP, "SPC700"),
    (MDMA_CHANNELS[0], "DMA 0"),
    (MDMA_CHANNELS[1], "DMA 1"),
    (MDMA_CHANNELS[2], "DMA 2"),
    (MDMA_CHANNELS[3], "DMA 3"),
    (MDMA_CHANNELS[4], "DMA 4"),
    (MDMA_CHANNELS[5], "DMA 5"),
    (MDMA_CHANNELS[6], "DMA 6"),
    (MDMA_CHANNELS[7], "DMA 7"),
    (HDMA_CHANNELS[0], "HDMA 0"),
    (HDMA_CHANNELS[1], "HDMA 1"),
    (HDMA_CHANNELS[2], "HDMA 2"),
    (HDMA_CHANNELS[3], "HDMA 3"),
    (HDMA_CHANNELS[4], "HDMA 4"),
    (HDMA_CHANNELS[5], "HDMA 5"),
    (HDMA_CHANNELS[6], "HDMA 6"),
    (HDMA_CHANNELS[7], "HDMA 7"),
    (DEBUGGER, "Debugger"),
    (SDSP, "S-DSP"),
    (SA1, "SA-1"),
];

const NEC_SOURCES: &[(SourceId, &str)] = &[
    (CPU, "S-CPU"),
    (SMP, "SPC700"),
    (MDMA_CHANNELS[0], "DMA 0"),
    (MDMA_CHANNELS[1], "DMA 1"),
    (MDMA_CHANNELS[2], "DMA 2"),
    (MDMA_CHANNELS[3], "DMA 3"),
    (MDMA_CHANNELS[4], "DMA 4"),
    (MDMA_CHANNELS[5], "DMA 5"),
    (MDMA_CHANNELS[6], "DMA 6"),
    (MDMA_CHANNELS[7], "DMA 7"),
    (HDMA_CHANNELS[0], "HDMA 0"),
    (HDMA_CHANNELS[1], "HDMA 1"),
    (HDMA_CHANNELS[2], "HDMA 2"),
    (HDMA_CHANNELS[3], "HDMA 3"),
    (HDMA_CHANNELS[4], "HDMA 4"),
    (HDMA_CHANNELS[5], "HDMA 5"),
    (HDMA_CHANNELS[6], "HDMA 6"),
    (HDMA_CHANNELS[7], "HDMA 7"),
    (DEBUGGER, "Debugger"),
    (SDSP, "S-DSP"),
    (NEC_DSP, "NEC DSP"),
];

const GSU_SOURCES: &[(SourceId, &str)] = &[
    (CPU, "S-CPU"),
    (SMP, "SPC700"),
    (MDMA_CHANNELS[0], "DMA 0"),
    (MDMA_CHANNELS[1], "DMA 1"),
    (MDMA_CHANNELS[2], "DMA 2"),
    (MDMA_CHANNELS[3], "DMA 3"),
    (MDMA_CHANNELS[4], "DMA 4"),
    (MDMA_CHANNELS[5], "DMA 5"),
    (MDMA_CHANNELS[6], "DMA 6"),
    (MDMA_CHANNELS[7], "DMA 7"),
    (HDMA_CHANNELS[0], "HDMA 0"),
    (HDMA_CHANNELS[1], "HDMA 1"),
    (HDMA_CHANNELS[2], "HDMA 2"),
    (HDMA_CHANNELS[3], "HDMA 3"),
    (HDMA_CHANNELS[4], "HDMA 4"),
    (HDMA_CHANNELS[5], "HDMA 5"),
    (HDMA_CHANNELS[6], "HDMA 6"),
    (HDMA_CHANNELS[7], "HDMA 7"),
    (DEBUGGER, "Debugger"),
    (SDSP, "S-DSP"),
    (GSU, "Super FX"),
];

const CX4_SOURCES: &[(SourceId, &str)] = &[
    (CPU, "S-CPU"),
    (SMP, "SPC700"),
    (MDMA_CHANNELS[0], "DMA 0"),
    (MDMA_CHANNELS[1], "DMA 1"),
    (MDMA_CHANNELS[2], "DMA 2"),
    (MDMA_CHANNELS[3], "DMA 3"),
    (MDMA_CHANNELS[4], "DMA 4"),
    (MDMA_CHANNELS[5], "DMA 5"),
    (MDMA_CHANNELS[6], "DMA 6"),
    (MDMA_CHANNELS[7], "DMA 7"),
    (HDMA_CHANNELS[0], "HDMA 0"),
    (HDMA_CHANNELS[1], "HDMA 1"),
    (HDMA_CHANNELS[2], "HDMA 2"),
    (HDMA_CHANNELS[3], "HDMA 3"),
    (HDMA_CHANNELS[4], "HDMA 4"),
    (HDMA_CHANNELS[5], "HDMA 5"),
    (HDMA_CHANNELS[6], "HDMA 6"),
    (HDMA_CHANNELS[7], "HDMA 7"),
    (DEBUGGER, "Debugger"),
    (SDSP, "S-DSP"),
    (CX4, "Cx4"),
];

const ST018_SOURCES: &[(SourceId, &str)] = &[
    (CPU, "S-CPU"),
    (SMP, "SPC700"),
    (MDMA_CHANNELS[0], "DMA 0"),
    (MDMA_CHANNELS[1], "DMA 1"),
    (MDMA_CHANNELS[2], "DMA 2"),
    (MDMA_CHANNELS[3], "DMA 3"),
    (MDMA_CHANNELS[4], "DMA 4"),
    (MDMA_CHANNELS[5], "DMA 5"),
    (MDMA_CHANNELS[6], "DMA 6"),
    (MDMA_CHANNELS[7], "DMA 7"),
    (HDMA_CHANNELS[0], "HDMA 0"),
    (HDMA_CHANNELS[1], "HDMA 1"),
    (HDMA_CHANNELS[2], "HDMA 2"),
    (HDMA_CHANNELS[3], "HDMA 3"),
    (HDMA_CHANNELS[4], "HDMA 4"),
    (HDMA_CHANNELS[5], "HDMA 5"),
    (HDMA_CHANNELS[6], "HDMA 6"),
    (HDMA_CHANNELS[7], "HDMA 7"),
    (DEBUGGER, "Debugger"),
    (SDSP, "S-DSP"),
    (ST018, "ST018"),
];

const SGB_SOURCES: &[(SourceId, &str)] = &[
    (CPU, "S-CPU"),
    (SMP, "SPC700"),
    (MDMA_CHANNELS[0], "DMA 0"),
    (MDMA_CHANNELS[1], "DMA 1"),
    (MDMA_CHANNELS[2], "DMA 2"),
    (MDMA_CHANNELS[3], "DMA 3"),
    (MDMA_CHANNELS[4], "DMA 4"),
    (MDMA_CHANNELS[5], "DMA 5"),
    (MDMA_CHANNELS[6], "DMA 6"),
    (MDMA_CHANNELS[7], "DMA 7"),
    (HDMA_CHANNELS[0], "HDMA 0"),
    (HDMA_CHANNELS[1], "HDMA 1"),
    (HDMA_CHANNELS[2], "HDMA 2"),
    (HDMA_CHANNELS[3], "HDMA 3"),
    (HDMA_CHANNELS[4], "HDMA 4"),
    (HDMA_CHANNELS[5], "HDMA 5"),
    (HDMA_CHANNELS[6], "HDMA 6"),
    (HDMA_CHANNELS[7], "HDMA 7"),
    (DEBUGGER, "Debugger"),
    (SDSP, "S-DSP"),
    (SGB, "SGB SM83"),
];

const SA1_SPACES: &[(AddressSpace, &str)] = &[
    (LOGICAL, "S-CPU"),
    (WRAM, "WRAM"),
    (SRAM, "SRAM"),
    (ROM, "ROM"),
    (ARAM, "ARAM (physical)"),
    (SMP_LOGICAL, "SPC700 (logical)"),
    (DSP, "S-DSP registers"),
    (VRAM, "VRAM"),
    (CGRAM, "CGRAM"),
    (OAM, "OAM"),
    (PPU_PORTS, "PPU last write strobes"),
    (SA1_LOGICAL, "SA-1 (logical)"),
    (SA1_IRAM, "SA-1 I-RAM"),
    (SA1_BWRAM, "SA-1 BW-RAM"),
];

const NEC_SPACES: &[(AddressSpace, &str)] = &[
    (LOGICAL, "S-CPU"),
    (WRAM, "WRAM"),
    (SRAM, "SRAM"),
    (ROM, "ROM"),
    (ARAM, "ARAM (physical)"),
    (SMP_LOGICAL, "SPC700 (logical)"),
    (DSP, "S-DSP registers"),
    (VRAM, "VRAM"),
    (CGRAM, "CGRAM"),
    (OAM, "OAM"),
    (PPU_PORTS, "PPU last write strobes"),
    (NEC_PRAM, "NEC DSP Program ROM"),
    (NEC_DRAM, "NEC DSP Data RAM"),
    (NEC_DATA_ROM, "NEC DSP Data ROM"),
];

const GSU_SPACES: &[(AddressSpace, &str)] = &[
    (LOGICAL, "S-CPU"),
    (WRAM, "WRAM"),
    (SRAM, "SRAM"),
    (ROM, "ROM"),
    (ARAM, "ARAM (physical)"),
    (SMP_LOGICAL, "SPC700 (logical)"),
    (DSP, "S-DSP registers"),
    (VRAM, "VRAM"),
    (CGRAM, "CGRAM"),
    (OAM, "OAM"),
    (PPU_PORTS, "PPU last write strobes"),
    (GSU_LOGICAL, "Super FX (logical)"),
    (GSU_CACHE, "Super FX instruction cache"),
    (GSU_RAM, "Super FX Game Pak RAM"),
];

const CX4_SPACES: &[(AddressSpace, &str)] = &[
    (LOGICAL, "S-CPU"),
    (WRAM, "WRAM"),
    (SRAM, "SRAM"),
    (ROM, "ROM"),
    (ARAM, "ARAM (physical)"),
    (SMP_LOGICAL, "SPC700 (logical)"),
    (DSP, "S-DSP registers"),
    (VRAM, "VRAM"),
    (CGRAM, "CGRAM"),
    (OAM, "OAM"),
    (PPU_PORTS, "PPU last write strobes"),
    (CX4_PRAM, "Cx4 program cache"),
    (CX4_RAM, "Cx4 shared RAM"),
    (CX4_DATA_ROM, "Cx4 data ROM"),
];

const ST018_SPACES: &[(AddressSpace, &str)] = &[
    (LOGICAL, "S-CPU"),
    (WRAM, "WRAM"),
    (SRAM, "SRAM"),
    (ROM, "ROM"),
    (ARAM, "ARAM (physical)"),
    (SMP_LOGICAL, "SPC700 (logical)"),
    (DSP, "S-DSP registers"),
    (VRAM, "VRAM"),
    (CGRAM, "CGRAM"),
    (OAM, "OAM"),
    (PPU_PORTS, "PPU last write strobes"),
    (ST018_LOGICAL, "ST018 (logical)"),
    (ST018_PROG_ROM, "ST018 program ROM"),
    (ST018_DATA_ROM, "ST018 data ROM"),
    (ST018_RAM, "ST018 work RAM"),
];

const BSX_SPACES: &[(AddressSpace, &str)] = &[
    (LOGICAL, "S-CPU"),
    (WRAM, "WRAM"),
    (SRAM, "SRAM"),
    (ROM, "ROM"),
    (ARAM, "ARAM (physical)"),
    (SMP_LOGICAL, "SPC700 (logical)"),
    (DSP, "S-DSP registers"),
    (VRAM, "VRAM"),
    (CGRAM, "CGRAM"),
    (OAM, "OAM"),
    (PPU_PORTS, "PPU last write strobes"),
    (BSX_PSRAM, "BS-X PSRAM"),
    (BSX_FLASH, "BS-X Memory Pack"),
];

const SUFAMI_TURBO_SPACES: &[(AddressSpace, &str)] = &[
    (LOGICAL, "S-CPU"),
    (WRAM, "WRAM"),
    (SRAM, "SRAM"),
    (ROM, "ROM"),
    (ARAM, "ARAM (physical)"),
    (SMP_LOGICAL, "SPC700 (logical)"),
    (DSP, "S-DSP registers"),
    (VRAM, "VRAM"),
    (CGRAM, "CGRAM"),
    (OAM, "OAM"),
    (PPU_PORTS, "PPU last write strobes"),
    (ST_SLOT_A_ROM, "Sufami Turbo Slot A ROM"),
    (ST_SLOT_A_SRAM, "Sufami Turbo Slot A SRAM"),
    (ST_SLOT_B_ROM, "Sufami Turbo Slot B ROM"),
    (ST_SLOT_B_SRAM, "Sufami Turbo Slot B SRAM"),
];

const XBAND_SPACES: &[(AddressSpace, &str)] = &[
    (LOGICAL, "S-CPU"),
    (WRAM, "WRAM"),
    (SRAM, "SRAM"),
    (ROM, "ROM"),
    (ARAM, "ARAM (physical)"),
    (SMP_LOGICAL, "SPC700 (logical)"),
    (DSP, "S-DSP registers"),
    (VRAM, "VRAM"),
    (CGRAM, "CGRAM"),
    (OAM, "OAM"),
    (PPU_PORTS, "PPU last write strobes"),
    (XBAND_ROM, "XBAND ROM"),
    (XBAND_SRAM, "XBAND SRAM"),
];

const SGB_SPACES: &[(AddressSpace, &str)] = &[
    (LOGICAL, "S-CPU"),
    (WRAM, "WRAM"),
    (SRAM, "SRAM"),
    (ROM, "ROM"),
    (ARAM, "ARAM (physical)"),
    (SMP_LOGICAL, "SPC700 (logical)"),
    (DSP, "S-DSP registers"),
    (VRAM, "VRAM"),
    (CGRAM, "CGRAM"),
    (OAM, "OAM"),
    (PPU_PORTS, "PPU last write strobes"),
    (SGB_LOGICAL, "SGB SM83 (logical)"),
    (SGB_ROM, "SGB GB ROM"),
    (SGB_WRAM, "SGB GB WRAM"),
    (SGB_HRAM, "SGB GB HRAM"),
    (SGB_VRAM, "SGB GB VRAM"),
    (SGB_OAM, "SGB GB OAM"),
    (SGB_CART_RAM, "SGB GB Cart RAM"),
];

const XBAND_NEC_SPACES: &[(AddressSpace, &str)] = &[
    (LOGICAL, "S-CPU"),
    (WRAM, "WRAM"),
    (SRAM, "SRAM"),
    (ROM, "ROM"),
    (ARAM, "ARAM (physical)"),
    (SMP_LOGICAL, "SPC700 (logical)"),
    (DSP, "S-DSP registers"),
    (VRAM, "VRAM"),
    (CGRAM, "CGRAM"),
    (OAM, "OAM"),
    (PPU_PORTS, "PPU last write strobes"),
    (NEC_PRAM, "NEC DSP program ROM"),
    (NEC_DRAM, "NEC DSP data RAM"),
    (NEC_DATA_ROM, "NEC DSP data ROM"),
    (XBAND_ROM, "XBAND ROM"),
    (XBAND_SRAM, "XBAND SRAM"),
];

impl Probe for SnesDebugSession {
    fn snes_ext(&self) -> Option<&dyn top_host_api::SnesProbeExt> {
        Some(self)
    }

    fn snes_ext_mut(&mut self) -> Option<&mut dyn top_host_api::SnesProbeExt> {
        Some(self)
    }

    fn snes_hw_supported(&self) -> bool {
        true
    }

    fn snes_register_view(&self) -> Result<top_host_api::SnesRegisterView, DebugError> {
        Ok(snes_hw::registers(&self.system, self.events.as_deref()))
    }

    fn snes_audio_view(&self) -> Result<top_host_api::SnesAudioView, DebugError> {
        Ok(snes_hw::audio(
            &self.system,
            self.events.as_deref(),
            &self.audio_tools,
        ))
    }

    fn set_snes_voice_mix(&mut self, mix: top_host_api::SnesVoiceMix) -> Result<(), DebugError> {
        self.audio_tools.mix = mix;
        Ok(())
    }

    fn snes_brr_sample(&self, source: u8) -> Result<top_host_api::SnesBrrSample, DebugError> {
        Ok(snes_hw::brr(&self.system, source))
    }

    fn snes_capture_spc(&self, tags: &top_host_api::SnesSpcTags) -> Result<Vec<u8>, DebugError> {
        snes_hw::spc(&self.system, tags)
    }

    fn set_snes_spc_capture(
        &mut self,
        tags: Option<top_host_api::SnesSpcTags>,
    ) -> Result<(), DebugError> {
        self.audio_tools.set_capture(&self.system, tags);
        Ok(())
    }

    fn snes_spc_download(&self) -> Result<Vec<u8>, DebugError> {
        self.audio_tools.download()
    }

    fn snes_events_tracking(&self) -> Option<bool> {
        Some(self.events.is_some())
    }

    fn set_snes_events(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.events.get_or_insert_with(Box::default);
        } else {
            self.events = None;
        }
        Ok(())
    }

    fn snes_events_view(&self) -> Result<top_host_api::SnesEventsView, DebugError> {
        self.events
            .as_ref()
            .map(|events| events.view(self.system.cut(), self.system.snes_at_field_boundary()))
            .ok_or(DebugError::Unavailable)
    }

    fn clear_snes_events(&mut self) -> Result<(), DebugError> {
        self.events.as_mut().ok_or(DebugError::Unavailable)?.clear();
        Ok(())
    }

    fn call_history(&self, master: SourceId) -> Option<CallHistory> {
        if !self.call_stack_enabled && !self.calls_tracked {
            return None;
        }
        match master {
            CPU => Some(self.cpu_stack.history()),
            SMP => Some(self.smp_stack.history()),
            _ => None,
        }
    }

    fn cpus(&self) -> &[DebugCpu] {
        if self.system.snes_gsu().is_some() {
            &GSU_CPUS
        } else if self.system.snes_sa1_registers().is_some() {
            &SA1_CPUS
        } else if self.system.snes_has_nec_dsp() {
            &NEC_CPUS
        } else if self.system.snes_has_cx4() {
            &CX4_CPUS
        } else if self.system.snes_has_st018() {
            &ST018_CPUS
        } else if self.system.snes_has_sgb() {
            &SGB_CPUS
        } else {
            &SA1_CPUS[..2]
        }
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        if self.system.snes_gsu().is_some() {
            GSU_SOURCES
        } else if self.system.snes_sa1_registers().is_some() {
            SA1_SOURCES
        } else if self.system.snes_has_nec_dsp() {
            NEC_SOURCES
        } else if self.system.snes_has_cx4() {
            CX4_SOURCES
        } else if self.system.snes_has_st018() {
            ST018_SOURCES
        } else if self.system.snes_has_sgb() {
            SGB_SOURCES
        } else {
            &SA1_SOURCES[..SA1_SOURCES.len() - 1]
        }
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        if self.system.snes_has_xband() {
            if self.system.snes_has_nec_dsp() {
                XBAND_NEC_SPACES
            } else {
                XBAND_SPACES
            }
        } else if self.system.snes_gsu().is_some() {
            GSU_SPACES
        } else if self.system.snes_sa1_registers().is_some() {
            SA1_SPACES
        } else if self.system.snes_has_nec_dsp() {
            NEC_SPACES
        } else if self.system.snes_has_cx4() {
            CX4_SPACES
        } else if self.system.snes_has_st018() {
            ST018_SPACES
        } else if self.system.snes_has_bsx() {
            BSX_SPACES
        } else if self.system.snes_has_sufami_turbo() {
            SUFAMI_TURBO_SPACES
        } else if self.system.snes_has_sgb() {
            SGB_SPACES
        } else {
            &SA1_SPACES[..SA1_SPACES.len() - 3]
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        EDITABLE
            .into_iter()
            .filter(|&space| self.memory_len(space).is_some_and(|len| len != 0))
            .collect()
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            GSU_LOGICAL => self.system.snes_gsu().map(|_| 0x80_0000),
            GSU_CACHE => u64::try_from(self.system.snes_gsu_cache()?.len()).ok(),
            GSU_RAM => {
                self.system.snes_gsu()?;
                u64::try_from(self.system.snes_memory(Memory::Sram).len()).ok()
            }
            SMP_LOGICAL => Some(0x1_0000),
            DSP => Some(128),
            PPU_PORTS => Some(0x34),
            NEC_PRAM => self
                .system
                .snes_nec_prog_rom()
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            NEC_DRAM => self
                .system
                .snes_nec_dram()
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            NEC_DATA_ROM => self
                .system
                .snes_nec_data_rom()
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            CX4_PRAM => self
                .system
                .snes_cx4_pram()
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            CX4_RAM => self
                .system
                .snes_cx4_ram()
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            CX4_DATA_ROM => self
                .system
                .snes_cx4_data_rom()
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            ST018_LOGICAL => self.system.snes_has_st018().then_some(0x1_0000_0000),
            ST018_PROG_ROM | ST018_DATA_ROM | ST018_RAM => {
                u64::try_from(self.st018_memory(space)?.len()).ok()
            }
            SA1_LOGICAL => self.system.snes_sa1_registers().map(|_| 0x100_0000),
            SA1_IRAM => u64::try_from(self.system.snes_sa1_iram()?.len()).ok(),
            SA1_BWRAM => {
                self.system.snes_sa1_registers()?;
                u64::try_from(self.system.snes_memory(Memory::Sram).len()).ok()
            }
            BSX_PSRAM => self
                .system
                .snes_bsx_psram()
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            BSX_FLASH => self
                .system
                .snes_bsx_flash()
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            ST_SLOT_A_ROM => self
                .system
                .snes_sufami_slot_rom(SufamiSlotId::SlotA)
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            ST_SLOT_A_SRAM => self
                .system
                .snes_sufami_slot_sram(SufamiSlotId::SlotA)
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            ST_SLOT_B_ROM => self
                .system
                .snes_sufami_slot_rom(SufamiSlotId::SlotB)
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            ST_SLOT_B_SRAM => self
                .system
                .snes_sufami_slot_sram(SufamiSlotId::SlotB)
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            XBAND_ROM => self
                .system
                .snes_xband_rom()
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            XBAND_SRAM => self
                .system
                .snes_xband_sram()
                .and_then(|bytes| u64::try_from(bytes.len()).ok()),
            SGB_LOGICAL => self.system.snes_has_sgb().then_some(0x1_0000),
            SGB_ROM | SGB_WRAM | SGB_HRAM | SGB_VRAM | SGB_OAM | SGB_CART_RAM => {
                u64::try_from(self.sgb_memory(space)?.len()).ok()
            }
            _ => u64::try_from(self.system.snes_memory(memory(space)?).len()).ok(),
        }
    }

    fn beam(&self) -> Option<BeamPosition> {
        let beam = self.system.snes_beam();
        Some(BeamPosition {
            frame: beam.frame,
            line: beam.v,
            clock: beam.master_clock,
            held: false,
        })
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        let pc = match master {
            CPU => self.system.snes_pc(),
            SMP => u32::from(self.system.snes_spc_pc()),
            NEC_DSP => u32::from(self.system.snes_nec_pc().ok_or(DebugError::InvalidTarget)?),
            CX4 => self.system.snes_cx4_pc().ok_or(DebugError::InvalidTarget)?,
            ST018 => self
                .system
                .snes_st018_pc()
                .ok_or(DebugError::InvalidTarget)?,
            SGB => u32::from(
                self.system
                    .snes_sgb_sm83_pc()
                    .ok_or(DebugError::InvalidTarget)?,
            ),
            SA1 => {
                let reg = self
                    .system
                    .snes_sa1_registers()
                    .ok_or(DebugError::Unavailable)?;
                (u32::from(reg.k) << 16) | u32::from(reg.pc)
            }
            GSU => self.system.snes_gsu().ok_or(DebugError::Unavailable)?.pc(),
            _ => return Err(DebugError::InvalidTarget),
        };
        let row = self
            .decode_source(master, pc)
            .ok_or(DebugError::Unavailable)?;
        Ok(Location {
            pc,
            bytes: row.bytes,
            complete: true,
            label: self.resolve_symbol(master, pc),
        })
    }

    fn listing(
        &self,
        master: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        let valid_master = matches!(master, CPU | SMP | SA1 | GSU)
            || (master == NEC_DSP && self.system.snes_has_nec_dsp())
            || (master == CX4 && self.system.snes_has_cx4())
            || (master == ST018 && self.system.snes_has_st018())
            || (master == SGB && self.system.snes_has_sgb());
        if !valid_master || rows > 4096 {
            return Err(DebugError::InvalidTarget);
        }
        (0..rows)
            .map(|_| {
                let row = self
                    .decode_source(master, pc)
                    .ok_or(DebugError::InvalidTarget)?;
                pc = row.next;
                Ok(ListingLine {
                    pc: row.pc,
                    bytes: row.bytes,
                    label: self.resolve_symbol(master, row.pc),
                    text: row.text,
                    target: row
                        .target
                        .and_then(|target| self.resolve_symbol(master, target)),
                })
            })
            .collect()
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        match master {
            CPU => self
                .system
                .snes_disassemble_bytes_with_flags(pc, bytes, self.effective_width_flags(pc))
                .map(|op| op.to_string()),
            SA1 => self
                .system
                .snes_disassemble_bytes_with_flags(
                    pc,
                    bytes,
                    CpuWidthFlags::from_registers(self.system.snes_sa1_registers()?),
                )
                .map(|op| op.to_string()),
            SMP => self
                .system
                .snes_spc_disassemble_bytes(u16::try_from(pc).ok()?, bytes)
                .map(|(_, text)| text),
            NEC_DSP => self
                .system
                .snes_nec_disassemble_bytes(u16::try_from(pc).ok()?, bytes),
            CX4 => self.system.snes_cx4_disassemble_bytes(bytes),
            ST018 => self
                .system
                .snes_st018_disassemble_bytes(pc, bytes)
                .map(|op| op.to_string()),
            SGB => self
                .system
                .snes_has_sgb()
                .then(|| {
                    let pc16 = u16::try_from(pc).ok()?;
                    top_probe::gb::decode_bytes(pc16, bytes).map(|op| op.text)
                })
                .flatten(),
            GSU => self
                .system
                .snes_gsu_disassemble_bytes(pc, bytes)
                .map(|(_, text)| text),
            _ => None,
        }
    }

    fn symbol_at(&self, master: SourceId, pc: u32, _bank: Option<u16>) -> Option<(String, u32)> {
        self.resolve_symbol(master, pc)
    }

    fn space_symbol(&self, space: AddressSpace, offset: u64) -> Option<(String, u32)> {
        self.resolve_space_symbol(space, offset)
    }

    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<SourceView> {
        self.snes_source_view(master, pc, interleaved)
    }

    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        self.snes_break_at_label(name)
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        if master == NEC_DSP {
            return self.nec_registers();
        }
        if master == CX4 {
            return self.cx4_registers();
        }
        if master == ST018 {
            return self.st018_registers();
        }
        if master == SGB {
            return self.sgb_registers();
        }
        if master == SMP {
            return Ok(spc_registers(&self.system));
        }
        if master == GSU {
            const NAMES: [&str; 16] = [
                "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12",
                "R13", "R14", "R15",
            ];
            let state = self.system.snes_gsu().ok_or(DebugError::Unavailable)?;
            let mut out: Vec<_> = NAMES
                .into_iter()
                .zip(state.registers())
                .map(|(name, value)| Register {
                    name,
                    value: u64::from(value),
                    bits: 16,
                })
                .collect();
            out.push(Register {
                name: "SFR",
                value: u64::from(state.status()),
                bits: 16,
            });
            return Ok(out);
        }
        let reg = match master {
            CPU => self.system.snes_registers(),
            SA1 => self
                .system
                .snes_sa1_registers()
                .ok_or(DebugError::Unavailable)?,
            _ => return Err(DebugError::InvalidTarget),
        };
        let beam = (master == CPU).then(|| self.system.snes_beam());
        Ok(cpu_registers(reg, beam))
    }

    #[allow(clippy::too_many_lines)]
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space == ST018_LOGICAL {
            return self.peek_st018_logical(address, out);
        }
        let address = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = address
            .checked_add(out.len())
            .ok_or(DebugError::InvalidTarget)?;
        if space == GSU_LOGICAL && end <= 0x80_0000 {
            for (addr, byte) in (address..end).zip(out) {
                *byte = self
                    .system
                    .snes_gsu_peek(u32::try_from(addr).map_err(|_| DebugError::InvalidTarget)?)
                    .ok_or(DebugError::Unavailable)?;
            }
        } else if matches!(space, GSU_CACHE | GSU_RAM) {
            let bytes = if space == GSU_CACHE {
                self.system
                    .snes_gsu_cache()
                    .ok_or(DebugError::Unavailable)?
            } else {
                self.system.snes_gsu().ok_or(DebugError::Unavailable)?;
                self.system.snes_memory(Memory::Sram)
            };
            out.copy_from_slice(bytes.get(address..end).ok_or(DebugError::InvalidTarget)?);
        } else if let Some(region) = memory(space) {
            let bytes = self
                .system
                .snes_memory(region)
                .get(address..end)
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes);
        } else if matches!(space, SA1_IRAM | SA1_BWRAM) {
            let iram = self.system.snes_sa1_iram().ok_or(DebugError::Unavailable)?;
            let bytes = if space == SA1_IRAM {
                iram
            } else {
                self.system.snes_memory(Memory::Sram)
            };
            out.copy_from_slice(bytes.get(address..end).ok_or(DebugError::InvalidTarget)?);
        } else if space == SA1_LOGICAL && end <= 0x100_0000 {
            self.system
                .snes_sa1_registers()
                .ok_or(DebugError::Unavailable)?;
            for (addr, byte) in (address..end).zip(out) {
                *byte = self
                    .system
                    .snes_sa1_peek(u32::try_from(addr).map_err(|_| DebugError::InvalidTarget)?)
                    .ok_or(DebugError::InvalidTarget)?;
            }
        } else if space == SMP_LOGICAL && end <= 0x1_0000 {
            for (addr, byte) in (address..end).zip(out) {
                *byte = self
                    .system
                    .snes_spc_peek(u16::try_from(addr).map_err(|_| DebugError::InvalidTarget)?);
            }
        } else if space == PPU_PORTS && end <= 0x34 {
            let mut values = [0; 0x34];
            for (offset, value) in (address..end).zip(&mut values) {
                let register =
                    u16::try_from(offset).map_err(|_| DebugError::InvalidTarget)? + 0x2100;
                *value = self
                    .system
                    .snes_last_ppu_write(register)
                    .ok_or(DebugError::Unavailable)?
                    .value;
            }
            out.copy_from_slice(&values[..out.len()]);
        } else if space == DSP && end <= 128 {
            for (addr, byte) in (address..end).zip(out) {
                *byte = self
                    .system
                    .snes_dsp_peek(u8::try_from(addr).map_err(|_| DebugError::InvalidTarget)?);
            }
        } else if matches!(space, NEC_PRAM | NEC_DRAM | NEC_DATA_ROM) {
            return self.peek_nec(space, address, end, out);
        } else if matches!(space, CX4_PRAM | CX4_RAM | CX4_DATA_ROM) {
            return self.peek_cx4(space, address, end, out);
        } else if let Some(bytes) = self.st018_memory(space) {
            out.copy_from_slice(bytes.get(address..end).ok_or(DebugError::InvalidTarget)?);
        } else if matches!(space, BSX_PSRAM | BSX_FLASH) {
            return self.peek_bsx(space, address, end, out);
        } else if matches!(
            space,
            ST_SLOT_A_ROM | ST_SLOT_A_SRAM | ST_SLOT_B_ROM | ST_SLOT_B_SRAM
        ) {
            return self.peek_sufami_turbo(space, address, end, out);
        } else if matches!(space, XBAND_ROM | XBAND_SRAM) {
            return self.peek_xband(space, address, end, out);
        } else if space == SGB_LOGICAL {
            return self.peek_sgb_logical(address, end, out);
        } else if let Some(bytes) = self.sgb_memory(space) {
            out.copy_from_slice(bytes.get(address..end).ok_or(DebugError::InvalidTarget)?);
        } else if space == LOGICAL && end <= 0x100_0000 {
            let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            for (addr, byte) in (start..).zip(out) {
                *byte = self
                    .system
                    .snes_peek(addr)
                    .ok_or(DebugError::InvalidTarget)?;
            }
        } else {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.validate_rule(&rule)?;
        let id = self.allocate()?;
        self.rules.insert(id, rule);
        Ok(id)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.validate_rule(&rule)?;
        if !self.rules.contains_key(&id) {
            return Err(DebugError::UnknownRule);
        }
        let fresh = self.allocate()?;
        let _ = self.rules.remove(&id);
        self.rules.insert(fresh, rule);
        Ok(fresh)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.step.is_some_and(|(step_id, _)| id == step_id) {
            self.step = None;
            self.resume = None;
        } else if self.field_step == Some(id) {
            self.field_step = None;
        } else if self.rules.remove(&id).is_none() {
            return Err(DebugError::UnknownRule);
        }
        Ok(())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.rules
            .iter()
            .map(|(id, rule)| (*id, rule.clone()))
            .collect()
    }

    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.is_observing() || !self.tools.freezes.is_empty()
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        if self.played && unit == StepUnit::Field {
            let id = self.allocate()?;
            self.step = None;
            self.field_step = Some(id);
            return Ok(id);
        }
        let kind = match unit {
            StepUnit::Instruction { master } if matches!(master, CPU | SMP) => {
                StepKind::Into(master)
            }
            StepUnit::Instruction { master: NEC_DSP } if self.system.snes_has_nec_dsp() => {
                StepKind::Into(NEC_DSP)
            }
            StepUnit::Instruction { master: CX4 } if self.system.snes_has_cx4() => {
                StepKind::Into(CX4)
            }
            StepUnit::Instruction { master: ST018 } if self.system.snes_has_st018() => {
                StepKind::Into(ST018)
            }
            StepUnit::RunTo { master: ST018, pc }
                if pc.trailing_zeros() >= 2 && self.system.snes_has_st018() =>
            {
                StepKind::RunTo(ST018, pc)
            }
            StepUnit::RunTo { master: CPU, pc } if pc <= 0xff_ffff => StepKind::RunTo(CPU, pc),
            StepUnit::RunTo { master: GSU, pc }
                if pc <= 0x7f_ffff && self.system.snes_gsu().is_some() =>
            {
                StepKind::RunTo(GSU, pc)
            }
            StepUnit::RunTo { master: CX4, pc }
                if pc <= CX4_MAX_LOGICAL_PC && self.system.snes_has_cx4() =>
            {
                StepKind::RunTo(CX4, pc)
            }
            StepUnit::RunTo { master: SMP, pc } if u16::try_from(pc).is_ok() => {
                StepKind::RunTo(SMP, pc)
            }
            StepUnit::RunTo {
                master: NEC_DSP,
                pc,
            } if self
                .system
                .snes_nec_variant()
                .is_some_and(|variant| pc <= u32::from(variant.prog_mask())) =>
            {
                StepKind::RunTo(NEC_DSP, pc)
            }
            StepUnit::Over { master } if matches!(master, CPU | SMP) => self.step_over(master),
            StepUnit::Out { master: CPU } => {
                let regs = self.system.snes_registers();
                StepKind::Out {
                    master: CPU,
                    caller_sp: regs.s,
                    emulation: regs.e,
                }
            }
            StepUnit::Out { master: SMP } => StepKind::Out {
                master: SMP,
                caller_sp: u16::from(self.system.snes_spc_registers().sp),
                emulation: false,
            },
            StepUnit::Instruction { .. }
            | StepUnit::RunTo { .. }
            | StepUnit::Over { .. }
            | StepUnit::Out { .. } => return Err(DebugError::InvalidTarget),
            StepUnit::Line
            | StepUnit::Field
            | StepUnit::Beam(_)
            | StepUnit::Source { .. }
            | StepUnit::MariaZone
            | StepUnit::MariaDli
            | StepUnit::BranchAndDelaySlot { .. } => {
                return Err(DebugError::Unsupported);
            }
        };
        let id = self.allocate()?;
        self.field_step = None;
        self.step = Some((id, Step { unit, kind }));
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.step = None;
        Ok(self.system.cut())
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(self.tools.writers.is_some())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled && self.tools.writers.is_none() {
            let lengths = [
                (WRAM, self.system.snes_memory(Memory::Wram).len()),
                (SRAM, self.system.snes_memory(Memory::Sram).len()),
                (ARAM, self.system.snes_memory(Memory::Aram).len()),
                (PPU_PORTS, 0x34),
            ];
            self.tools.writers = Some(PhysicalWriters::new(self.system.cut(), &lengths));
        } else if !enabled {
            self.tools.writers = None;
        }
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        let key = match space {
            LOGICAL => {
                let addr = u32::try_from(address).ok()?;
                if let Some((region, offset)) = self.system.snes_backing(addr) {
                    (space_for(region), u64::try_from(offset).ok()?)
                } else {
                    let [lo, hi, bank, _] = addr.to_le_bytes();
                    if bank & 0x40 != 0 {
                        return None;
                    }
                    let offset = u16::from_le_bytes([lo, hi]).checked_sub(0x2100)?;
                    (PPU_PORTS, u64::from(offset))
                }
            }
            SMP_LOGICAL
                if !(0xf0..=0xff).contains(&address)
                    && (!self.system.snes_spc_ipl_enabled() || address < 0xffc0) =>
            {
                (ARAM, address)
            }
            _ => (space, address),
        };
        (physical_writer_space(key.0) && key.1 < self.memory_len(key.0)?).then_some(key)
    }

    fn last_writer(&self, space: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        if !physical_writer_space(space) {
            return Err(DebugError::Unsupported);
        }
        self.tools
            .writers
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .last_writer(space, offset)
    }

    fn evaluate_expression(&self, master: SourceId, text: &str) -> Result<i64, DebugError> {
        use top_probe::expression::{Context, Expression, Selector, SnesCpu};
        let cpu = match master {
            CPU => SnesCpu::Main,
            SMP => SnesCpu::Sound,
            _ => return Err(DebugError::InvalidTarget),
        };
        let expression =
            Expression::compile_for(text, Selector::Snes(cpu), None).map_err(|error| {
                DebugError::InvalidCondition {
                    offset: error.offset,
                }
            })?;
        expression
            .evaluate(&Context::SnesStop {
                system: &self.system,
                cpu,
            })
            .map_err(|_| DebugError::Unavailable)
    }

    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        let (source, len) = match space {
            LOGICAL => (CPU, 0x100_0000),
            SMP_LOGICAL => (SMP, 0x1_0000),
            _ => (
                CPU,
                self.memory_len(space).ok_or(DebugError::InvalidTarget)?,
            ),
        };
        let value = self.evaluate_expression(source, text)?;
        u64::try_from(value)
            .ok()
            .filter(|&address| address < len)
            .ok_or(DebugError::InvalidTarget)
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        let search = Search::start(
            request,
            self.system.cut(),
            self.search_storage(request.space)?,
        )?;
        let summary = search.summary();
        self.tools.search = Some(Box::new(search));
        Ok(summary)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        let search = self.tools.search.as_mut().ok_or(DebugError::Unavailable)?;
        let region = region_for(search.space()).ok_or(DebugError::InvalidTarget)?;
        search.refine(
            refinement,
            self.system.cut(),
            self.system.snes_memory(region),
        )
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.tools
            .search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.tools.search = None;
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        let search = self.tools.search.as_ref().ok_or(DebugError::Unavailable)?;
        let space = search.space();
        let len = search.verify_freeze(
            revision,
            self.system.cut(),
            address,
            self.search_storage(space)?,
        )?;
        self.register_freeze(space, address, len)
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.register_freeze(space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        let index = self
            .tools
            .freezes
            .iter()
            .position(|freeze| freeze.id == id)
            .ok_or(DebugError::InvalidTarget)?;
        let _ = self.tools.freezes.remove(index);
        Ok(())
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.tools.freezes.clone()
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.tools.freezes.clear();
        Ok(())
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.gdb_write(space, address, lanes, value, at)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.gdb_write_bytes(space, address, bytes, at)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.edit_memory_with_origin(space, address, bytes, MutationOrigin::UserEdit)
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_or_redo(true)
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_or_redo(false)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        Some(
            self.mutations
                .view(self.system.cut(), self.system.snes_debug_epoch()),
        )
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        let _ = self.poke_registers_with_origin(
            pokes,
            MutationOrigin::RegisterPoke,
            EntryKind::Normal,
        )?;
        Ok(())
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        let base = CPU_MASK.union(SMP_MASK);
        if self.system.snes_sa1_registers().is_some() {
            base.union(SA1_MASK)
        } else {
            base
        }
    }

    fn trace_cpu_choices(&self) -> Vec<(TraceCpuMask, &'static str)> {
        let mut cpus = Vec::from([(CPU_MASK, "S-CPU"), (SMP_MASK, "SPC700")]);
        if self.system.snes_sa1_registers().is_some() {
            cpus.push((SA1_MASK, "SA-1"));
        }
        cpus
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.tools.trace.as_ref().map(|trace| trace.ring.config())
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        if config.is_some_and(|config| !config.is_valid_for(self.trace_cpus())) {
            return Err(DebugError::InvalidTarget);
        }
        if config == self.trace_config() {
            return Ok(());
        }
        if let Some(trace) = self.tools.trace.take() {
            self.tools.trace_seq = trace.ring.next_seq();
            self.tools.trace_epoch = self.tools.trace_epoch.wrapping_add(1);
        }
        self.tools.trace = config.map(|config| {
            Box::new(SnesTrace::new(
                config,
                self.tools.trace_epoch,
                self.tools.trace_seq,
            ))
        });
        Ok(())
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        Ok(self.tools.trace.as_ref().map_or_else(
            || TraceLogView {
                epoch: self.tools.trace_epoch,
                ..TraceLogView::default()
            },
            |trace| trace.ring.view(),
        ))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        let trace = self.tools.trace.as_mut().ok_or(DebugError::Unavailable)?;
        self.tools.trace_epoch = self.tools.trace_epoch.wrapping_add(1);
        trace.clear(self.tools.trace_epoch);
        Ok(())
    }

    fn disassemble_trace(&self, entry: &TraceEntry) -> Option<String> {
        if matches!(entry.source, CPU | SA1)
            && let Some([e, m, x]) = entry.snes.and_then(|detail| detail.emx)
        {
            self.system
                .snes_disassemble_bytes_with_flags(
                    entry.pc,
                    entry.instruction_bytes(),
                    CpuWidthFlags { e, m, x },
                )
                .map(|op| op.to_string())
        } else {
            self.disassemble(entry.source, entry.pc, entry.instruction_bytes())
        }
    }

    fn profiler_enabled(&self) -> Option<bool> {
        Some(self.tools.profiler.is_some())
    }

    fn set_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled != self.tools.profiler.is_some() {
            self.tools.profile_epoch = self.tools.profile_epoch.wrapping_add(1);
            self.tools.profiler =
                enabled.then(|| Box::new(SnesProfiler::new(self.tools.profile_epoch)));
            if !self.call_stack_enabled {
                self.cpu_stack.clear();
                self.smp_stack.clear();
            }
        }
        Ok(())
    }

    fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        self.tools
            .profiler
            .as_ref()
            .map(|profile| profile.view())
            .ok_or(DebugError::Unavailable)
    }

    fn clear_profiler(&mut self) -> Result<(), DebugError> {
        let profile = self
            .tools
            .profiler
            .as_mut()
            .ok_or(DebugError::Unavailable)?;
        self.tools.profile_epoch = self.tools.profile_epoch.wrapping_add(1);
        **profile = SnesProfiler::new(self.tools.profile_epoch);
        Ok(())
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.cdl.as_ref().map(SnesCdl::config)
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        match config {
            None => {
                if let Some(cdl) = self.cdl.take() {
                    self.cdl_epoch = cdl.epoch().wrapping_add(1);
                }
            }
            Some(config) if !SnesCdl::valid(config) => return Err(DebugError::InvalidTarget),
            Some(config) => {
                let rom_len = self.system.snes_memory(Memory::Rom).len();
                let sram_len = self.system.snes_memory(Memory::Sram).len();
                if let Some(cdl) = &mut self.cdl {
                    let next_epoch = cdl.epoch().wrapping_add(1);
                    if cdl.reconfigure(config, rom_len, sram_len, next_epoch) {
                        self.cdl_epoch = next_epoch;
                    }
                } else {
                    self.cdl = Some(SnesCdl::new(config, rom_len, sram_len, self.cdl_epoch));
                }
            }
        }
        Ok(())
    }

    fn cdl_read(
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

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        Ok(self.cdl.as_ref().map_or_else(
            || CdlSummary {
                epoch: self.cdl_epoch,
                ..CdlSummary::default()
            },
            SnesCdl::summary,
        ))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        let cdl = self.cdl.as_mut().ok_or(DebugError::Unavailable)?;
        self.cdl_epoch = cdl.epoch().wrapping_add(1);
        cdl.clear(self.cdl_epoch);
        Ok(())
    }

    fn snes_ppu_supported(&self) -> bool {
        true
    }

    fn snes_ppu_view(&self) -> Result<SnesPpuView, DebugError> {
        Ok(snes_ppu::snapshot(&self.system, self.ppu_layer_mask))
    }

    fn snes_ppu_layer_mask(&self) -> Option<SnesPpuLayerMask> {
        Some(self.ppu_layer_mask)
    }

    fn set_snes_ppu_layer_mask(&mut self, mask: SnesPpuLayerMask) -> Result<(), DebugError> {
        self.ppu_layer_mask = mask.normalized();
        Ok(())
    }

    fn snes_ppu_edit_cgram(&mut self, index: u8, bgr555: u16) -> Result<(), DebugError> {
        self.edit_cgram_color(index, bgr555)
    }
}

pub(crate) fn spc_registers(system: &System<Snes>) -> Vec<Register> {
    let reg = system.snes_spc_registers();
    [
        ("PC", u64::from(reg.pc), 16),
        ("A", reg.a.into(), 8),
        ("X", reg.x.into(), 8),
        ("Y", reg.y.into(), 8),
        ("SP", reg.sp.into(), 8),
        ("PSW", reg.psw.into(), 8),
    ]
    .into_iter()
    .map(|(name, value, bits)| Register { name, value, bits })
    .collect()
}

pub(crate) fn cpu_registers(
    reg: CpuRegisters,
    beam: Option<top_core::snes::Beam>,
) -> Vec<Register> {
    let mut registers: Vec<Register> = [
        ("PC", u64::from(reg.k) << 16 | u64::from(reg.pc), 24),
        ("A", reg.a.into(), 16),
        ("X", reg.x.into(), 16),
        ("Y", reg.y.into(), 16),
        ("S", reg.s.into(), 16),
        ("D", reg.d.into(), 16),
        ("DBR", reg.dbr.into(), 8),
        ("P", reg.p.into(), 8),
        ("E", reg.e.into(), 1),
        ("M", u64::from(reg.p & 0x20 != 0), 1),
        ("XF", u64::from(reg.p & 0x10 != 0), 1),
    ]
    .into_iter()
    .map(|(name, value, bits)| Register { name, value, bits })
    .collect();
    if let Some(beam) = beam {
        registers.extend([
            Register {
                name: "V",
                value: beam.v.into(),
                bits: 9,
            },
            Register {
                name: "H",
                value: beam.h.into(),
                bits: 9,
            },
        ]);
    }
    registers
}

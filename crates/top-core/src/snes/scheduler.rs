// SPDX-License-Identifier: MPL-2.0
//! ADR-0028 exclusive cuts and ordered board edges.

use super::{
    BusBeat, FaultEvent, FaultProbe, KEY, Machine, Scalars, Snes, SnesField, SnesSample,
    audio::AudioClock,
    chips::{
        cx4::cycle_budget as cx4_cycle_budget,
        msu1::{SUBTICKS_PER_IN, SUBTICKS_PER_OUT, mix_stereo},
        nec_dsp::instruction_budget,
    },
    fault_probe::BoardBus,
    video,
};
use crate::{
    Composition, Exec, Execution, Resource, ResourceTable, RunFault, System, TableKind,
    profile::Hooks, static_table,
};
use core::cmp::Ordering;
use top_bus::av::{
    Aperture, FieldInfo, FrameSink, Parity, PixelCode, SourceId, Span, VideoStandard,
};
use top_cart::snes::Msu1ReadError;
use top_sdsp::SampleStems;
use top_spc700::Cycle as SpcCycle;
use top_sppu::PixelSink;
use top_state::StateError;
use top_time::{DomainId, SnesTimebase, Time};
use top_w65c816::CycleKind;

/// Canonical video source tag for SNES PPU publication (`SourceId::SnesPpu`).
pub const SNES_VIDEO_SOURCE: SourceId = SourceId::SnesPpu;

/// Observes committed edges and physical bus strobes. Logical CPU accesses are
/// reported separately and never include DMA strobes.
pub trait DebugObserver {
    /// Whether this observer performs zero observation, tracing, or fault/event
    /// capture in Play mode. Only `()` overrides this to `true`.
    fn is_noop_play(&self) -> bool {
        false
    }
    /// Whether this observer ignores every hook that fires per clock edge, bus
    /// strobe, CPU cycle, instruction or execute check. A run reads it once, at
    /// its start, and then skips those hooks; samples, PCM, video spans and
    /// requested raster events still arrive. The answer must hold for the whole
    /// run. Only an observer without those hooks may return `true`, and a
    /// wrapper forwards the answer of the observer inside it.
    fn is_quiet(&self) -> bool {
        false
    }
    /// Whether the observer consumes passive raster events.
    fn wants_raster_events(&self) -> bool {
        false
    }
    /// A committed raster event, available only when requested.
    fn raster_event(&mut self, _event: super::RasterEvent) {}
    fn edge(&mut self, _at: Time) {}
    fn bus(&mut self, _beat: BusBeat) {}
    /// A physical guest-fault fact from an explicitly instrumented run.
    fn fault(&mut self, _event: FaultEvent) {}
    fn apu_cycle(&mut self, _at: Time, _cycle: SpcCycle) {}
    fn wants_echo_writes(&self) -> bool {
        false
    }
    fn echo_write(&mut self, _at: Time, _address: u16, _value: u8) {}
    fn apu_sample(&mut self, _at: Time, _stems: SampleStems) {}
    fn pcm(&mut self, _sample: SnesSample) {}
    /// Audible dry voice bits for an optional host mix.
    fn audio_voice_mask(&self) -> u8 {
        u8::MAX
    }
    /// Projected audio on the canonical output grid, when monitoring is armed.
    fn monitor_pcm(&mut self, _sample: SnesSample) {}
    fn wants_spc_capture(&self) -> bool {
        false
    }
    fn spc_capture(&mut self, _snapshot: super::SpcSnapshot<'_>) {}

    fn video(&mut self, _span: Span, _codes: &[PixelCode]) {}
    fn cpu_access(&mut self, _beat: BusBeat) -> bool {
        false
    }
    /// Whether this observer tracks instruction, CDL, call-stack, or extended
    /// step events. Returns `false` by default so unobserved runs pay nothing.
    fn wants_trace(&self) -> bool {
        false
    }
    /// Pure pre-effect execute-range check for the S-CPU (24-bit PC).
    fn cpu_execute(&self, _pc: u32) -> bool {
        false
    }
    /// Pure pre-effect execute check for the SA-1 (24-bit PC).
    fn sa1_execute(&self, _pc: u32) -> bool {
        false
    }

    /// One completed SA-1 CPU cycle, in master-edge order.
    fn sa1_cycle(&mut self, _at: Time, _cycle: super::Sa1Cycle) {}

    /// Pure pre-effect execute-range check for the SPC700 (16-bit PC).
    fn apu_execute(&self, _pc: u16) -> bool {
        false
    }
    /// Pure pre-effect execute check at a Super FX instruction boundary.
    fn gsu_execute(&self, _pc: u32) -> bool {
        false
    }
    /// Fired on an S-CPU `ValidProgramFetch` strobe with live pins and pre-instruction registers.
    fn cpu_fetch(
        &mut self,
        _at: Time,
        _pc: u32,
        _opcode: u8,
        _pins: top_w65c816::CycleProposal,
        _pre_regs: top_w65c816::Registers,
    ) {
    }
    /// Fired when a hardware interrupt sequence begins on the S-CPU.
    fn cpu_interrupt_start(&mut self, _pre_pc: u32, _pre_s: u16) {}
    /// Fired when an S-CPU instruction retires. Returning `true` stops at this cut.
    fn cpu_retired(
        &mut self,
        _at: Time,
        _next_pc: u32,
        _regs: top_w65c816::Registers,
        _dormant: top_w65c816::Dormant,
    ) -> bool {
        false
    }
    /// Fired when a hardware interrupt vector pull completes on the S-CPU.
    /// Returning `true` stops at handler entry before its first instruction executes.
    fn cpu_interrupt(
        &mut self,
        _at: Time,
        _vector: u16,
        _handler_pc: u32,
        _regs: top_w65c816::Registers,
    ) -> bool {
        false
    }
    /// Fired when `WAI` wakes without taking an interrupt (`IRQ` with `I = 1`).
    /// Returning `true` stops at the instruction following `WAI`.
    fn cpu_wake(&mut self, _at: Time, _next_pc: u32, _regs: top_w65c816::Registers) -> bool {
        false
    }
    /// Fired on each completed SPC700 bus cycle with its semantic role and
    /// pre-cycle registers. Returning `true` stops after this cycle's effect.
    fn apu_access(
        &mut self,
        _at: Time,
        _cycle: SpcCycle,
        _role: top_spc700::CycleRole,
        _ipl_enabled: bool,
        _aram_writable: bool,
        _pre_regs: top_spc700::Registers,
    ) -> bool {
        false
    }
    /// Fired when an SPC700 instruction retires. Returning `true` stops at this cut.
    fn apu_retired(
        &mut self,
        _at: Time,
        _regs: top_spc700::Registers,
        _halted: Option<top_spc700::Halt>,
    ) -> bool {
        false
    }
    /// Fired when the APU resets on a warm master reset edge.
    fn apu_reset(&mut self, _at: Time) {}
    /// Pure pre-effect execute-range check for the NEC DSP (11/14-bit word PC).
    fn nec_execute(&self, _pc: u16) -> bool {
        false
    }
    /// Fired when a NEC DSP instruction retires. Returning `true` stops at this cut.
    fn nec_retired(&mut self, _at: Time, _pc: u16, _regs: top_upd77c25::Registers) -> bool {
        false
    }
    /// Pure pre-effect execute-range check for the Cx4 (23-bit logical word PC).
    fn cx4_execute(&self, _pc: u32) -> bool {
        false
    }
    /// Fired when a Cx4 instruction retires. Returning `true` stops at this cut.
    fn cx4_retired(&mut self, _at: Time, _pc: u32, _regs: top_hg51b::Registers) -> bool {
        false
    }

    /// Pre-effect execute check at an aligned ST018 ARM instruction address.
    fn st018_execute(&self, _pc: u32) -> bool {
        false
    }

    /// Fired after an ST018 instruction or exception entry completes.
    fn st018_retired(&mut self, _at: Time, _pc: u32, _regs: &super::St018Registers) -> bool {
        false
    }
}

impl DebugObserver for () {
    fn is_noop_play(&self) -> bool {
        true
    }

    fn is_quiet(&self) -> bool {
        true
    }
}

#[derive(Default)]
struct EdgePixels {
    items: [(u16, u64, u32, u32); 2],
    len: usize,
}

impl PixelSink for EdgePixels {
    fn pixel(&mut self, raster: u16, master: u64, code: u32) {
        self.pixel_with_period(raster, master, 4, code);
    }

    fn pixel_with_period(&mut self, raster: u16, master: u64, period: u32, code: u32) {
        if let Some(slot) = self.items.get_mut(self.len) {
            *slot = (raster, master, period, code);
            self.len += 1;
        }
    }
}

struct VideoObserver<'a> {
    inner: &'a mut dyn DebugObserver,
    video: &'a mut dyn FrameSink,
}

impl DebugObserver for VideoObserver<'_> {
    fn is_quiet(&self) -> bool {
        self.inner.is_quiet()
    }

    fn wants_raster_events(&self) -> bool {
        self.inner.wants_raster_events()
    }

    fn raster_event(&mut self, event: super::RasterEvent) {
        self.inner.raster_event(event);
    }

    fn edge(&mut self, at: Time) {
        self.inner.edge(at);
    }
    fn bus(&mut self, beat: BusBeat) {
        self.inner.bus(beat);
    }
    fn fault(&mut self, event: FaultEvent) {
        self.inner.fault(event);
    }
    fn apu_cycle(&mut self, at: Time, cycle: SpcCycle) {
        self.inner.apu_cycle(at, cycle);
    }

    fn wants_echo_writes(&self) -> bool {
        self.inner.wants_echo_writes()
    }

    fn echo_write(&mut self, at: Time, address: u16, value: u8) {
        self.inner.echo_write(at, address, value);
    }
    fn apu_sample(&mut self, at: Time, stems: SampleStems) {
        self.inner.apu_sample(at, stems);
    }
    fn audio_voice_mask(&self) -> u8 {
        self.inner.audio_voice_mask()
    }

    fn monitor_pcm(&mut self, sample: SnesSample) {
        self.inner.monitor_pcm(sample);
    }

    fn wants_spc_capture(&self) -> bool {
        self.inner.wants_spc_capture()
    }

    fn spc_capture(&mut self, snapshot: super::SpcSnapshot<'_>) {
        self.inner.spc_capture(snapshot);
    }

    fn pcm(&mut self, sample: SnesSample) {
        self.inner.pcm(sample);
    }
    fn video(&mut self, span: Span, codes: &[PixelCode]) {
        self.inner.video(span, codes);
        self.video.span(span, codes);
    }
    fn cpu_access(&mut self, beat: BusBeat) -> bool {
        self.inner.cpu_access(beat)
    }
    fn wants_trace(&self) -> bool {
        self.inner.wants_trace()
    }
    fn cpu_execute(&self, pc: u32) -> bool {
        self.inner.cpu_execute(pc)
    }
    fn sa1_execute(&self, pc: u32) -> bool {
        self.inner.sa1_execute(pc)
    }

    fn sa1_cycle(&mut self, at: Time, cycle: super::Sa1Cycle) {
        self.inner.sa1_cycle(at, cycle);
    }

    fn apu_execute(&self, pc: u16) -> bool {
        self.inner.apu_execute(pc)
    }
    fn gsu_execute(&self, pc: u32) -> bool {
        self.inner.gsu_execute(pc)
    }
    fn cpu_fetch(
        &mut self,
        at: Time,
        pc: u32,
        opcode: u8,
        pins: top_w65c816::CycleProposal,
        pre_regs: top_w65c816::Registers,
    ) {
        self.inner.cpu_fetch(at, pc, opcode, pins, pre_regs);
    }
    fn cpu_interrupt_start(&mut self, pre_pc: u32, pre_s: u16) {
        self.inner.cpu_interrupt_start(pre_pc, pre_s);
    }
    fn cpu_retired(
        &mut self,
        at: Time,
        next_pc: u32,
        regs: top_w65c816::Registers,
        dormant: top_w65c816::Dormant,
    ) -> bool {
        self.inner.cpu_retired(at, next_pc, regs, dormant)
    }
    fn cpu_interrupt(
        &mut self,
        at: Time,
        vector: u16,
        handler_pc: u32,
        regs: top_w65c816::Registers,
    ) -> bool {
        self.inner.cpu_interrupt(at, vector, handler_pc, regs)
    }
    fn cpu_wake(&mut self, at: Time, next_pc: u32, regs: top_w65c816::Registers) -> bool {
        self.inner.cpu_wake(at, next_pc, regs)
    }
    fn apu_access(
        &mut self,
        at: Time,
        cycle: SpcCycle,
        role: top_spc700::CycleRole,
        ipl_enabled: bool,
        aram_writable: bool,
        pre_regs: top_spc700::Registers,
    ) -> bool {
        self.inner
            .apu_access(at, cycle, role, ipl_enabled, aram_writable, pre_regs)
    }
    fn apu_retired(
        &mut self,
        at: Time,
        regs: top_spc700::Registers,
        halted: Option<top_spc700::Halt>,
    ) -> bool {
        self.inner.apu_retired(at, regs, halted)
    }
    fn apu_reset(&mut self, at: Time) {
        self.inner.apu_reset(at);
    }
    fn nec_execute(&self, pc: u16) -> bool {
        self.inner.nec_execute(pc)
    }
    fn nec_retired(&mut self, at: Time, pc: u16, regs: top_upd77c25::Registers) -> bool {
        self.inner.nec_retired(at, pc, regs)
    }
    fn st018_execute(&self, pc: u32) -> bool {
        self.inner.st018_execute(pc)
    }

    fn st018_retired(&mut self, at: Time, pc: u32, regs: &super::St018Registers) -> bool {
        self.inner.st018_retired(at, pc, regs)
    }

    fn cx4_execute(&self, pc: u32) -> bool {
        self.inner.cx4_execute(pc)
    }
    fn cx4_retired(&mut self, at: Time, pc: u32, regs: top_hg51b::Registers) -> bool {
        self.inner.cx4_retired(at, pc, regs)
    }
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Default)]
pub struct DebugRequest<'a> {
    /// Synthetic pre-effect stop coordinates. A shared instant can request
    /// either or both semantic domains.
    pub edges: &'a [Time],
    pub pcs: &'a [u32],
    pub step: bool,
    pub apu_pcs: &'a [u16],
    pub apu_step: bool,
    pub nec_pcs: &'a [u16],
    pub nec_step: bool,
    pub cx4_pcs: &'a [u32],
    pub cx4_step: bool,
    pub st018_pcs: &'a [u32],
    pub st018_step: bool,
    pub resume: Option<Resume>,
}

impl DebugRequest<'_> {
    pub(super) const fn is_empty(&self) -> bool {
        self.edges.is_empty()
            && self.pcs.is_empty()
            && !self.step
            && self.apu_pcs.is_empty()
            && !self.apu_step
            && self.nec_pcs.is_empty()
            && !self.nec_step
            && self.cx4_pcs.is_empty()
            && !self.cx4_step
            && self.st018_pcs.is_empty()
            && !self.st018_step
            && self.resume.is_none()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StopReasons {
    pub pc: Option<u32>,
    pub apu_pc: Option<u16>,
    pub sa1_pc: Option<u32>,
    pub gsu_pc: Option<u32>,
    pub apu_instruction_retired: Option<Time>,
    pub nec_pc: Option<u16>,
    pub nec_instruction_retired: Option<Time>,
    pub cx4_pc: Option<u32>,
    pub cx4_instruction_retired: Option<Time>,
    pub st018_pc: Option<u32>,
    pub st018_instruction_retired: Option<Time>,
    pub master: Option<Time>,
    pub apu: Option<Time>,
    pub instruction_retired: Option<Time>,
    pub access: Option<BusBeat>,
    pub apu_access: Option<(Time, SpcCycle)>,
    pub cpu_interrupt: Option<(Time, u16, u32)>,
    pub cpu_wake: Option<Time>,
}

/// Opaque, one-use suppression of pending reasons at the returned cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resume {
    instance: u64,
    epoch: u64,
    admission: u64,
    cut: Time,
    reasons: StopReasons,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DebugStop {
    pub cut: Time,
    pub reasons: StopReasons,
    pub pending: bool,
    pub resume: Option<Resume>,
}

#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopOutcome {
    Reached(Time),
    Stopped(DebugStop),
    /// Host MSU-1 media cache miss or I/O failure paused execution cleanly
    /// before the pending guest effect committed (`cart.rs` §5, ADR-0028 §7).
    MediaFault {
        cut: Time,
        error: Msu1ReadError,
    },
    InvalidTarget,
    InvalidResume,
    StateError(StateError),
}

impl Composition for Snes {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::SnesMaster;

    fn table(_: TableKind) -> &'static ResourceTable {
        static_table!(ResourceTable::exact::<2, { Resource::COUNT }>(|seed| seed))
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.canonical_scalars()
    }

    fn normalize_target(machine: &Machine, target: Time) -> Option<Time> {
        machine.board.clocks().normalize(target)
    }

    fn reference_bounds(machine: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        let grid = machine.board.clocks();
        if grid.compare(from, target)?.is_gt() {
            return None;
        }
        Some((grid.frontiers(from)?.0, grid.frontiers(target)?.0))
    }

    /// Only a read of the attached MSU-1 pack can fail.
    fn device_can_stop(machine: &Machine) -> bool {
        machine.msu1.is_some()
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        let _ = machine.run(
            Time::snes_master(exec.target()),
            DebugRequest::default(),
            &mut ExecObserver(exec),
            None,
            None,
            (),
        );
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        _: u64,
        target: Time,
    ) -> Result<(), (Time, RunFault)> {
        let (cut, _, _, fault) = machine.run(
            target,
            DebugRequest::default(),
            &mut ExecObserver(exec),
            None,
            None,
            (),
        );
        if let Some(error) = fault {
            return Err((cut, RunFault::Media(msu1_media_fault(error))));
        }
        Ok(())
    }
}

struct ExecObserver<'a, 'b, X: Exec>(&'a mut Execution<'b, X>);

impl<X: Exec> DebugObserver for ExecObserver<'_, '_, X> {
    fn is_quiet(&self) -> bool {
        !X::OBSERVED
    }

    fn cpu_access(&mut self, beat: BusBeat) -> bool {
        if X::OBSERVED
            && let Some(event) = super::logical_access(beat)
        {
            self.0.probe(&event);
        }
        false
    }
}

impl Machine {
    fn deadline(&self, grid: SnesTimebase) -> (Time, bool, bool) {
        let apu = Time::snes_apu(self.state.apu);
        let master = Time::snes_master(self.state.master);
        match grid.compare(master, apu) {
            Some(Ordering::Less) => (master, true, false),
            Some(Ordering::Equal) => (master, true, true),
            _ => (apu, false, apu != SnesTimebase::TERMINAL),
        }
    }

    fn pending_pc(&self, now: u64) -> Option<u32> {
        let state = &self.state;
        let cycle = state.cycle?;
        (cycle.pins.kind == CycleKind::ValidProgramFetch
            && cycle.clocks_to_strobe() == 1
            && state.reset != Some(now)
            && !self.refresh_at(now))
        .then_some(cycle.pins.addr)
    }

    #[allow(clippy::large_types_passed_by_value)]
    fn pending_reasons(
        &self,
        master: bool,
        apu: bool,
        request: DebugRequest<'_>,
        obs: &(impl DebugObserver + ?Sized),
    ) -> StopReasons {
        let mut reasons = StopReasons::default();
        if master {
            let edge = Time::snes_master(self.state.master);
            reasons.master = request.edges.contains(&edge).then_some(edge);
            reasons.pc = self
                .pending_pc(edge.edge)
                .filter(|pc| request.pcs.contains(pc) || obs.cpu_execute(*pc));
            if self.state.reset != Some(edge.edge) {
                if edge.edge & 1 != 0 {
                    reasons.sa1_pc = self
                        .state
                        .sa1
                        .as_ref()
                        .and_then(super::chips::sa1::Sa1Scalars::pending_pc)
                        .filter(|pc| obs.sa1_execute(*pc));
                }
                reasons.gsu_pc = self
                    .state
                    .gsu
                    .as_ref()
                    .and_then(top_gsu::GsuScalars::pending_pc)
                    .filter(|pc| obs.gsu_execute(*pc));
            }
        }
        if apu {
            let edge = Time::snes_apu(self.state.apu);
            reasons.apu = request.edges.contains(&edge).then_some(edge);
            if !master || self.state.reset != Some(self.state.master) {
                reasons.apu_pc = self
                    .apu
                    .pending_pc(self.state.apu_phase, edge.edge)
                    .filter(|pc| request.apu_pcs.contains(pc) || obs.apu_execute(*pc));
            }
        }
        reasons
    }

    fn next_master_starts_field(&self) -> bool {
        let state = &self.state;
        let mut next = state.raster.inner();
        next.advance(self.board.pal());
        state.reset != Some(state.master)
            && state.master != state.line_start
            && next.v == 0
            && next.h == 0
    }

    #[allow(clippy::large_types_passed_by_value)]
    fn advance_nec_to(
        &mut self,
        at: Time,
        request: DebugRequest<'_>,
        obs: &mut dyn DebugObserver,
        quiet: bool,
        suppress: &mut Option<(Time, u16)>,
    ) -> Option<(StopReasons, bool)> {
        let (Some(nec), Some(scalars)) = (&mut self.nec_dsp, &mut self.state.nec_dsp) else {
            return None;
        };
        let budget = instruction_budget(self.board, scalars.chip, scalars.epoch_master, at)?;
        let trace = !quiet && obs.wants_trace();
        let debugging = request.nec_step || !request.nec_pcs.is_empty() || trace;
        while scalars.retired < budget {
            if !debugging && nec.is_rqm_self_loop(&scalars.core, &self.cart.sram) {
                scalars.retired = budget;
                break;
            }
            let pc = scalars.core.pc;
            if request.nec_pcs.contains(&pc) || (!quiet && obs.nec_execute(pc)) {
                if *suppress == Some((at, pc)) {
                    *suppress = None;
                } else {
                    return Some((
                        StopReasons {
                            nec_pc: Some(pc),
                            ..StopReasons::default()
                        },
                        true,
                    ));
                }
            }
            nec.step_one(&mut scalars.core, &mut self.cart.sram);
            scalars.retired += 1;
            *suppress = None;
            let obs_stop = trace && obs.nec_retired(at, pc, scalars.core.registers());
            if request.nec_step || obs_stop {
                return Some((
                    StopReasons {
                        nec_instruction_retired: Some(at),
                        ..StopReasons::default()
                    },
                    false,
                ));
            }
        }
        None
    }

    #[allow(clippy::large_types_passed_by_value)]
    fn advance_cx4_to(
        &mut self,
        at: Time,
        request: DebugRequest<'_>,
        obs: &mut dyn DebugObserver,
        quiet: bool,
        suppress: &mut Option<(Time, u32)>,
    ) -> Option<(StopReasons, bool)> {
        let (Some(cx4), Some(scalars)) = (&mut self.cx4, &mut self.state.cx4) else {
            return None;
        };
        let budget = cx4_cycle_budget(self.board, scalars.epoch_master, at)?;
        let trace = !quiet && obs.wants_trace();
        while scalars.cycles < budget {
            if scalars.core.is_completely_idle() {
                scalars.cycles = budget;
                break;
            }
            if let Some(pc) = scalars.core.pending_pc()
                && (request.cx4_pcs.contains(&pc) || (!quiet && obs.cx4_execute(pc)))
            {
                if *suppress == Some((at, pc)) {
                    *suppress = None;
                } else {
                    return Some((
                        StopReasons {
                            cx4_pc: Some(pc),
                            ..StopReasons::default()
                        },
                        true,
                    ));
                }
            }
            let res = cx4.step_cycle(&mut scalars.core, &self.cart.rom);
            scalars.cycles += 1;
            if let Some(retired_pc) = res.retired_pc {
                *suppress = None;
                let obs_stop = trace && obs.cx4_retired(at, retired_pc, scalars.core.registers());
                if request.cx4_step || obs_stop {
                    return Some((
                        StopReasons {
                            cx4_instruction_retired: Some(at),
                            ..StopReasons::default()
                        },
                        false,
                    ));
                }
            }
        }
        None
    }

    #[allow(clippy::large_types_passed_by_value)]
    fn advance_st018_to(
        &mut self,
        at: Time,
        request: DebugRequest<'_>,
        obs: &mut dyn DebugObserver,
        quiet: bool,
        suppress: &mut Option<(Time, u32)>,
    ) -> Option<(StopReasons, bool)> {
        let (Some(st018), Some(s)) = (&mut self.st018, &mut self.state.st018) else {
            return None;
        };
        // At a canonical cut this is the first unprocessed master edge,
        // including a cut in the APU domain between two master edges.
        let budget = self.state.master;
        let trace = !quiet && obs.wants_trace();
        while s.runnable(budget) {
            let pc = s.pc()?;
            if (request.st018_pcs.contains(&pc) || (!quiet && obs.st018_execute(pc)))
                && *suppress != Some((at, pc))
            {
                return Some((
                    StopReasons {
                        st018_pc: Some(pc),
                        ..StopReasons::default()
                    },
                    true,
                ));
            }
            st018.step(s);
            *suppress = None;
            let obs_stop = trace && obs.st018_retired(at, pc, &s.arm);
            if request.st018_step || obs_stop {
                return Some((
                    StopReasons {
                        st018_instruction_retired: Some(at),
                        ..StopReasons::default()
                    },
                    false,
                ));
            }
        }
        None
    }

    fn advance_sgb_to(
        &mut self,
        audio: AudioClock,
        at: Time,
        obs: &mut dyn DebugObserver,
        mut monitor: Option<&mut top_audio::SnesMixer>,
    ) {
        if let (Some(sgb), Some(scalars)) = (&mut self.sgb, &mut self.state.sgb) {
            sgb.advance_to(
                scalars,
                self.board,
                audio,
                &mut self.state.mixer,
                at,
                &mut |sample| {
                    obs.pcm(sample);
                    if let Some(mixer) = monitor.as_deref_mut() {
                        obs.monitor_pcm(mixer.close(audio.width()));
                    }
                },
            );
        }
    }

    fn change_dsp_audio(
        &mut self,
        audio: AudioClock,
        at: Time,
        pair: [i16; 2],
        obs: &mut dyn DebugObserver,
        mut monitor: Option<&mut top_audio::SnesMixer>,
    ) {
        if let (Some(sgb), Some(scalars)) = (&self.sgb, &mut self.state.sgb) {
            scalars.audio.change_dsp(
                audio,
                sgb.clock(),
                &mut self.state.mixer,
                at,
                pair,
                &mut |sample| {
                    obs.pcm(sample);
                    if let Some(mixer) = monitor.as_deref_mut() {
                        obs.monitor_pcm(mixer.close(audio.width()));
                    }
                },
            );
        }
        audio.change(&mut self.state.mixer, at, pair);
    }

    fn sync_dsp_mute(
        &mut self,
        audio: AudioClock,
        at: Time,
        obs: &mut dyn DebugObserver,
        mut monitor: Option<&mut top_audio::SnesMixer>,
    ) {
        let muted = self.apu.dsp.muted();
        if let (Some(sgb), Some(scalars)) = (&self.sgb, &mut self.state.sgb) {
            scalars.audio.set_muted(
                audio,
                sgb.clock(),
                &mut self.state.mixer,
                at,
                muted,
                &mut |sample| {
                    obs.pcm(sample);
                    if let Some(mixer) = monitor.as_deref_mut() {
                        obs.monitor_pcm(mixer.close(audio.width()));
                    }
                },
            );
        }
    }

    fn advance_audio_to(
        &mut self,
        audio: AudioClock,
        at: Time,
        include_boundary: bool,
        obs: &mut dyn DebugObserver,
        mut monitor: Option<&mut top_audio::SnesMixer>,
    ) -> Result<(), Msu1ReadError> {
        if let (Some(sgb), Some(scalars)) = (&self.sgb, &mut self.state.sgb) {
            scalars.audio.publish_to(
                audio,
                sgb.clock(),
                &mut self.state.mixer,
                at,
                include_boundary,
                &mut |sample| {
                    obs.pcm(sample);
                    if let Some(mixer) = monitor.as_deref_mut() {
                        obs.monitor_pcm(mixer.close(audio.width()));
                    }
                },
            );
            return Ok(());
        }
        if self.msu1.is_none() {
            audio.publish(&mut self.state.mixer, at, include_boundary, &mut |sample| {
                obs.pcm(sample);
                if let Some(mixer) = monitor.as_deref_mut() {
                    obs.monitor_pcm(mixer.close(audio.width()));
                }
            });
            return Ok(());
        }
        let width = u128::from(audio.width());
        let sub_out = u128::from(SUBTICKS_PER_OUT);
        let sub_in = u128::from(SUBTICKS_PER_IN);
        let at_coord = audio.position(at) * sub_out;
        let dsp_muted = self.apu.dsp.muted();
        while let (Some(msu_state), Some(msu_dev)) = (self.state.msu1.as_mut(), self.msu1.as_ref())
        {
            let out_index = self.state.mixer.index();
            let next_out_coord = u128::from(out_index + 1) * width * sub_out;
            let next_msu_coord = u128::from(msu_state.sample_edge) * width * sub_in;
            let msu_first = next_msu_coord < next_out_coord;
            let due_coord = if msu_first {
                next_msu_coord
            } else {
                next_out_coord
            };
            if due_coord > at_coord || due_coord == at_coord && !include_boundary {
                break;
            }
            if msu_first {
                let interval_start = u128::from(out_index) * sub_out;
                let edge_subtick = u128::from(msu_state.sample_edge) * sub_in;
                let offset = u16::try_from(edge_subtick.saturating_sub(interval_start))
                    .unwrap_or(SUBTICKS_PER_OUT);
                msu_state.step_sample_edge(offset, dsp_muted, msu_dev.source())?;
            } else {
                let mut sample = self.state.mixer.close(audio.width());
                let msu_stereo = msu_state.close_output_interval();
                sample.stereo = mix_stereo(sample.stereo, msu_stereo);
                obs.pcm(sample);
                if let Some(mixer) = monitor.as_deref_mut() {
                    let mut sample = mixer.close(audio.width());
                    sample.stereo = mix_stereo(sample.stereo, msu_stereo);
                    obs.monitor_pcm(sample);
                }
            }
        }
        Ok(())
    }

    // The loop groups both exact clock domains and ordered board phases at each shared instant.
    #[allow(clippy::too_many_lines, clippy::large_types_passed_by_value)]
    fn run<H: Hooks>(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        obs: &mut dyn DebugObserver,
        mut faults: Option<&mut FaultProbe>,
        stop_at_field_end: Option<Time>,
        hooks: H,
    ) -> (Time, StopReasons, bool, Option<Msu1ReadError>) {
        let grid = self.board.clocks();
        let audio = AudioClock::new(self.board);
        // An unobserved run of a board that `play_fast` refuses comes through
        // here too, so the hooks that fire per edge must cost it no call.
        let quiet = obs.is_quiet();
        let watched = !quiet || !request.is_empty();
        let voice_mask = obs.audio_voice_mask();
        let mut monitor = (voice_mask != u8::MAX).then(|| {
            let held = self
                .apu
                .dsp
                .monitor_voices(self.state.apu_phase.stems(), voice_mask);
            top_audio::SnesMixer::from_hold(self.state.mixer.index(), held)
        });
        let mut capture_spc = obs.wants_spc_capture();
        let trace = !quiet && obs.wants_trace();
        let echo_writes = obs.wants_echo_writes();
        let mut raster_events = obs.wants_raster_events().then(alloc::vec::Vec::new);
        let mut nec_suppress = request
            .resume
            .and_then(|resume| resume.reasons.nec_pc.map(|pc| (resume.cut, pc)));
        let mut cx4_suppress = request
            .resume
            .and_then(|resume| resume.reasons.cx4_pc.map(|pc| (resume.cut, pc)));
        let mut st018_suppress = request
            .resume
            .and_then(|resume| resume.reasons.st018_pc.map(|pc| (resume.cut, pc)));
        loop {
            let (at, master, apu) = self.deadline(grid);
            let order = grid.compare(at, target);
            if order == Some(Ordering::Greater) || at == SnesTimebase::TERMINAL {
                break;
            }
            self.advance_sgb_to(audio, at, obs, monitor.as_mut());
            if let Err(err) = self.advance_audio_to(audio, at, false, obs, monitor.as_mut()) {
                return (at, StopReasons::default(), false, Some(err));
            }
            let resetting_now = master
                && order == Some(Ordering::Less)
                && self.state.reset == Some(self.state.master);
            if !resetting_now
                && let Some((nec_reasons, nec_pending)) =
                    self.advance_nec_to(at, request, obs, quiet, &mut nec_suppress)
            {
                return (at, nec_reasons, nec_pending, None);
            }
            if !resetting_now
                && let Some((cx4_reasons, cx4_pending)) =
                    self.advance_cx4_to(at, request, obs, quiet, &mut cx4_suppress)
            {
                return (at, cx4_reasons, cx4_pending, None);
            }
            if let Some((reasons, pending)) =
                self.advance_st018_to(at, request, obs, quiet, &mut st018_suppress)
            {
                return (at, reasons, pending, None);
            }
            let mut reasons = if watched {
                self.pending_reasons(master, apu, request, &*obs)
            } else {
                StopReasons::default()
            };
            if let Some(resume) = request.resume.filter(|resume| resume.cut == at) {
                if reasons.master == resume.reasons.master {
                    reasons.master = None;
                }
                if reasons.apu == resume.reasons.apu {
                    reasons.apu = None;
                }
                if reasons.pc == resume.reasons.pc {
                    reasons.pc = None;
                }
                if reasons.apu_pc == resume.reasons.apu_pc {
                    reasons.apu_pc = None;
                }
                if reasons.sa1_pc == resume.reasons.sa1_pc {
                    reasons.sa1_pc = None;
                }
                if reasons.gsu_pc == resume.reasons.gsu_pc {
                    reasons.gsu_pc = None;
                }
            }
            if reasons != StopReasons::default() {
                return (at, reasons, true, None);
            }
            if let Some(from) = stop_at_field_end
                && from != at
                && master
                && self.next_master_starts_field()
            {
                return (at, StopReasons::default(), false, None);
            }
            if order != Some(Ordering::Less) {
                break;
            }
            if master
                && self.will_read_msu1_data(self.state.master)
                && let Err(err) = self.preflight_msu1_data()
            {
                return (at, StopReasons::default(), false, Some(err));
            }
            if let Err(err) = self.advance_audio_to(audio, at, true, obs, monitor.as_mut()) {
                self.clear_msu1_preflight();
                return (at, StopReasons::default(), false, Some(err));
            }
            if master && self.state.reset == Some(self.state.master) {
                self.apu.reset(&mut self.state.apu_phase, self.state.apu);
                self.change_dsp_audio(audio, at, [0; 2], obs, monitor.as_mut());
                if let Some(mixer) = &mut monitor {
                    audio.change(mixer, at, [0; 2]);
                }
                self.sync_dsp_mute(audio, at, obs, monitor.as_mut());
                if trace {
                    obs.apu_reset(Time::snes_apu(self.state.apu));
                }
            }
            let apu_at = Time::snes_apu(self.state.apu);
            let mut apu_instruction_retired = None;
            let mut apu_access = None;
            if apu {
                if !quiet {
                    obs.edge(apu_at);
                }
                let apu_role = if trace {
                    self.apu.smp.cpu().next_cycle_role()
                } else {
                    None
                };
                let apu_pre_regs = if trace {
                    self.apu.smp.cpu().registers()
                } else {
                    top_spc700::Registers::default()
                };
                let event_pc = raster_events
                    .as_ref()
                    .map(|_| self.apu.smp.cpu().instruction_address());
                let apu_ipl = trace && self.apu.smp.ipl_enabled();
                let aram_writable = trace && self.apu.smp.aram_writable();
                let wants_echo = echo_writes || faults.is_some();
                let (sample, cycle, retired) = {
                    let mut echo = |address, value| {
                        if echo_writes {
                            obs.echo_write(apu_at, address, value);
                        }
                        if let Some(probe) = faults.as_deref_mut() {
                            probe.events.push(FaultEvent::EchoWrite {
                                at: apu_at,
                                address,
                            });
                        }
                    };
                    let tap = wants_echo.then_some(&mut echo as &mut dyn FnMut(u16, u8));
                    self.apu
                        .tick(&mut self.state.apu_phase, apu_at.edge, tap, hooks)
                };
                forward_faults(&mut faults, obs);
                if let Some(sample) = sample {
                    self.change_dsp_audio(audio, apu_at, sample.output, obs, monitor.as_mut());
                    obs.apu_sample(apu_at, sample);
                    if let Some(mixer) = &mut monitor {
                        let pair = self.apu.dsp.monitor_voices(sample, voice_mask);
                        audio.change(mixer, apu_at, pair);
                    }
                }
                self.sync_dsp_mute(audio, apu_at, obs, monitor.as_mut());
                if let Some(cycle) = cycle {
                    if !quiet {
                        obs.apu_cycle(apu_at, cycle);
                    }
                    if let Some(pc) = event_pc
                        && let Some(event) = self.spc_port_event(apu_at, cycle, pc)
                    {
                        obs.raster_event(event);
                    }
                    if let Some(role) = apu_role
                        && obs.apu_access(apu_at, cycle, role, apu_ipl, aram_writable, apu_pre_regs)
                    {
                        apu_access = Some((apu_at, cycle));
                    }
                }
                let stop_apu_retire = retired
                    && trace
                    && obs.apu_retired(
                        apu_at,
                        self.apu.smp.cpu().registers(),
                        self.apu.smp.cpu().halted(),
                    );
                apu_instruction_retired =
                    ((request.apu_step || stop_apu_retire) && retired).then_some(apu_at);
                self.state.apu += 1;
            }
            let mut access = None;
            let mut instruction_retired = None;
            let mut cpu_interrupt = None;
            let mut cpu_wake = None;
            if master {
                let edge = self.state.master;
                let master_at = Time::snes_master(edge);
                let prev_retired = self.state.retired;
                let prev_cycle = self.state.cycle;
                let prev_reset = self.state.reset == Some(edge);
                let prev_waking = trace && self.state.cpu.waking();
                let prev_in_interrupt = trace && self.state.cpu.in_interrupt();
                let prev_regs = self.state.cpu.registers();
                let finishing_vector_hi = prev_cycle.filter(|cycle| {
                    trace
                        && cycle.pins.kind == CycleKind::VectorPull
                        && cycle.pins.addr & 1 == 1
                        && cycle.finishing()
                });
                if !quiet {
                    obs.edge(master_at);
                }
                if let Some(cycle) = self.tick_sa1(edge)
                    && !quiet
                {
                    obs.sa1_cycle(master_at, cycle);
                }
                let mut pixels = EdgePixels::default();
                let mut strobe = |beat: BusBeat| {
                    obs.bus(beat);
                    if trace
                        && !beat.dma
                        && beat.kind == Some(CycleKind::ValidProgramFetch)
                        && let Some(cycle) = prev_cycle
                    {
                        obs.cpu_fetch(beat.at, beat.address, beat.data, cycle.pins, prev_regs);
                    }
                    if super::logical_access(beat).is_some() && obs.cpu_access(beat) {
                        access = Some(beat);
                    }
                };
                self.tick_master_video(
                    edge,
                    &mut BoardBus {
                        faults: faults.as_deref_mut(),
                        events: raster_events.as_mut(),
                        strobe: (!quiet).then_some(&mut strobe as &mut dyn FnMut(BusBeat)),
                    },
                    &mut pixels,
                    hooks,
                );
                if let Some(events) = &mut raster_events {
                    for event in events.drain(..) {
                        obs.raster_event(event);
                    }
                }
                self.clear_msu1_preflight();
                forward_faults(&mut faults, obs);
                for &(raster, master, period, code) in &pixels.items[..pixels.len] {
                    obs.video(
                        Span {
                            raster,
                            start: master,
                            period: u64::from(period),
                        },
                        &[PixelCode(code)],
                    );
                }
                self.state.master += 1;
                let cpu_retired_now = self.state.retired != prev_retired;
                if trace {
                    let post_regs = self.state.cpu.registers();
                    let next_pc = super::debug::program_address(post_regs.k, post_regs.pc);
                    if !prev_in_interrupt
                        && self.state.cpu.in_interrupt()
                        && !self.state.instruction_active
                    {
                        obs.cpu_interrupt_start(next_pc, post_regs.s);
                    }
                    if cpu_retired_now {
                        if obs.cpu_retired(master_at, next_pc, post_regs, self.state.cpu.dormant())
                        {
                            instruction_retired = Some(master_at);
                        }
                    } else if !prev_reset
                        && !self.state.cpu.in_interrupt()
                        && let Some(cycle) = finishing_vector_hi
                    {
                        let [lo, hi, ..] = cycle.pins.addr.to_le_bytes();
                        let vector = u16::from_le_bytes([lo & 0xfe, hi]);
                        if obs.cpu_interrupt(master_at, vector, next_pc, post_regs) {
                            cpu_interrupt = Some((master_at, vector, next_pc));
                        }
                    } else if prev_waking
                        && !self.state.cpu.waking()
                        && !self.state.cpu.in_interrupt()
                        && obs.cpu_wake(master_at, next_pc, post_regs)
                    {
                        cpu_wake = Some(master_at);
                    }
                }
                if request.step && cpu_retired_now {
                    instruction_retired = Some(master_at);
                }
            }
            if apu {
                self.apu.sample_port(&mut self.state.apu_phase, apu_at.edge);
                if capture_spc
                    && self.apu.dsp.step() == 0
                    && let Ok(snapshot) = self.spc_snapshot()
                {
                    obs.spc_capture(snapshot);
                    capture_spc = false;
                }
            }
            if access.is_some()
                || apu_access.is_some()
                || instruction_retired.is_some()
                || apu_instruction_retired.is_some()
                || cpu_interrupt.is_some()
                || cpu_wake.is_some()
            {
                let (cut, master, apu) = self.deadline(grid);
                self.advance_sgb_to(audio, cut, obs, monitor.as_mut());
                if let Err(err) = self.advance_audio_to(audio, cut, false, obs, monitor.as_mut()) {
                    return (cut, StopReasons::default(), false, Some(err));
                }
                let mut reasons = self.pending_reasons(master, apu, request, &*obs);
                let mut pending = reasons != StopReasons::default();
                if let Some((st018, st018_pending)) =
                    self.advance_st018_to(cut, request, obs, quiet, &mut st018_suppress)
                {
                    reasons.st018_pc = st018.st018_pc;
                    reasons.st018_instruction_retired = st018.st018_instruction_retired;
                    pending |= st018_pending;
                }
                reasons.instruction_retired = instruction_retired;
                reasons.apu_instruction_retired = apu_instruction_retired;
                reasons.access = access;
                reasons.apu_access = apu_access;
                reasons.cpu_interrupt = cpu_interrupt;
                reasons.cpu_wake = cpu_wake;
                return (cut, reasons, pending, None);
            }
        }
        if target != SnesTimebase::TERMINAL {
            self.advance_sgb_to(audio, target, obs, monitor.as_mut());
        }
        if let Err(err) = self.advance_audio_to(audio, target, false, obs, monitor.as_mut()) {
            return (target, StopReasons::default(), false, Some(err));
        }
        if target != SnesTimebase::TERMINAL
            && let Some((nec_reasons, nec_pending)) =
                self.advance_nec_to(target, request, obs, quiet, &mut nec_suppress)
        {
            return (target, nec_reasons, nec_pending, None);
        }
        if target != SnesTimebase::TERMINAL
            && let Some((cx4_reasons, cx4_pending)) =
                self.advance_cx4_to(target, request, obs, quiet, &mut cx4_suppress)
        {
            return (target, cx4_reasons, cx4_pending, None);
        }
        if let Some((reasons, pending)) =
            self.advance_st018_to(target, request, obs, quiet, &mut st018_suppress)
        {
            return (target, reasons, pending, None);
        }
        (target, StopReasons::default(), false, None)
    }
}

fn msu1_media_fault(error: Msu1ReadError) -> crate::MediaFault {
    use alloc::string::ToString;
    let (frame, code) = match error {
        Msu1ReadError::DataCacheMiss { offset } => (u32::try_from(offset).unwrap_or(u32::MAX), 1),
        Msu1ReadError::AudioCacheMiss { frame, .. } => {
            (u32::try_from(frame).unwrap_or(u32::MAX), 2)
        }
        Msu1ReadError::DataIoError { offset } => (u32::try_from(offset).unwrap_or(u32::MAX), 3),
        Msu1ReadError::AudioIoError { frame, .. } => (u32::try_from(frame).unwrap_or(u32::MAX), 4),
    };
    crate::MediaFault {
        frame,
        container: "msu1".into(),
        path: alloc::string::String::new(),
        code,
        reason: error.to_string(),
    }
}

fn forward_faults(probe: &mut Option<&mut FaultProbe>, observer: &mut dyn DebugObserver) {
    if let Some(probe) = probe {
        for event in probe.events.drain(..) {
            observer.fault(event);
        }
    }
}
/// Runs to an exclusive cut or a debugger stop, and field timing.
pub trait SnesRunExt: Sized {
    /// Run to an exact exclusive cut or to the earliest matching SNES stop.
    /// Pending stop discovery includes the host target and both domains at a tie.
    #[must_use]
    fn run_snes(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
    ) -> StopOutcome;

    /// Run to an exact exclusive cut with host-supplied profiling hooks.
    #[must_use]
    fn run_snes_with_hooks<H: Hooks>(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        hooks: H,
    ) -> StopOutcome;

    /// Run to the same exclusive cut with optional physical guest-fault instrumentation.
    #[must_use]
    fn run_snes_with_fault_probe(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        probe: Option<&mut FaultProbe>,
    ) -> StopOutcome;

    /// Like [`Self::run_snes`], with an additional exclusive cut at field completion.
    /// A reached cut can precede the requested target when a field completes.
    #[must_use]
    fn run_snes_to_field_end(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
    ) -> StopOutcome;

    /// Like [`Self::run_snes_to_field_end`], with optional physical guest-fault instrumentation.
    #[must_use]
    fn run_snes_to_field_end_with_fault_probe(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        probe: Option<&mut FaultProbe>,
    ) -> StopOutcome;

    /// Compare live SNES cuts across the two supported clock domains.
    #[must_use]
    fn snes_compare_cuts(&self, left: Time, right: Time) -> Option<Ordering>;

    /// Run to an exact exclusive cut while forwarding canonical S-PPU spans to
    /// `video` (`FrameSink`, tagged with [`SourceId::SnesPpu`]).
    #[must_use]
    fn run_snes_video(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        video: &mut dyn FrameSink,
    ) -> StopOutcome;

    /// Build [`FieldInfo`] metadata for a published SNES video interval whose
    /// `FieldWriter::finish_source` source tag is [`SourceId::SnesPpu`].
    #[must_use]
    fn snes_field_info(&self, start: u64, end: u64, complete: bool, aligned: bool) -> FieldInfo;

    /// Whether the current cut lies on an exact physical raster wrap boundary
    /// (`V=0, H=0` on `DomainId::SnesMaster`).
    #[must_use]
    fn snes_at_field_boundary(&self) -> bool;

    /// Predict the next physical SNES field wrap from the current cut, assuming
    /// no subsequent guest register writes (ADR-0028 §5).
    #[must_use]
    fn snes_predict_field(&self) -> SnesField;
}

impl SnesRunExt for System<Snes> {
    fn run_snes(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
    ) -> StopOutcome {
        run_inner(self, target, request, observer, None, false, ())
    }

    fn run_snes_with_hooks<H: Hooks>(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        hooks: H,
    ) -> StopOutcome {
        run_inner(self, target, request, observer, None, false, hooks)
    }

    fn run_snes_with_fault_probe(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        probe: Option<&mut FaultProbe>,
    ) -> StopOutcome {
        run_inner(self, target, request, observer, probe, false, ())
    }

    fn run_snes_to_field_end(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
    ) -> StopOutcome {
        run_inner(self, target, request, observer, None, true, ())
    }

    fn run_snes_to_field_end_with_fault_probe(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        probe: Option<&mut FaultProbe>,
    ) -> StopOutcome {
        run_inner(self, target, request, observer, probe, true, ())
    }

    fn snes_compare_cuts(&self, left: Time, right: Time) -> Option<Ordering> {
        self.machine().board.clocks().compare(left, right)
    }

    fn run_snes_video(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
        video: &mut dyn FrameSink,
    ) -> StopOutcome {
        let mut combined = VideoObserver {
            inner: observer,
            video,
        };
        self.run_snes(target, request, &mut combined)
    }

    fn snes_field_info(&self, start: u64, end: u64, complete: bool, aligned: bool) -> FieldInfo {
        let raster = self.machine().state.raster;
        let parity = if !raster.interlace {
            Parity::Progressive
        } else if raster.field {
            Parity::Odd
        } else {
            Parity::Even
        };
        FieldInfo {
            index: raster.frame,
            complete,
            aperture: Aperture::FullRaster,
            standard: if self.machine().board.pal() {
                VideoStandard::Pal
            } else {
                VideoStandard::Ntsc
            },
            start,
            end,
            parity,
            aligned,
            start_cut: None,
        }
    }

    fn snes_at_field_boundary(&self) -> bool {
        video::at_field_boundary(self)
    }

    fn snes_predict_field(&self) -> SnesField {
        video::predict_field(self)
    }
}

/// Count a pass that moved the cut or stopped, so that a [`Resume`] taken before
/// it no longer applies.
fn count_pass(system: &mut System<Snes>) {
    let counted = system.access(&KEY).record_finished_pass();
    debug_assert!(counted.is_ok(), "the pass published its cut");
}

/// Run to an exact exclusive cut using the bit-exact Play fast path.
pub(super) fn run_play_fast<H: Hooks>(
    system: &mut System<Snes>,
    target: Time,
    video: &mut super::video::DirectVideoSink<'_, '_>,
    pcm: &mut alloc::vec::Vec<SnesSample>,
    pcm_stereo: &mut alloc::vec::Vec<[i16; 2]>,
    hooks: H,
) -> StopOutcome {
    let from = system.cut();
    let grid = system.machine().board.clocks();
    let Some(target) = grid.normalize(target) else {
        return StopOutcome::InvalidTarget;
    };
    if !grid.compare(from, target).is_some_and(Ordering::is_le) {
        return StopOutcome::InvalidTarget;
    }
    if let Err(error) = system.state().canonical() {
        return StopOutcome::StateError(error);
    }
    let mut access = system.access(&KEY);
    let mut pass = access.begin_pass();
    let result = pass
        .machine_mut()
        .run_play_fast(target, video, pcm, pcm_stereo, hooks);
    let (Ok(cut) | Err((cut, _))) = result;
    pass.commit(cut);
    if cut != from {
        count_pass(system);
    }
    match result {
        Ok(cut) => StopOutcome::Reached(cut),
        Err((cut, error)) => StopOutcome::MediaFault { cut, error },
    }
}

#[allow(clippy::large_types_passed_by_value)]
pub(super) fn run_inner<H: Hooks>(
    system: &mut System<Snes>,
    target: Time,
    request: DebugRequest<'_>,
    observer: &mut dyn DebugObserver,
    probe: Option<&mut FaultProbe>,
    stop_at_field_end: bool,
    hooks: H,
) -> StopOutcome {
    let from = system.cut();
    let grid = system.machine().board.clocks();
    let Some(target) = grid.normalize(target) else {
        return StopOutcome::InvalidTarget;
    };
    let max_nec_pc = system
        .machine()
        .nec_dsp
        .as_ref()
        .map_or(0x3FFF, |nec| nec.variant().prog_mask());
    if !grid.compare(from, target).is_some_and(Ordering::is_le)
        || request.edges.iter().any(|edge| !grid.is_live(*edge))
        || request.pcs.iter().any(|&pc| pc > 0xff_ffff)
        || request.nec_pcs.iter().any(|&pc| pc > max_nec_pc)
        || request.st018_pcs.iter().any(|pc| pc & 3 != 0)
        || request
            .cx4_pcs
            .iter()
            .any(|&pc| pc > top_hg51b::MAX_LOGICAL_PC)
    {
        return StopOutcome::InvalidTarget;
    }
    if let Err(error) = system.state().canonical() {
        return StopOutcome::StateError(error);
    }
    if request.resume.is_some_and(|resume| {
        resume.instance != system.state().instance()
            || resume.epoch != system.debug_epoch()
            || resume.admission != system.history_stamp().admissions()
            || resume.cut != from
    }) {
        return StopOutcome::InvalidResume;
    }
    let mut access = system.access(&KEY);
    let mut pass = access.begin_pass();
    let (cut, reasons, pending, media_fault) = pass.machine_mut().run(
        target,
        request,
        observer,
        probe,
        stop_at_field_end.then_some(from),
        hooks,
    );
    pass.commit(cut);
    if cut != from || reasons != StopReasons::default() {
        count_pass(system);
    }
    if let Some(error) = media_fault {
        return StopOutcome::MediaFault { cut, error };
    }
    if reasons == StopReasons::default() {
        StopOutcome::Reached(cut)
    } else {
        let resume = pending.then(|| Resume {
            instance: system.state().instance(),
            epoch: system.debug_epoch(),
            admission: system.history_stamp().admissions(),
            cut,
            reasons,
        });
        StopOutcome::Stopped(DebugStop {
            cut,
            reasons,
            pending,
            resume,
        })
    }
}

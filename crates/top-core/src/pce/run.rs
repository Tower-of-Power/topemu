// SPDX-License-Identifier: MPL-2.0
//! Conservative deadline scan and strict CPU master-edge admission (ADR-0033 §3).
//!
//! An observed run services every master edge. An unobserved one lets the CPU
//! run by itself up to the next edge at which another device can act on it
//! (`run_cpu`), and the video catches up at that edge, at a port access or at
//! the cut (`Video::sync`). Both leave the same state, picture and sound at
//! every cut: `an_unobserved_run_matches_an_observed_one` compares them.

use alloc::vec::Vec;

use top_bus::{
    Apply, Class, CycleKind, CycleStatus, Event, InputKind, Observer, ProbeEvent, Reservation,
    Size, SourceId,
    arbitration::Deadline,
    av::{Aperture, FieldCut, FieldInfo, FrameSink, Parity, VideoStandard},
    pce_observe::{
        AccessSample, CaptureDetail, CpuSample, PceFact, PceObservation, TransferPhase, VdcLine,
        VideoOwner,
    },
};
use top_huc6270::BusOwner;
use top_huc6280::{Access, AccessKind, Bus as _, Direction, Event as CpuEvent, Phase, Retirement};
use top_state::Slot;
use top_time::{DomainId, PceTimebase as Grid, Time};

use super::{
    Pce, PceHostInput,
    board::{CD, CD_DMA, CPU, Machine, TABLE, VIDEO},
    cpu_bus::{self, CpuBus, CpuMemory, Effect},
    expansion::Expansion,
    state::PceScalars,
    video::{self, Pace},
};
use crate::{
    Exec, Inspect, Rewind, RuleMatch, RunOutcome, System, TableKind,
    exec::{
        Composition, DebugHistory, Execution, Pass, ResourceTable, RunMark, flatten, site_order,
        take_ties,
    },
    profile::{Callbacks, Hooks, Stage},
};

/// Profiling of the PC Engine scheduler.
trait PceHooks: Exec {
    #[inline]
    fn pce_hooks(&self) -> impl Hooks + '_ {
        self.run_hooks()
    }
}
impl<X: Exec> PceHooks for X {}

/// The PC Engine spelling of [`Inspect::with_profiling`].
pub trait PceInspectExt {
    /// Attach host profiling to a PC Engine command.
    fn with_pce_profiling<R>(
        &mut self,
        callbacks: Option<Callbacks>,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R;
}
impl<O: Observer> PceInspectExt for Inspect<O> {
    fn with_pce_profiling<R>(
        &mut self,
        callbacks: Option<Callbacks>,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.with_profiling(callbacks, run)
    }
}

impl Composition for Pce {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Pce;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> PceScalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        Machine::reference_bounds(from, target)
    }

    fn run<X: Exec>(machine: &mut Machine, run: &mut Execution<'_, X>, from: u64) {
        machine.run(run, from, &mut ());
    }
}

impl Machine {
    /// Whether the next CPU edge must go through [`Self::service`].
    fn cpu_pending(&self) -> bool {
        self.board.cpu_edge.is_none() || self.board.pending_reset
    }

    /// Take the master edges before `cut` that only count down in the CPU.
    fn catch_up_cpu(&mut self, cut: u64) {
        let ticks = self.cpu_edges(cut);
        if ticks == 0 {
            return;
        }
        let mut bus = CpuBus::new(&mut self.devices, self.board.next_master, ticks);
        let progress = self.cpu.step(&mut bus, ticks);
        debug_assert_eq!(progress.ticks, ticks);
        self.pass_cpu_edges(ticks);
    }

    /// CPU edges before `cut`.
    fn cpu_edges(&self, cut: u64) -> u32 {
        let gap = cut.saturating_sub(self.board.next_master);
        u32::try_from(gap.div_ceil(Grid::MASTER)).unwrap_or(u32::MAX)
    }

    fn pass_cpu_edges(&mut self, edges: u32) {
        self.board.next_master += u64::from(edges) * Grid::MASTER;
        self.board.cpu_edge = Some(self.board.next_master - Grid::MASTER);
    }

    /// Run the CPU by itself up to `cut`, before which no other device acts
    /// on it. Returns false after a device access, which can move that cut.
    fn run_cpu<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        cut: u64,
        sink: &mut dyn FrameSink,
    ) -> bool {
        loop {
            let edges = self.cpu_edges(cut);
            if edges == 0 {
                return true;
            }
            let lines = self.devices.lines();
            let done = {
                let hooks = run.exec.pce_hooks();
                let _guard = hooks.scope(Stage::PceCpu);
                let done = self
                    .cpu
                    .run_memory(&mut CpuMemory(&mut self.devices), lines, edges);
                hooks.work(Stage::PceCpu, u64::from(done.ticks));
                done
            };
            if done.ticks != 0 {
                self.pass_cpu_edges(done.ticks);
                self.board.seq = self.board.seq.wrapping_add(done.transfers);
                self.board.request = self
                    .cpu
                    .cycle_has_access()
                    .then_some(self.board.cpu_edge)
                    .flatten();
                if let Some(accepted) = done.interrupt {
                    self.board.accepted_irq = self.board.cpu_edge.filter(|_| accepted);
                }
            }
            let at = self.board.next_master + u64::from(self.cpu.idle_ticks()) * Grid::MASTER;
            if at >= cut {
                self.catch_up_cpu(cut);
                return true;
            }
            self.catch_up_cpu(at);
            let transferred = self.service_cpu_unobserved(run, at, sink);
            self.pass_cpu_edges(1);
            if transferred {
                return false;
            }
        }
    }

    fn deadline(&self, cut: u64, limit: u64, pace: Pace) -> Option<u64> {
        let mut next = Deadline::new(limit);
        next.include(self.board.next_host());
        next.include(
            self.devices
                .input
                .port()
                .and_then(super::input::port::PortState::next_host),
        );
        next.include(self.devices.expansion.next_tray().map(|e| e.at));
        if pace == Pace::Every || self.cpu_pending() {
            next.include(Some(self.board.next_master));
        } else {
            next.include(Some(self.devices.sound.source_edge()));
        }
        next.include(Some(self.devices.sound.next_edge()));
        next.include(Some(self.devices.video.next_due(pace)));
        next.include(self.devices.expansion.next_edge());
        next.include(self.devices.expansion.dma_edge(CD_DMA));
        next.next_at(cut)
    }

    /// An unobserved run lets the video fall behind the CPU, except under a
    /// `LaserActive` picture, whose mixer follows every dot.
    fn pace<X: Exec>(&self) -> Pace {
        let pac = self
            .devices
            .expansion
            .installed_cd()
            .is_some_and(|cd| cd.drive.pac.is_some());
        match (X::OBSERVED, pac) {
            (true, _) => Pace::Every,
            (false, true) => Pace::Active,
            (false, false) => Pace::Lazy,
        }
    }

    fn run<X: Exec>(&mut self, run: &mut Execution<'_, X>, from: u64, sink: &mut dyn FrameSink) {
        self.run_until(run, from, sink, None);
    }

    fn run_until<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        from: u64,
        sink: &mut dyn FrameSink,
        field: Option<u64>,
    ) {
        run.irq_at[usize::from(CPU)] = self.board.accepted_irq.map(Time::pce);
        let pace = self.pace::<X>();
        let mut cursor = from;
        loop {
            let mut limit = run.stop_at;
            if let Some(target) = field {
                let (current, _, end) = self.field_bounds(cursor);
                if current >= target {
                    limit = limit.min(end);
                }
            }
            let at = {
                let hooks = run.exec.pce_hooks();
                let _guard = hooks.scope(Stage::PceBoard);
                let at = self.deadline(cursor, limit, pace);
                if at.is_some() {
                    hooks.work(Stage::PceBoard, 1);
                }
                at
            };
            if pace != Pace::Every
                && !self.cpu_pending()
                && !self.run_cpu(run, at.unwrap_or(limit), sink)
            {
                cursor = self.board.next_master - Grid::MASTER + 1;
                continue;
            }
            if at.is_none() {
                self.devices.video.sync(limit, sink);
                run.stop_at = limit;
            }
            let Some(at) = at else { break };
            self.service(run, at, sink);
            cursor = at + 1;
            run.verify_cut(at);
        }
    }

    fn service<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, sink: &mut dyn FrameSink) {
        let master_due = self.board.next_master == at;
        let tray_changed = self.admit_inputs(run, at);
        let reset = master_due && (self.board.cpu_edge.is_none() || self.board.pending_reset);
        if reset {
            self.devices.video.sync(at, sink);
            if let Some(pins) = self.devices.reset(at) {
                run.exec.pce_hooks().work(Stage::PceInput, 1);
                fact(run, at, CPU, PceFact::ControllerPins(pins));
            }
            self.board.pending_reset = false;
            self.board.request = None;
            self.board.accepted_irq = None;
            if self.devices.video.chips().is_some() {
                sink.field_restart(at);
            }
        }
        {
            let hooks = run.exec.pce_hooks();
            let _guard = hooks.scope(Stage::PceSound);
            if self.devices.sound.close_output(at, sink) {
                hooks.work(Stage::PceSound, 1);
            }
            if reset {
                self.devices.sound.reset(at);
            } else if tray_changed {
                self.devices.sound.set_cdda(at, [0; 2]);
                if let Some(pac) = self
                    .devices
                    .expansion
                    .installed_cd()
                    .and_then(|cd| cd.drive.pac.as_ref())
                {
                    self.devices.sound.set_ld_audio(at, pac.audio());
                }
            }
        }
        self.service_video(run, at, sink);
        self.service_expansion(run, at);
        if at % Grid::PSG == 0 && master_due {
            let _guard = run.exec.pce_hooks().scope(Stage::PceSound);
            self.devices.sound.service_sources(at);
        }
        self.publish_pins(run, at);
        if master_due {
            self.service_cpu(run, at, reset, sink);
            self.board.next_master = at + Grid::MASTER;
            self.board.cpu_edge = Some(at);
        }
    }

    /// Admit every input due at `at` from the board, port and tray queues, in
    /// acceptance order. Returns whether the tray moved.
    fn admit_inputs<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) -> bool {
        let mut tray_changed = false;
        loop {
            let board = self.board.next_host_ordinal(at);
            let port = self.devices.input.port().and_then(|port| port.due(at));
            let from_port = match (board, port) {
                (Some(board), Some(port)) => port < board,
                (board, port) => board.is_none() && port.is_some(),
            };
            let host_ordinal = if from_port { port } else { board };
            if let Expansion::Cd(cd) = &mut self.devices.expansion
                && cd.next_tray().is_some_and(|e| {
                    e.at == at && host_ordinal.is_none_or(|ordinal| e.ordinal < ordinal)
                })
            {
                tray_changed |= cd.apply_tray();
                run.exec.pce_hooks().work(Stage::PceExpansion, 1);
                continue;
            }
            if host_ordinal.is_none() {
                break;
            }
            let admitted = {
                let hooks = run.exec.pce_hooks();
                let _guard = hooks.scope(Stage::PceInput);
                hooks.work(Stage::PceInput, 1);
                if from_port {
                    self.devices.input.port_mut().map(|port| {
                        let event = port.admit();
                        PceFact::Device {
                            ordinal: event.ordinal,
                            slot: event.slot,
                            code: event.code,
                            data: event.data,
                            motion: [event.dx, event.dy],
                        }
                    })
                } else {
                    self.board.take_host(at).map(|event| {
                        let buttons = if let PceHostInput::Pad(pressed) = event.input() {
                            self.devices.input.press(pressed);
                            Some(pressed.0.to_le_bytes()[0])
                        } else {
                            self.board.pending_reset = true;
                            None
                        };
                        PceFact::Host {
                            ordinal: event.ordinal,
                            buttons,
                        }
                    })
                }
            };
            let Some(admitted) = admitted else { break };
            fact(run, at, CPU, admitted);
        }
        tray_changed
    }

    fn service_video<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        sink: &mut dyn FrameSink,
    ) {
        let due = self.devices.video.next_due(self.pace::<X>()) == at;
        let observe = X::OBSERVED && X::Obs::BUS_STREAMS;
        let (line, status) = {
            let hooks = run.exec.pce_hooks();
            let _guard = hooks.scope(Stage::PceVideo);
            if due {
                self.devices.video.sync(at, sink);
                hooks.work(Stage::PceVideo, 1);
            }
            let pac = match &mut self.devices.expansion {
                Expansion::Cd(cd) => cd.drive.pac.as_deref_mut(),
                _ => None,
            };
            if due {
                let line = pac.map(|pac| move |raster| pac.line(raster));
                self.devices.video.service_raster(at, sink, observe, line)
            } else {
                (None, [0; 2])
            }
        };
        if due && observe {
            if let Some(chips) = self.devices.video.chips() {
                let storage = [(video::VRAM, video::SATB), (video::VRAM1, video::SATB1)];
                for ((vdc, status), (vram, satb)) in
                    chips.vdcs().into_iter().zip(status).zip(storage)
                {
                    let Some(vdc) = vdc else { continue };
                    for transfer in vdc.bus_transfers() {
                        let owner = match transfer.owner {
                            BusOwner::Display => VideoOwner::Display,
                            BusOwner::Cpu => VideoOwner::CpuPort,
                            BusOwner::VramDma => VideoOwner::VramDma,
                            BusOwner::SatbDma => VideoOwner::SatbDma,
                        };
                        let storage =
                            transfer
                                .populated
                                .then_some(if transfer.satb { satb } else { vram });
                        fact(
                            run,
                            at,
                            VIDEO,
                            PceFact::VideoBus {
                                owner,
                                address: transfer.address,
                                word: transfer.word,
                                write: transfer.write,
                                storage,
                            },
                        );
                    }
                    if status != 0 {
                        let fact_value = if vram == video::VRAM {
                            PceFact::VideoStatus(status)
                        } else {
                            PceFact::VideoStatus1(status)
                        };
                        fact(run, at, VIDEO, fact_value);
                    }
                }
            }
        }
        if let Some((field, line)) = line {
            fact(run, at, VIDEO, PceFact::Raster { field, line });
            if X::OBSERVED && X::Obs::PCE_DEBUG {
                // A line starts at this exclusive edge, before its pixel and CPU effects.
                if X::OBSERVED {
                    run.probe(&ProbeEvent::Before {
                        master: VIDEO,
                        addr: u32::from(line),
                        kind: CycleKind::Pin,
                        at,
                    });
                }
            }
            if pce_captures(run, Observer::wants_pce_capture)
                && let Some(chips) = self.devices.video.chips()
            {
                for (chip, vdc) in (0u8..).zip(chips.vdcs()) {
                    let Some(vdc) = vdc else { continue };
                    let beam = vdc.beam();
                    let register = |index| vdc.peek_register(index).unwrap_or_default();
                    let line = VdcLine {
                        relative: beam.relative_line,
                        rcr: register(6),
                        cr: register(5),
                        bxr: register(7),
                        byr: register(8),
                        display: beam.vertical_display,
                        burst: vdc.burst(),
                    };
                    capture(run, VIDEO, at, PceFact::VdcLine { chip, line });
                }
            }
        }
    }

    fn service_expansion<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        let wire_due = self.devices.expansion.next_edge() == Some(at);
        let dma_due = self.devices.expansion.dma_edge(CD_DMA) == Some(at);
        if wire_due || dma_due {
            let hooks = run.exec.pce_hooks();
            let guard = hooks.scope(Stage::PceExpansion);
            let adpcm_write = if X::OBSERVED
                && X::Obs::BUS_STREAMS
                && let Expansion::Cd(cd) = &self.devices.expansion
                && cd.adpcm.state.write_at == Some(at)
            {
                Some(PceFact::StorageWrite {
                    storage: top_bus::pce_observe::StorageByte {
                        id: super::cd::adpcm::RAM,
                        offset: u32::from(cd.adpcm.state.write_pointer),
                        lane: 0,
                    },
                    data: cd.adpcm.state.write_buffer,
                })
            } else {
                None
            };
            // The data sector this service may load, read before it does.
            let data_due = match &self.devices.expansion {
                Expansion::Cd(cd) => {
                    let transfer = cd.drive.transfer();
                    (transfer.deadline == Some(at)).then_some(transfer.next_lba)
                }
                _ => None,
            };
            let (adpcm, cdda) = self.devices.expansion.service(at);
            if let Some(sample) = adpcm {
                self.devices.sound.set_adpcm(at, sample);
            }
            if let Some(sample) = cdda {
                self.devices.sound.set_cdda(at, sample);
                if let Some(pac) = self
                    .devices
                    .expansion
                    .installed_cd()
                    .and_then(|cd| cd.drive.pac.as_ref())
                {
                    self.devices.sound.set_ld_audio(at, pac.audio());
                }
            }
            hooks.work(Stage::PceExpansion, 1);
            drop(guard);
            if let Some(write) = adpcm_write {
                fact(run, at, CD, write);
            }
            if pce_captures(run, Observer::wants_pce_capture)
                && let Expansion::Cd(cd) = &self.devices.expansion
            {
                if let Some(lba) = data_due
                    && cd.drive.transfer().next_lba != lba
                {
                    capture(run, CD, at, PceFact::CdSector { lba, audio: false });
                }
                if cdda.is_some()
                    && let Some(lba) = cd.drive.audio_sector_started()
                {
                    capture(run, CD, at, PceFact::CdSector { lba, audio: true });
                }
                if let Some((address, nibble)) = cd.adpcm.consumed {
                    capture(run, CD, at, PceFact::AdpcmNibble { address, nibble });
                }
            }
        }
    }

    fn publish_pins<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        let pins = self.devices.lines();
        let levels = u8::from(pins.irq2) | (u8::from(pins.irq1) << 1) | (u8::from(pins.nmi) << 2);
        let changed = self.board.irq ^ levels;
        if changed != 0 {
            self.board.irq = levels;
            self.board.irq_since = at;
            for (mask, master) in [(0b010, VIDEO), (0b001, CD), (0b100, CPU)] {
                if changed & mask != 0 {
                    fact(
                        run,
                        at,
                        master,
                        PceFact::IrqPins {
                            levels,
                            changed: mask,
                        },
                    );
                }
            }
        }
    }

    fn service_cpu<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        reset: bool,
        sink: &mut dyn FrameSink,
    ) {
        if !X::OBSERVED && !reset {
            self.service_cpu_unobserved(run, at, sink);
            return;
        }
        if reset {
            self.reset_cpu(run, at);
        } else {
            // Complete one staged master interval. Timed phases never run
            // during the zero-budget drain below.
            self.cpu_step(run, at, 1);
        }

        loop {
            let phase = self.cpu.phase();
            match phase {
                Phase::Start => self.begin_cycle(run, at),
                Phase::Effect => self.before_effect(run, at),
                Phase::Finish => {}
                _ => break,
            }
            self.cpu_step(run, at, 0);
        }
    }

    /// The same phases as [`Self::service_cpu`] without the facts. Returns
    /// whether a transfer completed.
    fn service_cpu_unobserved<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        sink: &mut dyn FrameSink,
    ) -> bool {
        let mut transferred = false;
        let mut lines = self.devices.lines();
        let mut budget = 1;
        loop {
            if self.cpu.phase() == Phase::Effect
                && self.cpu.pending_access().is_some_and(cpu_bus::is_video)
            {
                self.devices.video.sync(at + 1, sink);
            }
            let (progress, effect) = {
                let hooks = run.exec.pce_hooks();
                let _guard = hooks.scope(Stage::PceCpu);
                let mut bus = CpuBus::with_lines(&mut self.devices, at, budget, lines);
                let progress = self.cpu.step(&mut bus, budget);
                lines = bus.lines();
                hooks.work(Stage::PceCpu, u64::from(progress.ticks));
                (progress, bus.effects().next())
            };
            if let Some(effect) = effect {
                self.board.request = None;
                self.board.seq = self.board.seq.wrapping_add(1);
                if effect.pins.is_some() {
                    run.exec.pce_hooks().work(Stage::PceInput, 1);
                }
                self.publish_pins(run, at);
                transferred = true;
            }
            if let CpuEvent::Retired(retirement) = progress.event {
                self.retire(run, retirement, at);
            }
            match self.cpu.phase() {
                Phase::Start => {
                    if self.cpu.cycle_has_access() {
                        self.board.request = Some(at);
                    }
                }
                Phase::Effect | Phase::Finish => {}
                _ => break,
            }
            budget = 0;
        }
        transferred
    }

    fn reset_cpu<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        if X::OBSERVED {
            run.probe_committed(
                &ProbeEvent::Accept {
                    master: CPU,
                    kind: InputKind::Reset,
                    at,
                },
                Some(at),
            );
        }
        fact(run, at, CPU, PceFact::Reset);
        let mut bus = CpuBus::new(&mut self.devices, at, 0);
        self.cpu.reset(&mut bus);
        let effects: [Option<Effect>; 2] = {
            let mut effects = bus.effects();
            [effects.next(), effects.next()]
        };
        for effect in effects.into_iter().flatten() {
            self.board.request = Some(at);
            self.transfer_request(run, effect.transfer.access, at);
            self.report_transfer(run, effect, at);
        }
    }

    fn begin_cycle<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        if self.cpu.at_instruction_boundary() {
            if pce_captures(run, |obs| obs.wants_pce_detail(CaptureDetail::Instruction)) {
                capture(
                    run,
                    CPU,
                    at,
                    PceFact::InstructionStart {
                        cpu: self.cpu_sample(),
                        cycle_master_clocks: self.cpu.speed().ticks(),
                    },
                );
            }
            if X::OBSERVED {
                self.debug_probe(
                    run,
                    ProbeEvent::Insn {
                        master: CPU,
                        pc: u32::from(self.cpu.registers().pc),
                        at,
                    },
                    None,
                );
            }
        }
        if let Some(access) = self.cpu.pending_access() {
            self.board.request = Some(at);
            self.transfer_request(run, access, at);
        }
    }

    fn before_effect<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64) {
        if let Some(access) = self.cpu.pending_access() {
            if self.devices.video.contends(access) {
                transfer_fact(run, access, self.board.seq, at, TransferPhase::Retry);
            } else {
                if X::OBSERVED {
                    self.debug_probe(
                        run,
                        ProbeEvent::Before {
                            master: CPU,
                            addr: cpu_bus::physical(access),
                            kind: cycle_kind(access),
                            at,
                        },
                        Some(AccessSample {
                            address: cpu_bus::address(access),
                            data: match access.direction {
                                Direction::Read => None,
                                Direction::Write(data) => Some(data),
                            },
                            status: None,
                            storage: None,
                        }),
                    );
                }
                if X::OBSERVED && X::Obs::BUS_STREAMS {
                    run.reserve(
                        cpu_bus::space(&self.devices, access) as u16,
                        &Reservation {
                            master: CPU,
                            seq: self.board.seq,
                            grant: Time::pce(at),
                            end: Some(Time::pce(at)),
                        },
                    );
                }
            }
        }
    }

    fn cpu_step<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, budget: u32) {
        let phase = self.cpu.phase();
        let capture_timing = pce_captures(run, |obs| obs.wants_pce_detail(CaptureDetail::Timing));
        let timer = capture_timing && self.timer_irq();
        let old_mpr = if X::OBSERVED {
            self.cpu.registers().mpr
        } else {
            [0; 8]
        };
        if capture_timing && timer != self.timer_irq() {
            capture(run, CPU, at, PceFact::IrqTimer(!timer));
        }
        let (progress, effect) = {
            let hooks = run.exec.pce_hooks();
            let _guard = hooks.scope(Stage::PceCpu);
            let mut bus = CpuBus::new(&mut self.devices, at, budget);
            let progress = self.cpu.step(&mut bus, budget);
            hooks.work(Stage::PceCpu, u64::from(progress.ticks));
            (progress, bus.effects().next())
        };
        let sampled =
            matches!(phase, Phase::Nominal | Phase::WriteWait) && phase != self.cpu.phase();
        if sampled && X::OBSERVED && X::Obs::BUS_STREAMS {
            let raw = self.cpu.io().raw_requests(self.devices.lines());
            let masked = if self.cpu.registers().p & 4 == 0 {
                raw & !self.cpu.io().irq_disable()
            } else {
                0
            };
            fact(run, at, CPU, PceFact::IrqSample { raw, masked });
        }
        if let Some(effect) = effect {
            let seq = self.board.seq;
            self.report_transfer(run, effect, at);
            if capture_timing
                && matches!(effect.transfer.access.direction, Direction::Read)
                && effect.transfer.access.video_wait(self.cpu.speed()) != 0
                && effect.transfer.access.kind != AccessKind::ResetVector
            {
                self.video_wait_end(run, at, seq);
            }
            self.publish_pins(run, at);
        }
        if capture_timing && sampled && phase == Phase::WriteWait {
            self.video_wait_end(run, at, self.board.seq.wrapping_sub(1));
        }
        if X::OBSERVED && old_mpr != self.cpu.registers().mpr {
            fact(run, at, CPU, PceFact::Mpr(self.cpu.registers().mpr));
        }
        if let CpuEvent::Retired(retirement) = progress.event {
            self.retire(run, retirement, at);
        }
    }

    fn retire<X: Exec>(&mut self, run: &mut Execution<'_, X>, retirement: Retirement, at: u64) {
        match retirement {
            Retirement::Instruction { pc, opcode } => {
                if pce_captures(run, |obs| obs.wants_pce_detail(CaptureDetail::Instruction)) {
                    capture(
                        run,
                        CPU,
                        at,
                        PceFact::InstructionRetired {
                            pc,
                            opcode,
                            next_pc: self.cpu.registers().pc,
                        },
                    );
                }
                if !self.cpu.at_instruction_boundary() {
                    self.board.accepted_irq = Some(at);
                    fact(run, at, CPU, PceFact::IrqAccept);
                    if X::OBSERVED {
                        run.probe(&ProbeEvent::Accept {
                            master: CPU,
                            kind: InputKind::Interrupt,
                            at,
                        });
                    }
                }
                if X::OBSERVED {
                    run.probe_committed(&ProbeEvent::InsnEnd { master: CPU, at }, Some(at));
                }
            }
            Retirement::Interrupt { vector } => {
                self.board.accepted_irq = None;
                let pc = self.cpu.registers().pc;
                fact(run, at, CPU, PceFact::Handler { vector, pc });
                if X::OBSERVED {
                    run.probe(&ProbeEvent::HandlerEntry {
                        master: CPU,
                        pc: u32::from(pc),
                        at,
                    });
                }
            }
        }
    }

    fn video_wait_end<X: Exec>(&self, run: &mut Execution<'_, X>, at: u64, seq: u32) {
        capture(
            run,
            CPU,
            at,
            PceFact::VideoWaitEnd {
                seq,
                master_clocks: self.cpu.speed().ticks(),
            },
        );
    }

    fn timer_irq(&self) -> bool {
        self.cpu.io().raw_requests(top_huc6280::Lines::default()) & 4 != 0
    }

    fn transfer_request<X: Exec>(&self, run: &mut Execution<'_, X>, access: Access, at: u64) {
        transfer_fact(run, access, self.board.seq, at, TransferPhase::Request);
    }

    fn report_transfer<X: Exec>(&mut self, run: &mut Execution<'_, X>, effect: Effect, at: u64) {
        let Effect {
            transfer,
            storage,
            pins,
        } = effect;
        let access = transfer.access;
        let request = self.board.request.take().unwrap_or(at);
        let seq = self.board.seq;
        self.board.seq = seq.wrapping_add(1);
        let addr = cpu_bus::physical(access);
        let kind = cycle_kind(access);
        let data = u32::from(transfer.data);
        let status = if transfer.open_bus {
            CycleStatus::OpenBus
        } else {
            CycleStatus::Ok
        };
        if let Some(pins) = pins {
            run.exec.pce_hooks().work(Stage::PceInput, 1);
            fact(run, at, CPU, PceFact::ControllerPins(pins));
        }
        if X::OBSERVED && X::Obs::BUS_STREAMS {
            transfer_fact(
                run,
                access,
                seq,
                at,
                TransferPhase::Strobe {
                    data: transfer.data,
                    open_bus: transfer.open_bus,
                    storage,
                },
            );
            if let (
                top_huc6280::Target::Mapped {
                    physical: physical @ 0x1f_e400..=0x1f_e7ff,
                    ..
                },
                Direction::Write(_),
            ) = (access.target, access.direction)
            {
                if physical.trailing_zeros() >= 3 {
                    if let Some(chips) = self.devices.video.chips() {
                        fact(run, at, VIDEO, PceFact::VceControl(chips.vce.control()));
                    }
                }
            }
            let space = cpu_bus::space(&self.devices, access) as u16;
            run.event(
                CPU,
                &Event::Cycle {
                    seq,
                    target: space,
                    kind,
                    addr,
                    data,
                    status,
                    request,
                    grant: at,
                    effect: at,
                    end: at,
                },
            );
            let write = kind.is_write();
            run.apply(
                space,
                &Apply {
                    source: SourceId::Master(CPU),
                    class: if write { Class::Change } else { Class::Sample },
                    at: Time::pce(at),
                    order: CPU,
                    addr,
                    written: if write { data } else { 0 },
                    sampled: if write { 0 } else { data },
                    status,
                },
            );
        }
        self.capture_palette_write(run, access, storage, at);
        if X::OBSERVED {
            self.debug_probe(
                run,
                ProbeEvent::AfterWithStatus {
                    master: CPU,
                    addr,
                    size: Size::Byte,
                    pc: None,
                    data,
                    status,
                    kind,
                    at,
                },
                Some(AccessSample {
                    address: cpu_bus::address(access),
                    data: Some(transfer.data),
                    status: Some(status),
                    storage,
                }),
            );
        }
    }

    #[inline]
    fn capture_palette_write<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        access: Access,
        storage: Option<top_bus::pce_observe::StorageByte>,
        at: u64,
    ) {
        if X::OBSERVED
            && X::Obs::PCE_CAPTURE
            && matches!(access.direction, Direction::Write(_))
            && storage.is_some_and(|byte| byte.id == video::PALETTE)
            && pce_captures(run, |obs| {
                obs.wants_pce_detail(CaptureDetail::ActivePalette)
            })
            && let Some(chips) = self.devices.video.chips()
            && chips.active_picture(at)
        {
            capture(run, VIDEO, at, PceFact::ActivePaletteWrite);
        }
    }

    #[inline]
    fn debug_probe<X: Exec>(
        &self,
        run: &mut Execution<'_, X>,
        event: ProbeEvent,
        access: Option<AccessSample>,
    ) {
        if X::OBSERVED
            && X::Obs::PCE_DEBUG
            && let Some(observer) = run.exec.observer()
        {
            let r = self.cpu.registers();
            let cpu = self.cpu_sample();
            let access = if matches!(event, ProbeEvent::Insn { .. })
                && observer.wants_pce_instruction_storage()
            {
                let physical = top_huc6280::translate(&r.mpr, r.pc);
                let read = self.devices.peek(
                    physical,
                    super::debug::IoView::new(&self.cpu, self.devices.lines()),
                );
                Some(AccessSample {
                    address: top_bus::pce_observe::Address::Mapped {
                        logical: r.pc,
                        physical,
                    },
                    data: None,
                    status: None,
                    storage: read.storage,
                })
            } else {
                access
            };
            observer.pce_debug(&event, cpu, access, &|physical, address| {
                let physical = if physical {
                    (address < 0x20_0000).then_some(address)?
                } else {
                    top_huc6280::translate(&r.mpr, u16::try_from(address).ok()?)
                };
                let io = super::debug::IoView::new(&self.cpu, self.devices.lines());
                let read = self.devices.peek(physical, io);
                match (read.storage, read.value) {
                    (Some(_), top_huc6280::Read::Driven(byte)) => Some(byte),
                    _ => None,
                }
            });
        }
        if X::OBSERVED
            && X::Obs::PCE_DEBUG
            && let ProbeEvent::Insn { at, .. } = event
        {
            // At a retained PCE cut the preceding cycle has retired and the
            // nominal opcode cycle has started. Its strobe remains in the future.
            run.probe_committed(&event, Some(at));
        } else {
            run.probe(&event);
        }
    }

    fn cpu_sample(&self) -> CpuSample {
        let r = self.cpu.registers();
        CpuSample {
            a: r.a,
            x: r.x,
            y: r.y,
            s: r.s,
            p: r.p,
            pc: r.pc,
            mpr: r.mpr,
        }
    }
}

fn fact<X: Exec>(run: &mut Execution<'_, X>, at: u64, master: u8, fact: PceFact) {
    if X::OBSERVED && X::Obs::BUS_STREAMS {
        run.event(
            master,
            &Event::Pce(PceObservation {
                at: Time::pce(at),
                fact,
            }),
        );
    }
    if pce_captures(run, Observer::wants_pce_capture) {
        capture(run, master, at, fact);
    }
}

#[inline]
fn pce_captures<X: Exec>(run: &mut Execution<'_, X>, wants: impl FnOnce(&X::Obs) -> bool) -> bool {
    X::OBSERVED
        && X::Obs::PCE_CAPTURE
        && matches!(run.pass, Pass::Run | Pass::Retain)
        && run.exec.observer().is_some_and(|observer| wants(observer))
}

fn capture<X: Exec>(run: &mut Execution<'_, X>, master: u8, at: u64, fact: PceFact) {
    if let Some(observer) = run.exec.observer() {
        observer.pce_capture(
            master,
            PceObservation {
                at: Time::pce(at),
                fact,
            },
        );
    }
}

fn transfer_fact<X: Exec>(
    run: &mut Execution<'_, X>,
    access: Access,
    seq: u32,
    at: u64,
    phase: TransferPhase,
) {
    fact(
        run,
        at,
        CPU,
        PceFact::Transfer {
            seq,
            address: cpu_bus::address(access),
            role: cpu_bus::role(access),
            write: matches!(access.direction, Direction::Write(_)),
            phase,
        },
    );
}

const fn cycle_kind(access: Access) -> CycleKind {
    match (access.kind, access.direction) {
        (AccessKind::Opcode, _) => CycleKind::Fetch,
        (AccessKind::VdcStrobe, _) => CycleKind::IoWrite,
        (_, Direction::Read) => CycleKind::Read,
        (_, Direction::Write(_)) => CycleKind::Write,
    }
}

impl Machine {
    fn field_bounds(&self, cut: u64) -> (u64, u64, u64) {
        self.devices.video.chips().map_or_else(
            || {
                let index = cut / Grid::FIELD;
                let start = index * Grid::FIELD;
                (index, start, start + Grid::FIELD)
            },
            video::Fitted::field,
        )
    }

    fn field_restarted(&self, start: u64) -> bool {
        self.devices
            .video
            .chips()
            .is_some_and(|chips| chips.restarted_at(start))
    }
}

impl System<Pce> {
    /// Predict the next physical field rollover from the current D2 selection.
    #[must_use]
    pub fn pce_field_end(&self) -> Option<Time> {
        let cut = self.cut().edge;
        let (_, _, end) = self.machine.sys.field_bounds(cut);
        let end = if cut == end {
            let lines = self
                .machine
                .sys
                .devices
                .video
                .chips()
                .map_or(video::LINES, |chips| chips.vce.frame_lines());
            Grid::deadline(end, 1, u64::from(lines) * Grid::LINE)?
        } else {
            end
        };
        Machine::live_cut(end).then_some(Time::pce(end))
    }

    /// Describe the current native field from a retained or partial prefix.
    #[must_use]
    pub fn pce_field_info(&self, prefix: Time) -> Option<FieldInfo> {
        let cut = Grid::edge(prefix).ok()?;
        let (index, start, end) = self.machine.sys.field_bounds(cut);
        // At an exclusive rollover cut a new capture belongs to the
        // pending field. An earlier prefix still addresses the completed field.
        let (index, start, end) = if cut == end && self.cut().edge == end {
            (index + 1, end, self.pce_field_end()?.edge)
        } else {
            (index, start, end)
        };
        // A reset restarts the raster inside a capture, which then holds only
        // the new field. Any other prefix must lie within its own field.
        let cut = if cut < start && self.machine.sys.field_restarted(start) {
            start
        } else {
            cut
        };
        let local = cut.checked_sub(start)?;
        (cut <= self.cut().edge && self.cut().edge <= end).then_some(FieldInfo {
            index,
            complete: cut == start && self.cut().edge == end,
            aperture: Aperture::FullRaster,
            standard: VideoStandard::Ntsc,
            start,
            end: self.cut().edge,
            parity: Parity::Progressive,
            aligned: cut == start,
            start_cut: (local != 0).then_some(FieldCut {
                raster: u16::try_from(local / Grid::LINE).ok()?,
                offset: local % Grid::LINE,
                line_ticks: Grid::LINE,
            }),
        })
    }

    /// Run to the actual field rollover, reconsidering the boundary after
    /// each video edge and CPU effect. The next field's edge remains due.
    pub fn run_pce_field<X: Exec>(
        &mut self,
        exec: &mut X,
        sink: &mut dyn FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason> {
        if exec.stopping() {
            return RunOutcome::InvalidPolicy;
        }
        if self.machine.sys.devices.video.chips().is_none() {
            let Some(end) = self.pce_field_end() else {
                return RunOutcome::InvalidTarget;
            };
            return self.run_pce(exec, end, sink);
        }
        let from = self.cut().edge;
        let Some((limit, field)) = self.pce_field_run() else {
            return RunOutcome::InvalidTarget;
        };
        let mut run = Execution::new_reference(exec, limit, &TABLE);
        self.machine
            .sys
            .run_until(&mut run, from, sink, Some(field));
        let cut = Time::pce(run.stop_at);
        self.machine.set_cut(cut);
        RunOutcome::Reached(cut)
    }

    /// The deadline limit of a run to the actual rollover, and the index of
    /// the field that run completes. A reset can restart the raster at any
    /// point, so the limit leaves room for one more whole field.
    fn pce_field_run(&self) -> Option<(Time, u64)> {
        let from = self.cut().edge;
        let (index, start, end) = self.machine.sys.field_bounds(from);
        let next = from == end;
        let origin = if next { end } else { start };
        let limit =
            Grid::deadline(origin, 2 * 263, Grid::LINE).filter(|&cut| Machine::live_cut(cut))?;
        Some((Time::pce(limit), index + u64::from(next)))
    }

    /// Advance the board using the PCE Exact schedule and publish the
    /// retained native video and canonical PCM directly to the sink.
    pub fn run_pce<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        sink: &mut dyn FrameSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason> {
        let Some((from, _)) = Machine::reference_bounds(self.cut(), target) else {
            return RunOutcome::InvalidTarget;
        };
        if exec.stopping() {
            return RunOutcome::InvalidPolicy;
        }
        let mut run = Execution::new_reference(exec, target, &TABLE);
        self.machine.sys.run(&mut run, from, sink);
        self.machine.set_cut(target);
        RunOutcome::Reached(target)
    }

    /// Run with ADR-0013 exclusive stops. The provisional pass has no
    /// A/V sink. Only effects before the selected cut reach the real sink.
    pub fn run_pce_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        sink: &mut dyn FrameSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.pce_stoppable(inspect, target, None, recovery, endpoint, sink)
    }

    /// [`Self::run_pce_field`] with ADR-0013 exclusive stops: run to the
    /// actual field rollover unless a stop comes first.
    pub fn run_pce_field_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        sink: &mut dyn FrameSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        if self.machine.sys.devices.video.chips().is_none() {
            let Some(end) = self.pce_field_end() else {
                return RunOutcome::InvalidTarget;
            };
            return self.run_pce_stoppable(inspect, end, recovery, endpoint, sink);
        }
        let Some((limit, field)) = self.pce_field_run() else {
            return RunOutcome::InvalidTarget;
        };
        self.pce_stoppable(inspect, limit, Some(field), recovery, endpoint, sink)
    }

    fn pce_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        field: Option<u64>,
        recovery: &mut Slot<Machine>,
        endpoint: &mut Slot<Machine>,
        sink: &mut dyn FrameSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if Machine::reference_bounds(from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if from == target {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = endpoint
            .check(&self.machine)
            .and_then(|()| self.save(recovery))
        {
            return RunOutcome::StateError(error);
        }
        if let Some(history) = inspect.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                inspect.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                inspect.resume.clear();
            }
        }

        let entry = RunMark::take(inspect);
        let (cut, mut ties) = match self.pce_without_debug_output(|system| {
            let result = system.pce_probe_pass(inspect, Pass::Armed, from, target, field);
            entry.restore(inspect);
            top_state::load(&mut system.machine, recovery).map(|()| result)
        }) {
            Ok(result) => result,
            Err(error) => return RunOutcome::StateError(error),
        };

        // Replay into the returned cut. The endpoint probe is speculative and
        // rewound before the host observes its effects.
        let mut run = Execution::new_reference(inspect, cut, &TABLE);
        run.pass = Pass::Retain;
        run.from = from.edge;
        run.with_exact_matches();
        self.machine.sys.run(&mut run, from.edge, sink);
        take_ties(&mut run.requests, cut.edge, &mut ties);
        self.machine.set_cut(cut);
        if let Err(error) = top_state::save(&mut self.machine, endpoint) {
            return RunOutcome::StateError(error);
        }
        if Machine::live_cut(cut.edge + 1) {
            let mark = RunMark::take(inspect);
            if let Err(error) = self.pce_without_debug_output(|system| {
                let (_, frontier_requests) =
                    system.pce_probe_pass(inspect, Pass::Ties, cut, Time::pce(cut.edge + 1), None);
                ties.extend(frontier_requests);
                mark.restore(inspect);
                top_state::load(&mut system.machine, endpoint)
            }) {
                return RunOutcome::StateError(error);
            }
        }

        inspect.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            inspect.resume.clear();
        }
        let mut stops = flatten(ties, |_| None);
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }

    fn pce_probe_pass<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        pass: Pass,
        from: Time,
        target: Time,
        field: Option<u64>,
    ) -> (Time, Vec<crate::exec::Hit<Vec<RuleMatch<R>>>>)
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, target, &TABLE);
        run.pass = pass;
        run.from = from.edge;
        run.with_exact_matches();
        self.machine
            .sys
            .run_until(&mut run, from.edge, &mut (), field);
        let edge = if pass == Pass::Ties {
            from.edge
        } else {
            run.stop_at
        };
        let mut ties = Vec::new();
        take_ties(&mut run.requests, edge, &mut ties);
        (Time::pce(edge), ties)
    }
}

// SPDX-License-Identifier: MPL-2.0
//! ADR-0028 exclusive cuts and ordered board edges.

use super::{BusBeat, Machine, Scalars, Snes, SnesSample, audio::AudioClock};
use crate::{
    System,
    exec::{
        Composition, Exec, Execution, Resource, ResourceTable, RunFault, TableKind, static_table,
    },
};
use core::cmp::Ordering;
use top_bus::av::{
    Aperture, FieldInfo, FrameSink, Parity, PixelCode, SourceId, Span, VideoStandard,
};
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
    fn edge(&mut self, _at: Time) {}
    fn bus(&mut self, _beat: BusBeat) {}
    fn apu_cycle(&mut self, _at: Time, _cycle: SpcCycle) {}
    fn apu_sample(&mut self, _at: Time, _stems: SampleStems) {}
    fn pcm(&mut self, _sample: SnesSample) {}
    fn video(&mut self, _span: Span, _codes: &[PixelCode]) {}
    fn cpu_access(&mut self, _beat: BusBeat) -> bool {
        false
    }
}
impl DebugObserver for () {}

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
    fn edge(&mut self, at: Time) {
        self.inner.edge(at);
    }
    fn bus(&mut self, beat: BusBeat) {
        self.inner.bus(beat);
    }
    fn apu_cycle(&mut self, at: Time, cycle: SpcCycle) {
        self.inner.apu_cycle(at, cycle);
    }
    fn apu_sample(&mut self, at: Time, stems: SampleStems) {
        self.inner.apu_sample(at, stems);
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
}

#[derive(Clone, Copy, Default)]
pub struct DebugRequest<'a> {
    /// Synthetic pre-effect stop coordinates. A shared instant can request
    /// either or both semantic domains.
    pub edges: &'a [Time],
    pub pcs: &'a [u32],
    pub step: bool,
    pub apu_pcs: &'a [u16],
    pub apu_step: bool,
    pub resume: Option<Resume>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StopReasons {
    pub pc: Option<u32>,
    pub apu_pc: Option<u16>,
    pub apu_instruction_retired: Option<Time>,
    pub master: Option<Time>,
    pub apu: Option<Time>,
    pub instruction_retired: Option<Time>,
    pub access: Option<BusBeat>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopOutcome {
    Reached(Time),
    Stopped(DebugStop),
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

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.run(
            Time::snes_master(exec.target),
            DebugRequest::default(),
            &mut ExecObserver(exec),
        );
    }

    fn run_interval<X: Exec>(
        machine: &mut Machine,
        exec: &mut Execution<'_, X>,
        _: u64,
        target: Time,
    ) -> Result<(), (Time, RunFault)> {
        machine.run(target, DebugRequest::default(), &mut ExecObserver(exec));
        Ok(())
    }
}

struct ExecObserver<'a, 'b, X>(&'a mut Execution<'b, X>);

impl<X: Exec> DebugObserver for ExecObserver<'_, '_, X> {
    fn cpu_access(&mut self, beat: BusBeat) -> bool {
        if let Some(event) = super::logical_access(beat) {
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

    fn pending_reasons(&self, master: bool, apu: bool, request: DebugRequest<'_>) -> StopReasons {
        let mut reasons = StopReasons::default();
        if master {
            let edge = Time::snes_master(self.state.master);
            reasons.master = request.edges.contains(&edge).then_some(edge);
            reasons.pc = self
                .pending_pc(edge.edge)
                .filter(|pc| request.pcs.contains(pc));
        }
        if apu {
            let edge = Time::snes_apu(self.state.apu);
            reasons.apu = request.edges.contains(&edge).then_some(edge);
            if !master || self.state.reset != Some(self.state.master) {
                reasons.apu_pc = self
                    .apu
                    .pending_pc(self.state.apu_phase, edge.edge)
                    .filter(|pc| request.apu_pcs.contains(pc));
            }
        }
        reasons
    }

    #[allow(clippy::too_many_lines)]
    fn run(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        obs: &mut dyn DebugObserver,
    ) -> (Time, StopReasons, bool) {
        let grid = self.board.clocks();
        let retired = self.state.retired;
        let audio = AudioClock::new(self.board);
        loop {
            let (at, master, apu) = self.deadline(grid);
            let order = grid.compare(at, target);
            if order == Some(Ordering::Greater) || at == SnesTimebase::TERMINAL {
                break;
            }
            audio.publish(&mut self.state.mixer, at, false, &mut |sample| {
                obs.pcm(sample)
            });
            let mut reasons = self.pending_reasons(master, apu, request);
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
            }
            if reasons != StopReasons::default() {
                return (at, reasons, true);
            }
            if order != Some(Ordering::Less) {
                break;
            }
            audio.publish(&mut self.state.mixer, at, true, &mut |sample| {
                obs.pcm(sample)
            });
            if master && self.state.reset == Some(self.state.master) {
                self.apu.reset(&mut self.state.apu_phase, self.state.apu);
                audio.change(&mut self.state.mixer, at, [0; 2]);
            }
            let apu_at = Time::snes_apu(self.state.apu);
            let mut apu_instruction_retired = None;
            if apu {
                obs.edge(apu_at);
                let (sample, cycle, retired) =
                    self.apu.tick(&mut self.state.apu_phase, apu_at.edge);
                if let Some(sample) = sample {
                    audio.change(&mut self.state.mixer, apu_at, sample.output);
                    obs.apu_sample(apu_at, sample);
                }
                if let Some(cycle) = cycle {
                    obs.apu_cycle(apu_at, cycle);
                }
                apu_instruction_retired = (request.apu_step && retired).then_some(apu_at);
                self.state.apu += 1;
            }
            let mut access = None;
            let mut instruction_retired = None;
            if master {
                let edge = self.state.master;
                obs.edge(Time::snes_master(edge));
                let mut pixels = EdgePixels::default();
                self.tick_master_video(
                    edge,
                    &mut |beat| {
                        obs.bus(beat);
                        if super::logical_access(beat).is_some() && obs.cpu_access(beat) {
                            access = Some(beat);
                        }
                    },
                    &mut pixels,
                );
                for &(raster, master, period, code) in &pixels.items[..pixels.len] {
                    obs.video(
                        Span {
                            raster,
                            start: master,
                            period,
                        },
                        &[PixelCode(code)],
                    );
                }
                self.state.master += 1;
                instruction_retired = (request.step && self.state.retired != retired)
                    .then_some(Time::snes_master(edge));
            }
            if apu {
                self.apu.sample_port(&mut self.state.apu_phase, apu_at.edge);
            }
            if access.is_some()
                || instruction_retired.is_some()
                || apu_instruction_retired.is_some()
            {
                let (cut, master, apu) = self.deadline(grid);
                audio.publish(&mut self.state.mixer, cut, false, &mut |sample| {
                    obs.pcm(sample)
                });
                let mut reasons = self.pending_reasons(master, apu, request);
                let pending = reasons != StopReasons::default();
                reasons.instruction_retired = instruction_retired;
                reasons.apu_instruction_retired = apu_instruction_retired;
                reasons.access = access;
                return (cut, reasons, pending);
            }
        }
        audio.publish(&mut self.state.mixer, target, false, &mut |sample| {
            obs.pcm(sample)
        });
        (target, StopReasons::default(), false)
    }
}

impl System<Snes> {
    /// Run to an exact exclusive cut or to the earliest matching SNES stop.
    /// Pending stop discovery includes the host target and both domains at a tie.
    #[must_use]
    pub fn run_snes(
        &mut self,
        target: Time,
        request: DebugRequest<'_>,
        observer: &mut dyn DebugObserver,
    ) -> StopOutcome {
        let from = self.cut();
        let grid = self.machine.sys.board.clocks();
        let Some(target) = grid.normalize(target) else {
            return StopOutcome::InvalidTarget;
        };
        if !grid.compare(from, target).is_some_and(Ordering::is_le)
            || request.edges.iter().any(|edge| !grid.is_live(*edge))
            || request.pcs.iter().any(|&pc| pc > 0xff_ffff)
        {
            return StopOutcome::InvalidTarget;
        }
        if let Err(error) = self.machine.canonical() {
            return StopOutcome::StateError(error);
        }
        if request.resume.is_some_and(|resume| {
            resume.instance != self.machine.instance()
                || resume.epoch != self.debug_epoch
                || resume.admission != self.debug_admissions
                || resume.cut != from
        }) {
            return StopOutcome::InvalidResume;
        }
        let (cut, reasons, pending) = self.machine.sys.run(target, request, observer);
        if cut != from || reasons != StopReasons::default() {
            self.debug_admissions = self.debug_admissions.wrapping_add(1);
        }
        self.machine.set_cut(cut);
        if reasons == StopReasons::default() {
            StopOutcome::Reached(cut)
        } else {
            let resume = pending.then(|| Resume {
                instance: self.machine.instance(),
                epoch: self.debug_epoch,
                admission: self.debug_admissions,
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

    /// Run to an exact exclusive cut while forwarding canonical S-PPU spans to
    /// `video` (`FrameSink`, tagged with [`SourceId::SnesPpu`]).
    #[must_use]
    pub fn run_snes_video(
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

    /// Build [`FieldInfo`] metadata for a published SNES video interval whose
    /// `FieldWriter::finish_source` source tag is [`SourceId::SnesPpu`].
    #[must_use]
    pub fn snes_field_info(
        &self,
        start: u64,
        end: u64,
        complete: bool,
        aligned: bool,
    ) -> FieldInfo {
        let raster = self.machine.sys.state.raster;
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
            standard: if self.machine.sys.board.pal() {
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
}

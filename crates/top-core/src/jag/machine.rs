// SPDX-License-Identifier: MPL-2.0
//! Jaguar grid scheduler. Each deadline runs the ADR-0035 phases once.
//!
//! The launch grid supplies every console period. Transport, save devices
//! and 48 kHz audio use elapsed reference time. See ADR-0035, lines 99–147.
//!
//! HACK-0030 v1 suppresses only a quiescent 68000 BRA.S -2 in immutable
//! console ROM. It skips one CPU clock at a time after the other devices
//! settle. Reset, IRQ, trace, a changed ROM decode, and any in-flight CPU
//! instruction use ordinary execution. Bus grants to the other masters
//! still run on every system edge. Removing branch fetches changes
//! contention, so this is a machine-altering option (ADR-0035, line 341).
//! See `docs/hacks/HACK-0030-jag-idle-loop-skip.md`.

use alloc::sync::Arc;
use core::num::NonZeroU64;

use top_bus::{
    CycleKind, CycleStatus, Event, HackId, Limit, Master, Observer, Stop,
    arbitration::{Deadline, DmaChannel},
    guest::{GuestAccess, GuestCpu, GuestDiagnosticKind},
};
use top_m68000::{Config, DebugRegister, Inputs, M68000};
use top_state::{MachineIdentity, StateError, Synced};
use top_time::{ClockDef, DomainId, Ratio, Time};

use super::{
    CdSpeed, ExecutionProfile, JagOptions, JagTimebase, Profile,
    av::AvCapture,
    board::{Board, DRAM_LEN},
    bus::{Arbiter, Beat, Port, ReadyPort, RiscPort, deadline},
    cart::{Cartridge, CartridgeBoard, CartridgeFormat},
    debug::{Capture, DebugEvent, Variant, observe_field, observe_risc},
    device::{Device, Signals},
    firmware::Firmware,
    play,
    ports::{Controller, Pad},
    sideload::{Sideload, SideloadError, development},
    stages::enter,
    state::{JagScalars, Parameters},
};
use crate::{
    CdMedia, System,
    exec::{Composition, Exec, Execution, Resource, ResourceTable, TableKind},
    profile::{Hooks, Stage},
};

pub(super) const POLICY: &[u8] = b"jag/epoch-18/tie-1";
pub const EPOCH: u32 = 18;

crate::exec::register_masters!(Slot {
    Cpu,
    Gpu,
    Dsp,
    Op,
    Blitter,
    Refresh
});
pub const CPU: u8 = Slot::Cpu as u8;
pub const GPU: u8 = Slot::Gpu as u8;
pub const DSP: u8 = Slot::Dsp as u8;
pub const OP: u8 = Slot::Op as u8;
pub const BLITTER: u8 = Slot::Blitter as u8;
pub const REFRESH: u8 = Slot::Refresh as u8;

#[derive(Clone, Copy)]
enum Dma {
    Refresh,
    Dsp,
    Gpu,
    Blitter,
    Op,
}

const CHANNELS: [DmaChannel<Dma>; 5] = [
    DmaChannel {
        key: Dma::Refresh,
        master: REFRESH,
    },
    DmaChannel {
        key: Dma::Dsp,
        master: super::jerry::Jerry::MASTER,
    },
    DmaChannel {
        key: Dma::Gpu,
        master: GPU,
    },
    DmaChannel {
        key: Dma::Blitter,
        master: super::blitter::Blitter::MASTER,
    },
    DmaChannel {
        key: Dma::Op,
        master: super::op::ObjectProcessor::MASTER,
    },
];

fn describe(seed: u64) -> u64 {
    top_state::xxh64(
        top_state::xxh64(seed, POLICY),
        &CHANNELS.map(|channel| channel.master),
    )
}

static TABLE: ResourceTable =
    ResourceTable::exact::<{ Slot::COUNT }, { Resource::Global as usize + 1 }>(describe);

pub struct Jag;

pub struct JagMachine {
    pub(super) params: Parameters,
    pub(super) board: Board,
    pub(super) bus: Arbiter,
    pub(super) cpu: M68000,
    pub(super) av: AvCapture,
    sideload: Option<Sideload>,
    pub(super) play_decode: Option<[alloc::boxed::Box<top_jrisc::PlayCache>; 2]>,
    pub(super) play_spare: Option<alloc::boxed::Box<top_jrisc::Cpu>>,
}

#[derive(Clone, Copy)]
pub(super) struct EdgeHints {
    pub peripherals: bool,
    pub effect: bool,
    pub blitter_local: bool,
    /// When `PLAY` is true, `Some(clock)` iff `at == clock * bus.period`.
    pub system_clock: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CpuWait {
    Clock,
    Bus,
    Dormant,
}

#[derive(Debug)]
pub enum JagBootError {
    CartridgeLength(usize),
    CdMedia,
    Sideload(SideloadError),
    MemoryTrack,
    CdSpeedUnavailable,
    State(StateError),
}

impl core::fmt::Display for JagBootError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::CartridgeLength(len) => write!(f, "unsupported Jaguar cartridge size {len}"),
            Self::MemoryTrack => {
                f.write_str("Memory Track requires a Jaguar CD board and cartridge ROM")
            }
            Self::CdMedia => f.write_str("unsupported Jaguar CD media or storage configuration"),
            Self::Sideload(err) => err.fmt(f),
            Self::CdSpeedUnavailable => {
                f.write_str("CD speed override requires a qualified Jaguar CD row")
            }
            Self::State(err) => write!(f, "Jaguar state allocation: {err:?}"),
        }
    }
}

impl core::error::Error for JagBootError {}

pub(super) fn cpu_config(grid: JagTimebase) -> Config {
    Config {
        master: CPU,
        clock: ClockDef {
            domain: DomainId::Jag,
            period: NonZeroU64::new(grid.m68000_period()).unwrap_or(NonZeroU64::MIN),
            phase: 0,
            cost: Ratio::IDENTITY,
        },
    }
}

impl Board {
    /// The OP's pixel step, reporting only accepted stores.
    fn tick_pixels<X: Exec, D: Capture>(
        &mut self,
        at: u64,
        run: &mut Execution<'_, X>,
        debug: &mut D,
    ) {
        if !D::ENABLED && !X::Obs::DRAW_LIST {
            self.op.engine.tick_pixels(&mut self.tom.raster, at);
            return;
        }
        self.op
            .engine
            .tick_pixels_observed(&mut self.tom.raster, at, &mut |first, words| {
                if X::Obs::DRAW_LIST {
                    run.present(|obs| super::draw::written(obs, first, words));
                }
                if !D::ENABLED {
                    return;
                }
                for (word, &value) in (first..).zip(words) {
                    if let Ok(word) = u16::try_from(word) {
                        debug.push(DebugEvent::OpWrite { word, value });
                    }
                }
            });
    }

    /// The blitter's local tick, the bus effects and its retired transfer.
    /// A debugger sees each launch, transfer and end between them.
    fn blitter_phase<X: Exec, D: Capture>(
        &mut self,
        bus: &mut Arbiter,
        at: u64,
        run: &mut Execution<'_, X>,
        signals: &mut Signals,
        debug: &mut D,
        hints: EdgeHints,
    ) {
        if !D::ENABLED {
            let hooks = run.exec.hooks();
            if X::OBSERVED || hints.blitter_local {
                let _blitter = enter(hooks, Stage::JagBlitter, || self.blitter.local_tick_due(at));
                self.blitter.effects(at, signals);
            }
            if X::OBSERVED || hints.effect {
                bus.effect_observed(at, self, run, debug);
            }
            if X::OBSERVED || self.blitter.waits_for_bus() {
                let _blitter = enter(hooks, Stage::JagBlitter, || {
                    self.blitter.waits_for_bus() && bus.dma_result_ready(BLITTER)
                });
                let was = self.blitter.sequence();
                self.blitter.finish_bus(bus, signals);
                let transfers = self.blitter.sequence().wrapping_sub(was);
                if !hooks.is_noop() && transfers != 0 {
                    hooks.work(Stage::JagBlitter, u64::from(transfers));
                }
            }
            return;
        }
        let was = self.blitter.active();
        self.blitter.effects(at, signals);
        self.blitter
            .observe_edge(was, false, &self.tom.raster, debug);
        let was = self.blitter.active();
        bus.effect_observed(at, self, run, debug);
        self.blitter
            .observe_edge(was, true, &self.tom.raster, debug);
        let was = self.blitter.active();
        let posted = self.blitter.posted();
        self.blitter.finish_bus(bus, signals);
        self.blitter.observe_transfer(posted, debug);
        self.blitter
            .observe_edge(was, false, &self.tom.raster, debug);
    }

    pub(super) fn tick_gpu<D: Capture, const DRAIN: bool>(
        &mut self,
        at: u64,
        bus: &mut Arbiter,
        signals: &mut Signals,
        debug: &mut D,
    ) {
        let was = self.blitter.active();
        let mut active_write = None;
        let blitter = &mut self.blitter;
        let mut port = RiscPort {
            bus,
            at,
            device: |beat: Beat, write: bool| {
                if D::ENABLED && write && blitter.debug_active_write(beat) {
                    active_write.get_or_insert(beat.addr);
                }
                blitter.access(beat, write)
            },
        };
        let busy = core::mem::take(&mut self.gpu_host_busy);
        let tick = if D::ENABLED {
            let (tick, trace) = self
                .gpu
                .tick_debug_faults(&mut port, busy, debug.faults_enabled());
            if let Some(address) = active_write.filter(|_| debug.faults_enabled()) {
                debug.push(DebugEvent::GuestFault(super::faults::diagnostic(
                    GuestDiagnosticKind::JagActiveBlitterWrite,
                    GuestCpu::JagGpu,
                    GuestAccess::Write,
                    address,
                    trace.transfer_pc,
                )));
            }
            observe_risc(debug, Variant::Gpu, tick, trace);
            self.blitter
                .observe_edge(was, true, &self.tom.raster, debug);
            tick
        } else if DRAIN {
            self.gpu.drain_play(&mut port, busy)
        } else {
            self.gpu.tick(&mut port, busy)
        };
        if let Some(transfer) = tick.transfer {
            if transfer.seq.is_none() && transfer.kind == top_jrisc::Kind::Write {
                self.sync_gpu_word(transfer.address);
                if transfer.width == top_jrisc::Width::Phrase {
                    self.sync_gpu_word(transfer.address + 4);
                }
            }
        }
        if self.gpu.take_cpu_irq() {
            signals.tom |= 1 << 1;
        }
    }

    fn observe_irqs<D: Capture>(&self, signals: &Signals, debug: &mut D) {
        if D::ENABLED && signals.tom != 0 {
            debug.push(DebugEvent::TomIrq {
                sources: signals.tom,
                hc: self.tom.raster.read(4).unwrap_or_default(),
                vc: self.tom.raster.read(6).unwrap_or_default(),
            });
        }
    }
}

impl JagMachine {
    pub(super) fn peripheral_deadline(&self, from: u64) -> u64 {
        let board = &self.board;
        [
            board.state.reset,
            Some(board.jerry.deadline(self.params.grid.audio_48k_period())),
            board.ports.deadline(),
            board.cart.deadline(),
            self.cd_deadline(from),
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(u64::MAX)
    }

    fn cd_deadline(&self, from: u64) -> Option<u64> {
        self.board
            .cd
            .as_ref()
            .and_then(|cd| cd.deadline(from, !self.board.jerry.chip.serial_clock_internal()))
    }

    pub(super) fn next(&self, from: u64, target: u64) -> Option<u64> {
        let board = &self.board;
        let mut d = Deadline::new(target);
        d.include(Some(board.state.next_system));
        d.include(board.state.reset);
        d.include(self.bus.effect_deadline());
        d.include(self.bus.refresh_deadline());
        d.include(board.tom.deadline());
        d.include(board.blitter.deadline());
        d.include(Some(
            board.jerry.deadline(self.params.grid.audio_48k_period()),
        ));
        d.include(board.ports.deadline());
        d.include(board.cart.deadline());
        d.include(self.cd_deadline(from));
        d.next_at(from)
    }

    pub(super) fn step<X: Exec, D: Capture>(
        &mut self,
        at: u64,
        run: &mut Execution<'_, X>,
        debug: &mut D,
    ) {
        let hints = EdgeHints {
            peripherals: true,
            effect: self.bus.effect_deadline() == Some(at),
            blitter_local: self.board.blitter.deadline() == Some(at),
            system_clock: None,
        };
        self.step_with_peripherals::<X, D, false>(at, run, debug, hints, CpuWait::Clock);
    }

    pub(super) fn sync_dormant_cpu(&mut self) {
        let cpu_period = self.params.grid.m68000_period();
        let next = self
            .board
            .state
            .next_system
            .div_ceil(cpu_period)
            .saturating_mul(cpu_period);
        if next != u64::MAX {
            self.cpu.skip_to(next);
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The ordering of tied board phases is the scheduler contract"
    )]
    pub(super) fn step_with_peripherals<X: Exec, D: Capture, const PLAY: bool>(
        &mut self,
        at: u64,
        run: &mut Execution<'_, X>,
        debug: &mut D,
        hints: EdgeHints,
        mut cpu_wait: CpuWait,
    ) -> (CpuWait, bool) {
        debug_assert!(hints.peripherals || self.board.state.reset != Some(at));
        debug_assert_eq!(hints.effect, self.bus.effect_deadline() == Some(at));
        debug_assert_eq!(
            hints.blitter_local,
            self.board.blitter.deadline() == Some(at)
        );
        if PLAY {
            debug_assert_eq!(hints.system_clock.is_some(), at % self.bus.period == 0);
            if let Some(clock) = hints.system_clock {
                debug_assert_eq!(clock.saturating_mul(self.bus.period), at);
            }
        }
        if cpu_wait == CpuWait::Bus && hints.effect {
            cpu_wait = CpuWait::Clock;
        }
        if hints.peripherals {
            self.board.jerry.close_audio(
                at,
                self.params.grid.audio_48k_period(),
                &mut self.av.audio,
            );
            if self.board.state.reset == Some(at) {
                cpu_wait = CpuWait::Clock;
                if D::ENABLED {
                    debug.push(DebugEvent::Reset);
                }
                let period = self.params.grid.m68000_period();
                let next_cpu = at.div_ceil(period).saturating_mul(period);
                self.board.reset(at, self.board.state.next_system);
                self.bus = Arbiter::new(self.bus.period);
                self.cpu = M68000::power_on(
                    cpu_config(self.params.grid),
                    crate::cpu_identity::initial_main(),
                    next_cpu,
                );
            }
        }
        let hooks = run.exec.hooks();
        let board = &mut self.board;
        if hints.peripherals {
            if let Some(cd) = &mut board.cd {
                cd.host_cut(at);
            }
            board.ports.host_cut(at);
            board.cart.host_cut(at);
        }
        let inputs = Inputs {
            ipl: board.state.ipl,
            ..Inputs::default()
        };
        let mut signals = Signals::default();
        let video_edge = board.state.next_system == at;
        if video_edge {
            let had_pass = X::Obs::DRAW_LIST && board.tom.raster.pass().is_some();
            board.tom.sample_video(at, &mut signals, &mut self.av.video);
            observe_field(debug, &board.tom.raster, at, self.bus.period);
            if X::Obs::DRAW_LIST {
                run.present(|obs| super::draw::sample(obs, board, had_pass, at, self.bus.period));
            }
            if D::ENABLED
                || X::OBSERVED
                || board.op.engine.pass().is_some()
                || board.tom.raster.pass().is_some()
            {
                board
                    .op
                    .sample_video(at, &board.tom.raster, &mut self.bus, debug);
                if PLAY && board.op.engine.pass().is_some() {
                    play::video::handoff(board, &mut self.bus, at, &mut signals, run);
                }
            }
        }
        if hints.peripherals {
            if let Some(cd) = &mut board.cd {
                cd.sample_observed(
                    at,
                    !board.jerry.chip.serial_clock_internal(),
                    &mut signals,
                    debug,
                );
                board
                    .jerry
                    .chip
                    .sample_internal_serial_data(at, || cd.serial_data(at));
            }
            signals.jerry |= board
                .jerry
                .sample(at, self.bus.period, signals.jerry_serial, debug);
            board.cart.sample(at, &mut signals);
            board.ports.sample(at, &mut signals);
        }

        board.blitter_phase(&mut self.bus, at, run, &mut signals, debug, hints);
        board.tom.effects(at, &mut signals);
        if video_edge && (D::ENABLED || X::OBSERVED || !board.op.idle()) {
            let _objects = enter(hooks, Stage::JagObjects, || board.op.engine.pixels_due());
            board.tick_pixels(at, run, debug);
        }
        if D::ENABLED || X::OBSERVED || board.op.waits_for_bus() {
            let ready = || board.op.waits_for_bus() && self.bus.dma_result_ready(OP);
            let _objects = enter(hooks, Stage::JagObjects, ready);
            let was = board.op.sequence();
            let stage = board.op.finish_bus::<X::Obs, _>(
                &mut self.bus,
                &board.tom.raster,
                &mut signals,
                debug,
            );
            let phrases = board.op.sequence().wrapping_sub(was);
            if let Some(stage) = stage {
                run.present(|obs| {
                    super::draw::latched(
                        obs,
                        board,
                        self.bus.state.memcon1,
                        &board.op.engine,
                        &board.tom.raster,
                        stage,
                    );
                });
            }
            if !hooks.is_noop() && phrases != 0 {
                hooks.work(Stage::JagObjects, u64::from(phrases));
            }
        }
        board.ports.effects(at, &mut signals);
        board.cart.effects(at, &mut signals);
        if let Some(cd) = &mut board.cd {
            cd.effects(at, &mut signals);
        }

        if video_edge {
            board.state.next_system = deadline(at, 1, self.bus.period);
        }
        let system_edge = video_edge || (PLAY && hints.system_clock.is_some());
        let mut risc_settled = false;
        let jerry_write = system_edge
            && if PLAY {
                let clock = hints.system_clock.expect("Play system edge clock");
                let (reschedule, settled) = play::risc_edge(self, at, clock, &mut signals, run);
                risc_settled = settled;
                reschedule
            } else {
                if !D::ENABLED && self.board.gpu.can_skip_idle_clocks() {
                    self.board.gpu_host_busy = false;
                    self.board.gpu.advance_idle_clocks(1);
                } else {
                    let gpu = enter(hooks, Stage::JagGpu, || {
                        !D::ENABLED || !self.board.gpu.can_skip_idle_clocks()
                    });
                    if gpu.is_some() {
                        hooks.work(Stage::JagGpu, 1);
                    }
                    self.board
                        .tick_gpu::<D, false>(at, &mut self.bus, &mut signals, debug);
                }
                if !D::ENABLED && self.board.jerry.dsp.can_skip_idle_clocks() {
                    self.board.jerry.take_host_busy();
                    self.board.jerry.dsp.advance_idle_clocks(1);
                    false
                } else {
                    let dsp = enter(hooks, Stage::JagDsp, || {
                        !D::ENABLED || !self.board.jerry.dsp.can_skip_idle_clocks()
                    });
                    if dsp.is_some() {
                        hooks.work(Stage::JagDsp, 1);
                    }
                    self.board
                        .jerry
                        .tick::<D, false>(at, &mut self.bus, &self.board.wave, debug)
                }
            };
        if !risc_settled {
            self.board.observe_irqs(&signals, debug);
            self.board.settle(at, &mut signals, &mut self.bus);
        }
        if !system_edge {
            if !PLAY && !D::ENABLED && !X::OBSERVED && cpu_wait == CpuWait::Dormant {
                if inputs.ipl == self.board.state.ipl {
                    return (CpuWait::Dormant, false);
                }
                self.sync_dormant_cpu();
            }
            return (CpuWait::Clock, false);
        }
        let same_ipl = inputs.ipl == self.board.state.ipl;
        // A blocked run posted the same request or tried the same active
        // transfer. Neither result can change until a grant or an effect.
        let (wait, main_io) = if cpu_wait == CpuWait::Bus && same_ipl {
            (CpuWait::Bus, false)
        } else if PLAY && !self.bus.cpu_in_flight() && self.pending_ready_pc().is_none() {
            let clock = hints.system_clock.expect("Play system edge clock");
            play::main_edge(self, at, clock, cpu_wait, same_ipl, run)
        } else if !PLAY && !D::ENABLED && !X::OBSERVED && cpu_wait == CpuWait::Dormant {
            // Exact `tick_cpu` samples the pre-settle `inputs.ipl`, which is
            // identical to the IPL that entered `Dormant` (even if `board.settle`
            // just changed `board.state.ipl`). When `!same_ipl`, the post-grant
            // block below calls `sync_dormant_cpu()` to advance `cpu.now` past
            // this edge and resets `wait` to `CpuWait::Clock` for the next edge.
            (CpuWait::Dormant, false)
        } else {
            #[cfg(feature = "jag-play-stats")]
            if PLAY && self.cpu.now() <= at {
                let bus = self.bus.cpu_in_flight();
                if let Some(stats) = &mut self.board.play_counters {
                    let count = if bus {
                        &mut stats.cpu.m68k_bus
                    } else {
                        &mut stats.cpu.m68k_sideload
                    };
                    *count = count.saturating_add(1);
                }
            }
            (self.tick_cpu(at, &inputs, run, debug), false)
        };
        let granted_cpu = self.post_and_grant::<X, D, PLAY>(at, run, debug);
        let wait = if granted_cpu || !same_ipl {
            if !PLAY && !D::ENABLED && !X::OBSERVED && wait == CpuWait::Dormant {
                self.sync_dormant_cpu();
            }
            CpuWait::Clock
        } else {
            wait
        };
        (wait, jerry_write || main_io)
    }

    fn tick_cpu<X: Exec, D: Capture>(
        &mut self,
        at: u64,
        inputs: &Inputs,
        run: &mut Execution<'_, X>,
        debug: &mut D,
    ) -> CpuWait {
        if self.cpu.now() > at {
            return CpuWait::Clock;
        }
        let hooks = run.exec.hooks();
        let _main = hooks.scope(Stage::M68000);
        let ready_pc = self.pending_ready_pc();
        // The ready boundary can be a console self-branch, which the skip
        // would step over without a fetch.
        if ready_pc.is_none()
            && self.params.options.idle_loop_skip
            && self.board.state.ipl.level == 0
            && self.cpu.skip_idle_branch_clock(at, inputs, |pc| {
                self.board.console_self_branch(pc, self.bus.state.memcon1)
            })
        {
            if X::OBSERVED {
                run.event(
                    CPU,
                    &Event::HardwareHypothesis {
                        id: HackId::JagIdleLoopSkip,
                        at,
                    },
                );
            }
            return CpuWait::Clock;
        }
        let limit = Limit {
            until: at.saturating_add(1),
            steps: u32::MAX,
        };
        if let Some(ready_pc) = ready_pc {
            let mut port = ReadyPort::new(
                Port {
                    bus: &mut self.bus,
                    at,
                    debug: &mut *debug,
                    pc: if D::ENABLED {
                        self.cpu.debug_instruction_pc()
                    } else {
                        None
                    },
                    hooks,
                },
                ready_pc,
            );
            let stop = self.cpu.run(&mut port, inputs, limit);
            if !port.reached() {
                return self.cpu_wait(at, stop);
            }
            self.apply_sideload();
        }
        let mut port = Port {
            bus: &mut self.bus,
            at,
            debug,
            pc: if D::ENABLED {
                self.cpu.debug_instruction_pc()
            } else {
                None
            },
            hooks,
        };
        let stop = self.cpu.run(&mut port, inputs, limit);
        self.cpu_wait(at, stop)
    }

    pub(super) fn cpu_wait(&mut self, at: u64, stop: Stop) -> CpuWait {
        if stop == Stop::Dormant {
            let next = deadline(
                at - at % self.params.grid.m68000_period(),
                1,
                self.params.grid.m68000_period(),
            );
            if next != u64::MAX {
                self.cpu.skip_to(next);
            }
            CpuWait::Dormant
        } else if stop == Stop::Blocked {
            CpuWait::Bus
        } else {
            CpuWait::Clock
        }
    }

    /// The upload waits for DRAM to be mapped at zero by the console ROM.
    pub(super) fn pending_ready_pc(&self) -> Option<u32> {
        let state = &self.board.state;
        self.sideload
            .as_ref()
            .filter(|_| !state.sideloaded && state.overlay_done && self.bus.state.memcon1 & 1 != 0)
            .map(|sideload| sideload.ready_pc)
    }

    /// Enter the upload between two instructions, after copying the image and
    /// clearing the BSS of one that runs from DRAM. An upload in the cartridge
    /// window has been fitted since power-on.
    fn apply_sideload(&mut self) {
        let Some(sideload) = &self.sideload else {
            return;
        };
        let executable = sideload.executable();
        let load = executable.load_address() as usize;
        let entry = executable.entry();
        let fitted = load >= DRAM_LEN;
        if !fitted {
            let written = self.board.dram.write(load, executable.image());
            debug_assert!(written);
            let zeros = [0; 256];
            let mut at = load + executable.image().len();
            let mut left = executable.bss_len() as usize;
            while left != 0 {
                let len = left.min(zeros.len());
                let written = self.board.dram.write(at, &zeros[..len]);
                debug_assert!(written);
                at += len;
                left -= len;
            }
        }
        let (memory, base) = if fitted {
            (executable.image(), load)
        } else {
            (self.board.dram.bytes(), 0)
        };
        let fetch = |address: u32| {
            let index = address as usize - base;
            let byte = |at: usize| {
                memory
                    .get(at)
                    .copied()
                    .unwrap_or(if fitted { 0xff } else { 0 })
            };
            u16::from_be_bytes([byte(index), byte(index + 1)])
        };
        self.cpu.debug_apply_registers(
            &[
                (DebugRegister::Sr, 0x2700),
                (DebugRegister::Ssp, 0x20_0000),
                (DebugRegister::Pc, entry),
            ],
            Some((entry, fetch(entry), fetch(entry + 2))),
        );
        self.board.state.sideloaded = true;
    }

    fn post_and_grant<X: Exec, D: Capture, const PLAY: bool>(
        &mut self,
        at: u64,
        run: &mut Execution<'_, X>,
        debug: &mut D,
    ) -> bool {
        let hooks = run.exec.hooks();
        let board = &mut self.board;
        if PLAY {
            play::blit::launch(board, &mut self.bus, at, hooks);
        }
        for channel in CHANNELS {
            match channel.key {
                Dma::Refresh => self.bus.refresh(at, board.op.idle()),
                Dma::Blitter if D::ENABLED || X::OBSERVED || board.blitter.active() => {
                    board.blitter.post(at, &mut self.bus, hooks);
                }
                Dma::Op if D::ENABLED || X::OBSERVED || !board.op.idle() => {
                    board.op.post(at, &mut self.bus, hooks);
                }
                _ => {}
            }
        }
        if !D::ENABLED && !X::OBSERVED && !self.bus.can_grant(at) {
            return false;
        }
        let gpu_dma = board.gpu.flags() & 0x8000 != 0;
        let hold = [
            board.op.held_rank(),
            if PLAY { None } else { board.jerry.held_rank() },
            if PLAY {
                None
            } else {
                super::gpu::held_rank(&board.gpu)
            },
            board.blitter.held_rank(),
        ]
        .into_iter()
        .flatten()
        .min();
        let owner = self.bus.winner(
            at,
            board.blitter.bushi(),
            [gpu_dma, board.jerry.dma_enabled()],
            hold,
        );
        if let Some(owner) = owner {
            self.bus.grant_observed(at, owner, board, debug);
            if debug.load_enabled() {
                debug.push(DebugEvent::BusGrant {
                    master: owner,
                    request: self.bus.active_request_at().unwrap_or(at),
                });
            }
            if owner == REFRESH {
                // Refresh has no data effect. Report its hold to observers,
                // identified by the master.
                let end = self.bus.release();
                if debug.load_enabled() {
                    debug.push(DebugEvent::BusRelease { end });
                }
                run.event(
                    REFRESH,
                    &Event::Cycle {
                        seq: 0,
                        target: Resource::Global as u16,
                        kind: CycleKind::Read,
                        addr: 0,
                        data: 0,
                        status: CycleStatus::Ok,
                        request: at,
                        grant: at,
                        effect: at,
                        end,
                    },
                );
            }
        }
        if debug.bus_timeline_enabled() {
            debug.bus_waiting(self.bus.debug_waiting(at));
        }
        owner == Some(CPU)
    }

    /// Return the cursor immediately after the last clock consumed. Leave
    /// every event edge to the ordinary sample/effect/settle/grant path.
    fn skip_idle_clocks(&mut self, at: u64, boundary: u64, wait: CpuWait) -> Option<u64> {
        let cpu_period = self.params.grid.m68000_period();
        // The last clocks use the single-edge path's saturation rules.
        let boundary = boundary.min(u64::MAX - cpu_period);
        let limit = if wait == CpuWait::Clock {
            boundary.min(self.cpu.now())
        } else {
            boundary
        };
        let period = self.bus.period;
        let span = self.bus.idle_limit(at, limit).saturating_sub(at);
        if span <= period || !self.board.can_skip_clocks(at) {
            return None;
        }
        let clocks = self
            .board
            .tom
            .raster
            .advance_quiet_clocks(span.div_ceil(period));
        if clocks == 0 {
            return None;
        }
        self.board.gpu.advance_idle_clocks(clocks);
        self.board.jerry.dsp.advance_idle_clocks(clocks);
        self.board.jerry.dsp.take_irq_clears();
        let next = deadline(at, clocks, period);
        let last = next - period;
        self.board.state.next_system = next;
        if wait == CpuWait::Dormant {
            self.cpu
                .skip_to(deadline(last - last % cpu_period, 1, cpu_period));
        }
        Some(last + 1)
    }
}

impl Composition for Jag {
    type Machine = JagMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Jag;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn admits<X: Exec>(machine: &JagMachine, exec: &X, _: TableKind) -> bool {
        machine.params.options.execution == ExecutionProfile::Exact
            || !(X::OBSERVED || X::STEPPED || exec.stopping())
    }

    fn normalize_target(machine: &JagMachine, target: Time) -> Option<Time> {
        play::publication_cut(&machine.params, target)
    }

    fn scalar_seed(machine: &JagMachine) -> JagScalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut JagMachine, run: &mut Execution<'_, X>, from: u64) {
        machine.av.begin_pass();
        let mut cursor = from;
        if machine.params.options.execution == ExecutionProfile::Play {
            play::run(machine, run, from);
        } else if X::OBSERVED || X::STEPPED {
            while let Some(at) = machine.next(cursor, run.target) {
                machine.step(at, run, &mut ());
                cursor = at + 1;
            }
        } else {
            // Scoped to this pass so restore, host writes and topology
            // changes between calls always start from the device state.
            let mut peripherals = machine.peripheral_deadline(from);
            let mut cpu_wait = CpuWait::Clock;
            loop {
                let effect_at = machine.bus.effect_deadline();
                let blitter_at = machine.board.blitter.deadline();
                let mut next = Deadline::new(run.target);
                next.include(Some(peripherals));
                next.include(effect_at);
                next.include(machine.bus.refresh_deadline());
                next.include(blitter_at);
                let boundary = next.next_at(cursor).unwrap_or(run.target);
                let system = machine.board.state.next_system;
                let at = cursor.max(system.min(boundary));
                if at >= run.target {
                    break;
                }
                if at == system
                    && !machine.board.gpu.running()
                    && !machine.board.jerry.dsp.running()
                    && let Some(after) = machine.skip_idle_clocks(at, boundary, cpu_wait)
                {
                    cursor = after;
                    continue;
                }
                let due = at >= peripherals;
                let effect = effect_at == Some(at);
                let reschedule = due || (effect && machine.bus.peripheral_effect_at(at));
                let hints = EdgeHints {
                    peripherals: due,
                    effect,
                    blitter_local: blitter_at == Some(at),
                    system_clock: None,
                };
                let (wait, jerry_write) = machine.step_with_peripherals::<X, (), false>(
                    at,
                    run,
                    &mut (),
                    hints,
                    cpu_wait,
                );
                cpu_wait = wait;
                // DSP register writes bypass the main-bus effect phase.
                if reschedule || jerry_write {
                    peripherals = machine.peripheral_deadline(at + 1);
                }
                cursor = at + 1;
            }
            if cpu_wait == CpuWait::Dormant {
                machine.sync_dormant_cpu();
            }
        }
        machine.board.jerry.audio.advance(run.target);
    }
}

impl System<Jag> {
    /// Start the selected console and expansion from the ROM0 reset overlay.
    ///
    /// # Errors
    /// The cartridge exceeds the unbanked board aperture or internal state
    /// allocation failed.
    pub fn jag_power_on(
        firmware: Firmware,
        cartridge: Option<&[u8]>,
        seed: u64,
        instance: NonZeroU64,
    ) -> Result<Self, JagBootError> {
        let cartridge = cartridge
            .map(|bytes| Cartridge::parse(bytes, CartridgeFormat::Raw))
            .transpose()?;
        Self::jag_power_on_cartridge(firmware, cartridge, seed, instance)
    }

    /// Start with explicitly resolved retail cartridge media.
    ///
    /// # Errors
    /// Internal state allocation failed.
    pub fn jag_power_on_cartridge(
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        seed: u64,
        instance: NonZeroU64,
    ) -> Result<Self, JagBootError> {
        Self::jag_power_on_with_discs(firmware, cartridge, Arc::from([]), seed, instance)
    }

    /// Start a development ROM that will receive an executable upload. One in
    /// the cartridge window is fitted as the cartridge, with its EEPROM.
    ///
    /// # Errors
    /// The firmware is a retail row, a CD unit competes for the cartridge
    /// window, or internal state allocation failed.
    pub fn jag_power_on_sideload(
        firmware: Firmware,
        sideload: Sideload,
        seed: u64,
        instance: NonZeroU64,
        options: JagOptions,
    ) -> Result<Self, JagBootError> {
        if options.cd_speed != CdSpeed::Native && !JagOptions::cd_override_available(&firmware) {
            return Err(JagBootError::CdSpeedUnavailable);
        }
        if !development(firmware.console_class) {
            return Err(JagBootError::Sideload(SideloadError::Firmware));
        }
        // Its flash sits behind a cartridge, which an upload never has.
        if firmware.memory_track.is_some() {
            return Err(JagBootError::MemoryTrack);
        }
        let cartridge = sideload.executable().cartridge();
        // The CD unit's BIOS covers the start of the window.
        if cartridge.is_some() && firmware.expansion.is_some() {
            return Err(JagBootError::Sideload(SideloadError::Range));
        }
        Self::jag_assemble(
            firmware,
            cartridge,
            Arc::from([]),
            Some(sideload),
            seed,
            instance,
            options,
        )
    }

    /// Start with an ordered set of admitted discs. The first disc is in the
    /// closed tray. An empty set starts the expansion with a closed empty tray.
    ///
    /// # Errors
    /// Refuses invalid media geometry, CD storage on an incompatible board
    /// or a failed state allocation.
    pub fn jag_power_on_with_discs(
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        discs: Arc<[CdMedia]>,
        seed: u64,
        instance: NonZeroU64,
    ) -> Result<Self, JagBootError> {
        Self::jag_power_on_with_options(
            firmware,
            cartridge,
            discs,
            seed,
            instance,
            JagOptions::default(),
        )
    }

    /// Start with explicitly resolved Jaguar machine options and ordered media.
    ///
    /// # Errors
    /// Refuses unqualified speed overrides, invalid CD media or storage,
    /// and failed allocation.
    pub fn jag_power_on_with_options(
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        discs: Arc<[CdMedia]>,
        seed: u64,
        instance: NonZeroU64,
        options: JagOptions,
    ) -> Result<Self, JagBootError> {
        if options.cd_speed != CdSpeed::Native && !JagOptions::cd_override_available(&firmware) {
            return Err(JagBootError::CdSpeedUnavailable);
        }
        if firmware.memory_track.is_some()
            && (firmware.expansion.is_none()
                || cartridge
                    .as_ref()
                    .is_none_or(|cart| cart.board() != CartridgeBoard::Standard))
        {
            return Err(JagBootError::MemoryTrack);
        }
        let fixed_media = 4 + usize::from(firmware.cd_eeprom_seed.is_some());
        if (firmware.expansion.is_none() && firmware.cd_eeprom_seed.is_some())
            || discs.len() > usize::from(u16::MAX) - fixed_media
            || (firmware.expansion.is_none() && !discs.is_empty())
            || discs.iter().any(|disc| disc.tracks().is_empty())
        {
            return Err(JagBootError::CdMedia);
        }
        Self::jag_assemble(firmware, cartridge, discs, None, seed, instance, options)
    }

    fn jag_assemble(
        firmware: Firmware,
        cartridge: Option<Cartridge>,
        discs: Arc<[CdMedia]>,
        sideload: Option<Sideload>,
        seed: u64,
        instance: NonZeroU64,
        options: JagOptions,
    ) -> Result<Self, JagBootError> {
        let params = Parameters::new(
            &firmware,
            cartridge.as_ref(),
            discs.clone(),
            sideload.as_ref(),
            seed,
            TABLE.fingerprint(),
            options,
        );
        let fingerprint = params.fingerprint();
        let grid = params.grid;
        let mut synced = Synced::new(
            JagMachine {
                params,
                board: Board::new(firmware, cartridge, discs, grid, options.cd_speed),
                bus: Arbiter::new(grid.system_period().get()),
                av: AvCapture::default(),
                sideload,
                cpu: M68000::power_on(cpu_config(grid), crate::cpu_identity::initial_main(), 0),
                play_decode: (options.execution == ExecutionProfile::Play).then(|| {
                    core::array::from_fn(
                        |_| alloc::boxed::Box::new(top_jrisc::PlayCache::default()),
                    )
                }),
                play_spare: (options.execution == ExecutionProfile::Play)
                    .then(|| alloc::boxed::Box::new(top_jrisc::Cpu::new(top_jrisc::Variant::Gpu))),
            },
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: play::epoch(options.execution),
                tables: TABLE.fingerprint(),
                continuations: &crate::cpu_identity::continuation_identity(),
                host_event_capacity: 1,
            },
        )
        .map_err(JagBootError::State)?;
        synced.set_cut(Time::jag(0));
        Ok(Self::new(synced))
    }

    /// Map a requested guest cut to the next publication boundary.
    #[must_use]
    pub fn jag_turn_cut(&self, at: Time) -> Option<Time> {
        play::publication_cut(&self.machine.sys.params, at)
    }

    /// Start a new interval of Play fallback measurements.
    /// Enable it at power-on or after loading a starting state.
    #[cfg(feature = "jag-play-stats")]
    pub fn jag_start_play_fallback_stats(&mut self) {
        let board = &mut self.machine.sys.board;
        board.blitter.stats = Some(play::stats::BlitterStats::default());
        board.play_counters = Some(play::stats::PlayCounters::default());
    }

    /// Totals since collection began. Hardware reset and state restore keep
    /// the host counters and clear attribution of an in-flight blit.
    #[cfg(feature = "jag-play-stats")]
    #[must_use]
    pub fn jag_play_fallback_stats(&self) -> Option<super::PlayFallbackStats> {
        let board = &self.machine.sys.board;
        let counters = board.play_counters.as_ref()?;
        Some(super::PlayFallbackStats {
            blitter: board.blitter.stats.as_ref()?.totals,
            object_processor: counters.object_processor,
            cpu: counters.cpu,
            edges: counters.edges,
            stops: counters.stops,
        })
    }

    /// Start measurement, including the blitter fallback counters.
    #[cfg(feature = "jag-play-stats")]
    pub fn jag_start_blitter_fallback_stats(&mut self) {
        self.jag_start_play_fallback_stats();
    }

    /// Totals for blitter fallback since collection began.
    #[cfg(feature = "jag-play-stats")]
    #[must_use]
    pub fn jag_blitter_fallback_stats(&self) -> Option<super::BlitterFallbackStats> {
        self.jag_play_fallback_stats().map(|stats| stats.blitter)
    }

    /// Whether the machine started from the boot ROM that TopEmu carries.
    #[must_use]
    pub fn jag_uses_open_boot(&self) -> bool {
        self.machine.sys.params.console == super::Console::TopEmu
    }

    /// The console whose boot ROM the machine started from.
    #[must_use]
    pub fn jag_console_class(&self) -> super::Console {
        self.machine.sys.params.console
    }

    /// The SHA-256 and the length of the boot ROM and of the wave ROM.
    #[must_use]
    pub fn jag_firmware_identities(&self) -> [Option<([u8; 32], u64)>; 2] {
        [0, 1].map(|image| self.machine.sys.params.image_identity(image))
    }

    /// The SHA-256 and the length of the fitted cartridge's image.
    #[must_use]
    pub fn jag_cartridge_identity(&self) -> Option<([u8; 32], u64)> {
        self.machine.sys.params.image_identity(3)
    }

    /// Whether this machine was started as a development sideload.
    #[must_use]
    pub fn jag_is_sideload(&self) -> bool {
        self.machine.sys.sideload.is_some()
    }

    /// The board of the fitted cartridge.
    #[must_use]
    pub fn jag_cartridge_board(&self) -> super::CartridgeBoard {
        self.machine.sys.params.cart_board
    }

    /// Whether the cartridge hands text from the program to a connected
    /// computer, through [`top_bus::av::FrameSink::debug_log`].
    #[must_use]
    pub fn jag_sends_text(&self) -> bool {
        self.machine.sys.params.sends_text()
    }

    /// Whether the upload has replaced the console ROM's execution.
    #[must_use]
    pub fn jag_sideload_applied(&self) -> bool {
        self.machine.sys.board.state.sideloaded
    }

    #[must_use]
    pub fn jag_profile(&self) -> Profile {
        self.machine.sys.params.profile
    }

    #[must_use]
    pub fn jag_timebase(&self) -> JagTimebase {
        self.machine.sys.params.grid
    }

    /// The launch-time option values bound into this machine's identity.
    #[must_use]
    pub const fn jag_options(&self) -> JagOptions {
        self.machine.sys.params.options
    }

    /// Nominal host pacing before Tom can report a programmed field.
    #[must_use]
    pub fn jag_nominal_field_ticks(&self) -> u64 {
        let grid = self.jag_timebase();
        let fps = match self.jag_profile().region {
            super::JagStandard::Ntsc => 60,
            super::JagStandard::Pal => 50,
        };
        let (p, q) = self.jag_options().clock_scale.ratio().parts();
        grid.ticks_per_second() * u64::from(q) / (fps * u64::from(p))
    }

    /// The next candidate exclusive field cut under the current Tom timing.
    #[must_use]
    pub fn jag_field_candidate(&self) -> Time {
        let cut = self.cut();
        self.machine.sys.board.tom.field_timing(cut).map_or_else(
            || {
                let period = self.jag_nominal_field_ticks();
                Time::jag((cut.edge - cut.edge % period).saturating_add(period))
            },
            |(candidate, _)| candidate,
        )
    }

    /// Number of field boundaries reached, including nominal pacing cuts
    /// on the timing stub.
    #[must_use]
    pub fn jag_fields_completed(&self) -> u64 {
        let cut = self.cut();
        self.machine.sys.board.tom.field_timing(cut).map_or_else(
            || cut.edge / self.jag_nominal_field_ticks(),
            |(_, complete)| complete,
        )
    }

    /// The held switches of port 0 or 1: the pad, or tap socket 0. Other
    /// ports read released.
    #[must_use]
    pub fn jag_pad(&self, port: u8) -> Pad {
        self.jag_socket_pad(port, 0)
    }

    /// The held switches of one tap socket.
    #[must_use]
    pub fn jag_socket_pad(&self, port: u8, socket: u8) -> Pad {
        self.machine.sys.board.ports.pad(port, socket)
    }

    /// Apply a standard pad sample at the current exclusive cut. During
    /// reset the port adapter is responsible for preserving held switches.
    pub fn jag_set_pad(&mut self, port: u8, pad: Pad) {
        self.jag_set_socket_pad(port, 0, pad);
    }

    /// Apply a pad sample to a tap socket at the current exclusive cut.
    pub fn jag_set_socket_pad(&mut self, port: u8, socket: u8, pad: Pad) {
        self.machine.sys.board.ports.set_pad(port, socket, pad);
    }

    /// The device plugged into port 0 or 1.
    #[must_use]
    pub fn jag_controller(&self, port: u8) -> Controller {
        self.machine.sys.board.ports.controller(port)
    }

    /// Plug a device into a port at the current exclusive cut, with no
    /// reset. False when the port does not take it.
    pub fn jag_attach(&mut self, port: u8, controller: Controller) -> bool {
        self.machine.sys.board.ports.attach(port, controller)
    }

    /// Plug or unplug a tap socket's pad at the current exclusive cut.
    pub fn jag_attach_socket(&mut self, port: u8, socket: u8, connected: bool) -> bool {
        self.machine
            .sys
            .board
            .ports
            .attach_socket(port, socket, connected)
    }

    /// Occupied tap sockets of a port, one bit each.
    #[must_use]
    pub fn jag_sockets(&self, port: u8) -> u8 {
        self.machine.sys.board.ports.sockets(port)
    }

    /// Queue rotary or mouse motion in encoder states: `dx` right, `dy` up.
    pub fn jag_move(&mut self, port: u8, dx: i32, dy: i32) {
        self.machine.sys.board.ports.motion(port, dx, dy);
    }

    /// Held mouse buttons: bit 0 left, bit 1 right.
    pub fn jag_set_mouse_buttons(&mut self, port: u8, buttons: u8) {
        self.machine
            .sys
            .board
            .ports
            .set_mouse_buttons(port, buttons);
    }

    /// Schedule one reset before any other work at that reference tick.
    /// Returns false for a foreign/past cut, or while a reset is pending.
    pub fn jag_schedule_reset(&mut self, at: Time) -> bool {
        if !self.jag_timebase().is_live(at)
            || at.edge < self.cut().edge
            || self.machine.sys.board.state.reset.is_some()
        {
            return false;
        }
        self.machine.sys.board.state.reset = Some(at.edge);
        true
    }

    /// Return the lid state and any selected disc in the admitted set.
    #[must_use]
    pub fn jag_cd_tray(&self) -> Option<(bool, Option<u16>)> {
        let state = &self.machine.sys.board.cd.as_ref()?.drive.state;
        Some((state.open, state.disc))
    }

    /// Apply a lid or media change at the current exclusive cut. An open
    /// tray may retain a selected disc for subsequent insertion.
    pub fn jag_set_cd_tray(&mut self, open: bool, disc: Option<u16>) -> bool {
        let at = self.cut().edge;
        let board = &mut self.machine.sys.board;
        let Some(cd) = &mut board.cd else {
            return false;
        };
        let reset = open && !cd.drive.state.open && cd.chip.lid_reset();
        if !cd.set_tray(open, disc, at) {
            return false;
        }
        if reset && board.state.reset.is_none_or(|pending| at < pending) {
            board.state.reset = Some(at);
        }
        true
    }

    #[must_use]
    pub fn jag_dram(&self) -> &[u8] {
        self.machine.sys.board.dram.bytes()
    }

    /// Diagnostic marker for the first bus effect to hit Tom's VMODE.
    #[must_use]
    pub fn jag_video_setup_seen(&self) -> bool {
        self.machine.sys.board.tom.video_setup_seen
    }
}

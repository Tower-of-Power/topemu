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
    CycleKind, CycleStatus, Event, HackId, Limit, Master, Stop,
    arbitration::{Deadline, DmaChannel},
    guest::{GuestAccess, GuestCpu, GuestDiagnosticKind},
};
use top_m68000::{Config, DebugRegister, Inputs, M68000};
use top_state::{MachineIdentity, StateError, Synced};
use top_time::{ClockDef, DomainId, Ratio, Time};

use super::{
    CdSpeed, JagOptions, JagTimebase, Profile,
    av::AvCapture,
    board::Board,
    bus::{Arbiter, Beat, Port, ReadyPort, RiscPort, arbiter::DeadlineOwner, deadline},
    cart::{Cartridge, CartridgeFormat},
    debug::{Capture, DebugEvent, Variant, observe_field, observe_risc},
    device::{Device, Signals},
    firmware::Firmware,
    ports::{Controller, Pad},
    sideload::{Sideload, SideloadError, development},
    state::{JagScalars, Parameters},
    window::{RiscWindows, WindowLimit},
};
use crate::{
    CdMedia, System,
    exec::{Composition, Exec, Execution, Resource, ResourceTable, TableKind},
};

pub(super) const POLICY: &[u8] = b"jag/epoch-17/tie-1";
pub const EPOCH: u32 = 17;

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
    #[cfg(feature = "jag-play-stats")]
    play_stats: super::PlayStats,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CpuWait {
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
    /// The OP's pixel step, reporting stored words only to a debugger.
    fn tick_pixels<D: Capture>(&mut self, at: u64, debug: &mut D) {
        if !D::ENABLED {
            self.op.engine.tick_pixels(&mut self.tom.raster, at);
            return;
        }
        self.op
            .engine
            .tick_pixels_observed(&mut self.tom.raster, at, &mut |first, words| {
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
    ) {
        if !D::ENABLED {
            self.blitter.effects(at, signals);
            if X::OBSERVED || bus.effect_deadline() == Some(at) {
                bus.effect_observed(at, self, run, debug);
            }
            self.blitter.finish_bus(bus, signals);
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

    fn tick_gpu<D: Capture>(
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
        // Tom's board does not route GPU FLAGS clears to another device.
        self.gpu.take_irq_clears();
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

    fn tick_and_settle<D: Capture>(
        &mut self,
        at: u64,
        bus: &mut Arbiter,
        signals: &mut Signals,
        debug: &mut D,
        windows: Option<&mut RiscWindows>,
    ) -> (bool, bool) {
        let system_edge = self.state.next_system == at;
        let jerry_write = system_edge && {
            self.state.next_system = deadline(at, 1, bus.period);
            if windows
                .as_ref()
                .is_none_or(|windows| !windows.gpu.covers(at))
            {
                self.tick_gpu(at, bus, signals, debug);
            }
            windows
                .as_ref()
                .is_none_or(|windows| !windows.dsp.covers(at))
                && self.jerry.tick(at, bus, &self.wave, debug)
        };
        if let Some(windows) = windows {
            windows.before_settle(self, signals.gpu, signals.jerry, bus.period);
            if system_edge && self.tom.raster.field_edges(at, self.state.next_system).1 {
                windows.sync_both(self, bus.period);
            }
        }
        self.observe_irqs(signals, debug);
        self.settle(at, signals, bus);
        (system_edge, jerry_write)
    }
}

impl JagMachine {
    #[cfg(feature = "jag-play-stats")]
    fn record_play_edge(&mut self, at: u64, due: bool, wait: CpuWait, windows: &RiscWindows) {
        use super::stats::PlayEdge;

        let board = &self.board;
        let blitter_due = board.blitter.deadline() == Some(at);
        self.play_stats.blitter_slots += u64::from(blitter_due);
        if board.state.next_system != at {
            self.play_stats.non_system_edges += 1;
            return;
        }
        self.play_stats.raster_visits += 1;
        self.play_stats.op_visits += 1;
        let reason = if board.state.reset == Some(at) {
            PlayEdge::Reset
        } else if self.bus.effect_deadline() == Some(at) {
            PlayEdge::BusEffect
        } else if self.bus.refresh_deadline() == Some(at) {
            PlayEdge::Refresh
        } else if blitter_due {
            PlayEdge::BlitterSlot
        } else if due {
            PlayEdge::Peripheral
        } else if !windows.gpu.covers(at)
            && (board.gpu_host_busy || !board.gpu.can_skip_idle_clocks())
        {
            PlayEdge::Gpu
        } else if !windows.dsp.covers(at)
            && (board.jerry.host_busy() || !board.jerry.dsp.can_skip_idle_clocks())
        {
            PlayEdge::Dsp
        } else if wait == CpuWait::Clock && self.cpu.now() <= at {
            PlayEdge::HostCpu
        } else if self.bus.idle_limit(at, u64::MAX) == at {
            PlayEdge::Arbitration
        } else if !board.op.can_skip_clocks(&board.tom.raster, at) {
            PlayEdge::Object
        } else if board.can_skip_board_clocks(at) {
            PlayEdge::Raster
        } else {
            PlayEdge::BoardLatch
        };
        self.play_stats.edge(reason);
    }

    /// Board events independent of the recurring system edge. The quiet
    /// span also has to end before a CPU clock or a possible bus grant.
    fn play_event(&self, cursor: u64, target: u64, peripherals: u64) -> u64 {
        let mut next = Deadline::new(target);
        next.include(Some(peripherals));
        next.include(self.bus.effect_deadline());
        next.include(self.bus.refresh_deadline());
        next.include(self.board.tom.deadline());
        next.include(self.board.blitter.deadline());
        next.next_at(cursor).unwrap_or(target)
    }

    fn play_quiet_limit(&self, at: u64, boundary: u64, wait: CpuWait) -> u64 {
        let cpu_period = self.params.grid.m68000_period();
        // The last clocks use the single-edge path's saturation rules.
        let mut limit = boundary.min(u64::MAX - cpu_period);
        if wait == CpuWait::Clock {
            limit = limit.min(self.cpu.now());
        }
        self.bus.idle_limit(at, limit)
    }

    fn play_window_limit(&self, at: u64, boundary: u64, target: u64, wait: CpuWait) -> WindowLimit {
        let period = self.bus.period;
        let certified = if self.board.can_skip_board_clocks(at) {
            self.play_quiet_limit(at, boundary, wait).min(deadline(
                at,
                self.board.tom.raster.board_fence(),
                period,
            ))
        } else {
            at
        };
        WindowLimit {
            at,
            target,
            certified,
            period,
        }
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
        d.include(board.cd.as_ref().and_then(Device::deadline));
        d.next_at(from)
    }

    pub(super) fn step<X: Exec, D: Capture>(
        &mut self,
        at: u64,
        run: &mut Execution<'_, X>,
        debug: &mut D,
    ) {
        self.step_with_peripherals(at, run, debug, true, CpuWait::Clock, None);
    }

    fn reset_at<D: Capture>(&mut self, at: u64, debug: &mut D) {
        if D::ENABLED {
            debug.push(DebugEvent::Reset);
        }
        let period = self.params.grid.m68000_period();
        let next_cpu = at.div_ceil(period).saturating_mul(period);
        self.board.reset(at, self.board.state.next_system);
        self.bus = Arbiter::new(self.bus.period);
        self.cpu = M68000::power_on(
            cpu_config(self.params.grid),
            crate::md::initial_main(),
            next_cpu,
        );
    }

    fn step_with_peripherals<X: Exec, D: Capture>(
        &mut self,
        at: u64,
        run: &mut Execution<'_, X>,
        debug: &mut D,
        peripherals_due: bool,
        mut cpu_wait: CpuWait,
        mut windows: Option<&mut RiscWindows>,
    ) -> (CpuWait, bool) {
        let reset = self.board.state.reset == Some(at);
        let parked_cpu = windows.is_some() && cpu_wait == CpuWait::Bus;
        if cpu_wait != CpuWait::Clock && self.wake_cpu(at, reset, parked_cpu) {
            cpu_wait = CpuWait::Clock;
        }
        if peripherals_due {
            self.board.jerry.close_audio(
                at,
                self.params.grid.audio_48k_period(),
                &mut self.av.audio,
            );
        }
        if reset {
            if let Some(windows) = &mut windows {
                windows.sync_both(&mut self.board, self.bus.period);
            }
            self.reset_at(at, debug);
        }
        let board = &mut self.board;
        if peripherals_due {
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
        if board.state.next_system == at {
            board.tom.sample_video(at, &mut signals, &mut self.av.video);
            observe_field(debug, &board.tom.raster, at, self.bus.period);
            board
                .op
                .sample_video(at, &board.tom.raster, &mut self.bus, debug);
        }
        if peripherals_due {
            if let Some(cd) = &mut board.cd {
                cd.sample_observed(at, &mut signals, debug);
            }
            signals.jerry |= board
                .jerry
                .sample(at, self.bus.period, signals.jerry_serial, debug);
            board.cart.sample(at, &mut signals);
            board.ports.sample(at, &mut signals);
        }

        if let Some(windows) = &mut windows {
            windows.before_bus(board, &self.bus, at);
        }
        board.blitter_phase(&mut self.bus, at, run, &mut signals, debug);
        board.tom.effects(at, &mut signals);
        let pixels_due = if windows.is_some() {
            board.op.engine.has_pixel_work()
        } else {
            !board.op.idle()
        };
        if board.state.next_system == at && (D::ENABLED || X::OBSERVED || pixels_due) {
            #[cfg(feature = "jag-play-stats")]
            if windows.is_some() {
                self.play_stats.op_pixel_visits += 1;
            }
            board.tick_pixels(at, debug);
        }
        board
            .op
            .finish_bus(&mut self.bus, &board.tom.raster, &mut signals, debug);
        board.ports.effects(at, &mut signals);
        board.cart.effects(at, &mut signals);
        if let Some(cd) = &mut board.cd {
            cd.effects(at, &mut signals);
        }

        let (system_edge, jerry_write) = board.tick_and_settle(
            at,
            &mut self.bus,
            &mut signals,
            debug,
            windows.as_deref_mut(),
        );
        let same_ipl = inputs.ipl == board.state.ipl;
        if !system_edge {
            let wait = if parked_cpu && same_ipl && !reset {
                cpu_wait
            } else {
                CpuWait::Clock
            };
            return (wait, false);
        }
        // A blocked run posted the same request or tried the same active
        // transfer. Neither result can change until a grant or an effect.
        let wait = if cpu_wait == CpuWait::Bus && same_ipl {
            CpuWait::Bus
        } else {
            self.tick_cpu(at, &inputs, run, debug)
        };
        let wait = if self.post_and_grant(at, run, debug, windows.as_deref()) || !same_ipl {
            CpuWait::Clock
        } else {
            wait
        };
        (wait, jerry_write)
    }

    fn wake_cpu(&self, at: u64, reset: bool, parked: bool) -> bool {
        reset
            || if parked {
                // A blocked request cannot observe a result until its last
                // beat. Grant acceptance is still scheduled by post_and_grant.
                self.bus.cpu_response_at(at)
            } else {
                self.bus.effect_deadline() == Some(at)
            }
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
        };
        let stop = self.cpu.run(&mut port, inputs, limit);
        self.cpu_wait(at, stop)
    }

    fn cpu_wait(&mut self, at: u64, stop: Stop) -> CpuWait {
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
    fn pending_ready_pc(&self) -> Option<u32> {
        let state = &self.board.state;
        self.sideload
            .as_ref()
            .filter(|_| !state.sideloaded && state.overlay_done && self.bus.state.memcon1 & 1 != 0)
            .map(|sideload| sideload.ready_pc)
    }

    /// Copy the image and BSS and enter it, between two instructions.
    fn apply_sideload(&mut self) {
        let Some(sideload) = &self.sideload else {
            return;
        };
        let executable = sideload.executable();
        let load = executable.load_address() as usize;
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
        let entry = executable.entry();
        let dram = self.board.dram.bytes();
        let fetch = |address: u32| {
            let index = address as usize;
            u16::from_be_bytes([
                dram.get(index).copied().unwrap_or(0),
                dram.get(index + 1).copied().unwrap_or(0),
            ])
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

    fn post_and_grant<X: Exec, D: Capture>(
        &mut self,
        at: u64,
        run: &mut Execution<'_, X>,
        debug: &mut D,
        windows: Option<&RiscWindows>,
    ) -> bool {
        let board = &mut self.board;
        for channel in CHANNELS {
            match channel.key {
                Dma::Refresh => self.bus.refresh(at, board.op.idle()),
                Dma::Blitter if D::ENABLED || X::OBSERVED || board.blitter.active() => {
                    board.blitter.post(at, &mut self.bus);
                }
                Dma::Op if D::ENABLED || X::OBSERVED || !board.op.idle() => {
                    board.op.post(at, &mut self.bus);
                }
                _ => {}
            }
        }
        if !D::ENABLED && !X::OBSERVED && !self.bus.can_grant(at) {
            return false;
        }
        let gpu_dma = board.gpu.flags() & 0x8000 != 0;
        let after = board.state.next_system;
        let (gpu_rank, dsp_rank) = if let Some(windows) = windows {
            (
                windows.gpu.rank_at(after, &board.gpu),
                windows.dsp.rank_at(after, &board.jerry.dsp),
            )
        } else {
            (super::gpu::held_rank(&board.gpu), board.jerry.held_rank())
        };
        let hold = [
            board.op.held_rank(),
            dsp_rank,
            gpu_rank,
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
            #[cfg(feature = "jag-play-stats")]
            if windows.is_some() {
                self.play_stats.grants[usize::from(owner)] += 1;
            }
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
    fn skip_quiet_clocks(
        &mut self,
        at: u64,
        boundary: u64,
        wait: CpuWait,
        windows: &RiscWindows,
    ) -> Option<u64> {
        let period = self.bus.period;
        let span = self.play_quiet_limit(at, boundary, wait).saturating_sub(at);
        if span == 0 || !self.board.can_skip_board_clocks(at) {
            return None;
        }
        let clocks = self.board.tom.raster.advance_scanout(
            at,
            period,
            span.div_ceil(period),
            &mut self.av.video,
        );
        if clocks == 0 {
            return None;
        }
        #[cfg(feature = "jag-play-stats")]
        {
            self.play_stats.raster_batches += 1;
            self.play_stats.skipped_system_edges += clocks;
        }
        Some(self.advance_quiet_devices(at, clocks, wait, windows) - period + 1)
    }

    fn advance_quiet_devices(
        &mut self,
        at: u64,
        clocks: u64,
        wait: CpuWait,
        windows: &RiscWindows,
    ) -> u64 {
        windows.skip_idle(&mut self.board, clocks);
        let next = deadline(at, clocks, self.bus.period);
        self.board.state.next_system = next;
        if wait == CpuWait::Dormant {
            let last = next - self.bus.period;
            let cpu_period = self.params.grid.m68000_period();
            self.cpu
                .skip_to(deadline(last - last % cpu_period, 1, cpu_period));
        }
        next
    }

    /// Advance a private DRAM chain with no intervening board work.
    /// The arbiter, scanout and the blitter still consume their canonical
    /// physical edges. A final RISC beat stays on the ordinary path because
    /// its acknowledgement can change issue on that same edge.
    fn chain_play_bus<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        peripherals: u64,
        wait: CpuWait,
        windows: &mut RiscWindows,
    ) -> Option<u64> {
        if wait == CpuWait::Bus
            || windows.frontier <= at
            || (!self.board.blitter.active() && self.bus.risc_burst_deadline().is_none())
            || !self.board.op.idle()
            || !self.board.can_skip_board_clocks(at)
        {
            return None;
        }
        let period = self.bus.period;
        let mut limit = peripherals
            .min(windows.frontier)
            .min(run.target)
            .min(self.bus.refresh_deadline().unwrap_or(u64::MAX))
            .min(deadline(at, self.board.tom.raster.board_fence(), period));
        if wait == CpuWait::Clock {
            limit = limit.min(self.cpu.now());
        }
        let mut next = at;
        while next < limit {
            let (edge, blitter) = if let Some(edge) = self.bus.risc_burst_deadline() {
                if self.board.blitter.deadline().is_some_and(|t| t <= edge) {
                    break;
                }
                (edge, false)
            } else if let Some(bus_edge) = self.bus.blitter_only_deadline() {
                (
                    self.board
                        .blitter
                        .deadline()
                        .map_or(bus_edge, |t| t.min(bus_edge)),
                    true,
                )
            } else {
                break;
            };
            if edge < next || edge >= limit || (edge - next) % period != 0 {
                break;
            }
            let clocks = (edge - next) / period + 1;
            let raster =
                self.board
                    .tom
                    .raster
                    .advance_scanout(next, period, clocks, &mut self.av.video);
            if raster == 0 {
                break;
            }
            next = self.advance_quiet_devices(next, raster, wait, windows);
            #[cfg(feature = "jag-play-stats")]
            {
                self.play_stats.raster_batches += 1;
                self.play_stats.skipped_system_edges += raster - u64::from(raster == clocks);
            }
            if raster != clocks {
                break;
            }
            if !blitter {
                // In-flight beats cannot grant or fire an unrelated local
                // blitter slot. Enter only if none is due by this beat.
                self.bus
                    .effect_observed(edge, &mut self.board, run, &mut ());
                #[cfg(feature = "jag-play-stats")]
                {
                    self.play_stats.chained_risc_beats += 1;
                }
                continue;
            }

            let irq = self.chain_blitter_edge(run, edge, windows);
            if irq {
                break;
            }
        }
        (next > at).then(|| next - period + 1)
    }

    fn chain_blitter_edge<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        windows: &mut RiscWindows,
    ) -> bool {
        #[cfg(feature = "jag-play-stats")]
        let previous = self.board.blitter.stats_sequence();
        #[cfg(feature = "jag-play-stats")]
        let local = self.board.blitter.deadline() == Some(at);
        let mut signals = Signals::default();
        self.board
            .blitter_phase(&mut self.bus, at, run, &mut signals, &mut ());
        #[cfg(feature = "jag-play-stats")]
        {
            self.play_stats.chained_blitter_edges += 1;
            self.play_stats.blitter_slots +=
                u64::from(local) + u64::from(previous != self.board.blitter.stats_sequence());
        }
        if signals.gpu != 0 {
            windows.before_settle(&mut self.board, signals.gpu, 0, self.bus.period);
            self.board.settle(at, &mut signals, &mut self.bus);
        }
        self.post_and_grant(at, run, &mut (), Some(windows));
        signals.gpu != 0
    }
}

// Host inputs and restore start a new Play pass. Within the pass each
// peripheral's deadline is refreshed by its own sample or bus effect.
struct PlayDeadlines {
    jerry: u64,
    cart: Option<u64>,
    cd: Option<u64>,
    next: u64,
}

impl PlayDeadlines {
    fn new(board: &Board, audio_period: u64) -> Self {
        let mut deadlines = Self {
            jerry: board.jerry.deadline(audio_period),
            cart: board.cart.deadline(),
            cd: Self::cd_deadline(board),
            next: u64::MAX,
        };
        deadlines.refresh_min(board);
        deadlines
    }

    fn cd_deadline(board: &Board) -> Option<u64> {
        board
            .cd
            .as_ref()
            .and_then(|cd| cd.play_deadline(&board.jerry.chip))
    }

    fn refresh_min(&mut self, board: &Board) {
        self.next = [
            self.cart,
            self.cd,
            board.state.reset,
            board.ports.deadline(),
        ]
        .into_iter()
        .flatten()
        .fold(self.jerry, u64::min);
    }

    fn update(
        &mut self,
        machine: &JagMachine,
        at: u64,
        owner: DeadlineOwner,
        cd_due: bool,
        jerry_write: bool,
    ) {
        let board = &machine.board;
        let audio_period = machine.params.grid.audio_48k_period();
        if self.jerry <= at || jerry_write || owner == DeadlineOwner::Jerry {
            self.jerry = board.jerry.deadline(audio_period);
        }
        if self.cart.is_some_and(|t| t <= at) || owner == DeadlineOwner::Cart {
            self.cart = board.cart.deadline();
        }
        if cd_due
            || self.cd.is_some_and(|t| t <= at)
            || matches!(owner, DeadlineOwner::Cd | DeadlineOwner::Jerry)
            || jerry_write
        {
            self.cd = Self::cd_deadline(board);
        }
        self.refresh_min(board);
    }
}

impl Composition for Jag {
    type Machine = JagMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Jag;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn normalize_target(machine: &JagMachine, target: Time) -> Option<Time> {
        machine.params.grid.is_live(target).then_some(target)
    }

    fn scalar_seed(machine: &JagMachine) -> JagScalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut JagMachine, run: &mut Execution<'_, X>, from: u64) {
        machine.av.begin_pass();
        let mut cursor = from;
        if X::OBSERVED || X::STEPPED {
            while let Some(at) = machine.next(cursor, run.target) {
                machine.step(at, run, &mut ());
                cursor = at + 1;
            }
        } else {
            // Scoped to this pass so restore, host writes and topology
            // changes between calls always start from the device state.
            let mut peripherals =
                PlayDeadlines::new(&machine.board, machine.params.grid.audio_48k_period());
            let mut cpu_wait = CpuWait::Clock;
            let mut windows = RiscWindows::new();
            loop {
                let boundary = machine.play_event(cursor, run.target, peripherals.next);
                let system = machine.board.state.next_system;
                let at = cursor.max(system.min(boundary));
                if at >= run.target {
                    break;
                }
                if at == system {
                    if at >= windows.frontier {
                        let limit = machine.play_window_limit(at, boundary, run.target, cpu_wait);
                        windows.prepare(&mut machine.board, limit);
                    }
                    if let Some(after) =
                        machine.chain_play_bus(run, at, peripherals.next, cpu_wait, &mut windows)
                    {
                        cursor = after;
                        continue;
                    }
                    if let Some(after) = machine.skip_quiet_clocks(
                        at,
                        boundary.min(windows.frontier),
                        cpu_wait,
                        &windows,
                    ) {
                        cursor = after;
                        continue;
                    }
                }
                let cd_due =
                    machine.board.cd.as_mut().is_some_and(|cd| {
                        cd.advance_play_serial(&mut machine.board.jerry.chip, at)
                    });
                let due = at >= peripherals.next || cd_due;
                #[cfg(feature = "jag-play-stats")]
                machine.record_play_edge(at, due, cpu_wait, &windows);
                let owner = machine.bus.deadline_owner_at(at);
                let resetting = machine.board.state.reset == Some(at);
                #[cfg(feature = "jag-play-stats")]
                let previous_blitter = machine.board.blitter.stats_sequence();
                let (wait, jerry_write) = machine.step_with_peripherals(
                    at,
                    run,
                    &mut (),
                    due,
                    cpu_wait,
                    Some(&mut windows),
                );
                #[cfg(feature = "jag-play-stats")]
                if machine.board.blitter.stats_sequence() != previous_blitter {
                    machine.play_stats.blitter_slots += 1;
                }
                cpu_wait = wait;
                // DSP register writes bypass the main-bus effect phase.
                if resetting {
                    peripherals =
                        PlayDeadlines::new(&machine.board, machine.params.grid.audio_48k_period());
                } else if due || owner != DeadlineOwner::None || jerry_write {
                    peripherals.update(machine, at, owner, cd_due, jerry_write);
                }
                cursor = at + 1;
            }
            if let Some(cd) = &mut machine.board.cd {
                cd.advance_play_serial(&mut machine.board.jerry.chip, run.target);
            }
            windows.sync_both(&mut machine.board, machine.bus.period);
            #[cfg(feature = "jag-play-stats")]
            {
                machine.play_stats.gpu.accumulate(&windows.gpu.stats);
                machine.play_stats.dsp.accumulate(&windows.dsp.stats);
            }
        }
        machine.board.jerry.audio.advance(run.target);
    }
}

impl System<Jag> {
    /// Diagnostic counters accumulated by Play since power-on.
    #[cfg(feature = "jag-play-stats")]
    #[must_use]
    pub const fn jag_play_stats(&self) -> &super::PlayStats {
        &self.machine.sys.play_stats
    }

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

    /// Start a development ROM that will receive an executable upload.
    ///
    /// # Errors
    /// The firmware is a retail row or internal state allocation failed.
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
        Self::jag_assemble(
            firmware,
            None,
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
        if firmware.memory_track.is_some() && (firmware.expansion.is_none() || cartridge.is_none())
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
                #[cfg(feature = "jag-play-stats")]
                play_stats: super::PlayStats::default(),
                cpu: M68000::power_on(cpu_config(grid), crate::md::initial_main(), 0),
            },
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: EPOCH,
                tables: TABLE.fingerprint(),
                continuations: &crate::md::continuation_identity(),
                host_event_capacity: 1,
            },
        )
        .map_err(JagBootError::State)?;
        synced.set_cut(Time::jag(0));
        Ok(Self::new(synced))
    }

    /// Whether this machine was started as a development sideload.
    #[must_use]
    pub fn jag_is_sideload(&self) -> bool {
        self.machine.sys.sideload.is_some()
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

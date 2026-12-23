// SPDX-License-Identifier: MPL-2.0
//! Jaguar's opt-in Play schedule. The public cut grid is anchored to
//! power-on, with at most 64 system clocks of rounding at each cut. Within
//! a turn, device effects and IRQs are sampled at guest deadlines. Work
//! charged beyond an instruction's issue edge is recorded in the existing
//! core clock. We finish pending Exact transfers before switching a core
//! to inline memory, and single-step stays on the exact RISC pipeline.
//!
//! Tom visits HDB, half-line and PIT edges directly. The OP draws into
//! its write bank at HDB and charges the shared release clock. Branches
//! see the HDB counter throughout that pass. Inline scanout remains stable
//! between device edges, and samples through a tied video MMIO access
//! before applying its write. This keeps mid-line video writes visible;
//! Play keeps them visible during the current half-line.
//!
//! A DRAM blit applies its writes at launch. IDLE and the GPU interrupt
//! wait until its charged end. The unboosted 68000 waits for the blitter.
//! Collision control, large commands and non-DRAM slots use the slot
//! schedule. DRAM prefixes already completed inline stay visible.
//!
//! Device effects precede tied DSP, GPU and 68000 work. Between device
//! deadlines each master runs a budget in this order. A device access or
//! IRQ recognition is a sync point. Earlier masters can have spent more
//! of the turn than a later master when it reaches a sync point. Ordinary
//! memory is shared in this deterministic order, with no rollback.
//! Instruction groups apply memory effects at their first issue edge.
//! Host collisions delay
//! instructions while a restored Exact transaction is still draining.
//! Jerry and CD preserve the word strobes, receive latches, FIFO pairs
//! and frame publications. A quiet word body is shifted arithmetically
//! up to a device effect or a cut. With routed CD data and Jerry on its
//! internal clock, sample the live data pin at each Jerry half-edge.
pub(super) mod blit;
#[cfg(feature = "jag-play-stats")]
pub(super) mod blitter_stats;
mod bus;
mod sound;
pub(super) mod video;

use alloc::boxed::Box;

use top_bus::{Limit, Master};
use top_jrisc::{Cpu, Variant};
use top_m68000::Inputs;
use top_time::Time;

use crate::exec::{Exec, Execution};

use super::{
    ExecutionProfile,
    av::VideoCapture,
    board::Board,
    bus::{Arbiter, deadline},
    device::{Device, Signals},
    machine::{CpuWait, EPOCH, JagMachine},
    state::Parameters,
};

pub(super) const TURN_CLOCKS: u64 = 64;
pub(super) const MAX_RISC_LEAD: u64 = 1024;
/// Behaviour epoch of the opt-in Play profile.
pub const PLAY_BEHAVIOUR_EPOCH: u32 = 19;
pub(super) const SCHEDULE_VERSION: u32 = 1;

pub(super) const fn epoch(profile: ExecutionProfile) -> u32 {
    match profile {
        ExecutionProfile::Exact => EPOCH,
        ExecutionProfile::Play => PLAY_BEHAVIOUR_EPOCH,
    }
}

pub(super) fn publication_cut(params: &Parameters, target: Time) -> Option<Time> {
    if !params.grid.is_live(target) {
        return None;
    }
    if params.options.execution == ExecutionProfile::Exact {
        return Some(target);
    }
    let period = params.grid.system_period().get() * TURN_CLOCKS;
    let cut = Time::jag(target.edge.div_ceil(period).checked_mul(period)?);
    params.grid.is_live(cut).then_some(cut)
}

pub(super) fn run<X: Exec>(machine: &mut JagMachine, run: &mut Execution<'_, X>, from: u64) {
    let turn_period = machine.bus.period * TURN_CLOCKS;
    let target = run.target;
    let mut cursor = from;
    let mut due = sound::deadline(machine, from);
    let mut wait = CpuWait::Clock;
    let mut video_fence = None;
    while cursor < target {
        let end = deadline(cursor - cursor % turn_period, 1, turn_period).min(target);
        run.with_window(end, |run| {
            let period = machine.bus.period;
            loop {
                let system = cursor.div_ceil(period).saturating_mul(period);
                let next_video = machine.board.state.next_system;
                let video_at = match video_fence {
                    Some((next, event)) if next == next_video => event,
                    _ => {
                        let event = video::event(&machine.board, period);
                        video_fence = Some((next_video, event));
                        event
                    }
                };
                let effect = machine.bus.effect_deadline().unwrap_or(u64::MAX);
                let device = [
                    due,
                    video_at,
                    effect,
                    machine.bus.refresh_deadline().unwrap_or(u64::MAX),
                    machine.bus.play_release_edge(system),
                    machine.board.blitter.deadline().unwrap_or(u64::MAX),
                ]
                .into_iter()
                .fold(end, u64::min)
                .max(cursor);
                let at = if system < device {
                    actor_budget(machine, system, device, &mut wait)
                } else {
                    device
                };
                if at >= end {
                    break;
                }
                if at == video_at || at == effect || machine.board.state.reset == Some(at) {
                    video::advance(&mut machine.board, period, at, &mut machine.av.video);
                }
                let peripheral = at >= due;
                let serial_limit = at.saturating_add(u64::from(!peripheral));
                sound::advance(&mut machine.board, period, cursor, serial_limit);
                let reschedule = peripheral || machine.bus.peripheral_effect_at(at);
                let (next_wait, changed) = machine.step_with_peripherals::<X, (), true>(
                    at,
                    run,
                    &mut (),
                    peripheral,
                    wait,
                );
                wait = next_wait;
                if reschedule || changed {
                    due = sound::deadline(machine, at + 1);
                }
                cursor = at + 1;
            }
            video::advance(&mut machine.board, period, end, &mut machine.av.video);
            sound::advance(&mut machine.board, period, cursor, end);
            if wait == CpuWait::Dormant {
                machine.cpu.skip_to(end);
            }
        });
        run.note_executed(end);
        cursor = end;
    }
}

fn actor_budget(machine: &mut JagMachine, start: u64, mut until: u64, wait: &mut CpuWait) -> u64 {
    let board = &mut machine.board;
    let arbiter = &mut machine.bus;
    let period = arbiter.period;
    let clock = start / period;
    let spare = machine.play_spare.as_mut().expect("Play core storage");
    let decode = machine.play_decode.as_mut().expect("Play decode storage");
    for (variant, cache) in [Variant::Dsp, Variant::Gpu].into_iter().zip(decode) {
        let core = risc_core(board, variant);
        if core.can_skip_idle_clocks() || core.now() >= until.div_ceil(period) {
            continue;
        }
        if core.play_ready() {
            core.align_play_clock(clock);
            core::mem::swap(core, spare);
            let mut port = bus::Risc {
                board,
                bus: arbiter,
                at: start,
                variant,
                video: &mut machine.av.video,
                reschedule: false,
            };
            spare.play_run(until.div_ceil(period), cache, &mut port);
            core::mem::swap(risc_core(board, variant), spare);
        }
        until = until.min(deadline(0, core_clock(board, variant).max(clock), period));
    }
    let at = main_time(machine, start, *wait);
    if at < until {
        if machine.bus.cpu_in_flight() || machine.pending_ready_pc().is_some() {
            return at;
        }
        let inputs = Inputs {
            ipl: machine.board.state.ipl,
            ..Inputs::default()
        };
        let mut port = bus::Main::<true> {
            board: &mut machine.board,
            bus: &mut machine.bus,
            at,
            until,
            writes: 0,
            video: &mut machine.av.video,
            reschedule: false,
        };
        match machine.cpu.run_polling(
            &mut port,
            &inputs,
            Limit {
                until,
                steps: u32::MAX,
            },
            bus::Main::repeat_stamp,
        ) {
            top_bus::Stop::Dormant => *wait = machine.cpu_wait(at, top_bus::Stop::Dormant),
            top_bus::Stop::Blocked => return until.min(machine.cpu.now().max(at)),
            top_bus::Stop::Bound => {}
        }
    }
    until
}

fn risc_core(board: &mut Board, variant: Variant) -> &mut Box<Cpu> {
    match variant {
        Variant::Dsp => &mut board.jerry.dsp,
        Variant::Gpu => &mut board.gpu,
    }
}

fn core_clock(board: &Board, variant: Variant) -> u64 {
    match variant {
        Variant::Dsp => board.jerry.dsp.now(),
        Variant::Gpu => board.gpu.now(),
    }
}

fn main_time(machine: &JagMachine, system: u64, wait: CpuWait) -> u64 {
    if wait != CpuWait::Clock {
        return u64::MAX;
    }
    let period = machine.params.grid.m68000_period();
    let mut at = system.max(machine.cpu.now());
    if !machine.bus.state.boost && machine.board.blitter.held_rank().is_some() {
        at = at.max(machine.board.blitter.deadline().unwrap_or(system));
    }
    at.div_ceil(period).saturating_mul(period)
}

pub(super) fn risc_edge(
    board: &mut Board,
    arbiter: &mut Arbiter,
    spare: &mut Box<Cpu>,
    at: u64,
    signals: &mut Signals,
    video: &mut VideoCapture,
) -> bool {
    let clock = at / arbiter.period;
    let mut reschedule = false;
    for variant in [Variant::Dsp, Variant::Gpu] {
        let (cpu, busy) = match variant {
            Variant::Dsp => {
                let busy = board.jerry.take_host_busy();
                (&mut board.jerry.dsp, busy)
            }
            Variant::Gpu => (&mut board.gpu, core::mem::take(&mut board.gpu_host_busy)),
        };
        if cpu.now() > clock {
            continue;
        }
        if !cpu.play_ready() {
            match variant {
                Variant::Dsp => {
                    // The exact drain consumes the pending collision flag.
                    if busy {
                        board.jerry.mark_host_busy();
                    }
                    reschedule |= board
                        .jerry
                        .tick::<(), true>(at, arbiter, &board.wave, &mut ());
                }
                Variant::Gpu => {
                    board.gpu_host_busy = busy;
                    board.tick_gpu::<(), true>(at, arbiter, signals, &mut ());
                }
            }
        } else if cpu.running() {
            cpu.align_play_clock(clock);
            core::mem::swap(cpu, spare);
            let mut port = bus::Risc {
                board,
                bus: arbiter,
                at,
                variant,
                video,
                reschedule: false,
            };
            spare.play_step(&mut port);
            reschedule |= port.reschedule;
            let dst = match variant {
                Variant::Dsp => &mut board.jerry.dsp,
                Variant::Gpu => &mut board.gpu,
            };
            core::mem::swap(dst, spare);
        }
        if board.gpu.take_cpu_irq() {
            signals.tom |= 1 << 1;
        }
        board.settle(at, signals, arbiter);
        *signals = Signals::default();
    }
    reschedule
}

pub(super) fn main_edge(
    machine: &mut JagMachine,
    at: u64,
    wait: CpuWait,
    same_ipl: bool,
) -> (CpuWait, bool) {
    if machine.cpu.now() > at
        || at % machine.params.grid.m68000_period() != 0
        || !machine.bus.state.boost && machine.board.blitter.held_rank().is_some()
    {
        return (CpuWait::Clock, false);
    }
    if wait == CpuWait::Dormant && same_ipl {
        return (machine.cpu_wait(at, top_bus::Stop::Dormant), false);
    }
    let inputs = Inputs {
        ipl: machine.board.state.ipl,
        ..Inputs::default()
    };
    let mut port = bus::Main::<false> {
        board: &mut machine.board,
        bus: &mut machine.bus,
        at,
        video: &mut machine.av.video,
        until: at.saturating_add(1),
        writes: 0,
        reschedule: false,
    };
    let stop = machine.cpu.run(
        &mut port,
        &inputs,
        Limit {
            until: at.saturating_add(1),
            steps: u32::MAX,
        },
    );
    let reschedule = port.reschedule;
    machine
        .board
        .settle(at, &mut Signals::default(), &mut machine.bus);
    (machine.cpu_wait(at, stop), reschedule)
}

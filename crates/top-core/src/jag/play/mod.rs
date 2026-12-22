// SPDX-License-Identifier: MPL-2.0
//! Jaguar's opt-in Play schedule. The public cut grid is anchored to
//! power-on, with at most 64 system clocks of rounding at each cut. Within
//! a turn, device effects and IRQs are sampled at guest deadlines. Work
//! charged beyond an instruction's issue edge is recorded in the existing
//! core clock. We finish pending Exact transfers before switching a core
//! to inline memory, and single-step stays on the exact RISC pipeline.
//!
//! Display, OP and refresh use their existing phases. Immediate CPU
//! transfers share the physical bus decode and row history. A DRAM blit
//! applies its writes at launch. IDLE and the GPU interrupt wait until
//! its charged end. The unboosted 68000 waits for the blitter. Collision
//! control, large commands and non-DRAM slots use the slot schedule. If a
//! command leaves DRAM, any DRAM prefix already completed inline stays
//! visible. At tied system edges the device phases run
//! first, then DSP, GPU and 68000, with IRQs applied between actors.
//! Interpreted instruction groups (including branch and delay slot) apply
//! their memory effects at their first issue edge. Host collisions only
//! delay an instruction when an Exact transaction is still draining.

pub(super) mod blit;
mod bus;

use alloc::boxed::Box;

use top_bus::{Limit, Master};
use top_jrisc::{Cpu, Variant};
use top_m68000::Inputs;
use top_time::Time;

use crate::exec::{Exec, Execution};

use super::{
    ExecutionProfile,
    board::Board,
    bus::{Arbiter, deadline},
    device::{Device, Signals},
    machine::{CpuWait, EPOCH, JagMachine},
    state::Parameters,
};

const TURN_CLOCKS: u64 = 64;
pub(super) const MAX_RISC_LEAD: u64 = 1024;
pub(super) const IDENTITY: &[u8] = b"jag/play-v1/64clocks";

pub(super) const fn epoch(profile: ExecutionProfile) -> u32 {
    match profile {
        ExecutionProfile::Exact => EPOCH,
        ExecutionProfile::Play => EPOCH + 1,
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
    let edge = target.edge.div_ceil(period).checked_mul(period)?;
    (edge < u64::MAX).then_some(Time::jag(edge))
}

pub(super) fn run<X: Exec>(machine: &mut JagMachine, run: &mut Execution<'_, X>, from: u64) {
    let turn_period = machine.bus.period * TURN_CLOCKS;
    let target = run.target;
    let mut cursor = from;
    let mut due = machine.peripheral_deadline(from);
    let mut wait = CpuWait::Clock;
    while cursor < target {
        let end = deadline(cursor - cursor % turn_period, 1, turn_period).min(target);
        run.with_window(end, |run| {
            loop {
                let boundary = end
                    .min(due)
                    .min(machine.bus.effect_deadline().unwrap_or(u64::MAX))
                    .min(machine.bus.refresh_deadline().unwrap_or(u64::MAX))
                    .min(machine.board.blitter.deadline().unwrap_or(u64::MAX));
                let at = cursor.max(machine.board.state.next_system.min(boundary));
                if at >= end {
                    break;
                }
                if at == machine.board.state.next_system
                    && let Some(after) = skip_quiet(machine, at, boundary, wait)
                {
                    cursor = after;
                    continue;
                }
                let peripheral = at >= due;
                let reschedule =
                    peripheral || machine.bus.peripheral_effect_at(at) || machine.cpu.now() <= at;
                let (next_wait, wrote_jerry) = machine.step_with_peripherals::<X, (), true>(
                    at,
                    run,
                    &mut (),
                    peripheral,
                    wait,
                );
                wait = next_wait;
                if reschedule || wrote_jerry {
                    due = machine.peripheral_deadline(at + 1);
                }
                cursor = at + 1;
            }
        });
        run.note_executed(end);
        cursor = end;
    }
}

fn skip_quiet(machine: &mut JagMachine, at: u64, boundary: u64, wait: CpuWait) -> Option<u64> {
    let board = &mut machine.board;
    if !board.blitter.can_skip_clocks()
        || !board.op.can_skip_clocks(&board.tom.raster, at)
        || board.cd.as_ref().is_some_and(|cd| cd.chip.irq_pending())
    {
        return None;
    }
    let period = machine.bus.period;
    let mut limit = machine.bus.idle_limit(at, boundary);
    for risc in [&board.jerry.dsp, &board.gpu] {
        if !risc.can_skip_idle_clocks() {
            limit = limit.min(risc.now().saturating_mul(period));
        }
    }
    if wait != CpuWait::Dormant {
        limit = limit.min(machine.cpu.now());
    }
    let span = limit.saturating_sub(at);
    if span <= period {
        return None;
    }
    let clocks = board.tom.raster.advance_quiet_clocks(span.div_ceil(period));
    if clocks == 0 {
        return None;
    }
    board.state.next_system = deadline(at, clocks, period);
    if wait == CpuWait::Dormant {
        let cpu = machine.params.grid.m68000_period();
        let last = board.state.next_system - period;
        machine.cpu.skip_to(deadline(last - last % cpu, 1, cpu));
    }
    Some(board.state.next_system - period + 1)
}

pub(super) fn risc_edge(
    board: &mut Board,
    arbiter: &mut Arbiter,
    spare: &mut Box<Cpu>,
    at: u64,
    signals: &mut Signals,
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
) -> CpuWait {
    if machine.cpu.now() > at
        || at % machine.params.grid.m68000_period() != 0
        || !machine.bus.state.boost && machine.board.blitter.held_rank().is_some()
    {
        return CpuWait::Clock;
    }
    if wait == CpuWait::Dormant && same_ipl {
        return machine.cpu_wait(at, top_bus::Stop::Dormant);
    }
    let inputs = Inputs {
        ipl: machine.board.state.ipl,
        ..Inputs::default()
    };
    let mut port = bus::Main {
        board: &mut machine.board,
        bus: &mut machine.bus,
        at,
    };
    let stop = machine.cpu.run(
        &mut port,
        &inputs,
        Limit {
            until: at.saturating_add(1),
            steps: u32::MAX,
        },
    );
    machine
        .board
        .settle(at, &mut Signals::default(), &mut machine.bus);
    machine.cpu_wait(at, stop)
}

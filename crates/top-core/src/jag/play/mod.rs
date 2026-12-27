// SPDX-License-Identifier: MPL-2.0
//! Jaguar's opt-in Play schedule on the same board and register map as Exact.
//! Timing observation and debugger stepping require the Exact profile.
//! Guest hardware stepping still uses the timed RISC pipeline.
//!
//! ## Scheduling rules and quirks
//!
//! 1. Publish at power-on-anchored 64-system-clock boundaries. Device edges
//!    can shorten a CPU budget without changing the publication grid. This
//!    is an emulator policy selected during the Play trials [1].
//! 2. Device effects precede tied DSP, GPU and 68000 work. In a budget these
//!    masters see ordinary memory in that order. A read that lies wholly
//!    in immutable ROM stays in the budget of all three: the cartridge
//!    outside the Memory Track pass-through width, and the CD boot ROM.
//!    Its data cannot depend on that order. The same holds for a DSP
//!    read of the wave table ROM on its local bus. Effects of an instruction
//!    group use its first issue edge. Device accesses and IRQ recognition
//!    are sync points. Earlier masters can have advanced farther when a
//!    later master reaches one. Pending Exact transfers drain before their
//!    masters switch to inline memory.
//! 3. Tom advances HDB, half-line and PIT edges directly. At HDB, the Object
//!    Processor can draw a prefix on a free bus. It counts phrase occupancy
//!    and plot ticks against the time until the next HDB, leaving the edge
//!    free for arbitration. Only phrase occupancy extends the release time.
//!    A declined phrase and the rest of the pass use the timed engine. An
//!    earlier HDB after a register write cannot stack debt on a busy bus.
//!    Inline scanout samples through a tied video MMIO access before its write.
//! 4. A completed inline blit applies its writes at launch. IDLE and the
//!    GPU IRQ wait until its charged end. The unboosted 68000 waits for that
//!    deadline. The GPU and DSP keep running during an inline blit. A refused
//!    burst retains its retired prefix and its clocks delay posting the first
//!    exact slot. Collision control, zero outer count, unsupported targets
//!    and commands over 262,144 iterations can require timed slots. The
//!    iteration cap bounds synchronous host work from a single command.
//! 5. Inline transfers to lower-priority initiators wait up to 64 clocks
//!    for shared bus release. This one-turn cap bounds the delay charged to
//!    a single inline access while the scheduler handles bus progress.
//! 6. Jerry and CD preserve the word strobes, receive latches, FIFO pairs
//!    and frame publications. A quiet word body is shifted arithmetically
//!    up to a device effect or a cut. With routed CD data and Jerry on its
//!    internal clock, sample the data pin at each Jerry half-edge.
//!
//! ## Known unknowns
//!
//! Exact models hardware ordering [2]. The Play order and inline timings are
//! approximations. The supported timing margin for mid-pass changes to HDB
//! and for GPU/DSP contention during a long inline blit remains unmeasured.
//!
//! ## References
//!
//! [1] TopEmu Jaguar Play trials, `9a3f7164c` and `767c236a6`,
//! `crates/top-core/src/jag/play/mod.rs` (`TURN_CLOCKS`). The 256-clock trial
//! changed native A/V digests in five of six scenes, so Play retained 64.
//! [2] ADR-0035, "Bus, execution and tie policy revision 1", and the Jaguar
//! family module references for clocks and arbitration constraints.
pub(super) mod blit;
mod bus;
mod sound;
#[cfg(feature = "jag-play-stats")]
pub(super) mod stats;
pub(super) mod video;

use alloc::boxed::Box;

use top_bus::{Limit, Master};
use top_jrisc::{Cpu, Variant};
use top_m68000::Inputs;
use top_time::Time;

use crate::{
    exec::{Exec, Execution},
    profile::{Hooks, Stage},
};

use super::{
    ExecutionProfile,
    board::Board,
    bus::deadline,
    device::{Device, Signals},
    machine::{CpuWait, EPOCH, EdgeHints, JagMachine},
    stages::{enter, enter_risc, risc},
    state::Parameters,
};

pub(super) const TURN_CLOCKS: u64 = 64;
pub(super) const MAX_RISC_LEAD: u64 = 1024;
pub(super) const PLAY_EPOCH_BASE: u32 = 1000;
/// Behaviour epoch of the opt-in Play profile. 1001: a GPU or DSP read of
/// immutable ROM no longer ends the core's budget (rule 2). 1002: nor does
/// a DSP read of the wave table ROM.
pub const PLAY_BEHAVIOUR_EPOCH: u32 = PLAY_EPOCH_BASE + 2;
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

fn advance_system_grid(cursor: u64, period: u64, sys_clock: &mut u64, system: &mut u64) {
    while *system < cursor {
        if cursor - *system <= period {
            *sys_clock += 1;
            *system = system.saturating_add(period);
        } else {
            *sys_clock = cursor.div_ceil(period);
            *system = sys_clock.saturating_mul(period);
            break;
        }
    }
}

fn system_clock_at(at: u64, system: u64, sys_clock: u64, period: u64) -> Option<u64> {
    match at.cmp(&system) {
        core::cmp::Ordering::Equal => Some(sys_clock),
        core::cmp::Ordering::Less => None,
        core::cmp::Ordering::Greater => {
            let q = at / period;
            (q.saturating_mul(period) == at).then_some(q)
        }
    }
}

#[cfg(feature = "jag-play-stats")]
fn record_edge_stat(machine: &mut JagMachine, at: u64, video_at: u64, due: u64, device: u64) {
    if let Some(stats) = &mut machine.board.play_counters {
        let count = if video_at <= at {
            &mut stats.edges.video
        } else if at >= due {
            &mut stats.edges.peripheral
        } else if at == device {
            &mut stats.edges.bus
        } else {
            &mut stats.edges.actor
        };
        *count = count.saturating_add(1);
    }
}

struct TurnState {
    cursor: u64,
    due: u64,
    wait: CpuWait,
    video_fence: Option<(u64, u64)>,
}

pub(super) fn run<X: Exec>(machine: &mut JagMachine, run: &mut Execution<'_, X>, from: u64) {
    let turn_period = machine.bus.period * TURN_CLOCKS;
    let target = run.target;
    let mut state = TurnState {
        cursor: from,
        due: sound::deadline(machine, from),
        wait: CpuWait::Clock,
        video_fence: None,
    };
    while state.cursor < target {
        let end = deadline(state.cursor - state.cursor % turn_period, 1, turn_period).min(target);
        run.with_window(end, |run| {
            run_turn_window(machine, run, end, &mut state);
        });
        run.note_executed(end);
        state.cursor = end;
    }
}

fn run_turn_window<X: Exec>(
    machine: &mut JagMachine,
    run: &mut Execution<'_, X>,
    end: u64,
    state: &mut TurnState,
) {
    let period = machine.bus.period;
    let mut sys_clock = state.cursor.div_ceil(period);
    let mut system = sys_clock.saturating_mul(period);
    loop {
        advance_system_grid(state.cursor, period, &mut sys_clock, &mut system);
        let next_video = machine.board.state.next_system;
        let video_at = match state.video_fence {
            Some((next, event)) if next == next_video => event,
            _ => {
                let event = video::event(&machine.board, period);
                state.video_fence = Some((next_video, event));
                event
            }
        };
        let effect = machine.bus.effect_deadline().unwrap_or(u64::MAX);
        let blitter_at = machine.board.blitter.deadline().unwrap_or(u64::MAX);
        let device = [
            state.due,
            video_at,
            effect,
            machine.bus.refresh_deadline().unwrap_or(u64::MAX),
            machine.bus.play_release_edge(system),
            blitter_at,
        ]
        .into_iter()
        .fold(end, u64::min)
        .max(state.cursor);
        let at = if system < device {
            actor_budget(machine, system, sys_clock, device, &mut state.wait, run)
        } else {
            device
        };
        if at >= end {
            break;
        }
        #[cfg(feature = "jag-play-stats")]
        record_edge_stat(machine, at, video_at, state.due, device);
        if at == video_at || at == effect || machine.board.state.reset == Some(at) {
            video::advance(&mut machine.board, period, at, &mut machine.av.video);
        }
        let peripheral = at >= state.due;
        let serial_limit = at.saturating_add(u64::from(!peripheral));
        sound::advance(&mut machine.board, period, state.cursor, serial_limit);
        let reschedule = peripheral || (at == effect && machine.bus.peripheral_effect_at(at));
        let hints = EdgeHints {
            peripherals: peripheral,
            effect: at == effect,
            blitter_local: at == blitter_at,
            system_clock: system_clock_at(at, system, sys_clock, period),
        };
        let (next_wait, changed) =
            machine.step_with_peripherals::<X, (), true>(at, run, &mut (), hints, state.wait);
        state.wait = next_wait;
        if reschedule || changed {
            state.due = sound::deadline(machine, at + 1);
        }
        state.cursor = at + 1;
    }
    video::advance(&mut machine.board, period, end, &mut machine.av.video);
    sound::advance(&mut machine.board, period, state.cursor, end);
    if state.wait == CpuWait::Dormant {
        machine.cpu.skip_to(end);
    }
}

fn actor_budget<X: Exec>(
    machine: &mut JagMachine,
    start: u64,
    clock: u64,
    mut until: u64,
    wait: &mut CpuWait,
    run: &mut Execution<'_, X>,
) -> u64 {
    let hooks = run.exec.hooks();
    let board = &mut machine.board;
    let arbiter = &mut machine.bus;
    let period = arbiter.period;
    let spare = machine.play_spare.as_mut().expect("Play core storage");
    let decode = machine.play_decode.as_mut().expect("Play decode storage");
    let mut until_clock = until.div_ceil(period);
    for (variant, cache) in [Variant::Dsp, Variant::Gpu].into_iter().zip(decode) {
        let core = risc_core(board, variant);
        if core.can_skip_idle_clocks() || core.now() >= until_clock {
            continue;
        }
        if core.play_ready() {
            let _risc = enter_risc(hooks, core);
            core.align_play_clock(clock);
            let was = core.now();
            core::mem::swap(core, spare);
            let mut port = bus::Risc {
                run,
                board,
                bus: arbiter,
                at: start,
                variant,
                video: &mut machine.av.video,
                reschedule: false,
            };
            let stop = spare.play_run(until_clock, cache, &mut port);
            hooks.work(risc(variant), spare.now() - was);
            core::mem::swap(risc_core(board, variant), spare);
            #[cfg(feature = "jag-play-stats")]
            if let Some(stats) = &mut board.play_counters {
                stats.stops.count(stop);
            }
            #[cfg(not(feature = "jag-play-stats"))]
            let _ = stop;
        }
        let next_clock = core_clock(board, variant).max(clock);
        let next_edge = deadline(0, next_clock, period);
        if next_edge < until {
            until = next_edge;
            until_clock = next_clock;
        }
    }
    let at = main_time(machine, start, clock, *wait);
    if at < until {
        if machine.bus.cpu_in_flight() || machine.pending_ready_pc().is_some() {
            return at;
        }
        let inputs = Inputs {
            ipl: machine.board.state.ipl,
            ..Inputs::default()
        };
        let _main = enter(hooks, Stage::M68000, || true);
        let mut port = bus::Main::<_, X, true> {
            run,
            board: &mut machine.board,
            bus: &mut machine.bus,
            at,
            until,
            writes: 0,
            video: &mut machine.av.video,
            reschedule: false,
            hooks,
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

fn main_time(machine: &JagMachine, system: u64, sys_clock: u64, wait: CpuWait) -> u64 {
    if wait != CpuWait::Clock {
        return u64::MAX;
    }
    let period = machine.bus.period;
    let cpu_now = machine.cpu.now();
    let blitter_wait = if !machine.bus.state.boost && machine.board.blitter.held_rank().is_some() {
        machine.board.blitter.deadline().unwrap_or(system)
    } else {
        0
    };
    let at = system.max(cpu_now).max(blitter_wait);
    if at == system {
        if sys_clock & 1 == 0 {
            system
        } else {
            system.saturating_add(period)
        }
    } else {
        let cpu_period = 2 * period;
        at.div_ceil(cpu_period).saturating_mul(cpu_period)
    }
}

fn step_risc_core<X: Exec>(
    machine: &mut JagMachine,
    slot: usize,
    variant: Variant,
    at: u64,
    clock: u64,
    signals: &mut Signals,
    run: &mut Execution<'_, X>,
) -> (bool, bool) {
    let hooks = run.exec.hooks();
    let board = &mut machine.board;
    let arbiter = &mut machine.bus;
    let spare = machine.play_spare.as_mut().expect("Play core storage");
    let cache = &mut machine.play_decode.as_mut().expect("Play decode storage")[slot];
    let (cpu, busy) = match variant {
        Variant::Dsp => {
            let busy = board.jerry.take_host_busy();
            (&mut board.jerry.dsp, busy)
        }
        Variant::Gpu => (&mut board.gpu, core::mem::take(&mut board.gpu_host_busy)),
    };
    if cpu.now() > clock {
        return (false, false);
    }
    let _stage = enter_risc(hooks, cpu);
    if !cpu.play_ready() {
        hooks.work(risc(variant), 1);
        #[cfg(feature = "jag-play-stats")]
        if let Some(stats) = &mut board.play_counters {
            let count = match variant {
                Variant::Dsp => &mut stats.cpu.dsp_pipeline,
                Variant::Gpu => &mut stats.cpu.gpu_pipeline,
            };
            *count = count.saturating_add(1);
        }
        let reschedule = match variant {
            Variant::Dsp => {
                // The exact drain consumes the pending collision flag.
                if busy {
                    board.jerry.mark_host_busy();
                }
                board
                    .jerry
                    .tick::<(), true>(at, arbiter, &board.wave, &mut ())
            }
            Variant::Gpu => {
                board.gpu_host_busy = busy;
                board.tick_gpu::<(), true>(at, arbiter, signals, &mut ());
                false
            }
        };
        return (true, reschedule);
    }
    if !cpu.running() {
        return (true, false);
    }
    cpu.align_play_clock(clock);
    let was = cpu.now();
    core::mem::swap(cpu, spare);
    #[cfg(feature = "jag-play-stats")]
    if let Some(stats) = &mut board.play_counters {
        let count = match variant {
            Variant::Dsp => &mut stats.cpu.dsp_edge,
            Variant::Gpu => &mut stats.cpu.gpu_edge,
        };
        *count = count.saturating_add(1);
    }
    let mut port = bus::Risc {
        run,
        board,
        bus: arbiter,
        at,
        variant,
        video: &mut machine.av.video,
        reschedule: false,
    };
    spare.play_step_cached(cache, &mut port);
    hooks.work(risc(variant), spare.now() - was);
    let reschedule = port.reschedule;
    core::mem::swap(risc_core(board, variant), spare);
    (true, reschedule)
}

pub(super) fn risc_edge<X: Exec>(
    machine: &mut JagMachine,
    at: u64,
    clock: u64,
    signals: &mut Signals,
    run: &mut Execution<'_, X>,
) -> (bool, bool) {
    let mut reschedule = false;
    let mut settled = false;
    for (slot, variant) in [Variant::Dsp, Variant::Gpu].into_iter().enumerate() {
        let (due, core_reschedule) =
            step_risc_core(machine, slot, variant, at, clock, signals, run);
        reschedule |= core_reschedule;
        if due {
            if machine.board.gpu.take_cpu_irq() {
                signals.tom |= 1 << 1;
            }
            machine.board.settle(at, signals, &mut machine.bus);
            *signals = Signals::default();
            settled = true;
        }
    }
    (reschedule, settled)
}

pub(super) fn main_edge<X: Exec>(
    machine: &mut JagMachine,
    at: u64,
    clock: u64,
    wait: CpuWait,
    same_ipl: bool,
    run: &mut Execution<'_, X>,
) -> (CpuWait, bool) {
    let hooks = run.exec.hooks();
    debug_assert_eq!(
        clock & 1 == 0,
        at % machine.params.grid.m68000_period() == 0
    );
    if machine.cpu.now() > at
        || clock & 1 != 0
        || !machine.bus.state.boost && machine.board.blitter.held_rank().is_some()
    {
        return (CpuWait::Clock, false);
    }
    if wait == CpuWait::Dormant && same_ipl {
        let next = deadline(at, 1, machine.params.grid.m68000_period());
        if next != u64::MAX {
            machine.cpu.skip_to(next);
        }
        return (CpuWait::Dormant, false);
    }
    let inputs = Inputs {
        ipl: machine.board.state.ipl,
        ..Inputs::default()
    };
    let stage = enter(hooks, Stage::M68000, || true);
    let mut port = bus::Main::<_, X, false> {
        run,
        board: &mut machine.board,
        bus: &mut machine.bus,
        at,
        video: &mut machine.av.video,
        until: at.saturating_add(1),
        writes: 0,
        reschedule: false,
        hooks,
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
    drop(stage);
    machine
        .board
        .settle(at, &mut Signals::default(), &mut machine.bus);
    (machine.cpu_wait(at, stop), reschedule)
}

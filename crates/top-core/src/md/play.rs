// SPDX-License-Identifier: MPL-2.0
//! Closed MD windows. Declined cycles publish the generic driver's Posted seam.
//!
//! A CPU without a cycle of its own does not end a window. The Z80 can be
//! held in reset or be off its bus, and the 68000 can wait in STOP. A device
//! change or the host ends the wait, and both are fences of the window. The
//! 68000 ends a reset or a bus request with a write that leaves the window.
//! The other CPU then has one turn up to that fence. The driver owns the wake
//! and the clock of the sleeper.
//!
//! # Proved fast path for the native SVP board
//!
//! The DSP cannot drive CPU pins or touch CPU RAM. Between host effects
//! its only input here is the reservation seen by `Chips::clock_svp`.
//! A complete, unpatched 68000 ROM read has the storage effect described
//! in `scheduler`. Before replacing the reservation, clock the DSP through
//! the start tick with the previous owner, as in `Runtime::run_window` and
//! `Port::request_cycle`. The new grant blocks it through the refresh-adjusted
//! end, even on early retirement.
//!
//! Ordinary 68000 DRAM and mailbox transfers keep the generic port's
//! grant, reservation and pending effect. Like `Runtime::run_window`,
//! run the DSP strictly *before* that effect, then use the same
//! `Effect::at` and `Effect::apply` as `Runtime::change`. This orders a
//! status clear or a write before a tied DSP clock. These effects change
//! only the SVP, so the CPU inputs and device deadline remain valid.
//! A tie with DMA, reset or the exclusive cut leaves the effect to the
//! driver. Observation, stepping and `md-play-reference` disable the window.
#[cfg(any(test, feature = "calendar-verify", feature = "x32-bench"))]
use super::Responses;
#[cfg(test)]
use super::{CycleKind, Transaction};
#[path = "play/ahead.rs"]
pub(super) mod ahead;
#[path = "play/kernel.rs"]
mod kernel;
use crate::profile::{Hooks, Stage};

use super::{
    Access, BUSREQ, BoardState, Bus, CycleReq, DeviceResponses, Devices, Exec, Execution, Finish,
    IslandView, Limit, LocalDecode, MAIN, Master, Mode, NEVER, Port, Received, RecordPhase,
    RouteExt, Runtime, SOUND, Scheduling, Stop, TIMEBASE, effects, rank, settled_interrupt,
};
#[cfg(any(test, feature = "calendar-verify"))]
use super::{FloorAudit, master_id};
#[cfg(any(test, feature = "calendar-verify"))]
use crate::md::MdPass;
use ahead::{Ahead, Turn};

#[inline]
pub(super) fn admission_mutated(id: u8) -> bool {
    #[cfg(test)]
    {
        tests::ADMISSION.get() == id
    }
    #[cfg(not(test))]
    {
        let _ = id;
        false
    }
}

fn p2_mutated(id: u8) -> bool {
    #[cfg(test)]
    {
        tests::P2_MUTANT.get() == id
    }
    #[cfg(not(test))]
    {
        let _ = id;
        false
    }
}

#[inline]
fn lookahead_floor<const N: usize, const SLOT: usize>(
    board: &BoardState<N>,
    peer: u64,
    horizon: u64,
) -> u64 {
    if SLOT == 0 || horizon == 0 {
        return horizon;
    }
    let record = &board.state.transactions[0];
    let start = if record.phase() == RecordPhase::Posted {
        peer.max(record.req().request.edge)
    } else if record.phase() == RecordPhase::Idle {
        board
            .state
            .reservations
            .iter()
            .filter(|r| r.owner == Some(MAIN))
            .filter_map(|r| r.end)
            .fold(peer, u64::max)
    } else {
        peer.max(record.timing().end.unwrap())
    };
    horizon.min(start.saturating_add(effects::MAIN_CONTROL_LEAD))
}

fn window_horizon(target: u64, change: u64, host: u64, ack: u64, reset: u64, extra: &[u64]) -> u64 {
    extra
        .iter()
        .copied()
        .fold(target.min(change).min(host).min(ack).min(reset), u64::min)
}

/// The native slot has already checked the lanes and alignment. Keep
/// locked cycles, the halt latch and banked Z80 traffic on the driver.
fn svp_data_cycle(route: super::Route, req: &CycleReq) -> bool {
    route.target == super::Target::Svp
        && req.master == MAIN
        && matches!(
            req.kind,
            top_bus::CycleKind::Read | top_bus::CycleKind::Write
        )
        && matches!(route.address, 0x30_0000..=0x37_ffff | 0xa1_5000..=0xa1_5005)
}

pub(super) fn run<E: Devices<N>, X: Exec, const N: usize, const PBC: bool>(
    runtime: &mut Runtime<'_, '_, E, X, N, PBC>,
) -> bool {
    #[cfg(feature = "serial-measurement")]
    if X::MEASURE {
        return false;
    }
    #[cfg(feature = "x32-bench")]
    runtime
        .exec
        .structural(crate::structural::Record::Count("md.play.admissions", 1));
    if runtime.play_blocked_cpu().is_some() {
        return false;
    }
    let change = runtime.next_change();
    let admitted = runtime.play_admit_after_cpus(change);
    #[cfg(any(test, feature = "calendar-verify"))]
    assert_eq!(
        admitted,
        !runtime.play_rejections(change).iter().any(|&(_, bad)| bad)
    );
    if !admitted {
        return false;
    }
    // next_change includes CPU effects. Keep them dynamic: finish may clear
    // them during this window. A retained device deadline separates that
    // calendar from the CPU effects; without one, change is the conservative
    // fence, including the uncached device calendar (never default to NEVER).
    let device = runtime.device_deadline.unwrap_or(change);
    debug_assert!(device != NEVER || !E::HAS_CHANGES);
    let horizon = window_horizon(
        runtime.exec.target,
        device,
        runtime.island.board.state.host[0].at,
        runtime.island.board.state.ack_pending.at,
        runtime.scheduling.reset_deadline,
        &runtime.effect_deadlines[2..],
    );
    let interrupts = *runtime.extension.interrupts();
    let resets: [top_bus::AsyncIn; 2] =
        core::array::from_fn(|i| runtime.island.board.state.reset[i].async_input(&E::RECEIVERS[i]));
    let at = runtime.play_at();
    let busreq = runtime
        .island
        .board
        .state
        .busreq
        .sample(&TIMEBASE, &BUSREQ, at);
    let rom = runtime.extension.play_rom();
    if !kernel::accepts_records(runtime.island.board, rom.as_ref(), runtime.decode) {
        return false;
    }
    let facts = kernel::Facts::new(
        runtime.island.board,
        rom,
        runtime.decode,
        runtime
            .exec
            .target
            .min(runtime.island.board.state.host[0].at),
        at,
    );
    let mut context = Context {
        facts,
        board: runtime.island.board,
        extension: runtime.extension,
        exec: runtime.exec,
        scheduling: runtime.scheduling,
        settled: &mut runtime.settled,
        at: &mut runtime.at,
        effect_deadlines: &mut runtime.effect_deadlines,
        device_deadline: &mut runtime.device_deadline,
        decode: runtime.decode,
        active: runtime.active,
        horizon,
        cut: kernel::Cut {
            at,
            bound: at,
            peer: at,
        },
        start_peer: at,
        grant: false,
        leave: false,
        ahead: Ahead::default(),
    };
    let mut cpus = Cpus {
        main: runtime.island.main,
        sound: runtime.island.sound,
    };
    let mut inputs = Inputs::new(resets, &interrupts, busreq, at);
    if context.board.state.mode[0] == Mode::Dormant {
        Context::<E, X, N>::count(context.exec, "md.p2.main.stopped");
    }
    if context.board.state.mode[1] == Mode::Dormant && !context.board.state.awaiting_release[1] {
        Context::<E, X, N>::count(context.exec, "md.p2.sound.off_bus");
    }
    let (progress, left) = context.run(&mut cpus, &mut inputs);
    runtime.active = context.active;
    if let Some(i) = left {
        let active = runtime.active;
        runtime.refresh_source(i);
        if runtime.active != active {
            runtime.close_inactive();
        }
    }
    progress
}

/// The same M-side context can be lent by a future adapter window owner.
struct Cpus<'a> {
    main: &'a mut top_m68000::M68000,
    sound: &'a mut top_z80::Z80,
}
struct Inputs {
    main: top_m68000::Inputs,
    sound: top_z80::Z80Inputs,
}
impl Inputs {
    fn new(
        resets: [top_bus::AsyncIn; 2],
        interrupts: &[super::InterruptLine; 2],
        busreq: Received,
        at: u64,
    ) -> Self {
        Self {
            main: top_m68000::Inputs {
                reset: resets[0],
                ipl: settled_interrupt(interrupts, 0, at).unwrap(),
            },
            sound: top_z80::Z80Inputs {
                reset: resets[1],
                busreq,
                int: settled_interrupt(interrupts, 1, at).unwrap(),
                nmi: Received::default(),
            },
        }
    }
}
struct Context<'a, 'b, E, X: Exec, const N: usize> {
    facts: kernel::Facts,
    board: &'a mut BoardState<N>,
    extension: &'a mut E,
    exec: &'a mut Execution<'b, X>,
    scheduling: &'a mut Scheduling<N>,
    settled: &'a mut [u64; N],
    at: &'a mut u64,
    effect_deadlines: &'a mut [u64; N],
    device_deadline: &'a mut Option<u64>,
    decode: LocalDecode,
    active: u8,
    horizon: u64,
    cut: kernel::Cut,
    start_peer: u64,
    grant: bool,
    leave: bool,
    ahead: Ahead,
}
impl<E: Devices<N>, X: Exec, const N: usize> Context<'_, '_, E, X, N> {
    fn now(&self, cpus: &Cpus<'_>) -> [u64; 2] {
        [
            cpus.main.now().max(*self.at),
            cpus.sound.now().max(*self.at),
        ]
    }
    #[inline]
    fn sources(&self, now: [u64; 2]) -> [(u64, bool); 2] {
        core::array::from_fn(|i| {
            let record = &self.board.state.transactions[i];
            // Reset release and BUSREQ writes leave through the generic
            // port. The driver owns the dormant clock at the wake or cut.
            if self.board.state.mode[i] == Mode::Dormant {
                (NEVER, false)
            } else if self.board.state.mode[i] != Mode::Waiting {
                (now[i], false)
            } else if record.phase() == RecordPhase::Posted {
                let req = record.req();
                let route = self
                    .facts
                    .route(req)
                    .expect("only local posts stay in Play");
                (
                    super::earliest(self.board, req, route, now[i], E::RECEIVERS[i].clock),
                    true,
                )
            } else if record.phase() == RecordPhase::Effected {
                (now[i], false)
            } else {
                (NEVER, false)
            }
        })
    }
    #[cfg(any(test, feature = "calendar-verify"))]
    fn assert_sources(&mut self, cpus: &mut Cpus<'_>, sources: [(u64, bool); 2]) {
        let table = self.exec.table;
        let r = Runtime::<_, _, N> {
            island: IslandView {
                main: cpus.main,
                sound: cpus.sound,
                board: self.board,
            },
            scheduling: self.scheduling,
            extension: self.extension,
            exec: self.exec,
            table,
            at: *self.at,
            settled: *self.settled,
            device_deadline: *self.device_deadline,
            active: self.active,
            pending_resets: 0,
            decode: self.decode,
            effect_deadlines: *self.effect_deadlines,
        };
        assert_eq!(
            sources,
            [r.source(0), r.source(1)],
            "Play source/discovery order"
        );
        for i in 0..2 {
            assert_eq!(
                r.effect_deadlines[i],
                r.island.board.state.transactions[i]
                    .pending_effect()
                    .unwrap_or(NEVER),
                "Play effect deadline {i}"
            );
        }
    }
    /// Only the 68000 can retain a device grant on an SVP board. Any
    /// simultaneous Z80 effect is local to sound RAM.
    fn prepare_svp_effect(&mut self, edge: u64) -> bool {
        let record = &self.board.state.transactions[0];
        if self.effect_deadlines[0] != edge
            || !svp_data_cycle(self.board.state.route(0), record.req())
        {
            return false;
        }
        // A tied DSP clock must still see the host effect below.
        self.extension.advance_private(
            self.exec.exec.hooks(),
            super::DeviceView::from_board(self.board),
            edge,
        );
        #[cfg(test)]
        tests::svp_effect(record.req(), record.timing());
        true
    }

    /// Both samples are taken before either change. These are the generic
    /// effect functions. Local effects cannot drive a line, alter a map or
    /// invalidate the retained device calendar.
    fn local_effects(&mut self, edge: u64) -> bool {
        let storage = (0..2)
            .filter(|&i| self.effect_deadlines[i] == edge)
            .all(|i| {
                self.facts.route(self.board.state.transactions[i].req())
                    == Some(self.board.state.route(i))
            });
        if !(storage || self.board.svp && self.prepare_svp_effect(edge)) {
            return false;
        }
        if p2_mutated(1) {
            for deadline in &mut self.effect_deadlines[..2] {
                if *deadline == edge {
                    *deadline = NEVER;
                }
            }
            return true;
        }
        let _scope = self.exec.exec.hooks().scope(Stage::Scheduler);
        let mut responses = DeviceResponses::<_, N, false>(&mut *self.extension);
        let effects: [Option<super::Effect>; 2] = core::array::from_fn(|i| {
            super::Effect::at(self.board, &mut responses, self.exec, i, edge)
        });
        for i in if self.board.config.reverse_priority {
            [1, 0]
        } else {
            [0, 1]
        } {
            if let Some(effect) = effects[i] {
                effect.apply(self.board, &mut responses, self.exec, edge);
                self.effect_deadlines[i] = NEVER;
                Self::count(self.exec, "md.p2.local_effects");
            }
        }
        true
    }
    /// Device effects retain the generic ordered change pass. Recheck all
    /// non-record guards and refresh the device fence and input snapshots.
    fn device_effects(&mut self, cpus: &mut Cpus<'_>, inputs: &mut Inputs, edge: u64) -> bool {
        if p2_mutated(2) {
            for deadline in &mut self.effect_deadlines[..2] {
                if *deadline == edge {
                    *deadline = NEVER;
                }
            }
            return true;
        }
        let table = self.exec.table;
        let mut r = Runtime::<_, _, N> {
            island: IslandView {
                main: cpus.main,
                sound: cpus.sound,
                board: self.board,
            },
            scheduling: self.scheduling,
            extension: self.extension,
            exec: self.exec,
            table,
            at: edge,
            settled: *self.settled,
            device_deadline: *self.device_deadline,
            active: self.active,
            pending_resets: 0,
            decode: self.decode,
            effect_deadlines: *self.effect_deadlines,
        };
        r.change(edge, None);
        Self::count(r.exec, "md.p2.device_effects");
        r.exec.target = r.exec.target.min(r.extension.window_end());
        if r.extension.stopped() {
            // Match the driver's cut when a device stops inside a window.
            r.exec.target = edge;
        }
        let change = r.next_change();
        let admitted = !r.extension.stopped() && r.play_admit_after_cpus(change);
        self.active = r.active;
        *self.at = r.at;
        *self.settled = r.settled;
        *self.effect_deadlines = r.effect_deadlines;
        *self.device_deadline = r.device_deadline;
        self.horizon = window_horizon(
            r.exec.target,
            r.device_deadline.unwrap_or(change),
            r.island.board.state.host[0].at,
            r.island.board.state.ack_pending.at,
            r.scheduling.reset_deadline,
            &r.effect_deadlines[2..],
        );
        if admitted {
            let at = r.play_at();
            let lines = r.extension.interrupts();
            if let (Some(main), Some(sound)) = (
                settled_interrupt(lines, 0, at),
                settled_interrupt(lines, 1, at),
            ) {
                inputs.main.ipl = main;
                inputs.sound.int = sound;
                Self::count(r.exec, "md.p2.device_continue");
                return true;
            }
        }
        false
    }
    /// The bound of generic lookahead in this turn. A repeated Z80 cycle
    /// must not read the 68000 record: it can already be a later one.
    fn lookahead(&self) -> u64 {
        if self.ahead.turn == Turn::Replay {
            0
        } else {
            self.exec.target.min(self.board.state.host[0].at)
        }
    }
    fn ahead_parts(&mut self) -> (&mut Ahead, ahead::Parts<'_, N>, &mut ahead::Reach) {
        let slot = usize::from(SOUND);
        (
            &mut self.ahead,
            ahead::Parts {
                board: &mut *self.board,
                undo: &mut self.facts.undo,
                settled: &mut self.settled[slot],
                effect: &mut self.effect_deadlines[slot],
                last_commit: &mut self.exec.last_commit[slot],
                irq_at: &mut self.exec.irq_at[slot],
                boundaries: &mut self.exec.boundaries[slot * 2..slot * 2 + 2],
            },
            &mut self.scheduling.sound_reach,
        )
    }
    /// The edge to which private Z80 cycles can go first, if that is worth a
    /// saved state. Its own pending effect is no fence: a private write
    /// completes in the kernel.
    #[inline]
    fn sound_reach(&mut self, sources: [(u64, bool); 2]) -> Option<u64> {
        let (at, posted) = sources[1];
        if posted
            || self.ahead.paused
            || self.board.svp
            || self.board.state.mode[1] != Mode::Running
        {
            return None;
        }
        let fence = self.horizon.min(self.effect_deadlines[0]);
        let reach = fence.min(at.saturating_add(self.scheduling.sound_reach.ticks()));
        let near = sources[0].0.max(at).saturating_add(ahead::WORTH);
        if reach <= near {
            return None;
        }
        let record = &self.board.state.transactions[1];
        let private =
            record.phase() == RecordPhase::Idle || self.facts.route(record.req()).is_some();
        (private && self.scheduling.sound_reach.take_chance()).then_some(reach)
    }
    /// Return the Z80 to the 68000's side of `edge`. Every cycle it has
    /// started must be before it.
    #[inline(never)]
    fn return_sound(
        &mut self,
        cpus: &mut Cpus<'_>,
        main: top_m68000::Inputs,
        now: &mut [u64; 2],
        edge: u64,
    ) {
        let Some(reach) = self.ahead.reach() else {
            return;
        };
        if edge >= reach.min(cpus.sound.now()) {
            self.keep_sound();
            return;
        }
        Self::count(self.exec, "md.p2.sound.returns");
        let (ahead, mut parts, reach) = self.ahead_parts();
        let Some((from, sound)) = ahead.restore(&mut parts, cpus, reach) else {
            return;
        };
        now[1] = from;
        if edge > from {
            self.ahead.turn = Turn::Replay;
            let lookahead = core::mem::take(&mut self.facts.lookahead);
            let leave = self.leave;
            let inputs = Inputs { main, sound };
            self.slice::<1>(cpus, &inputs, now, edge, [(NEVER, false), (from, false)]);
            self.leave = leave;
            self.facts.lookahead = lookahead;
            self.ahead.turn = Turn::Ordered;
        }
    }
    #[inline]
    fn keep_sound(&mut self) {
        self.ahead
            .keep(&mut self.facts.undo, &mut self.scheduling.sound_reach);
    }
    /// The last edge at which the 68000 used something outside the window's
    /// private stores, when its turn ends the window. The Z80 comes first
    /// before a waiting request, and on the same edge before a granted one.
    fn leaving_edge(&self, cpus: &Cpus<'_>) -> u64 {
        let record = &self.board.state.transactions[0];
        match record.phase() {
            RecordPhase::Posted => record.req().request.edge.max(self.cut.at),
            RecordPhase::Granted | RecordPhase::Effected => record.timing().grant + 1,
            RecordPhase::Idle => cpus.main.now().max(self.cut.at),
        }
    }
    /// The 68000 ends the window: the Z80 may be past the edge of its turn.
    #[inline]
    fn leave_sound(&mut self, cpus: &mut Cpus<'_>, main: top_m68000::Inputs, now: &mut [u64; 2]) {
        if self.ahead.live() {
            let edge = self.leaving_edge(cpus);
            self.return_sound(cpus, main, now, edge);
        }
    }
    /// The Z80 goes ahead to the fence, or to the 68000 when that is near.
    #[inline]
    fn sound_turn(
        &mut self,
        cpus: &mut Cpus<'_>,
        inputs: &Inputs,
        now: &mut [u64; 2],
        bound: u64,
        sources: [(u64, bool); 2],
    ) -> Stop {
        let Some(reach) = self.sound_reach(sources) else {
            self.ahead.paused = false;
            return self.slice::<1>(cpus, inputs, now, bound, sources);
        };
        Self::count(self.exec, "md.p2.sound.ahead");
        let (ahead, mut parts, _) = self.ahead_parts();
        ahead.save(&mut parts, cpus, inputs.sound, now[1], reach);
        self.ahead.turn = Turn::Ahead;
        let sources = [(NEVER, false), sources[1]];
        let stop = self.slice::<1>(cpus, inputs, now, reach, sources);
        self.ahead.turn = Turn::Ordered;
        stop
    }
    #[cfg(feature = "x32-bench")]
    fn count_fence(&mut self, horizon: u64) {
        if self.horizon < self.exec.target
            && self.horizon < self.effect_deadlines[0].min(self.effect_deadlines[1])
            && self.horizon < self.device_deadline.unwrap_or(NEVER)
        {
            self.exec.structural(crate::structural::Record::Count(
                "md.p2.leave.retained_cpu_horizon",
                1,
            ));
        }
        self.exec.structural(crate::structural::Record::Count(
            if horizon == self.exec.target {
                "md.play.leave.target"
            } else if self.effect_deadlines[..2].contains(&horizon) {
                "md.play.leave.effect"
            } else {
                "md.play.leave.change"
            },
            1,
        ));
    }
    /// A 68000 access to these ports cannot reach the Z80 or its bus. It can
    /// still move a fence, so the caller compares them afterwards.
    fn effect_spares_sound(&self, edge: u64) -> bool {
        self.effect_deadlines[0] == edge
            && self.effect_deadlines[1] != edge
            && matches!(
                self.board.state.route(0).target,
                super::Target::VdpData
                    | super::Target::VdpStatus
                    | super::Target::VdpCounter
                    | super::Target::Io
                    | super::Target::Version
            )
    }
    /// A device change, also under a Z80 that is ahead.
    fn ordered_effects(
        &mut self,
        cpus: &mut Cpus<'_>,
        inputs: &mut Inputs,
        now: &mut [u64; 2],
        edge: u64,
    ) -> bool {
        if !self.ahead.live() || !self.effect_spares_sound(edge) {
            self.return_sound(cpus, inputs.main, now, edge);
            return self.device_effects(cpus, inputs, edge);
        }
        let before = (inputs.main, inputs.sound);
        let admitted = self.device_effects(cpus, inputs, edge);
        if !admitted
            || inputs.sound != before.1
            || self.ahead.reach().is_some_and(|reach| self.horizon < reach)
        {
            self.return_sound(cpus, before.0, now, edge);
        }
        admitted
    }
    fn run(&mut self, cpus: &mut Cpus<'_>, inputs: &mut Inputs) -> (bool, Option<usize>) {
        let mut progress = false;
        let mut now = self.now(cpus);
        let priority = [
            rank(MAIN, self.board.config.reverse_priority),
            rank(SOUND, self.board.config.reverse_priority),
        ];
        loop {
            let sources = self.sources(now);
            #[cfg(any(test, feature = "calendar-verify"))]
            self.assert_sources(cpus, sources);
            if self.ahead.live() && sources[0].0 >= sources[1].0 {
                self.keep_sound();
            }
            let i = usize::from((sources[1], priority[1]) < (sources[0], priority[0]));
            #[cfg(test)]
            let i = tests::mutated_tie(sources, i);
            let at = sources[i].0;
            let horizon = self
                .horizon
                .min(self.effect_deadlines[0])
                .min(self.effect_deadlines[1]);
            #[cfg(test)]
            let horizon = tests::mutated_horizon(
                self.horizon,
                [self.effect_deadlines[0], self.effect_deadlines[1]],
                horizon,
            );
            let reached = at >= horizon;
            #[cfg(test)]
            let reached = tests::mutated_edge(at, horizon, reached);
            if reached {
                if horizon < self.horizon {
                    *self.at = horizon;
                    progress = true;
                    if self.local_effects(horizon)
                        || self.ordered_effects(cpus, inputs, &mut now, horizon)
                    {
                        now = self.now(cpus);
                        continue;
                    }
                    return (progress, None);
                }
                #[cfg(feature = "x32-bench")]
                self.count_fence(horizon);
                return (progress, None);
            }
            let bound = if sources[i].1 || sources[i ^ 1].0 <= at {
                at.saturating_add(1)
            } else {
                sources[i ^ 1].0
            }
            .min(horizon);
            *self.at = at;
            now = now.map(|position| position.max(at));
            let stop = if i == 0 {
                self.slice::<0>(cpus, inputs, &mut now, bound, sources)
            } else {
                self.sound_turn(cpus, inputs, &mut now, bound, sources)
            };
            progress = true;
            if self.leave {
                self.leave_sound(cpus, inputs.main, &mut now);
                return (progress, Some(i));
            }
            let record = &self.board.state.transactions[i];
            let retained = stop == Stop::Blocked
                && match record.phase() {
                    RecordPhase::Posted => self.facts.route(record.req()).is_some(),
                    RecordPhase::Granted | RecordPhase::Effected => true,
                    RecordPhase::Idle => false,
                };
            let left = stop != Stop::Bound && !retained;
            #[cfg(test)]
            let left = tests::mutated_stop(stop, left);
            if left {
                #[cfg(feature = "x32-bench")]
                self.exec.structural(crate::structural::Record::Count(
                    if stop == Stop::Dormant {
                        "md.play.leave.dormant"
                    } else {
                        "md.play.leave.blocked"
                    },
                    1,
                ));
                self.leave_sound(cpus, inputs.main, &mut now);
                return (progress, Some(i));
            }
        }
    }
    #[cfg(any(test, feature = "calendar-verify"))]
    fn lookahead_horizon<const SLOT: usize>(&self, now: [u64; 2]) -> u64 {
        lookahead_floor::<N, SLOT>(self.board, now[SLOT ^ 1], self.lookahead())
    }
    #[cfg(any(test, feature = "calendar-verify"))]
    fn assert_horizon<const SLOT: usize>(&mut self, cpus: &mut Cpus<'_>, horizon: u64) {
        {
            let table = self.exec.table;
            let reference = Runtime::<_, _, N> {
                island: IslandView {
                    main: cpus.main,
                    sound: cpus.sound,
                    board: self.board,
                },
                scheduling: self.scheduling,
                extension: self.extension,
                exec: self.exec,
                table,
                at: *self.at,
                settled: *self.settled,
                device_deadline: *self.device_deadline,
                active: self.active,
                pending_resets: 0,
                decode: self.decode,
                effect_deadlines: *self.effect_deadlines,
            };
            let floor = reference.effect_horizon(SLOT, self.horizon);
            if reference.island.board.state.mode[SLOT ^ 1] == Mode::Dormant {
                // The driver also counts the sleep up to the next device
                // change. The window does not need that: its bound is there.
                assert!(horizon <= floor, "play lookahead floor of a sleeper");
            } else {
                assert_eq!(horizon, floor, "play lookahead floor");
            }
        }
    }
    #[inline]
    fn slice<const SLOT: usize>(
        &mut self,
        cpus: &mut Cpus<'_>,
        inputs: &Inputs,
        now: &mut [u64; 2],
        bound: u64,
        sources: [(u64, bool); 2],
    ) -> Stop {
        #[cfg(test)]
        tests::hit(SLOT);
        #[cfg(any(test, feature = "calendar-verify"))]
        {
            let horizon = self.lookahead_horizon::<SLOT>(*now);
            if self.ahead.turn != Turn::Replay {
                self.assert_horizon::<SLOT>(cpus, horizon);
            }
            self.facts.effect_horizon = horizon;
        }
        self.cut = kernel::Cut {
            at: now[SLOT],
            bound,
            peer: now[SLOT ^ 1],
        };
        self.start_peer = sources[SLOT ^ 1].0;
        self.grant = sources[SLOT].1;
        self.leave = false;
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL {
            for name in [
                "md.play.entries",
                "md.p1.cpu_entries",
                "md.p1.closed_entries",
                "md.useful_master_entries",
            ] {
                self.exec
                    .structural(crate::structural::Record::Count(name, 1));
            }
        }
        let limit = Limit {
            until: bound,
            steps: u32::MAX,
        };
        let scope =
            self.exec
                .exec
                .hooks()
                .scope(if SLOT == 0 { Stage::M68000 } else { Stage::Z80 });
        let mut port = PlayPort::<E, X, N, SLOT> { context: self };
        let stop = if SLOT == 0 {
            cpus.main.run(&mut port, &inputs.main, limit)
        } else {
            cpus.sound.run(&mut port, &inputs.sound, limit)
        };
        drop(scope);
        let end = if SLOT == 0 {
            cpus.main.now()
        } else {
            cpus.sound.now()
        };
        now[SLOT] = end.max(*self.at);
        if SLOT == 1 && self.ahead.turn == Turn::Ahead {
            // HALT repeats its sample in the ordered turn, like a request.
            self.ahead.paused |= stop == Stop::Dormant;
            if self.ahead.paused {
                self.settled[1] = self.settled[1].max(end.min(self.cut.bound));
                self.board.state.mode[1] = Mode::Running;
                return Stop::Bound;
            }
        }
        if stop != Stop::Bound || end >= self.cut.bound {
            self.settled[SLOT] = self.cut.bound;
        }
        self.board.state.mode[SLOT] = match stop {
            Stop::Bound => Mode::Running,
            Stop::Blocked => Mode::Waiting,
            Stop::Dormant => Mode::Dormant,
        };
        if SLOT == 1 && self.board.bank_stolen != 0 {
            let clocks = core::mem::take(&mut self.board.bank_stolen);
            super::apply_bank_budget(self.board, cpus.main, clocks);
            now[0] = cpus.main.now().max(*self.at);
        }
        stop
    }
}

/// The reference owns only a board copy. Cold device effects belong to the
/// generic driver after a decline; never apply them to the live extension while
/// computing the reference board delta. Eligible inline samples are immutable.
#[cfg(any(test, feature = "calendar-verify"))]
struct OracleResponses<'a, E, const N: usize>(&'a mut E);
#[cfg(any(test, feature = "calendar-verify"))]
impl<E: Devices<N>, const N: usize> crate::MdExt for OracleResponses<'_, E, N> {}
#[cfg(any(test, feature = "calendar-verify"))]
impl<E: Devices<N>, const N: usize> super::PortResponses<N> for OracleResponses<'_, E, N> {}
#[cfg(any(test, feature = "calendar-verify"))]
impl<E: Devices<N>, const N: usize> Responses for OracleResponses<'_, E, N> {
    const CPU_CLOCKS: [top_time::ClockDef; 2] = [E::RECEIVERS[0].clock, E::RECEIVERS[1].clock];
    fn route(&self, r: super::Route, q: &CycleReq) -> super::Route {
        self.0.route(r, q)
    }
    fn linear_rom(&self, route: super::Route) -> Option<top_cart::LinearRom<'_>> {
        self.0.linear_rom(route)
    }
    fn inline_cart(&self, r: super::Route, q: &CycleReq) -> bool {
        self.0.inline_cart(r, q)
    }
    fn fifo_wait(&self, r: super::Route, q: &CycleReq) -> bool {
        self.0.fifo_wait(r, q)
    }
    fn selects_cartridge_save(&self, a: u32, q: &CycleReq) -> bool {
        self.0.selects_cartridge_save(a, q)
    }
    fn response(
        &self,
        r: super::Route,
        q: &CycleReq,
        g: u64,
    ) -> Option<(top_bus::Timing, u32, Option<u64>)> {
        self.0.response(r, q, g)
    }
    fn sample(
        &mut self,
        h: impl crate::profile::Hooks,
        r: super::Route,
        q: &CycleReq,
        at: u64,
    ) -> Option<(u16, u16)> {
        assert!(!E::LIVE_CROSSINGS);
        match r.target {
            super::Target::Cartridge | super::Target::Svp => self.0.sample(h, r, q, at),
            super::Target::SoundFloat | super::Target::Float => None,
            _ => panic!("new cold inline device sample needs an extension fork"),
        }
    }
}

/// A typed borrow of the one port built for the window. No per-slice port copy.
struct PlayPort<'p, 'a, 'b, E: Devices<N>, X: Exec, const N: usize, const SLOT: usize> {
    context: &'p mut Context<'a, 'b, E, X, N>,
}
impl<E: Devices<N>, X: Exec, const N: usize> Context<'_, '_, E, X, N> {
    fn generic<const SLOT: usize, R>(
        &mut self,
        f: impl FnOnce(&mut Port<'_, '_, DeviceResponses<'_, E, N, false>, X, N, SLOT>) -> R,
    ) -> R {
        let mut sources = [(NEVER, false); N];
        sources[SLOT] = (self.cut.at, false);
        sources[SLOT ^ 1] = (self.start_peer, false);
        let horizon = lookahead_floor::<N, SLOT>(self.board, self.cut.peer, self.lookahead());
        let mut port = Port {
            board: self.board,
            extension: DeviceResponses::<_, N, false>(self.extension),
            exec: self.exec,
            i: SLOT,
            bound: self.cut.bound,
            horizon,
            foreign: E::FOREIGN_STORAGE,
            device_deadline: self.device_deadline,
            effect_deadline: &mut self.effect_deadlines[SLOT],
            at: self.cut.at,
            grant: self.grant,
            sources: &sources,
            decode: self.decode,
            active: self.active,
            clock: E::RECEIVERS[SLOT].clock,
            refusal: None,
            floor_audit: &mut self.scheduling.floor_audit,
        };
        let result = f(&mut port);
        self.cut.bound = port.bound;
        result
    }
    fn count(exec: &Execution<'_, X>, name: &'static str) {
        let _ = (exec, name);
        #[cfg(test)]
        {
            tests::hit(match name {
                "md.play.direct" => 2,
                "md.play.carried" => 3,
                "md.play.finish" => 4,
                "md.play.leave.nonlocal" => 5,
                _ => 6,
            });
            tests::p2_hit(name);
        }
        #[cfg(feature = "x32-bench")]
        exec.structural(crate::structural::Record::Count(name, 1));
    }
    #[cfg(any(test, feature = "calendar-verify"))]
    fn oracle_call<const SLOT: usize>(
        &mut self,
        req: Option<&CycleReq>,
        seq: u32,
    ) -> (
        Option<Access>,
        Option<Finish>,
        BoardState<N>,
        u64,
        Option<u64>,
    ) {
        self.generic::<SLOT, _>(|original| {
            assert_eq!(original.foreign, E::FOREIGN_STORAGE);
            let mut board = original.board.oracle_copy(&E::RECEIVERS);
            let mut effect_deadline = *original.effect_deadline;
            let mut device_deadline = *original.device_deadline;
            let mut audit = FloorAudit::new();
            let mut play = crate::Play;
            let mut exec = Execution::new(&mut play, original.exec.target, original.exec.table);
            let bound = original.bound;
            let (access, finish) = {
                let mut reference = Port::<_, _, N, SLOT> {
                    board: &mut board,
                    extension: OracleResponses::<_, N>(&mut *original.extension.0),
                    exec: &mut exec,
                    i: SLOT,
                    bound,
                    horizon: original.horizon,
                    foreign: E::FOREIGN_STORAGE,
                    device_deadline: &mut device_deadline,
                    effect_deadline: &mut effect_deadline,
                    at: original.at,
                    grant: original.grant,
                    sources: original.sources,
                    decode: original.decode,
                    active: original.active,
                    clock: original.clock,
                    refusal: None,
                    floor_audit: &mut audit,
                };
                if let Some(req) = req {
                    (Some(reference.request_cycle(req)), None)
                } else {
                    (None, Some(reference.finish_cycle(master_id(SLOT), seq)))
                }
            };
            (access, finish, board, effect_deadline, device_deadline)
        })
    }

    #[cfg(any(test, feature = "calendar-verify"))]
    fn assert_delta<const SLOT: usize>(
        &self,
        board: &BoardState<N>,
        effect: u64,
        device: Option<u64>,
    ) {
        Self::assert_boards(self.board, board);
        assert_eq!(self.effect_deadlines[SLOT], effect);
        assert_eq!(*self.device_deadline, device);
    }
    #[cfg(any(test, feature = "calendar-verify"))]
    fn assert_boards(a: &BoardState<N>, board: &BoardState<N>) {
        assert_eq!(a.work.bytes(), board.work.bytes(), "play work RAM delta");
        assert_eq!(a.sound.bytes(), board.sound.bytes(), "play sound RAM delta");
        assert_eq!(
            top_state::scalar_hash([0; 4], *b"ORCL", &a.state),
            top_state::scalar_hash([0; 4], *b"ORCL", &board.state),
            "play board scalar delta"
        );
        assert_eq!(a.bank_stolen, board.bank_stolen);
        assert_eq!(a.schedule_dirty, board.schedule_dirty);
        for (a, b) in a.grant_classes.iter().zip(board.grant_classes) {
            assert_eq!(
                a.map(|c| (
                    c.covered,
                    c.entry.object,
                    c.entry.class as u8,
                    c.entry.residue
                )),
                b.map(|c| (
                    c.covered,
                    c.entry.object,
                    c.entry.class as u8,
                    c.entry.residue
                ))
            );
        }
    }

    /// Complete a certified device grant or decline at the Posted seam.
    fn closed_cycle<const SLOT: usize>(&mut self, req: &CycleReq) -> Option<Access> {
        if self.board.state.transactions[SLOT].phase() != RecordPhase::Idle {
            return None;
        }
        let at = req.request.edge.max(self.cut.at);
        if self.start_peer <= at {
            return None;
        }
        let route = self
            .extension
            .route(self.board.route_profile(req, false), req);
        if self.board.svp {
            if SLOT != 0 || !svp_data_cycle(route, req) || at >= self.cut.bound {
                return None;
            }
            // The generic port synchronizes later grants in this slice.
            // At entry it relies on the driver having done so already.
            if at == self.cut.at {
                self.extension.advance_private(
                    self.exec.exec.hooks(),
                    super::DeviceView::from_board(self.board),
                    at + 1,
                );
            }
            let result = self.generic::<SLOT, _>(|port| port.request_cycle(req));
            self.leave |= matches!(result, Access::Granted(t) if t.effect.is_none());
            return Some(result);
        }
        // A prefetch past the last backed word of a linear ROM needs the
        // generic port's open-bus handling. With the Z80 parked there is
        // no peer to arbitrate with. Avoid posting and re-entering the
        // scheduler on every branch, but leave any unfinished beat to it.
        if SLOT == 0
            && !E::LIVE_CROSSINGS
            && self.active & (1 << SOUND) == 0
            && req.kind == top_bus::CycleKind::Fetch
            && route.target == super::Target::Cartridge
            && self.decode.route(req, self.board.internal_boot()) == Some(route)
        {
            let result = self.generic::<SLOT, _>(|port| port.request_cycle(req));
            self.leave |= !matches!(result, Access::Done(_));
            return Some(result);
        }
        let peer_record = &self.board.state.transactions[SLOT ^ 1];
        let peer_local = peer_record.phase() == RecordPhase::Idle
            || self.facts.route(peer_record.req()).is_some();
        let bank_idle = !(req.master == SOUND && route.uses(super::Resource::Main))
            || self.board.state.transactions[0].phase() == RecordPhase::Idle;
        if peer_local
            && bank_idle
            && (p2_mutated(3) || self.extension.play_closed_cycle(route, req))
        {
            let result = self.generic::<SLOT, _>(|port| port.request_cycle(req));
            if let Access::Granted(timing) = result {
                self.leave |= timing.effect.is_none()
                    || timing.end.is_none()
                    || self.device_deadline.is_none();
                Self::count(self.exec, "md.p2.device_grants");
                Self::count(
                    self.exec,
                    match route.target {
                        super::Target::Cartridge => "md.p2.device.bank",
                        super::Target::Ym if req.kind.is_write() => "md.p2.device.ym_write",
                        super::Target::Ym => "md.p2.device.ym_read",
                        super::Target::VdpData => "md.p2.device.vdp_data",
                        super::Target::VdpStatus if req.kind.is_write() => {
                            "md.p2.device.vdp_control"
                        }
                        super::Target::VdpStatus => "md.p2.device.vdp_status",
                        super::Target::VdpCounter => "md.p2.device.hv",
                        _ => "md.p2.device.pad",
                    },
                );
            }
            return Some(result);
        }
        None
    }

    #[inline]
    fn kernel_cycle<const SLOT: usize>(
        &mut self,
        req: &CycleReq,
        route: Option<super::Route>,
        discovered: bool,
    ) -> Access {
        let result = self.facts.cycle::<E, N, SLOT>(
            self.board,
            req,
            route,
            self.cut,
            (!discovered).then_some(self.start_peer),
            |board, at| {
                self.extension.advance_private(
                    self.exec.exec.hooks(),
                    super::DeviceView::from_board(board),
                    at.saturating_add(1),
                );
            },
        );
        if let Access::Granted(timing) = result {
            self.effect_deadlines[SLOT] = timing.effect.unwrap_or(NEVER);
        }
        result
    }

    #[inline]
    fn cycle_impl<const SLOT: usize>(&mut self, req: &CycleReq) -> Access {
        let cut = self.cut;
        if p2_mutated(0) && self.start_peer == req.request.edge.max(self.cut.at) {
            self.grant = true;
        }
        // A Posted local start is granted only after the peer's same-edge
        // discovery, exactly as ADR-0002 §4.4. The kernel consumes that
        // certificate; it never grants an undiscovered tie early (J3).
        let discovered = core::mem::take(&mut self.grant);
        if discovered {
            Self::count(self.exec, "md.p2.discovered_grants");
        }
        self.facts.declined = 0;
        let route = self.facts.route(req);
        if E::HAS_CD_WORD_RAM
            && SLOT == 0
            && route.is_none()
            && let Some(done) = self.facts.word_ram_cycle(
                self.board,
                self.extension,
                req,
                cut,
                (!discovered).then_some(self.start_peer),
            )
        {
            Self::count(self.exec, "md.play.direct");
            Self::count(self.exec, "md.play.completed");
            return done;
        }
        let closed = if route.is_none() {
            self.closed_cycle::<SLOT>(req)
        } else {
            None
        };
        let result = closed.unwrap_or_else(|| {
            // The generic port owns the census for certified device attempts.
            // Count here only when this call is going through the kernel.
            #[cfg(feature = "x32-bench")]
            if X::STRUCTURAL {
                let local = self.facts.route(req);
                self.generic::<SLOT, _>(|port| {
                    let route = local.unwrap_or_else(|| {
                        port.extension
                            .route(port.board.route_profile(req, false), req)
                    });
                    port.census_request(
                        req,
                        route,
                        local,
                        port.board.state.transactions[SLOT].phase(),
                    );
                });
            }
            self.kernel_cycle::<SLOT>(req, route, discovered)
        });
        #[cfg(feature = "x32-bench")]
        if X::STRUCTURAL && result == Access::Posted && self.facts.declined == 1 {
            let at = req.request.edge.max(cut.at);
            for (name, yes) in [
                ("md.p2.start.peer_equal", self.start_peer == at),
                ("md.p2.start.peer_before", self.start_peer < at),
                ("md.p2.start.bound", at >= cut.bound),
                (
                    "md.p2.start.grid",
                    super::align_clock(E::RECEIVERS[SLOT].clock, at) != at,
                ),
                (
                    "md.p2.start.reservation",
                    self.board.state.reservations[SLOT]
                        .end
                        .is_none_or(|end| end > at),
                ),
            ] {
                if yes {
                    Self::count(self.exec, name);
                }
            }
        }
        match result {
            Access::Done(_) => {
                Self::count(self.exec, "md.play.direct");
                Self::count(self.exec, "md.play.completed");
            }
            Access::Granted(_) => Self::count(self.exec, "md.play.carried"),
            Access::Posted => Self::count(
                self.exec,
                match self.facts.declined {
                    1 => "md.play.leave.start",
                    2 => "md.play.leave.timing",
                    _ => "md.play.leave.nonlocal",
                },
            ),
        }
        result
    }
}
impl<E: Devices<N>, X: Exec, const N: usize> Context<'_, '_, E, X, N> {
    #[inline]
    fn cycle<const SLOT: usize>(&mut self, req: &CycleReq) -> Access {
        let hooks = self.exec.exec.hooks();
        let _scope = hooks.scope(Stage::Scheduler);
        hooks.work(Stage::Scheduler, 1);
        if SLOT == 1 && self.ahead.turn == Turn::Ahead {
            let route = self.facts.route(req);
            if route.is_none() || self.facts.undo.full() {
                // Not published: the ordered turn repeats the request.
                self.ahead.paused = true;
                return Access::Posted;
            }
            #[cfg(not(any(test, feature = "calendar-verify", feature = "x32-bench")))]
            return self.kernel_cycle::<SLOT>(req, route, false);
        }
        #[cfg(any(test, feature = "calendar-verify"))]
        let oracle_state = (!E::HAS_CD_WORD_RAM).then(|| {
            let prefix = (
                self.board.state,
                top_state::xxh64(0, self.board.work.bytes()),
                top_state::xxh64(0, self.board.sound.bytes()),
                self.effect_deadlines[SLOT],
                *self.device_deadline,
                self.board.bank_stolen,
                self.board.schedule_dirty,
                self.board.grant_classes,
            );
            let oracle = self.oracle_call::<SLOT>(Some(req), req.seq);
            (prefix, oracle)
        });
        let answer = self.cycle_impl::<SLOT>(req);
        #[cfg(any(test, feature = "calendar-verify"))]
        if let Some((prefix, mut oracle)) = oracle_state {
            if answer == Access::Posted {
                let mut posted = prefix.0;
                posted.transactions[SLOT] = top_bus::Transaction::posted(*req);
                assert_eq!(
                    top_state::scalar_hash([0; 4], *b"ORCL", &self.board.state),
                    top_state::scalar_hash([0; 4], *b"ORCL", &posted),
                    "decline publishes only the request"
                );
                assert_eq!(top_state::xxh64(0, self.board.work.bytes()), prefix.1);
                assert_eq!(top_state::xxh64(0, self.board.sound.bytes()), prefix.2);
                assert_eq!(
                    (
                        self.effect_deadlines[SLOT],
                        *self.device_deadline,
                        self.board.bank_stolen,
                        self.board.schedule_dirty
                    ),
                    (prefix.3, prefix.4, prefix.5, prefix.6)
                );
                for (a, b) in self.board.grant_classes.iter().zip(prefix.7) {
                    assert_eq!(
                        a.map(|c| (
                            c.covered,
                            c.entry.object,
                            c.entry.class as u8,
                            c.entry.residue
                        )),
                        b.map(|c| (
                            c.covered,
                            c.entry.object,
                            c.entry.class as u8,
                            c.entry.residue
                        ))
                    );
                }
                let mut continued = self.oracle_call::<SLOT>(Some(req), req.seq);
                // A posted grant may retain a class after retiring, whereas a
                // fresh direct receipt leaves the old idle cache. Neither idle
                // cache participates in the next cycle. Preserve exact active
                // classes and compare the same canonical continuation.
                for i in 0..N {
                    if continued.2.state.transactions[i].phase() == RecordPhase::Idle {
                        continued.2.grant_classes[i] = None;
                    }
                    if oracle.2.state.transactions[i].phase() == RecordPhase::Idle {
                        oracle.2.grant_classes[i] = None;
                    }
                }
                assert_eq!(
                    continued.0, oracle.0,
                    "decline continuation result at original bound"
                );
                Self::assert_boards(&continued.2, &oracle.2);
                assert_eq!((continued.3, continued.4), (oracle.3, oracle.4));
            } else {
                assert_eq!(Some(answer), oracle.0, "play request result: {req:?}");
                self.assert_delta::<SLOT>(&oracle.2, oracle.3, oracle.4);
            }
        }
        answer
    }
    fn finish<const SLOT: usize>(&mut self, master: u8, seq: u32) -> Finish {
        let _scope = self.exec.exec.hooks().scope(Stage::Scheduler);
        #[cfg(any(test, feature = "calendar-verify"))]
        let oracle = (!E::HAS_CD_WORD_RAM).then(|| self.oracle_call::<SLOT>(None, seq));
        let local = self
            .facts
            .route(self.board.state.transactions[SLOT].req())
            .is_some();
        let result = if local {
            self.facts.finish::<N, SLOT>(
                self.board,
                master,
                seq,
                kernel::Cut {
                    at: self.cut.at,
                    bound: self.cut.bound,
                    peer: self.cut.peer,
                },
                &mut self.effect_deadlines[SLOT],
            )
        } else {
            self.generic::<SLOT, _>(|port| port.finish_cycle(master, seq))
        };
        #[cfg(any(test, feature = "calendar-verify"))]
        if let Some(oracle) = oracle {
            assert_eq!(Some(result), oracle.1, "play finish result");
            self.assert_delta::<SLOT>(&oracle.2, oracle.3, oracle.4);
        }
        if matches!(result, Finish::Done(_)) {
            Self::count(self.exec, "md.play.completed");
            Self::count(self.exec, "md.play.finish");
        }
        result
    }
}

impl<E: Devices<N>, X: Exec, const N: usize, const SLOT: usize> Bus
    for PlayPort<'_, '_, '_, E, X, N, SLOT>
{
    #[inline]
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if SLOT == 0 {
            self.context
                .extension
                .md_wait(req.request.edge, self.context.exec);
        }
        self.context.cycle::<SLOT>(req)
    }
    #[inline]
    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        self.context.finish::<SLOT>(master, seq)
    }
    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.context.generic::<SLOT, _>(|p| p.abandon(master, at))
    }
    fn dismiss(&mut self, master: u8, at: u64) {
        self.context.generic::<SLOT, _>(|p| p.dismiss(master, at));
    }
    fn exit_reset(&mut self, master: u8, at: u64) {
        self.context
            .generic::<SLOT, _>(|p| p.exit_reset(master, at));
    }
    fn granted(&self, master: u8, seq: u32) -> bool {
        self.context.board.state.transactions[SLOT].granted(master, seq)
    }
    fn until(&self) -> u64 {
        self.context.cut.bound
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
    fn fold_start(&self) -> bool {
        true
    }
    fn boundary_horizon(&self) -> u64 {
        self.context.exec.stop_at
    }
    fn retain_boundary(&mut self, master: u8, at: u64, pc: Option<u32>) {
        super::retain_boundary(self.context.exec, SLOT, master, at, pc);
    }
    fn interrupt_at(&mut self, at: Option<u64>) {
        self.context.exec.irq_at[SLOT] = at.map(crate::Time::md);
    }
    fn committed(&mut self, at: u64) {
        self.context.exec.last_commit[SLOT] = at;
    }
    fn instruction_retired(&mut self, at: u64) {
        let _ = at;
        self.context
            .exec
            .exec
            .hooks()
            .work(if SLOT == 0 { Stage::M68000 } else { Stage::Z80 }, 1);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::super::tests::support;
    use super::super::chips::BURSTS_STARTED;
    use super::*;
    use crate::{Board, Inspect, Play, RunOutcome, Silent, TableKind, Time};
    use core::cell::Cell;
    std::thread_local! { static HITS: Cell<[u64; 7]> = const { Cell::new([0; 7]) };
    pub(super) static ADMISSION:Cell<u8> = const {Cell::new(255)};
    pub(super) static P2_MUTANT:Cell<u8> = const {Cell::new(255)};
    static P2_HITS:Cell<u16> = const {Cell::new(0)};
    static LEAVE:Cell<u8> = const {Cell::new(255)}; }
    const SOUND_AHEAD: u16 = 4096;
    const SOUND_RETURNS: u16 = 8192;
    const MAIN_STOPPED: u16 = 16384;
    const SOUND_OFF_BUS: u16 = 32768;
    std::thread_local! {
        static SVP_EFFECTS: Cell<[Option<top_bus::Timing>; 5]> = const { Cell::new([None; 5]) };
    }
    pub(super) fn svp_effect(req: &CycleReq, timing: top_bus::Timing) {
        let mut effects = SVP_EFFECTS.get();
        let index = match req.addr {
            0xa1_5004..=0xa1_5005 => 4,
            0xa1_5000..=0xa1_5003 => 2 + usize::from(req.kind.is_write()),
            _ => usize::from(req.kind.is_write()),
        };
        effects[index].get_or_insert(timing);
        SVP_EFFECTS.set(effects);
    }
    pub(super) fn p2_hit(name: &str) {
        let bit = match name {
            "md.p2.local_effects" => 1,
            "md.p2.device_effects" => 2,
            "md.p2.discovered_grants" => 4,
            "md.p2.device_grants" => 8,
            "md.p2.device.bank" => 16,
            "md.p2.device.ym_write" => 32,
            "md.p2.device.ym_read" => 64,
            "md.p2.device.vdp_data" => 128,
            "md.p2.device.vdp_control" => 256,
            "md.p2.device.vdp_status" => 512,
            "md.p2.device.hv" => 1024,
            "md.p2.device.pad" => 2048,
            "md.p2.sound.ahead" => SOUND_AHEAD,
            "md.p2.sound.returns" => SOUND_RETURNS,
            "md.p2.main.stopped" => MAIN_STOPPED,
            "md.p2.sound.off_bus" => SOUND_OFF_BUS,
            _ => 0,
        };
        P2_HITS.set(P2_HITS.get() | bit);
    }
    pub(super) fn hit(i: usize) {
        let mut counts = HITS.get();
        counts[i] += 1;
        HITS.set(counts);
    }

    fn cartridge() -> alloc::vec::Vec<u8> {
        let mut rom = support::header();
        support::sound_boot(&mut rom, &[0x21, 0, 0x10, 0x34, 0x7e, 0x18, 0xfc]);
        support::emit(&mut rom, &[0x5279, 0x00ff, 0, 0x60f8]);
        rom
    }
    #[test]
    fn window_horizon_keeps_each_non_cpu_fence() {
        for i in 0..6 {
            for edge in [99, 100, 101] {
                let mut fences = [NEVER; 6];
                fences[i] = edge;
                assert_eq!(
                    window_horizon(
                        1000,
                        fences[0],
                        fences[1],
                        fences[2],
                        fences[3],
                        &fences[4..]
                    ),
                    edge
                );
                assert_eq!(
                    window_horizon(42, fences[0], fences[1], fences[2], fences[3], &fences[4..]),
                    42
                );
            }
        }
    }
    #[test]
    fn lookahead_floor_retains_every_owned_bus() {
        fixture(|r| {
            r.island.board.state.reservations[1].owner = Some(MAIN);
            r.island.board.state.reservations[1].end = Some(210);
            let floor = lookahead_floor::<2, 1>(r.island.board, r.now(0), r.exec.target);
            assert_eq!(floor, 210 + effects::MAIN_CONTROL_LEAD);
            assert_eq!(floor, r.effect_horizon(1, NEVER));
        });
    }
    #[test]
    fn empty_rom_and_expansion_float_are_not_answered_as_cartridge() {
        use crate::md::decode::Target;
        use alloc::sync::Arc;
        use top_bus::Size;
        fixture(|r| {
            let empty =
                kernel::Facts::new(r.island.board, Some((Arc::from([]), 0)), r.decode, 1000, 21);
            for kind in [CycleKind::Read, CycleKind::Fetch] {
                for address in [0, 0x20_0000, 0x3f_fffe] {
                    let request = req(MAIN, kind, address, Size::Word, 21);
                    assert!(empty.route(&request).is_none(), "vacant ROM {request:?}");
                }
            }
            // Even a full, mirrored cartridge cannot certify the expansion
            // aperture that disc boot deliberately leaves floating.
            let full = kernel::Facts::new(
                r.island.board,
                Some((Arc::from(alloc::vec![0; 0x40_0000]), 0x3f_ffff)),
                r.decode,
                1000,
                21,
            );
            for address in [0x40_0000, 0x40_0001, 0x60_0000, 0x7f_fffe, 0x7f_ffff] {
                for kind in [CycleKind::Read, CycleKind::Fetch, CycleKind::Write] {
                    let request = req(MAIN, kind, address, Size::Byte, 21);
                    assert_eq!(r.island.board.route(&request).target, Target::Float);
                    assert!(full.route(&request).is_none(), "expansion {request:?}");
                }
            }
        });
    }
    struct Fixture {
        dma: bool,
        cart: Option<top_cart::Cartridge>,
        lines: [super::super::InterruptLine; 2],
        response: Option<top_bus::Timing>,
        stopped: bool,
    }
    impl crate::MdExt for Fixture {}
    impl Devices<2> for Fixture {
        const RECEIVERS: [top_bus::Receiver; 2] = crate::md::RESETS;
        const HAS_CHANGES: bool = false;
        const PLAY_CENSUS: bool = true;
        const RESET_SOURCE_IS_BOARD_ONLY: bool = true;
        fn now(&self, _: usize) -> u64 {
            0
        }
        fn skip(&mut self, _: usize, _: u64) {}
        fn run<B: Bus>(&mut self, _: usize, _: &mut B, _: top_bus::AsyncIn, _: Limit) -> Stop {
            unreachable!()
        }
        fn interrupts(&self) -> &[super::super::InterruptLine; 2] {
            &self.lines
        }
        fn play_dma_request(&self) -> bool {
            self.dma
        }
        fn stopped(&self) -> bool {
            self.stopped
        }
        fn play_closed_cycle(&self, _: super::super::Route, _: &CycleReq) -> bool {
            self.response.is_some()
        }
        fn response(
            &self,
            _: super::super::Route,
            _: &CycleReq,
            _: u64,
        ) -> Option<(top_bus::Timing, u32, Option<u64>)> {
            self.response.map(|timing| (timing, 1, None))
        }
        fn play_rom(&self) -> Option<(alloc::sync::Arc<[u8]>, u32)> {
            Some(self.cart.as_ref()?.shared_rom())
        }
        fn linear_rom(&self, route: super::super::Route) -> Option<top_cart::LinearRom<'_>> {
            self.cart.as_ref()?.linear_rom(route.address)
        }
        fn local_decode(&self, _: bool) -> LocalDecode {
            LocalDecode {
                aperture: None,
                enabled: true,
                svp_rom: false,
                rom_before: 0x40_0000,
                rom_after: 0x40_0000,
                rom_end: 0x40_0000,
            }
        }
    }
    fn fixture(test: impl FnOnce(&mut Runtime<'_, '_, Fixture, Play, 2>)) {
        let rom = cartridge();
        let mut machine =
            crate::md::benchmark::MdCpuOnly::machine(&rom, core::num::NonZeroU64::MIN);
        let mut recovery = machine.slot();
        let at = Time::md(21);
        assert_eq!(
            machine.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(at)
        );
        let island = &mut machine.machine.sys;
        island.main.skip_to(21);
        island.sound.skip_to(45);
        island.board.state.mode = [Mode::Running; 2];
        island.board.state.reset = [top_bus::Receiving::default(); 2];
        island.board.state.awaiting_release = [false; 2];
        let mut devices = Fixture {
            dma: false,
            cart: None,
            lines: [super::super::InterruptLine::LOW; 2],
            response: None,
            stopped: false,
        };
        let mut play = Play;
        let mut exec = Execution::new(&mut play, 1000, &crate::md::FAST);
        let mut runtime = Runtime::new(island, &mut devices, &mut exec, 21);
        assert!(runtime.play_rejections(1000).iter().all(|(_, v)| !v));
        test(&mut runtime);
    }
    /// A machine whose 68000 has just got the Z80 bus and runs in ROM.
    fn fixture_off_bus(test: impl FnOnce(&mut Runtime<'_, '_, Fixture, Play, 2>, u64)) {
        let rom = bus_holding_cartridge();
        let mut machine =
            crate::md::benchmark::MdCpuOnly::machine(&rom, core::num::NonZeroU64::MIN);
        let mut recovery = machine.slot();
        let mut at = 0;
        loop {
            at += 1_000;
            assert!(at < 2_000_000, "the 68000 never had the Z80 bus");
            let cut = Time::md(at);
            assert_eq!(
                machine.run_until(&mut Play, cut, &mut recovery),
                RunOutcome::Reached(cut)
            );
            let island = &machine.machine.sys;
            let s = &island.board.state;
            if s.mode[1] == Mode::Dormant && !s.awaiting_release[1] && island.sound.busack() {
                break;
            }
        }
        let island = &mut machine.machine.sys;
        at = island.main.now().max(at);
        island.main.skip_to(at);
        island.board.state.mode[0] = Mode::Running;
        island.board.state.transactions[0] = Transaction::default();
        let mut devices = Fixture {
            dma: false,
            cart: None,
            lines: [super::super::InterruptLine::LOW; 2],
            response: None,
            stopped: false,
        };
        let target = at + 1_000;
        let mut play = Play;
        let mut exec = Execution::new(&mut play, target, &crate::md::FAST);
        let mut runtime = Runtime::new(island, &mut devices, &mut exec, at);
        test(&mut runtime, target);
    }
    fn port<const SLOT: usize>(
        r: &mut Runtime<'_, '_, Fixture, Play, 2>,
        cut: kernel::Cut,
        f: impl FnOnce(&mut PlayPort<'_, '_, '_, Fixture, Play, 2, SLOT>),
    ) {
        r.exec.target = 10000;
        let mut facts = kernel::Facts::new(
            r.island.board,
            r.extension.play_rom(),
            r.decode,
            10000.min(r.island.board.state.host[0].at),
            cut.at,
        );
        facts.effect_horizon =
            lookahead_floor::<2, SLOT>(r.island.board, cut.peer, facts.lookahead);
        let mut context = Context {
            facts,
            board: r.island.board,
            extension: r.extension,
            exec: r.exec,
            scheduling: r.scheduling,
            settled: &mut r.settled,
            at: &mut r.at,
            effect_deadlines: &mut r.effect_deadlines,
            device_deadline: &mut r.device_deadline,
            decode: r.decode,
            active: 3,
            horizon: 10000,
            cut,
            start_peer: cut.peer,
            grant: false,
            leave: false,
            ahead: Ahead::default(),
        };
        let mut port = PlayPort::<Fixture, Play, 2, SLOT> {
            context: &mut context,
        };
        f(&mut port);
    }
    fn req(master: u8, kind: CycleKind, addr: u32, size: top_bus::Size, edge: u64) -> CycleReq {
        CycleReq {
            master,
            seq: 123,
            kind,
            addr,
            size,
            data: 0xabcd,
            request: Time::md(edge),
            ..CycleReq::default()
        }
    }
    #[test]
    fn a_certified_open_wait_leaves_and_a_posted_cycle_is_not_recertified() {
        fixture(|r| {
            r.extension.response = Some(top_bus::Timing {
                grant: 315,
                sample: top_bus::SampleAt::None,
                effect: None,
                end: None,
            });
            port::<1>(
                r,
                kernel::Cut {
                    at: 315,
                    bound: 316,
                    peer: 1000,
                },
                |p| {
                    let request = req(SOUND, CycleKind::Read, 0x4000, top_bus::Size::Byte, 315);
                    assert!(matches!(p.cycle(&request), Access::Granted(_)));
                    assert!(
                        p.context.leave,
                        "an open device wait invalidates the window"
                    );
                    p.context.board.state.transactions[1] = Transaction::posted(request);
                    assert_eq!(p.context.closed_cycle::<1>(&request), None);
                },
            );
        });
    }
    #[test]
    fn a_discovered_grant_consumes_its_flag_and_refreshes_the_decline_cause() {
        fixture(|r| {
            port::<0>(
                r,
                kernel::Cut {
                    at: 315,
                    bound: 1000,
                    peer: 1000,
                },
                |p| {
                    let request = req(MAIN, CycleKind::Read, 0xff_0000, top_bus::Size::Word, 315);
                    p.context.board.state.transactions[0] = Transaction::posted(request);
                    p.context.grant = true;
                    p.context.facts.declined = 2;
                    assert!(matches!(p.cycle(&request), Access::Done(_)));
                    assert!(!p.context.grant);
                    assert_ne!(p.context.facts.declined, 2);
                },
            );
        });
    }
    #[test]
    fn in_window_device_stop_cuts_the_execution_target() {
        fixture(|r| {
            let facts = kernel::Facts::new(r.island.board, None, r.decode, 1000, 21);
            r.extension.stopped = true;
            let mut context = Context {
                facts,
                board: r.island.board,
                extension: r.extension,
                exec: r.exec,
                scheduling: r.scheduling,
                settled: &mut r.settled,
                at: &mut r.at,
                effect_deadlines: &mut r.effect_deadlines,
                device_deadline: &mut r.device_deadline,
                decode: r.decode,
                active: r.active,
                horizon: 1000,
                cut: kernel::Cut {
                    at: 21,
                    bound: 1000,
                    peer: 45,
                },
                start_peer: 45,
                grant: false,
                leave: false,
                ahead: Ahead::default(),
            };
            let mut cpus = Cpus {
                main: r.island.main,
                sound: r.island.sound,
            };
            let mut inputs = Inputs {
                main: top_m68000::Inputs::default(),
                sound: top_z80::Z80Inputs::default(),
            };
            assert!(!context.device_effects(&mut cpus, &mut inputs, 42));
            assert_eq!(context.exec.target, 42);
        });
    }
    fn kernel_memory_cases() {
        use top_bus::Size::{Byte, Word};
        for kind in [CycleKind::Read, CycleKind::Fetch, CycleKind::Write] {
            for (addr, size) in [
                (0xff_0000, Word),
                (0xff_0000, Byte),
                (0xff_0001, Byte),
                (0, Word),
                (0, Byte),
                (1, Byte),
                (2, Word),
                (4, Word),
            ] {
                fixture(|r| {
                    r.island.board.fixture_rom =
                        alloc::sync::Arc::from(&[0x12, 0x34, 0x56, 0x78][..]);
                    assert!(r.island.board.work.set16(0, 0x1234));
                    port::<0>(
                        r,
                        kernel::Cut {
                            at: 42,
                            bound: 43,
                            peer: 45,
                        },
                        |p| {
                            p.cycle(&req(MAIN, kind, addr, size, 42));
                        },
                    );
                });
            }
        }
        for at in [105, 126, 147] {
            fixture(|r| {
                r.island.board.config.external_refresh = Some(crate::md::Refresh {
                    period: 126,
                    phase: 0,
                    wait: 2,
                });
                port::<0>(
                    r,
                    kernel::Cut {
                        at,
                        bound: at + 1,
                        peer: at + 2,
                    },
                    |p| {
                        p.cycle(&req(MAIN, CycleKind::Fetch, 0, Word, at));
                    },
                );
            });
        }
        fixture(|r| {
            let mut board = top_cart::Board::linear(53_693);
            board.rom_mask = 3;
            r.extension.cart = Some(
                top_cart::Cartridge::new(
                    top_cart::Image::from_raw(
                        alloc::vec![0x12, 0x34, 0x56, 0x78].into_boxed_slice(),
                    ),
                    board,
                    *b"TEST",
                )
                .unwrap(),
            );
            port::<0>(
                r,
                kernel::Cut {
                    at: 42,
                    bound: 43,
                    peer: 45,
                },
                |p| {
                    assert!(
                        matches!(p.cycle(&req(MAIN,CycleKind::Read,4,Word,42)),Access::Done(c) if c.data==0x1234)
                    );
                },
            );
        });
    }
    #[test]
    fn kernel_oracle_covers_lanes_refresh_mirroring_and_carried_finishes() {
        use top_bus::Size::{Byte, Word};
        kernel::coverage(true);
        kernel_memory_cases();
        for (at, peer) in [(180, 210), (225, 252), (45, 126), (45, 46)] {
            for kind in [CycleKind::Fetch, CycleKind::Read, CycleKind::Write] {
                fixture(|r| {
                    port::<1>(
                        r,
                        kernel::Cut {
                            at,
                            bound: at + 1,
                            peer,
                        },
                        |p| {
                            let request = req(SOUND, kind, 0x1000, Byte, at);
                            if let Access::Granted(t) = p.cycle(&request) {
                                let answer = p.finish(SOUND, request.seq);
                                if matches!(answer, Finish::Pending) {
                                    p.context.cut.bound = t.end.unwrap() + 1;
                                    assert!(matches!(
                                        p.finish(SOUND, request.seq),
                                        Finish::Done(_)
                                    ));
                                }
                            }
                        },
                    );
                });
            }
        }
        fixture(|r| {
            port::<0>(
                r,
                kernel::Cut {
                    at: 42,
                    bound: 43,
                    peer: 42,
                },
                |p| {
                    assert_eq!(
                        p.cycle(&req(MAIN, CycleKind::Read, 0, Word, 42)),
                        Access::Posted
                    );
                },
            );
        });
        let mask = kernel::coverage(false);
        for bit in [
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 19, 20, 21, 22, 23,
        ] {
            assert_ne!(
                mask & (1 << bit),
                0,
                "kernel branch {bit} not hit: {mask:x}"
            );
        }
    }
    #[test]
    fn each_kernel_mutant_is_killed_by_the_generic_port_oracle() {
        use top_bus::Size::{Byte, Word};
        for mutant in 1..=7 {
            let failed = std::panic::catch_unwind(|| {
                fixture(|r| {
                    assert!(r.island.board.work.set16(0, 0x1234));
                    if mutant == 2 {
                        r.island.board.config.external_refresh = Some(crate::md::Refresh {
                            period: 126,
                            phase: 0,
                            wait: 2,
                        });
                    }
                    kernel::set_mutant(mutant);
                    if mutant == 5 || mutant == 6 {
                        let (at, peer, kind) = if mutant == 5 {
                            (225, 252, CycleKind::Fetch)
                        } else {
                            (45, 126, CycleKind::Read)
                        };
                        port::<1>(
                            r,
                            kernel::Cut {
                                at,
                                bound: at + 1,
                                peer,
                            },
                            |p| {
                                let request = req(SOUND, kind, 0x1000, Byte, at);
                                if matches!(p.cycle(&request), Access::Granted(_)) {
                                    p.finish(SOUND, request.seq);
                                }
                            },
                        );
                    } else {
                        let at = if mutant == 2 { 126 } else { 42 };
                        let addr = if mutant == 4 { 0xff_0000 } else { 0 };
                        let size = if mutant == 4 { Byte } else { Word };
                        port::<0>(
                            r,
                            kernel::Cut {
                                at,
                                bound: at + 1,
                                peer: at + 2,
                            },
                            |p| {
                                p.cycle(&req(MAIN, CycleKind::Fetch, addr, size, at));
                            },
                        );
                    }
                });
            });
            kernel::set_mutant(0);
            assert!(failed.is_err(), "kernel mutant {mutant} survived");
        }
    }
    pub(super) fn mutated_horizon(window: u64, deadlines: [u64; 2], expected: u64) -> u64 {
        let h = if LEAVE.get() == 0 { NEVER } else { window };
        let a = if LEAVE.get() == 1 {
            NEVER
        } else {
            deadlines[0]
        };
        let b = if LEAVE.get() == 2 {
            NEVER
        } else {
            deadlines[1]
        };
        let actual = h.min(a).min(b);
        assert_eq!(actual, expected, "window horizon oracle");
        actual
    }
    pub(super) fn mutated_edge(at: u64, h: u64, expected: bool) -> bool {
        let actual = if LEAVE.get() == 3 { at > h } else { at >= h };
        assert_eq!(actual, expected, "exclusive leave oracle");
        actual
    }
    pub(super) fn mutated_stop(stop: Stop, expected: bool) -> bool {
        let actual = expected
            && !((LEAVE.get() == 4 && stop == Stop::Blocked)
                || (LEAVE.get() == 5 && stop == Stop::Dormant));
        assert_eq!(actual, expected, "stop leave oracle");
        actual
    }
    pub(super) fn mutated_tie(sources: [(u64, bool); 2], expected: usize) -> usize {
        let actual = if LEAVE.get() == 6 && sources[0] == sources[1] {
            expected ^ 1
        } else {
            expected
        };
        assert_eq!(actual, expected, "rank tie oracle");
        actual
    }
    #[test]
    fn leave_and_tie_mutants_fail_at_the_directed_edges() {
        for (window, effects, id) in [
            (90, [NEVER; 2], 0),
            (100, [90, NEVER], 1),
            (100, [NEVER, 90], 2),
        ] {
            for at in [89, 90, 91] {
                assert_eq!(
                    mutated_edge(at, mutated_horizon(window, effects, 90), at >= 90),
                    at >= 90
                );
            }
            LEAVE.set(id);
            let failed = std::panic::catch_unwind(|| mutated_horizon(window, effects, 90));
            LEAVE.set(255);
            assert!(failed.is_err());
        }
        LEAVE.set(3);
        let failed = std::panic::catch_unwind(|| mutated_edge(90, 90, true));
        LEAVE.set(255);
        assert!(failed.is_err());
        for (stop, id) in [(Stop::Blocked, 4), (Stop::Dormant, 5)] {
            assert!(mutated_stop(stop, true));
            LEAVE.set(id);
            let failed = std::panic::catch_unwind(|| mutated_stop(stop, true));
            LEAVE.set(255);
            assert!(failed.is_err());
        }
        for reverse in [false, true] {
            for at in [89, 90, 91] {
                let now = [at, 90];
                let i = usize::from((now[1], rank(SOUND, reverse)) < (now[0], rank(MAIN, reverse)));
                assert_eq!(mutated_tie(now.map(|at| (at, false)), i), i);
            }
        }
        LEAVE.set(6);
        assert_eq!(mutated_tie([(90, false), (90, true)], 0), 0);
        let failed = std::panic::catch_unwind(|| mutated_tie([(90, false); 2], 0));
        LEAVE.set(255);
        assert!(failed.is_err());
    }
    #[test]
    fn each_posted_decline_is_checked_at_the_original_bound() {
        use top_bus::Size::Word;
        for cause in 0..3 {
            for mutant in [false, true] {
                let result = std::panic::catch_unwind(|| {
                    fixture(|r| {
                        let at = if cause == 2 {
                            (NEVER - 1) / super::super::M * super::super::M
                        } else {
                            42
                        };
                        let peer = if cause == 1 { at } else { at + 1 };
                        let addr = if cause == 0 { 0xc0_0004 } else { 0 };
                        kernel::set_mutant(if mutant { 9 } else { 0 });
                        port::<0>(
                            r,
                            kernel::Cut {
                                at,
                                bound: at + 1,
                                peer,
                            },
                            |p| {
                                if cause == 2 {
                                    p.context.exec.target = NEVER;
                                    p.context.facts.lookahead = NEVER;
                                }
                                assert_eq!(
                                    p.cycle(&req(MAIN, CycleKind::Read, addr, Word, at)),
                                    Access::Posted
                                );
                                assert_eq!(p.context.facts.declined, cause);
                            },
                        );
                    });
                });
                kernel::set_mutant(0);
                assert_eq!(result.is_err(), mutant, "decline cause {cause}");
            }
        }
    }
    fn admission_mutant_fails(r: &mut Runtime<'_, '_, Fixture, Play, 2>, id: u8) {
        ADMISSION.set(id);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            super::run(r);
        }));
        ADMISSION.set(255);
        assert!(failed.is_err(), "admission mutant {id} survived");
    }
    #[test]
    fn line_edges_at_slice_and_z80_sample_fence_the_kernel() {
        for anchor in [0_u64, 135] {
            for delta in [-1, 0, 1] {
                for i in 0..2 {
                    fixture(|r| {
                        let now = r.now(0).min(r.now(1));
                        let anchor = if anchor == 0 { now } else { anchor };
                        r.extension.lines[i] = super::super::InterruptLine {
                            drive: Time::md(anchor.checked_add_signed(delta).unwrap()),
                            before: Received {
                                level: 0,
                                ..Received::default()
                            },
                            after: Received {
                                level: if i == 0 { 7 } else { 1 },
                                ..Received::default()
                            },
                        };
                        assert_eq!(
                            r.play_admit(1000),
                            now > anchor.checked_add_signed(delta).unwrap(),
                            "line {i} at {anchor}+{delta}"
                        );
                        assert_eq!(
                            settled_interrupt(&r.extension.lines, i, anchor).is_some(),
                            delta < 0
                        );
                        assert_eq!(
                            r.play_admit(1000),
                            !r.play_rejections(1000).iter().any(|&(_, bad)| bad)
                        );
                    });
                }
            }
        }
    }
    #[test]
    fn every_admission_guard_has_an_independent_rejection_fixture() {
        // Execution is const-dispatched out before the context. Every mutable
        // admission family is falsified alone, so deleting its guard fails.
        for guard in 1..12 {
            fixture(|r| {
                match guard {
                    1 => r.decode.enabled = false,
                    2 => r.island.board.state.mode[0] = Mode::Waiting,
                    3 => {
                        r.island.board.state.transactions[0] =
                            Transaction::posted(CycleReq::default());
                    }
                    4 => r.island.board.state.awaiting_release[0] = true,
                    5 => r.scheduling.deferred_resets = 1,
                    6 => {
                        r.island.board.state.reservations[0] = super::super::Arbiter {
                            owner: Some(MAIN),
                            end: Some(21),
                            rmw: true,
                            held: false,
                        }
                    }
                    7 => r.extension.dma = true,
                    8 => r.island.board.state.bank_resume = 90,
                    9 => r.island.board.state.busreq.level = 1,
                    10 => r.island.board.state.main_wake = Some(42),
                    11 => r.exec.target = 21,
                    _ => unreachable!(),
                }
                let rejected = r.play_rejections(1000);
                assert!(rejected[guard].1, "guard {guard}");
                assert_eq!(
                    rejected.iter().filter(|(_, bad)| *bad).count(),
                    1,
                    "independent guard {guard}"
                );
                // Omitting exactly this guard would admit the fixture.
                assert!(
                    rejected
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != guard)
                        .all(|(_, (_, bad))| !bad)
                );
                admission_mutant_fails(r, u8::try_from(guard).unwrap());
            });
        }
    }
    #[test]
    fn only_a_settled_stop_of_the_68000_is_admitted() {
        type Change = fn(&mut Runtime<'_, '_, Fixture, Play, 2>);
        let refused: [Change; 6] = [
            |r| r.active |= 1,
            |r| r.island.board.state.mode[1] = Mode::Waiting,
            |r| r.island.board.state.awaiting_release[0] = true,
            |r| r.island.board.state.transactions[0] = Transaction::posted(CycleReq::default()),
            |r| r.island.board.state.main_wake = Some(42),
            |r| r.island.board.svp = true,
        ];
        for (case, change) in refused.into_iter().enumerate() {
            fixture(|r| {
                r.island.board.state.mode[0] = Mode::Dormant;
                r.active &= !1;
                assert_eq!(r.play_at(), r.now(1), "the live CPU gives the edge");
                assert!(r.play_admit(1000), "a settled stop");
                change(r);
                assert!(!r.play_admit(1000), "case {case}");
            });
        }
    }
    #[test]
    fn only_a_settled_grant_of_the_z80_bus_is_admitted() {
        type Change = fn(&mut Runtime<'_, '_, Fixture, Play, 2>);
        let refused: [Change; 9] = [
            |r| r.active |= 2,
            |r| r.island.board.state.busreq.level = 0,
            |r| r.island.board.state.reset[1].level = 1,
            |r| r.island.board.state.reset[1].seen = 1,
            |r| r.island.board.state.awaiting_release[1] = true,
            |r| r.island.board.state.transactions[1] = Transaction::posted(CycleReq::default()),
            |r| r.island.board.state.sound_wake = Some(42),
            |r| r.island.board.svp = true,
            |r| {
                r.island.board.state.mode[0] = Mode::Dormant;
                r.active &= !1;
            },
        ];
        for (case, change) in refused.into_iter().enumerate() {
            fixture_off_bus(|r, target| {
                assert_eq!(r.play_at(), r.now(0), "the live CPU gives the edge");
                assert!(r.play_admit(target), "a settled grant");
                assert!(r.play_rejections(target).iter().all(|(_, v)| !v));
                change(r);
                assert!(!r.play_admit(target), "case {case}");
            });
        }
    }
    #[test]
    fn excluded_control_cycles_post_and_kill_a_missing_post_mutant() {
        use top_bus::Size::{Byte, Word};
        // These are the non-local controls named in the design. A control
        // first leaves through Posted; its effect is then owned by the generic
        // driver. The independent record guard prevents re-entry in between.
        for (master, kind, address, size) in [
            (MAIN, CycleKind::Write, 0xa1_1100, Word),   // BUSREQ
            (MAIN, CycleKind::Write, 0xa1_1200, Word),   // Z80 reset
            (MAIN, CycleKind::RmwRead, 0xff_0000, Byte), // TAS
            (SOUND, CycleKind::Read, 0x8000, Byte),      // banked main bus
            (MAIN, CycleKind::Iack, 0xff_fff1, Byte),
            (MAIN, CycleKind::Write, 0xa1_4101, Byte), // TMSS boot switch
            (MAIN, CycleKind::Write, 0xa1_30f3, Byte), // mapper window
            (MAIN, CycleKind::Write, 0xa1_30f1, Byte), // save-RAM latch
        ] {
            for delta in [-1, 0, 1] {
                for mutant in [false, true] {
                    let result = std::panic::catch_unwind(|| {
                        fixture(|r| {
                            let at: u64 = if master == MAIN { 42 } else { 90 };
                            let request = req(
                                master,
                                kind,
                                address,
                                size,
                                at.checked_add_signed(delta).unwrap(),
                            );
                            let cut = kernel::Cut {
                                at,
                                bound: at + 1,
                                peer: at + 1,
                            };
                            kernel::set_mutant(if mutant { 9 } else { 0 });
                            if master == MAIN {
                                port::<0>(r, cut, |p| {
                                    assert_eq!(p.cycle(&request), Access::Posted);
                                });
                            } else {
                                port::<1>(r, cut, |p| {
                                    assert_eq!(p.cycle(&request), Access::Posted);
                                });
                            }
                            assert!(!r.play_admit(1000));
                            admission_mutant_fails(r, 3);
                        });
                    });
                    kernel::set_mutant(0);
                    ADMISSION.set(255);
                    assert_eq!(result.is_err(), mutant, "control {address:x} at {delta}");
                }
            }
        }
    }

    #[test]
    fn host_changes_dma_and_undecided_reset_fence_admission() {
        for cause in 0..4 {
            for delta in [-1, 0, 1] {
                fixture(|r| {
                    let at = r.now(0).min(r.now(1));
                    let edge = at.checked_add_signed(delta).unwrap();
                    match cause {
                        0 | 1 => {
                            r.island.board.state.host[0] = super::super::super::board::HostChange {
                                at: edge,
                                asserted: cause == 0,
                                input: (cause == 1)
                                    .then_some(super::super::super::board::HostInput::default()),
                            };
                            // A future host event bounds the slice. At or
                            // behind the earlier CPU it rejects admission.
                            assert_eq!(r.play_admit(edge), delta > 0);
                            if delta <= 0 {
                                admission_mutant_fails(r, 11);
                            }
                        }
                        2 => {
                            r.extension.dma = true;
                            admission_mutant_fails(r, 7);
                        }
                        3 => {
                            r.island.board.state.reset[0].edge_id =
                                r.island.board.state.decided[0] + 1;
                            admission_mutant_fails(r, 4);
                        }
                        _ => unreachable!(),
                    }
                });
            }
        }
    }

    #[test]
    fn carried_record_admission_rejects_each_invalid_record_class() {
        for case in 0..9 {
            fixture(|r| {
                let mut req = CycleReq {
                    master: SOUND,
                    addr: 0x1000,
                    kind: CycleKind::Read,
                    request: Time::md(45),
                    ..CycleReq::default()
                };
                let mut route = r.decode.route(&req, false).unwrap();
                let mut timing = top_bus::Timing {
                    grant: 45,
                    sample: top_bus::SampleAt::At(135),
                    effect: Some(180),
                    end: Some(180),
                };
                match case {
                    1 => req.master = MAIN,
                    2 => {
                        req.addr = 0x4000;
                        route.address = req.addr;
                        route.target = super::super::Target::Ym;
                    }
                    3 => {
                        timing.sample = top_bus::SampleAt::Open;
                        timing.effect = None;
                        timing.end = None;
                    }
                    5 => req.kind = CycleKind::Pin,
                    6 => req.kind = CycleKind::RmwRead,
                    _ => {}
                }
                let record = &mut r.island.board.state.transactions[1];
                *record = Transaction::posted(req);
                assert!(record.grant(u16::from(route.target as u8), timing, 3));
                if case == 4 {
                    record.abandon();
                }
                r.island.board.state.set_route(1, route);
                r.effect_deadlines[1] = timing.effect.unwrap_or(NEVER);
                if case == 7 {
                    r.effect_deadlines[1] = 181;
                }
                if case == 8 {
                    assert!(
                        r.island.board.state.transactions[1]
                            .apply_effect(0, super::super::CycleStatus::Ok)
                    );
                    r.effect_deadlines[1] = NEVER;
                }
                assert_eq!(
                    r.census_local_record(1),
                    matches!(case, 0 | 8),
                    "record class {case}"
                );
                if !matches!(case, 0 | 8) {
                    admission_mutant_fails(r, 3);
                }
            });
        }
    }

    #[derive(Default, Debug, PartialEq, Eq)]
    struct Video(alloc::vec::Vec<(u16, u64, u32)>);
    impl crate::av::FrameSink for Video {
        fn span(&mut self, span: crate::av::Span, codes: &[crate::av::PixelCode]) {
            for (i, c) in codes.iter().enumerate() {
                self.0.push((
                    span.raster,
                    span.start + u64::try_from(i).unwrap() * span.period,
                    c.0,
                ));
            }
        }
    }
    #[derive(Default, Debug, PartialEq, Eq)]
    struct Audio(alloc::vec::Vec<(u64, [i16; 2])>);
    impl crate::av::AudioSink for Audio {
        fn push(&mut self, b: crate::av::PcmBatch<'_>) {
            assert_eq!(b.rate, 48000);
            for (i, v) in b.frames.iter().enumerate() {
                self.0.push((b.first + u64::try_from(i).unwrap(), *v));
            }
        }
    }
    #[derive(Default, Debug, PartialEq, Eq)]
    struct Output {
        video: Video,
        audio: Audio,
    }
    fn captured<X: Exec>(m: &mut crate::System<crate::Md>, x: &mut X, cut: Time) -> Output
    where
        X::Obs: crate::Rewind,
    {
        let mut out = Output::default();
        let mut staging = crate::MdOutput::default();
        let mut recovery = m.slot();
        let result = m.run_with_output(
            x,
            cut,
            &mut recovery,
            &mut staging,
            &mut out.video,
            &mut out.audio,
        );
        assert!(
            matches!(result,RunOutcome::Reached(at) if at==cut),
            "capture did not reach {cut:?}"
        );
        out
    }
    fn hash(m: &mut crate::System<crate::Md>) -> u64 {
        let (mut s, mut c) = m.hash_tools();
        m.state_hash(&mut s, &mut c).unwrap()
    }

    fn svp_machine(id: u64, strict_video: bool) -> crate::System<crate::Md> {
        let mut rom = support::header();
        support::write(&mut rom, 0xff_0000, 0x1111, true);
        support::emit(&mut rom, &[0x60f6]); // Repeat the immediate fetch.
        rom.resize(0x800, 0);
        rom[0x1c8..0x1ca].copy_from_slice(b"SV");
        support::emit(&mut rom, &[0x08b0, 0xbeef, 0x4c00, 0x0400]);
        let mut irom = [0; 2048];
        irom[0x7f8..0x7fa].copy_from_slice(&0x0400_u16.to_be_bytes());
        crate::System::load_image(
            Board::EARLY_NTSC,
            &rom,
            crate::cartridge::Format::Raw,
            alloc::boxed::Box::new([]),
            &irom,
            crate::MdOptions {
                strict_video,
                ..crate::MdOptions::default()
            },
            core::num::NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn svp_kernel_certifies_only_backed_native_rom_beats() {
        use super::super::Target;
        use alloc::sync::Arc;
        use top_bus::Size::{Byte, Long, Word};
        let md = svp_machine(1, false);
        let chips = &md.machine.sys.chips;
        let board = &md.machine.sys.island.board;
        let decode = chips.local_decode(false);
        let (rom, _) = chips.play_rom().unwrap();
        let mask = 0x7ff; // Must not mirror even with an explicit cartridge mask.
        let facts = kernel::Facts::new(board, Some((rom, mask)), decode, 1000, 21);
        for (master, kind, address, size, eligible) in [
            (MAIN, CycleKind::Fetch, 0x806, Word, true),
            (MAIN, CycleKind::Read, 0x806, Byte, true),
            (MAIN, CycleKind::Read, 0x807, Byte, true),
            (MAIN, CycleKind::Read, 0x807, Word, false),
            (MAIN, CycleKind::Read, 0x808, Byte, false),
            (MAIN, CycleKind::Fetch, 0x1000, Word, false),
            (MAIN, CycleKind::Read, 0x100, Long, false),
            (MAIN, CycleKind::Write, 0x100, Word, false),
            (MAIN, CycleKind::RmwRead, 0x100, Byte, false),
            (MAIN, CycleKind::RmwWrite, 0x100, Byte, false),
            (MAIN, CycleKind::Read, 0x30_0000, Word, false),
            (MAIN, CycleKind::Read, 0xa1_5004, Word, false),
            (SOUND, CycleKind::Read, 0x8100, Byte, false),
            (super::super::DMA, CycleKind::Read, 0x100, Word, false),
        ] {
            let request = req(master, kind, address, size, 21);
            assert_eq!(
                facts.route(&request).map(|r| r.target),
                eligible.then_some(Target::Svp),
                "{request:?}"
            );
            assert_eq!(decode.route(&request, false), None);
        }
        let short = kernel::Facts::new(board, Some((Arc::from([1, 2, 3]), mask)), decode, 1000, 21);
        assert_eq!(short.route(&req(MAIN, CycleKind::Read, 2, Byte, 21)), None);
        let full = kernel::Facts::new(
            board,
            Some((Arc::from(alloc::vec![0; 0x20_0002]), mask)),
            decode,
            1000,
            21,
        );
        assert!(
            full.route(&req(MAIN, CycleKind::Read, 0x1f_ffff, Byte, 21))
                .is_some()
        );
        assert!(
            full.route(&req(MAIN, CycleKind::Read, 0x20_0000, Word, 21))
                .is_none()
        );
    }

    #[test]
    fn svp_data_cycles_require_an_ordinary_native_host_transfer() {
        use top_bus::Size::{Byte, Long, Word};
        let md = svp_machine(1, false);
        let sys = &md.machine.sys;
        for (master, kind, address, size, eligible) in [
            (MAIN, CycleKind::Read, 0x30_0000, Word, true),
            (MAIN, CycleKind::Write, 0x37_ffff, Byte, true),
            (MAIN, CycleKind::Read, 0x30_0001, Word, false),
            (MAIN, CycleKind::Write, 0x30_0000, Long, false),
            (MAIN, CycleKind::Fetch, 0x30_0000, Word, false),
            (MAIN, CycleKind::RmwRead, 0x30_0000, Byte, false),
            (MAIN, CycleKind::RmwWrite, 0x30_0000, Byte, false),
            (MAIN, CycleKind::Read, 0x39_0000, Word, false),
            (MAIN, CycleKind::Write, 0xa1_5002, Word, true),
            (MAIN, CycleKind::Read, 0xa1_5005, Byte, true),
            (MAIN, CycleKind::Write, 0xa1_5006, Word, false),
            (SOUND, CycleKind::Read, 0x8000, Byte, false),
            (super::super::DMA, CycleKind::Read, 0x30_0000, Word, false),
        ] {
            let request = req(master, kind, address, size, 21);
            let mut route = sys.island.board.route_profile(&request, false);
            if master == SOUND {
                route.address = 0x30_0000; // Banked Z80 read of DRAM.
            }
            let route = sys.chips.route(route, &request);
            assert_eq!(svp_data_cycle(route, &request), eligible, "{request:?}");
        }
    }

    #[test]
    fn svp_dram_and_mailbox_effects_match_exact_across_grants_and_restore() {
        let mut rom = support::header();
        support::write(&mut rom, 0x30_0001, 0x55, false);
        support::write(&mut rom, 0xa1_5002, 0x1234, true);
        support::emit(
            &mut rom,
            &[
                0x33f9, 0x0030, 0, 0x00ff, 0, // DRAM
                0x33f9, 0x00a1, 0x5000, 0x00ff, 2, // XST
                0x13f9, 0x00a1, 0x5005, 0x00ff, 4,      // Status, clear bit 0
                0x60d0, // Repeat the writes and reads
            ],
        );
        rom.resize(0x800, 0);
        rom[0x1c8..0x1ca].copy_from_slice(b"SV");
        // Run from IROM so even a busy cartridge ROM cannot stall the DSP.
        // Publish a changing value to XST and DRAM, then clear status bit 1.
        let mut irom = alloc::vec::Vec::new();
        support::emit(
            &mut irom,
            &[
                0x08e0, 0, 0x08e0, 0x0018, 0x00c0, // PM4 writes to DRAM word 0
                0x9801, 0x00b3, 0x00c3, 0x0018, 0x4c00, 0xfc05,
            ],
        );
        irom.resize(2048, 0);
        irom[0x7f8..0x7fa].copy_from_slice(&0xfc00_u16.to_be_bytes());
        let make = |id| {
            crate::System::load_image(
                Board::EARLY_NTSC,
                &rom,
                crate::cartridge::Format::Raw,
                alloc::boxed::Box::new([]),
                &irom,
                crate::MdOptions::default(),
                core::num::NonZeroU64::new(id).unwrap(),
            )
            .unwrap()
        };
        let (mut play, mut exact) = (make(1), make(2));
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        let end = Time::md(20_000);
        SVP_EFFECTS.set([None; 5]);
        let output = captured(&mut play, &mut Play, end);
        let effects = SVP_EFFECTS.get();
        assert_eq!(output, captured(&mut exact, &mut reference, end));
        assert_eq!(hash(&mut play), hash(&mut exact));
        if cfg!(feature = "md-play-reference") {
            assert_eq!(effects, [None; 5]);
            return;
        }
        for timing in effects {
            let timing = timing.expect("both directions of DRAM and mailbox ran in Play");
            let effect = timing.effect.unwrap();
            for tick in [
                timing.grant,
                timing.grant + 1,
                effect - 1,
                effect,
                effect + 1,
            ] {
                let (mut fast, mut model) = (make(3), make(4));
                let cut = Time::md(tick);
                assert_eq!(
                    captured(&mut fast, &mut Play, cut),
                    captured(&mut model, &mut reference, cut)
                );
                assert_eq!(hash(&mut fast), hash(&mut model), "cut {tick}");
                let mut saved = fast.slot();
                fast.save(&mut saved).unwrap();
                captured(&mut fast, &mut Play, Time::md(tick + 127));
                fast.load(&mut saved).unwrap();
                assert_eq!(hash(&mut fast), hash(&mut model), "restored at {tick}");
                let after = Time::md(tick + 997);
                assert_eq!(
                    captured(&mut fast, &mut Play, after),
                    captured(&mut model, &mut reference, after)
                );
                assert_eq!(hash(&mut fast), hash(&mut model), "reload {tick}");
            }
        }
    }

    #[test]
    fn svp_device_window_survives_32x_aperture_translation() {
        use crate::mcd::Boot;
        use crate::x32::map::{CartridgeSlot, Map};
        use top_bus::Size;
        let patch = top_cheats::Patches::from_patches([top_cheats::Patch::RomWord {
            address: 0x102,
            value: 0xbeef,
        }]);
        for strict in [false, true] {
            let mut md = svp_machine(1, strict);
            for patched in [false, true] {
                if patched {
                    assert!(md.set_cheats(&patch).rom);
                }
                let slot = md.machine.sys.chips.local_decode(false);
                assert_eq!(slot.svp_rom, !strict && !patched);
                for boot in [None, Some(Boot::Cartridge)] {
                    for bank in 0..4 {
                        let mut map = Map::POWER;
                        map.aden = true;
                        map.bank = bank;
                        let adapter = Some((&map, CartridgeSlot::Inserted));
                        let decode = LocalDecode::expansion(boot, adapter, true, || slot);
                        assert!(!decode.svp_rom);
                        // The fixed and banked apertures both require the
                        // device sampler, including for a patched word.
                        for addr in [0x88_0102, 0x8f_fffe, 0x90_0102, 0x9f_fffe] {
                            let read = req(MAIN, CycleKind::Read, addr, Size::Word, 21);
                            assert_eq!(decode.route(&read, false), None, "{bank} {addr:x}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn svp_kernel_orders_posted_grants_and_refresh_before_retirement() {
        use super::super::{Arbiter, DeviceView, M, Target};
        use crate::md::chips::Chips;
        let mut md = svp_machine(1, false);
        let sys = &mut md.machine.sys;
        let board = &mut sys.island.board;
        let at = 2688; // A refresh boundary on the early board.
        let end = at + 6 * M;
        let cut = kernel::Cut {
            at,
            bound: at + 1,
            peer: at,
        };
        let mut facts = kernel::Facts::new(
            board,
            sys.chips.play_rom(),
            sys.chips.local_decode(false),
            end,
            at,
        );
        let request = req(MAIN, CycleKind::Fetch, 0x102, top_bus::Size::Word, at);
        let route = facts.route(&request);
        board.state.svp_buses[0] = Arbiter::reserved_for_test(MAIN, at - 1);
        let rom = top_svp::Resource::Rom;
        assert_eq!(
            facts.cycle::<Chips, 3, 0>(board, &request, route, cut, Some(at), |_, _| panic!(
                "posted"
            )),
            Access::Posted
        );
        let mut grants = 0;
        let receipt =
            facts.cycle::<Chips, 3, 0>(board, &request, route, cut, None, |old, grant| {
                grants += 1;
                assert_eq!(grant, at);
                assert_eq!(DeviceView::from_board(old).svp_free_at(rom), at);
            });
        assert_eq!(grants, 1);
        assert!(matches!(receipt, Access::Granted(t) if t.effect == Some(end)));
        assert_eq!(board.state.route(0).target, Target::Svp);
        assert_eq!(
            facts.cycle::<Chips, 3, 0>(board, &request, route, cut, None, |_, _| panic!("retry")),
            receipt
        );
        let mut deadline = end;
        let later = kernel::Cut {
            bound: end + 1,
            ..cut
        };
        let done = facts.finish::<3, 0>(board, MAIN, request.seq, later, &mut deadline);
        assert!(matches!(done, Finish::Done(c) if c.data == 0x1111 && c.end == end));
        assert_eq!(deadline, NEVER);
        let view = DeviceView::from_board(board);
        assert_eq!(view.svp_free_at(rom), end + 1);
        assert!(view.svp_free_at(top_svp::Resource::Dram) <= end);
    }

    #[test]
    fn svp_kernel_rechecks_patches_and_leaves_strict_and_observed_runs_alone() {
        let patch = top_cheats::Patches::from_patches([top_cheats::Patch::RomWord {
            address: 0x102,
            value: 0xbeef,
        }]);
        let clear = top_cheats::Patches::new();
        let mut play = svp_machine(1, false);
        let mut exact = svp_machine(2, false);
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        for (tick, patches, value) in [
            (10_000, &clear, 0x1111_u16),
            (20_000, &patch, 0xbeef),
            (30_000, &clear, 0x1111),
        ] {
            assert!(play.set_cheats(patches).rom && exact.set_cheats(patches).rom);
            let cut = Time::md(tick);
            kernel::coverage(true);
            let output = captured(&mut play, &mut Play, cut);
            let used = kernel::coverage(true) & (1 << 24) != 0;
            assert_eq!(
                used,
                !cfg!(feature = "md-play-reference") && value == 0x1111
            );
            assert_eq!(output, captured(&mut exact, &mut reference, cut));
            assert_eq!(kernel::coverage(false) & (1 << 24), 0);
            assert_eq!(&play.work_ram()[..2], &value.to_be_bytes());
            assert_eq!(hash(&mut play), hash(&mut exact));
        }
        let mut strict = svp_machine(3, true);
        captured(&mut strict, &mut Play, Time::md(10_000));
        assert_eq!(kernel::coverage(false) & (1 << 24), 0);
    }

    #[test]
    fn parked_z80_runs_only_main_in_play() {
        let mut rom = support::header();
        support::emit(&mut rom, &[0x5279, 0x00ff, 0, 0x60f8]);
        let mut play = support::machine(Board::EARLY_NTSC, &rom, 1);
        let mut exact = support::machine(Board::EARLY_NTSC, &rom, 2);
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        for tick in [4000, 8111, 20000] {
            HITS.set([0; 7]);
            let cut = Time::md(tick);
            assert_eq!(
                captured(&mut play, &mut Play, cut),
                captured(&mut exact, &mut reference, cut)
            );
            let hits = HITS.get();
            assert!(hits[0] > 0 && hits[2] > 0, "main and direct: {hits:?}");
            assert_eq!(hits[1], 0);
            let island = &play.machine.sys.island;
            assert_eq!(island.board.state.mode[1], Mode::Dormant);
            assert!(island.sound.held_in_reset());
            assert_eq!(island.sound.now(), exact.machine.sys.island.sound.now());
            assert_eq!(hash(&mut play), hash(&mut exact));
        }
    }

    #[test]
    fn parked_z80_keeps_short_rom_prefetch_in_the_main_slice() {
        let mut rom = support::header();
        support::emit(&mut rom, &[0x60fe]); // BRA.S to the last word
        let mut play = support::machine(Board::EARLY_NTSC, &rom, 1);
        let mut exact = support::machine(Board::EARLY_NTSC, &rom, 2);
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        HITS.set([0; 7]);
        let cut = Time::md(20000);
        assert_eq!(
            captured(&mut play, &mut Play, cut),
            captured(&mut exact, &mut reference, cut)
        );
        assert_eq!(hash(&mut play), hash(&mut exact));
        let hits = HITS.get();
        assert!(
            hits[2] > hits[0],
            "expected multiple direct fetches per slice: {hits:?}"
        );
    }

    #[test]
    fn parked_z80_matches_exact_at_busreq_reset_and_halt_edges() {
        let mut rom = support::header();
        // Toggle BUSREQ under reset, release reset with the bus taken,
        // then wake a halted Z80 by BUSREQ and by another reset.
        for value in [0x100, 0] {
            support::emit(&mut rom, &[0x4e71; 16]);
            support::write(&mut rom, 0xa1_1100, value, true);
        }
        support::emit(&mut rom, &[0x4e71; 16]);
        support::sound_boot(&mut rom, &[0x76]);
        for (address, value) in [
            (0xa1_1100, 0x100),
            (0xa1_1100, 0),
            (0xa1_1200, 0),
            (0xa1_1200, 0x100),
        ] {
            support::emit(&mut rom, &[0x4e71; 16]);
            support::write(&mut rom, address, value, true);
        }
        support::emit(&mut rom, &[0x5279, 0x00ff, 0, 0x60f8]);

        // Discover the actual receiver and CPU transitions with Exact. Run
        // both policies in spans between those edges so Play can batch.
        let mut probe = support::machine(Board::EARLY_NTSC, &rom, 1);
        let mut slot = probe.slot();
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        let mut cuts = alloc::collections::BTreeSet::from([16000]);
        let mut previous = None;
        let mut releases = 0;
        let mut grants = 0;
        for tick in 1..=16000 {
            let at = Time::md(tick);
            assert_eq!(
                probe.run_until(&mut reference, at, &mut slot),
                RunOutcome::Reached(at)
            );
            let island = &probe.machine.sys.island;
            let s = &island.board.state;
            let phase = (
                s.busreq.level,
                s.sound_wake,
                s.reset[1].level,
                s.reset[1].seen,
                island.sound.held_in_reset(),
                island.sound.busack(),
                island.sound.halted(),
            );
            if let Some(old) = previous.replace(phase)
                && old != phase
            {
                let (.., was_reset, had_busack, _) = old;
                releases += usize::from(was_reset && !island.sound.held_in_reset());
                grants += usize::from(!had_busack && island.sound.busack());
                cuts.extend([tick - 1, tick, tick + 1]);
            }
        }
        assert_eq!(releases, 2);
        assert!(grants >= 2);
        assert!(probe.machine.sys.island.sound.halted());

        let mut play = support::machine(Board::EARLY_NTSC, &rom, 2);
        let mut exact = support::machine(Board::EARLY_NTSC, &rom, 3);
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        let mut scratch = play.state_scratch();
        let mut actual = alloc::vec![0; play.positional_len()];
        let mut expected = actual.clone();
        for tick in cuts {
            let cut = Time::md(tick);
            assert_eq!(
                captured(&mut play, &mut Play, cut),
                captured(&mut exact, &mut reference, cut),
                "output at {tick}"
            );
            play.encode(&mut actual, &mut scratch).unwrap();
            exact.encode(&mut expected, &mut scratch).unwrap();
            assert!(actual == expected, "savestate at {tick}");
        }
    }

    fn carried_timings(probe: &mut crate::System<crate::Md>) -> [top_bus::Timing; 3] {
        let mut selected = [None; 3];
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        let mut recovery = probe.slot();
        for tick in 20001..30000 {
            assert_eq!(
                probe.run_until(&mut exact, Time::md(tick), &mut recovery),
                RunOutcome::Reached(Time::md(tick))
            );
            let record = &probe.machine.sys.island.board.state.transactions[1];
            if record.phase() == RecordPhase::Granted && record.req().addr < 0x4000 {
                let timing = record.timing();
                let kind = match record.req().kind {
                    CycleKind::Read => Some(1),
                    CycleKind::Write => Some(2),
                    CycleKind::Fetch if timing.effect.unwrap() % super::super::M == 0 => Some(0),
                    _ => None,
                };
                if let Some(i) = kind.filter(|&i| selected[i].is_none()) {
                    if timing.grant > 20000 && matches!(timing.sample, top_bus::SampleAt::At(_)) {
                        selected[i] = Some(timing);
                    }
                }
            }
            if selected.iter().all(Option::is_some) {
                return selected.map(Option::unwrap);
            }
        }
        panic!("missing fetch/read/write carried cycles: {selected:?}");
    }
    #[test]
    fn carried_read_write_and_phase_missed_fetch_reload_at_every_milestone() {
        use alloc::collections::BTreeSet;
        let rom = cartridge();
        for reverse in [false, true] {
            let board = Board {
                reverse_priority: reverse,
                ..Board::EARLY_NTSC
            };
            let mut probe = support::machine(board, &rom, 1);
            let mut exact = Inspect::trace(Silent, TableKind::Exact);
            assert_eq!(
                probe.run_until(&mut exact, Time::md(20000), &mut probe.slot()),
                RunOutcome::Reached(Time::md(20000))
            );
            let mut anchor = probe.slot();
            probe.save(&mut anchor).unwrap();
            let timings = carried_timings(&mut probe);
            for timing in timings {
                let top_bus::SampleAt::At(sample) = timing.sample else {
                    unreachable!()
                };
                let effect = timing.effect.unwrap();
                let mut cuts = BTreeSet::new();
                for edge in [
                    timing.grant,
                    u64::midpoint(timing.grant, sample),
                    sample,
                    u64::midpoint(sample, effect),
                    effect,
                ] {
                    for delta in [-1, 0, 1] {
                        cuts.insert(edge.checked_add_signed(delta).unwrap());
                    }
                }
                for tick in cuts {
                    let mut play = support::machine(board, &rom, 2);
                    let mut reference = support::machine(board, &rom, 3);
                    play.load(&mut anchor).unwrap();
                    reference.load(&mut anchor).unwrap();
                    let cut = Time::md(tick);
                    assert_eq!(
                        captured(&mut play, &mut Play, cut),
                        captured(&mut reference, &mut exact, cut),
                        "raw prefix {tick}"
                    );
                    assert_eq!(hash(&mut play), hash(&mut reference));
                    let mut saved = play.slot();
                    play.save(&mut saved).unwrap();
                    play.load(&mut saved).unwrap();
                    reference.load(&mut saved).unwrap();
                    let end = Time::md(tick + 4096);
                    let a = captured(&mut play, &mut Play, end);
                    let b = captured(&mut reference, &mut exact, end);
                    assert!(!a.audio.0.is_empty());
                    assert!(!a.video.0.is_empty());
                    assert_eq!(a, b, "raw continuation {tick}");
                    assert_eq!(hash(&mut play), hash(&mut reference), "continuation {tick}");
                }
            }
        }
    }

    #[test]
    fn direct_and_carried_windows_resume_in_both_policies_at_every_tick() {
        let rom = cartridge();
        for reverse in [false, true] {
            let board = Board {
                reverse_priority: reverse,
                ..Board::EARLY_NTSC
            };
            let mut source = support::machine(board, &rom, 1);
            let mut source_slot = source.slot();
            let start = Time::md(20_000);
            assert_eq!(
                source.run_until(&mut Play, start, &mut source_slot),
                RunOutcome::Reached(start)
            );
            let mut anchor = source.slot();
            source.save(&mut anchor).unwrap();
            HITS.set([0; 7]);
            for tick in start.edge + 1..start.edge + 316 {
                let mut play = support::machine(board, &rom, 2);
                let mut exact = support::machine(board, &rom, 3);
                play.load(&mut anchor).unwrap();
                exact.load(&mut anchor).unwrap();
                let mut reference = Inspect::trace(Silent, TableKind::Exact);
                let cut = Time::md(tick);
                assert_eq!(
                    play.run_until(&mut Play, cut, &mut play.slot()),
                    RunOutcome::Reached(cut)
                );
                assert_eq!(
                    exact.run_until(&mut reference, cut, &mut exact.slot()),
                    RunOutcome::Reached(cut)
                );
                let (mut scratch, mut cache) = play.hash_tools();
                assert_eq!(
                    play.state_hash(&mut scratch, &mut cache).unwrap(),
                    exact.state_hash(&mut scratch, &mut cache).unwrap(),
                    "cut {tick} reverse={reverse}"
                );
                let mut saved = play.slot();
                play.save(&mut saved).unwrap();
                exact.load(&mut saved).unwrap();
                play.load(&mut saved).unwrap();
                let end = Time::md(tick + 337);
                assert_eq!(
                    play.run_until(&mut Play, end, &mut play.slot()),
                    RunOutcome::Reached(end)
                );
                assert_eq!(
                    exact.run_until(&mut reference, end, &mut exact.slot()),
                    RunOutcome::Reached(end)
                );
                assert_eq!(
                    play.state_hash(&mut scratch, &mut cache).unwrap(),
                    exact.state_hash(&mut scratch, &mut cache).unwrap(),
                    "resume {tick}"
                );
            }
            let hits = HITS.get();
            assert!(
                hits[..5].iter().all(|&n| n > 0),
                "main/sound/direct/carried/finish: {hits:?}"
            );
        }
    }
    /// The 68000 counts in work RAM for some lines and then runs `tail`.
    fn counting_cartridge(
        z80: &[u8],
        tail: impl Fn(&mut alloc::vec::Vec<u8>),
    ) -> alloc::vec::Vec<u8> {
        let mut rom = support::header();
        support::sound_boot(&mut rom, z80);
        let start = rom.len();
        // MOVE.W #$40,D7 / ADDQ.W #1,$FF0000 / DBRA D7
        support::emit(&mut rom, &[0x3e3c, 0x40, 0x5279, 0x00ff, 0, 0x51cf, 0xfff8]);
        tail(&mut rom);
        let back = start.wrapping_sub(rom.len() + 2);
        let [low, high, ..] = back.to_le_bytes();
        support::emit(&mut rom, &[0x6000, u16::from_le_bytes([low, high])]);
        rom
    }
    /// Private cycles, and a bank read and a YM write in each 32nd turn.
    const SHARED_SOUND: [u8; 29] = [
        0x31, 0, 0x1f, 0x21, 0, 0x10, 0x34, 0x23, 0x7c, 0xe6, 0x17, 0xf6, 0x10, 0x67, 0xe5, 0xc1,
        0x7d, 0xe6, 0x1f, 0x20, 0xf1, 0x3a, 0, 0x80, 0x32, 0, 0x40, 0x18, 0xe9,
    ];
    /// The 68000 writes the VDP, takes the bus and reads a byte of sound RAM.
    fn shared_sound_cartridge(z80: &[u8]) -> alloc::vec::Vec<u8> {
        counting_cartridge(z80, |rom| {
            support::write(rom, 0xc0_0004, 0x4000, true);
            support::write(rom, 0xc0_0004, 0, true);
            support::write(rom, 0xc0_0000, 0x1234, true);
            support::write(rom, 0xa1_1100, 0x100, true);
            // Wait for the bus, then MOVE.B $A01000,$FF0002.
            support::emit(rom, &[0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4]);
            support::emit(rom, &[0x13f9, 0x00a0, 0x1000, 0x00ff, 2]);
            support::write(rom, 0xa1_1100, 0, true);
        })
    }
    /// The same Z80 program under a 68000 that counts, and then stops until
    /// the next horizontal (each 33rd line) or vertical interrupt.
    fn stopping_cartridge() -> alloc::vec::Vec<u8> {
        let mut rom = counting_cartridge(&SHARED_SOUND, |rom| {
            for register in [0x8014, 0x8174, 0x8a20, 0x8c81] {
                support::write(rom, 0xc0_0004, register, true);
            }
            // MOVE #$2000,SR / STOP #$2000 / ADDQ.W #1,$FF0004
            support::emit(rom, &[0x46fc, 0x2000, 0x4e72, 0x2000, 0x5279, 0x00ff, 4]);
        });
        // Levels 4 and 6 go to an RTE.
        for vector in [0x70, 0x78] {
            rom[vector + 3] = 0xf0;
        }
        rom[0xf0..0xf2].copy_from_slice(&[0x4e, 0x73]);
        rom
    }
    /// The 68000 keeps the Z80 bus while it counts. It then writes sound RAM,
    /// the YM2612 and the VDP, and counts again before it gives the bus back.
    fn bus_holding_cartridge() -> alloc::vec::Vec<u8> {
        counting_cartridge(&SHARED_SOUND, |rom| {
            support::write(rom, 0xa1_1100, 0x100, true);
            support::emit(rom, &[0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4]);
            // MOVE.W #$80,D6 / ADDQ.W #1,$FF0004 / DBRA D6
            let count = [0x3c3c, 0x80, 0x5279, 0x00ff, 4, 0x51ce, 0xfff8];
            support::emit(rom, &count);
            support::write(rom, 0xa0_1f80, 0x55, false);
            support::write(rom, 0xa0_4000, 0x2b, false);
            support::write(rom, 0xa0_4001, 0x80, false);
            support::write(rom, 0xc0_0004, 0x4000, true);
            support::write(rom, 0xc0_0004, 0, true);
            support::write(rom, 0xc0_0000, 0x1234, true);
            support::emit(rom, &count);
            support::write(rom, 0xa1_1100, 0, true);
        })
    }
    /// Bus DMAs to CRAM, VSRAM and VRAM between two counts, with the first
    /// access of the 68000 after each of them on the VDP. `source` is a word
    /// address. With `stop` the Z80 has no bus during the DMAs.
    fn dma_cartridge(source: u32, display: bool, stop: bool) -> alloc::vec::Vec<u8> {
        const CONTROL: u32 = 0xc0_0004;
        let [low, middle, high, _] = source.to_le_bytes().map(u16::from);
        counting_cartridge(&SHARED_SOUND, |rom| {
            if stop {
                support::write(rom, 0xa1_1100, 0x100, true);
                support::emit(rom, &[0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4]);
            }
            let mode = if display { 0x8174 } else { 0x8114 };
            for word in [mode, 0x8c81, 0x8f02, 0x9400] {
                support::write(rom, CONTROL, word, true);
            }
            for (length, command) in [
                (64, [0xc000, 0x0080]),
                (40, [0x4000, 0x0090]),
                (120, [0x4000, 0x0080]),
            ] {
                let registers = [
                    0x9300 | length,
                    0x9500 | low,
                    0x9600 | middle,
                    0x9700 | high,
                ];
                for word in registers.into_iter().chain(command) {
                    support::write(rom, CONTROL, word, true);
                }
                support::write(rom, 0xc0_0000, 0x0246, true);
            }
            if stop {
                support::write(rom, 0xa1_1100, 0, true);
            }
        })
    }
    fn play_agrees(rom: &[u8], cuts: impl Iterator<Item = u64>) -> crate::System<crate::Md> {
        let mut play = support::machine(Board::EARLY_NTSC, rom, 1);
        let mut exact = support::machine(Board::EARLY_NTSC, rom, 2);
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        for tick in cuts {
            let cut = Time::md(tick);
            assert_eq!(
                captured(&mut play, &mut Play, cut),
                captured(&mut exact, &mut reference, cut),
                "output at {tick}"
            );
            assert_eq!(hash(&mut play), hash(&mut exact), "state at {tick}");
        }
        play
    }

    #[test]
    fn z80_ahead_matches_exact_when_it_is_kept_and_when_it_returns() {
        let rom = shared_sound_cartridge(&SHARED_SOUND);
        for step in [4_999, 97_001] {
            P2_HITS.set(0);
            play_agrees(&rom, (1..).map(|n| n * step).take_while(|&at| at < 900_000));
            let hits = P2_HITS.get();
            assert_ne!(hits & SOUND_AHEAD, 0, "step {step}");
            assert_ne!(hits & SOUND_RETURNS, 0, "step {step}");
        }
    }

    #[test]
    fn a_return_of_the_z80_restores_its_index_and_shadow_registers() {
        // LD SP,$1F00 / LD IX,$1000 / LD IY,$1100, and then for ever:
        // INC IX / DEC IY / EX AF,AF' / ADD A,3 / EXX / INC BC / INC DE /
        // INC HL / LD I,A / PUSH IX / PUSH HL / POP HL / POP IX.
        // Each turn changes the registers in private cycles only, so a value
        // that a return leaves behind is counted twice.
        let z80 = [
            0x31, 0, 0x1f, 0xdd, 0x21, 0, 0x10, 0xfd, 0x21, 0, 0x11, 0xdd, 0x23, 0xfd, 0x2b, 0x08,
            0xc6, 3, 0xd9, 0x03, 0x13, 0x23, 0xed, 0x47, 0xdd, 0xe5, 0xe5, 0xe1, 0xdd, 0xe1, 0x18,
            0xeb,
        ];
        let rom = shared_sound_cartridge(&z80);
        for step in [4_999, 97_001] {
            P2_HITS.set(0);
            let play = play_agrees(&rom, (1..).map(|n| n * step).take_while(|&at| at < 900_000));
            assert_ne!(P2_HITS.get() & SOUND_RETURNS, 0, "step {step}");
            // IX as the last turn pushed it. It starts at $1000 and the first
            // turn pushes $1001, so a larger value needs the IX of a turn
            // before.
            let sound = play.machine.sys.island.board.sound.bytes();
            let ix = u16::from_le_bytes([sound[0x1efe], sound[0x1eff]]);
            assert!(ix > 0x1001, "step {step}: {ix:04x}");
        }
    }

    #[test]
    fn z80_ahead_can_stop_at_any_cut_and_resume_in_both_policies() {
        let rom = shared_sound_cartridge(&SHARED_SOUND);
        let start = 400_000;
        let mut source = support::machine(Board::EARLY_NTSC, &rom, 1);
        captured(&mut source, &mut Play, Time::md(start));
        let mut anchor = source.slot();
        source.save(&mut anchor).unwrap();
        P2_HITS.set(0);
        for cut in (start + 1_100..start + 62_000).step_by(1_009) {
            let mut play = support::machine(Board::EARLY_NTSC, &rom, 2);
            let mut exact = support::machine(Board::EARLY_NTSC, &rom, 3);
            play.load(&mut anchor).unwrap();
            exact.load(&mut anchor).unwrap();
            let mut reference = Inspect::trace(Silent, TableKind::Exact);
            assert_eq!(
                captured(&mut play, &mut Play, Time::md(cut)),
                captured(&mut exact, &mut reference, Time::md(cut)),
                "output at {cut}"
            );
            assert_eq!(hash(&mut play), hash(&mut exact), "state at {cut}");
            let mut saved = play.slot();
            play.save(&mut saved).unwrap();
            exact.load(&mut saved).unwrap();
            play.load(&mut saved).unwrap();
            let end = Time::md(cut + 3_001);
            assert_eq!(
                captured(&mut play, &mut Play, end),
                captured(&mut exact, &mut reference, end),
                "output after {cut}"
            );
            assert_eq!(hash(&mut play), hash(&mut exact), "state after {cut}");
        }
        assert_eq!(
            P2_HITS.get() & (SOUND_AHEAD | SOUND_RETURNS),
            SOUND_AHEAD | SOUND_RETURNS
        );
    }

    #[test]
    fn z80_ahead_halts_in_time_order_and_wakes_by_reset() {
        // LD HL,$1000 / LD B,10 / INC (HL) / DJNZ / HALT
        let rom = counting_cartridge(&[0x21, 0, 0x10, 0x06, 10, 0x34, 0x10, 0xfd, 0x76], |rom| {
            support::write(rom, 0xa1_1200, 0, true);
            support::emit(rom, &[0x4e71; 16]);
            support::write(rom, 0xa1_1200, 0x100, true);
        });
        P2_HITS.set(0);
        let play = play_agrees(&rom, (1..160).map(|n| n * 4_999));
        assert_ne!(P2_HITS.get() & SOUND_AHEAD, 0);
        assert!(play.machine.sys.island.board.sound.bytes()[0x1000] > 10);
    }

    #[test]
    fn z80_ahead_takes_the_vertical_interrupt_in_time_order() {
        // LD SP,$1F00 / IM 1 / EI / HALT / LD HL,$1000 / LD B,$20 /
        // INC (HL) / INC HL / DJNZ / JR to HALT. The handler is EI / RET.
        let mut z80 = [0; 0x3a];
        z80[..18].copy_from_slice(&[
            0x31, 0, 0x1f, 0xed, 0x56, 0xfb, 0x76, 0x21, 0, 0x10, 0x06, 0x20, 0x34, 0x23, 0x10,
            0xfc, 0x18, 0xf4,
        ]);
        z80[0x38..].copy_from_slice(&[0xfb, 0xc9]);
        let rom = counting_cartridge(&z80, |_| ());
        let play = play_agrees(&rom, (1..13).map(|n| n * 233_333));
        assert_ne!(play.machine.sys.island.board.sound.bytes()[0x1000], 0);
    }
    #[test]
    fn z80_keeps_its_window_while_the_68000_is_stopped() {
        let rom = stopping_cartridge();
        for step in [10_007, 97_001] {
            P2_HITS.set(0);
            let play = play_agrees(
                &rom,
                (1..).map(|n| n * step).take_while(|&at| at < 1_500_000),
            );
            assert_ne!(P2_HITS.get() & MAIN_STOPPED, 0, "step {step}");
            let work = play.machine.sys.island.board.work.bytes();
            assert!(work[5] > 1, "the interrupts end each stop: {}", work[5]);
        }
    }

    #[test]
    fn a_68000_that_keeps_the_z80_bus_matches_exact() {
        let rom = bus_holding_cartridge();
        for step in [10_007, 97_001] {
            P2_HITS.set(0);
            let play = play_agrees(
                &rom,
                (1..).map(|n| n * step).take_while(|&at| at < 1_500_000),
            );
            assert_ne!(P2_HITS.get() & SOUND_OFF_BUS, 0, "step {step}");
            let work = play.machine.sys.island.board.work.bytes();
            assert!(work[4] > 1, "the bus was kept more than once: {}", work[4]);
        }
    }

    /// The header of the cartridge, and work RAM where the source address
    /// leaves its window of 128 KiB and returns to the counter.
    const DMA_SOURCES: [u32; 2] = [0x100 / 2, 0xff_ffc0 / 2];

    #[test]
    fn a_dma_that_takes_its_words_in_one_turn_matches_exact() {
        for (source, display, stop) in [
            (DMA_SOURCES[0], true, false),
            (DMA_SOURCES[1], false, false),
            (DMA_SOURCES[1], true, true),
            (DMA_SOURCES[0], false, true),
        ] {
            let rom = dma_cartridge(source, display, stop);
            // Cuts inside each burst, and bursts as long as they get.
            for (step, end) in [(1_009, 300_000), (97_001, 1_500_000)] {
                BURSTS_STARTED.set(0);
                play_agrees(&rom, (1..).map(|n| n * step).take_while(|&at| at < end));
                let bursts = BURSTS_STARTED.get();
                assert!(bursts > 8, "{source:x} {display} {stop} {step}: {bursts}");
            }
        }
    }

    #[test]
    fn a_dma_resumes_in_either_policy() {
        for source in DMA_SOURCES {
            resumes_in_either_policy(&dma_cartridge(source, true, false), |s| {
                s.machine.sys.island.board.state.reservations[0].held_by(2)
            });
        }
    }

    #[test]
    fn a_stopped_68000_resumes_in_either_policy() {
        resumes_in_either_policy(&stopping_cartridge(), |s| {
            s.machine.sys.island.board.state.mode[0] == Mode::Dormant
        });
    }

    #[test]
    fn a_z80_off_its_bus_resumes_in_either_policy() {
        resumes_in_either_policy(&bus_holding_cartridge(), |s| {
            let s = &s.machine.sys.island.board.state;
            s.mode[1] == Mode::Dormant && s.busreq.level != 0
        });
    }

    fn resumes_in_either_policy(rom: &[u8], sleeps: impl Fn(&crate::System<crate::Md>) -> bool) {
        let mut source = support::machine(Board::EARLY_NTSC, rom, 1);
        let mut play = support::machine(Board::EARLY_NTSC, rom, 2);
        let mut exact = support::machine(Board::EARLY_NTSC, rom, 3);
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        let mut asleep = 0;
        for cut in (700_000..1_100_000).step_by(33_331) {
            captured(&mut source, &mut Play, Time::md(cut));
            asleep += u32::from(sleeps(&source));
            let mut saved = source.slot();
            source.save(&mut saved).unwrap();
            play.load(&mut saved).unwrap();
            exact.load(&mut saved).unwrap();
            let end = Time::md(cut + 23_003);
            assert_eq!(
                captured(&mut play, &mut Play, end),
                captured(&mut exact, &mut reference, end),
                "output after {cut}"
            );
            assert_eq!(hash(&mut play), hash(&mut exact), "state after {cut}");
        }
        assert!(asleep > 2, "cuts while a CPU sleeps or waits: {asleep}");
    }
    fn device_cartridge() -> alloc::vec::Vec<u8> {
        let mut rom = support::header();
        support::sound_boot(
            &mut rom,
            &[
                0x3e, 0x22, 0x32, 0, 0x40, 0x3e, 8, 0x32, 1, 0x40, 0x3a, 0, 0x40, 0x3a, 0, 0x80,
                0x32, 0, 0x10, 0x18, 0xeb,
            ],
        );
        support::emit(
            &mut rom,
            &[
                0x33fc, 0x4000, 0x00c0, 4, 0x33fc, 0x4000, 0x00c0, 4, 0x33fc, 0x1234, 0x00c0, 0,
                0x3039, 0x00c0, 4, 0x3239, 0x00c0, 8, 0x3439, 0x00a1, 0, 0xc0c1, 0x60d2,
            ],
        );
        rom
    }

    #[test]
    fn device_windows_match_exact_and_resume_at_each_carried_milestone() {
        let rom = device_cartridge();
        for reverse in [false, true] {
            let board = Board {
                reverse_priority: reverse,
                ..Board::EARLY_NTSC
            };
            let start = Time::md(40_000);
            let mut probe = support::machine(board, &rom, 1);
            captured(&mut probe, &mut Play, start);
            let mut anchor = probe.slot();
            probe.save(&mut anchor).unwrap();
            P2_HITS.set(0);
            captured(&mut probe, &mut Play, Time::md(start.edge + 100_000));
            probe.load(&mut anchor).unwrap();
            let mut timings = alloc::vec::Vec::new();
            let mut seen = 0u16;
            for edge in (start.edge + 21..start.edge + 100_000).step_by(21) {
                captured(&mut probe, &mut Play, Time::md(edge));
                let state = &probe.machine.sys.island.board.state;
                for i in 0..2 {
                    let record = &state.transactions[i];
                    if record.phase() != RecordPhase::Granted {
                        continue;
                    }
                    let route = state.route(i);
                    let bit = match route.target {
                        super::super::Target::Ym if record.req().kind.is_write() => 1,
                        super::super::Target::Ym => 2,
                        super::super::Target::Cartridge if i == 1 => 4,
                        super::super::Target::VdpData => 8,
                        super::super::Target::VdpStatus if record.req().kind.is_write() => 16,
                        super::super::Target::VdpStatus => 32,
                        super::super::Target::VdpCounter => 64,
                        super::super::Target::Io | super::super::Target::Version => 128,
                        _ => 0,
                    };
                    if bit != 0 && seen & bit == 0 {
                        seen |= bit;
                        timings.push(record.timing());
                    }
                }
                if seen == 255 && P2_HITS.get() & 4095 == 4095 {
                    break;
                }
            }
            assert_eq!(seen, 255, "carried device milestones reverse={reverse}");
            assert_eq!(
                P2_HITS.get() & 4095,
                4095,
                "P2 path coverage reverse={reverse}"
            );
            for timing in timings {
                let mut cuts = alloc::vec![
                    timing.grant,
                    timing.grant + 1,
                    timing.effect.unwrap() - 1,
                    timing.effect.unwrap(),
                    timing.effect.unwrap() + 1,
                    timing.end.unwrap(),
                    timing.end.unwrap() + 1
                ];
                if let top_bus::SampleAt::At(at) = timing.sample {
                    cuts.extend([at - 1, at, at + 1]);
                }
                cuts.sort_unstable();
                cuts.dedup();
                for cut in cuts {
                    let mut fast = support::machine(board, &rom, 2);
                    let mut exact = support::machine(board, &rom, 3);
                    fast.load(&mut anchor).unwrap();
                    exact.load(&mut anchor).unwrap();
                    let mut reference = Inspect::trace(Silent, TableKind::Exact);
                    assert_eq!(
                        captured(&mut fast, &mut Play, Time::md(cut)),
                        captured(&mut exact, &mut reference, Time::md(cut))
                    );
                    assert_eq!(
                        hash(&mut fast),
                        hash(&mut exact),
                        "device cut {cut} reverse={reverse}"
                    );
                    let mut saved = fast.slot();
                    fast.save(&mut saved).unwrap();
                    fast.load(&mut saved).unwrap();
                    exact.load(&mut saved).unwrap();
                    assert_eq!(
                        captured(&mut fast, &mut Play, Time::md(cut + 997)),
                        captured(&mut exact, &mut reference, Time::md(cut + 997))
                    );
                    assert_eq!(
                        hash(&mut fast),
                        hash(&mut exact),
                        "device reload {cut} reverse={reverse}"
                    );
                }
            }
        }
    }

    #[test]
    fn p2_discovery_effect_and_certification_mutants_are_detected() {
        for mutant in [0, 3] {
            let failed = std::panic::catch_unwind(|| {
                fixture(|r| {
                    port::<0>(
                        r,
                        kernel::Cut {
                            at: 315,
                            bound: 316,
                            peer: if mutant == 0 { 315 } else { 316 },
                        },
                        |p| {
                            // Exercise a local start: discovery no longer grants non-local ROM writes.
                            let addr = if mutant == 0 { 0xff_0000 } else { 0xa1_1100 };
                            P2_MUTANT.set(mutant);
                            assert_eq!(
                                p.cycle(&req(
                                    MAIN,
                                    CycleKind::Write,
                                    addr,
                                    top_bus::Size::Word,
                                    315
                                )),
                                Access::Posted
                            );
                        },
                    );
                });
            });
            P2_MUTANT.set(255);
            assert!(failed.is_err(), "P2 mutant {mutant} survived");
        }
        for mutant in [1, 2] {
            let failed = std::panic::catch_unwind(|| {
                let rom = device_cartridge();
                let mut fast = support::machine(Board::EARLY_NTSC, &rom, 1);
                let mut exact = support::machine(Board::EARLY_NTSC, &rom, 2);
                P2_MUTANT.set(mutant);
                captured(&mut fast, &mut Play, Time::md(140_000));
                P2_MUTANT.set(255);
                captured(
                    &mut exact,
                    &mut Inspect::trace(Silent, TableKind::Exact),
                    Time::md(140_000),
                );
                assert_eq!(hash(&mut fast), hash(&mut exact));
            });
            P2_MUTANT.set(255);
            assert!(failed.is_err(), "P2 mutant {mutant} survived");
        }
    }
    #[test]
    fn closed_device_certificate_excludes_control_handoffs_fifo_waits_and_dma_triggers() {
        use super::super::Target;
        let rom = device_cartridge();
        let mut machine = support::machine(Board::EARLY_NTSC, &rom, 1);
        let chips = &mut machine.machine.sys.chips;
        let route = |target| super::super::Route {
            target,
            address: 0,
            buses: 1,
        };
        for target in [
            Target::BusRequest,
            Target::Reset,
            Target::Bank,
            Target::MemoryMode,
            Target::BootSelect,
            Target::Signature,
            Target::Float,
        ] {
            assert!(!chips.play_closed_cycle(
                route(target),
                &req(MAIN, CycleKind::Write, 0, top_bus::Size::Word, 315)
            ));
        }
        for kind in [
            CycleKind::Iack,
            CycleKind::Pin,
            CycleKind::RmwRead,
            CycleKind::RmwWrite,
        ] {
            assert!(!chips.play_closed_cycle(
                route(Target::Ym),
                &req(MAIN, kind, 0, top_bus::Size::Word, 315)
            ));
        }
        assert!(!chips.play_closed_cycle(
            route(Target::Io),
            &req(MAIN, CycleKind::Write, 0, top_bus::Size::Byte, 315)
        ));
        assert!(!chips.play_closed_cycle(
            route(Target::Cartridge),
            &req(SOUND, CycleKind::Write, 0x8000, top_bus::Size::Byte, 315)
        ));
        let mut write = req(MAIN, CycleKind::Write, 0xc0_0004, top_bus::Size::Word, 315);
        chips.console.vdp.write_control(0x8114); // Enable the existing DMA decoder.
        chips.console.vdp.write_control(0x9780); // Fill mode.
        chips.console.vdp.write_control(0x4000);
        write.data = 0x80;
        assert!(!chips.play_closed_cycle(route(Target::VdpStatus), &write));
        chips.console.vdp.write_control(0x80);
        assert_eq!(
            chips.console.vdp.dma_phase(),
            top_vdp::DmaPhase::AwaitFillWord
        );
        assert!(!chips.play_closed_cycle(route(Target::VdpData), &write));
        let mut machine = support::machine(Board::EARLY_NTSC, &rom, 2);
        let chips = &mut machine.machine.sys.chips;
        for _ in 0..4 {
            assert!(chips.console.vdp.write_data(0));
        }
        assert!(!chips.play_closed_cycle(route(Target::VdpData), &write));
    }
}

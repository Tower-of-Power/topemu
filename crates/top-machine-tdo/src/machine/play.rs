// SPDX-License-Identifier: MPL-2.0
//! The opt-in Play schedule of the 3DO (ADR-0026, "Opt-in Play execution
//! profile"), on the same machine and state layouts as Exact.
//!
//! ## Rules
//!
//! 1. Time is divided into turns of [`TURN_TICKS`] 25 MHz ticks, anchored to
//!    power-on. The ARM60 multiplier does not change their length. A field
//!    edge also ends a turn and leaves the grid as it is.
//! 2. ARM60 runs alone inside a turn, on RAM and ROM. At the boundary every
//!    device deadline before it is served in time order, in the six steps of
//!    the Exact schedule, with its own timestamp.
//! 3. Before an ARM60 access to anything else, all devices are served up to
//!    and including the tick of the access. Work that the access makes
//!    possible starts at that same tick. The grid does not move.
//! 4. ARM60 and DMA do not meet on the bus, so each pays for the other. The
//!    bus time granted to DMA in a service holds back ARM60's next request.
//!    CEL waits for one ARM60 cycle after a full burst, and in a pause between
//!    pixels until the first end of a cycle at which it is ready. A cycle is
//!    [`ARM_CYCLE_TICKS`], and ARM60 is off the bus in one pause out of
//!    [`ARM_IDLE_SLOT`]. The other channels wait for each other only. CEL does
//!    not leave a slot free for a pending `nFIQ`.
//! 5. A deferred soft reset is served at its own tick. A watchdog reset found
//!    while serving devices reaches ARM60 at the tick being served up to.
//! 6. A cut serves no device. Every device keeps its own position in the state,
//!    so a run gives the same result however it is split. Eligible DMA is
//!    always granted by the event or access that made it eligible, so no
//!    scheduler cursor has to be saved.
//! 7. The dots of the current line are produced at the end of the line, at a
//!    field edge or before an ARM60 access outside memory, unless that access
//!    is listed in `raster_access.rs` as unable to see or change the raster.
//! 8. The state at a cut is canonical: how far the line has been drawn follows
//!    from the state alone, not from how long the engine let dots wait. Before a
//!    run returns, the dots are produced up to the cut, or up to a pending PBUS
//!    load before it. That load can arm a light gun, which then looks for the
//!    beam from the last dot on, so dots past it could hide a hit. States from
//!    before this rule can have dots waiting, and go on the same way.
//!
//! ## Known unknowns
//!
//! Rule 4 uses averages of the Exact schedule, not of hardware (U-1023).

use super::{
    CelPhase, Exec, Execution, FULL_LINE, Hooks, MADAM_CEL_MASTER_ID, PixelCode, Stage, TURN, Tap,
    TdoArmBus, TdoMachine, VideoOut, XBUS_DMA_MASTER_ID, raster_access::leaves_raster_alone,
};
use top_bus::{Limit, Master, Observer};
use top_madam::CelWindow;
use top_time::TdoTimebase;

/// Turn length in 25 MHz bus ticks.
pub(crate) const TURN_TICKS: u64 = 64;
/// ARM60 bus cycle that a CEL pause waits for, in 25 MHz bus ticks (U-1023).
const ARM_CYCLE_TICKS: u64 = 3;
/// One CEL pause in this many finds ARM60 off the bus (U-1023).
const ARM_IDLE_SLOT: u32 = 5;
/// Behaviour epoch of Play. Its reserved range starts at 1000.
pub(crate) const BEHAVIOUR_EPOCH: u32 = 1002;
/// Names the epoch, the schedule version and [`TURN_TICKS`].
pub(crate) const POLICY: &[u8] = b"tdo/play-1002/schedule-1/turn-64";

/// Whether a CEL pause at `at` finds ARM60 off the bus. Scrambled, because the
/// engine has a rhythm of a few ticks itself.
fn arm_is_idle(at: u64, bus_period: u64) -> bool {
    #[allow(clippy::cast_possible_truncation, reason = "only mixes low bits")]
    let mix = ((at / bus_period) as u32).wrapping_mul(0x9E37_79B1) >> 16;
    mix % ARM_IDLE_SLOT == 0
}

/// Whether nothing watches single CEL beats.
/// Whatever starts to listen to `commit_cel_beat` or `arbitrate_cel` has to be
/// listed here, or it hears nothing in Play.
fn runs_alone<X: Exec, D: Tap>() -> bool {
    #[cfg(test)]
    if crate::play_tests::steps_cel_beats() {
        return false;
    }
    !(X::OBSERVED || X::Obs::DRAW_LIST || D::ENABLED || D::FAULTS || D::RAM_WRITES)
}

const fn turn_period(timebase: TdoTimebase) -> u64 {
    #[allow(clippy::cast_lossless, reason = "const integer widening")]
    let tick = timebase.dspp() as u64;
    tick * TURN_TICKS
}

/// Start of the grid turn that contains `cut`, or `cut` itself on a boundary.
pub(crate) const fn turn_start(cut: u64, timebase: TdoTimebase) -> u64 {
    cut - cut % turn_period(timebase)
}

/// Longest time after a cut that DMA can hold ARM60 off the bus: a service
/// covers at most a turn, and its last beat can end after it.
pub(crate) const fn max_hold(timebase: TdoTimebase) -> u64 {
    2 * turn_period(timebase)
}

impl TdoMachine {
    /// Runs the half-open interval `[from, run.stop_at())` in turns.
    pub(super) fn run_turns<X: Exec, V: VideoOut, D: Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        from: u64,
        video: &mut V,
        debug: &mut D,
    ) -> u64 {
        let horizon = run.stop_at();
        let hooks = run.policy().hooks();
        let mut codes = [PixelCode::rgb888(top_bus::av::SourceId::TdoClio, None); FULL_LINE];
        let mut cursor = from;
        while cursor < horizon {
            let field_edge = self.field_edge().filter(|&edge| edge > cursor);
            let period = turn_period(self.bus.timebase);
            let grid = (cursor / period + 1).saturating_mul(period);
            let end = field_edge.map_or(grid, |edge| edge.min(grid));
            let board = &self.bus.board;
            let reset = board
                .pending_soft_reset
                .then_some(board.soft_reset_at)
                .filter(|&at| at < end);
            let stop = reset.unwrap_or(end).min(horizon);

            if let Some(at) = self.run_arm_turn(run, stop, debug) {
                self.serve_devices(run, at + 1, at, video, debug, &mut codes);
                let flush = !leaves_raster_alone(self.bus.board.in_flight_addr);
                #[cfg(test)]
                let flush = crate::play_tests::counts_as_raster_access(flush);
                if flush {
                    self.flush_turn(at + 1, video, &mut codes, hooks);
                }
                if !self.bus.board.reset_pending_arm {
                    self.run_access(run, at, debug);
                }
                // The access can move the field edge, not the grid.
                continue;
            }
            if stop == horizon && stop != end {
                break;
            }
            if reset == Some(stop) {
                self.serve_devices(run, stop + 1, stop, video, debug, &mut codes);
                continue;
            }
            self.serve_devices(run, end, end, video, debug, &mut codes);
            if field_edge == Some(end) {
                self.flush_turn(end, video, &mut codes, hooks);
            }
            cursor = end;
        }
        self.settle_dots(horizon, video, &mut codes, hooks);
        horizon
    }

    /// Produces the dots that wait at a cut (rule 8).
    fn settle_dots<V: VideoOut>(
        &mut self,
        cut: u64,
        video: &mut V,
        codes: &mut [PixelCode; FULL_LINE],
        hooks: impl Hooks,
    ) {
        #[cfg(test)]
        if crate::play_tests::leaves_dots_waiting() {
            return;
        }
        let load = self.bus.pbus.pending_load();
        self.flush_turn(load.map_or(cut, |edge| edge.min(cut)), video, codes, hooks);
    }

    /// Start tick of the next field while the raster is on the last line.
    fn field_edge(&self) -> Option<u64> {
        let clio = &self.bus.clio;
        (clio.dot_emitted() && clio.vcnt() + 1 == clio.field_lines()).then(|| self.line_edge())
    }

    fn line_edge(&self) -> u64 {
        let clio = &self.bus.clio;
        self.bus
            .board
            .dot_epoch
            .saturating_add(u64::from(clio.line_dots() - clio.hcnt()) * self.bus.dot_period)
    }

    /// Runs ARM60 up to `stop`. Returns the effect tick of an access that
    /// needs the devices, which stays pending.
    fn run_arm_turn<X: Exec, D: Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        stop: u64,
        debug: &mut D,
    ) -> Option<u64> {
        loop {
            let (deferred, stepped) = self.arm_turn_call(run, stop, None, debug);
            if deferred {
                return Some(self.bus.board.in_flight_effect);
            }
            // A debug tap takes the ARM60 context before every phase.
            if !D::ENABLED || !stepped {
                return None;
            }
        }
    }

    /// Completes the access pending at `at`, once the devices are there too.
    fn run_access<X: Exec, D: Tap>(&mut self, run: &mut Execution<'_, X>, at: u64, debug: &mut D) {
        while self.arm_turn_call(run, at + 1, Some(at), debug).1 && D::ENABLED {}
        let grant = self.bus.madam.state().active_dma_effect();
        self.service_cel_internal(run, at);
        self.arbitrate_dma::<X, true>(run, at);
        let taken = self.granted_since(grant, at);
        self.hold_arm(at, taken);
        self.step_xbus_dma(run, at, XBUS_DMA_MASTER_ID, debug);
        self.settle_fiq(at);
    }

    fn arm_turn_call<X: Exec, D: Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        stop: u64,
        serviced: Option<u64>,
        debug: &mut D,
    ) -> (bool, bool) {
        if D::ENABLED {
            debug.arm_context(self.arm.state());
        }
        let _arm = run.policy().hooks().scope(Stage::TdoArm);
        let inputs = self.arm_inputs();
        let mut port = TdoArmBus::<X, D, TURN> {
            bus: &mut self.bus,
            run,
            debug,
            now: stop,
            horizon: stop,
            deferred: false,
            serviced,
            stepped: false,
        };
        let limit = Limit {
            until: stop,
            steps: if D::ENABLED { 1 } else { u32::MAX },
        };
        let _ = if D::ENABLED {
            self.arm.run(&mut port, &inputs, limit)
        } else {
            self.arm.run_play(&mut port, &inputs, limit)
        };
        (port.deferred, port.stepped)
    }

    /// Serves every device deadline before `limit`. ARM60 stands at `arm_at`.
    fn serve_devices<X: Exec, V: VideoOut, D: Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        limit: u64,
        arm_at: u64,
        video: &mut V,
        debug: &mut D,
        codes: &mut [PixelCode; FULL_LINE],
    ) {
        let mut cursor = turn_start(limit - 1, self.bus.timebase);
        let mut taken = 0;
        loop {
            let deferred = self.defers_line();
            let timers = self.bus.clio.timers_enabled();
            let mut end = self.next_device_tick::<true>(cursor, limit, timers, false);
            let raster = if deferred {
                self.line_edge()
            } else {
                let beam = self.bus.pbus.next_beam_edge(
                    &self.bus.clio,
                    self.bus.board.dot_epoch,
                    self.bus.timebase,
                );
                end = beam.map_or(end, |edge| edge.max(cursor).min(end));
                let dot = self.next_dot_tick();
                if dot < end && self.skip_blank_dot_run(run, end, video) {
                    continue;
                }
                dot
            };
            end = end.min(raster.max(cursor));
            // DSPP issue and CEL beats up to that deadline are independent of
            // each other. A DSPP event becomes the deadline.
            let dspp_end = self.dspp_window_end::<X, D>(end, limit);
            let at = self
                .run_dspp_window(dspp_end, run.policy().hooks())
                .unwrap_or(end)
                .max(cursor);
            taken += self.run_cel_beats(run, cursor, at, debug);
            if at >= limit {
                break;
            }
            let sync_raster = !deferred
                || at == raster
                || self.bus.board.pending_soft_reset && self.bus.board.soft_reset_at <= at
                || self.bus.pbus.next_edge() == Some(at)
                || self.bus.madam.state().pbus_effect() == Some(at);
            if deferred && sync_raster {
                self.flush_scanline_before(at, video, codes, run.policy().hooks());
            }
            let grant = self.bus.madam.state().active_dma_effect();
            self.service_scheduled_edge::<X, V, D, true>(run, at, video, debug, sync_raster);
            taken += self.granted_since(grant, at);
            cursor = at + 1;
        }
        self.hold_arm(arm_at, taken);

        let xbus = self.bus.xbus.state();
        if xbus.dma_armed && xbus.dma_active {
            // Finishes a descriptor that has no beat left to wait for.
            self.step_xbus_dma(run, limit - 1, XBUS_DMA_MASTER_ID, debug);
            self.settle_fiq(limit - 1);
        }
        self.advance_clio_timers_to(limit, false);

        let release = arm_at.saturating_add(self.bus.bus_period);
        let board = &mut self.bus.board;
        if board.reset_pending_arm && board.reset_since < arm_at {
            board.reset_since = arm_at;
            board.reset_released = Some(release);
        }
    }

    /// Steps the CEL engine through its deadlines before `end`. Returns the
    /// bus time it was granted.
    #[inline]
    fn run_cel_beats<X: Exec, D: Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        mut cursor: u64,
        end: u64,
        debug: &mut D,
    ) -> u64 {
        let mut taken = 0;
        if self.bus.madam.state().cel_phase() == CelPhase::Idle {
            return taken;
        }
        if runs_alone::<X, D>() {
            return self.run_cel_alone(run, cursor, end);
        }
        while let Some(at) = self.next_cel_tick::<true>(cursor).filter(|&at| at < end) {
            // A DMA beat of another channel is a device deadline, so the
            // engine owns the bus or finds it free here.
            self.commit_cel_beat(run, at, debug);
            self.yield_cel(at);
            self.service_cel_internal(run, at);
            if self.bus.madam.state().active_dma_effect().is_none() {
                self.arbitrate_cel::<X, true>(run, at);
                taken += self.granted_since(None, at);
            }
            cursor = at + 1;
        }
        taken
    }

    /// The same steps as the loop above, without a way back to the board after
    /// each of them.
    fn run_cel_alone<X: Exec>(&mut self, run: &mut Execution<'_, X>, from: u64, end: u64) -> u64 {
        let madam = self.bus.madam.state();
        let other_dma = madam.pbus_effect().max(madam.audio_effect());
        let bus_period = self.bus.bus_period;
        let window = CelWindow {
            from,
            end,
            bus_free: other_dma.unwrap_or(0),
            bus_period,
            cpu_cycle: ARM_CYCLE_TICKS * bus_period,
            fiq: self.bus.board.fiq_line,
        };
        #[cfg(test)]
        let step = crate::play_tests::log_cel_step;
        #[cfg(not(test))]
        let step = |_, _, _| {};
        // The batch already returns its committed beat count. Profiling can
        // keep the same MADAM loop as an ordinary turn.
        let hooks = run.policy().hooks();
        let _cel = super::enter(hooks, Stage::TdoCel, || {
            self.next_cel_tick::<true>(from).is_some_and(|at| at < end)
        });
        let done = self.bus.madam.run_cel_alone(
            window,
            &mut self.bus.dram,
            &mut self.bus.vram,
            |at| arm_is_idle(at, bus_period),
            step,
        );
        if done.beats != 0 {
            hooks.work(Stage::TdoCel, done.beats);
        }
        run.count(|c| c.masters[usize::from(MADAM_CEL_MASTER_ID)].cycles += done.beats);
        done.taken
    }

    /// Lets the engine wait as long as ARM60 makes it wait under Exact.
    #[inline]
    pub(super) fn yield_cel(&mut self, at: u64) {
        let period = self.bus.bus_period;
        self.bus
            .madam
            .yield_cel_to_cpu(at, ARM_CYCLE_TICKS * period, || arm_is_idle(at, period));
    }

    /// Bus time of the DMA beat granted at `at`, if it is not `before`.
    fn granted_since(&self, before: Option<u64>, at: u64) -> u64 {
        let grant = self.bus.madam.state().active_dma_effect();
        grant.filter(|_| grant != before).map_or(0, |end| end - at)
    }

    /// Holds ARM60's next bus request back by the bus time DMA took.
    fn hold_arm(&mut self, at: u64, taken: u64) {
        if taken != 0 {
            let held = &mut self.bus.board.arm_retry_at;
            *held = Some(held.map_or(at, |edge| edge.max(at)) + taken);
        }
    }

    /// Whether the dots left on this line can wait for its end.
    fn defers_line(&self) -> bool {
        self.bus.clio.dot_emitted() && self.bus.clio.vint_sampled() && !self.bus.pbus.armed_guns()
    }

    fn flush_turn<V: VideoOut>(
        &mut self,
        limit: u64,
        video: &mut V,
        codes: &mut [PixelCode; FULL_LINE],
        hooks: impl Hooks,
    ) {
        if self.defers_line() {
            self.flush_scanline_before(limit, video, codes, hooks);
        }
    }
}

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
//! 4. No DMA channel waits for ARM60 and ARM60 waits for none. The channels
//!    still exclude each other. CEL does not leave a bus slot free for a
//!    pending `nFIQ`, because ARM60 does not need one.
//! 5. A deferred soft reset is served at its own tick. A watchdog reset found
//!    while serving devices reaches ARM60 at the tick being served up to.
//! 6. A cut serves nothing. Every device keeps its own position in the state,
//!    so a run gives the same result however it is split. Eligible DMA is
//!    always granted by the event or access that made it eligible, so no
//!    scheduler cursor has to be saved.
//! 7. The dots of the current line are produced at the end of the line, at a
//!    field edge or before an access outside memory. Nothing else can see
//!    them.
//!
//! ## Known unknowns
//!
//! The bus time that DMA takes from ARM60 is not charged (U-1023).

use super::{
    CelPhase, Exec, Execution, FULL_LINE, PixelCode, TURN, Tap, TdoArmBus, TdoMachine, VideoOut,
    XBUS_DMA_MASTER_ID,
};
use top_bus::{Limit, Master};
use top_time::TdoTimebase;

/// Turn length in 25 MHz bus ticks.
pub(in crate::tdo) const TURN_TICKS: u64 = 64;
/// First behaviour epoch of the range reserved for Play.
pub(in crate::tdo) const BEHAVIOUR_EPOCH: u32 = 1000;
/// Names the epoch, the schedule version and [`TURN_TICKS`].
pub(in crate::tdo) const POLICY: &[u8] = b"tdo/play-1000/schedule-1/turn-64";

const fn turn_period(timebase: TdoTimebase) -> u64 {
    #[allow(clippy::cast_lossless, reason = "const integer widening")]
    let tick = timebase.dspp() as u64;
    tick * TURN_TICKS
}

/// Start of the grid turn that contains `cut`, or `cut` itself on a boundary.
pub(in crate::tdo) const fn turn_start(cut: u64, timebase: TdoTimebase) -> u64 {
    cut - cut % turn_period(timebase)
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
                self.flush_turn(at + 1, video, &mut codes);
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
                self.flush_turn(end, video, &mut codes);
            }
            cursor = end;
        }
        horizon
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
        self.service_cel_internal(run, at);
        self.arbitrate_dma::<X, true>(run, at);
        self.step_xbus_dma(run, at, XBUS_DMA_MASTER_ID);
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
        let _ = self.arm.run(&mut port, &inputs, limit);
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
            let at = self.run_dspp_window(end).unwrap_or(end).max(cursor);
            self.run_cel_beats(run, cursor, at, debug);
            if at >= limit {
                break;
            }
            let sync_raster = !deferred
                || at == raster
                || self.bus.board.pending_soft_reset && self.bus.board.soft_reset_at <= at
                || self.bus.pbus.next_edge() == Some(at)
                || self.bus.madam.state().pbus_effect() == Some(at);
            if deferred && sync_raster {
                self.flush_scanline_before(at, video, codes);
            }
            self.service_scheduled_edge::<X, V, D, true>(run, at, video, debug, sync_raster);
            cursor = at + 1;
        }

        let xbus = self.bus.xbus.state();
        if xbus.dma_armed && xbus.dma_active {
            // Finishes a descriptor that has no beat left to wait for.
            self.step_xbus_dma(run, limit - 1, XBUS_DMA_MASTER_ID);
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

    /// Steps the CEL engine through its deadlines before `end`.
    #[inline]
    fn run_cel_beats<X: Exec, D: Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        mut cursor: u64,
        end: u64,
        debug: &mut D,
    ) {
        if self.bus.madam.state().cel_phase() == CelPhase::Idle {
            return;
        }
        while let Some(at) = self.next_cel_tick::<true>(cursor).filter(|&at| at < end) {
            // A DMA beat of another channel is a device deadline, so the
            // engine owns the bus or finds it free here.
            self.commit_cel_beat(run, at, debug);
            self.service_cel_internal(run, at);
            if self.bus.madam.state().active_dma_effect().is_none() {
                self.arbitrate_cel::<X, true>(run, at);
            }
            cursor = at + 1;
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
    ) {
        if self.defers_line() {
            self.flush_scanline_before(limit, video, codes);
        }
    }
}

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
//! 6. A cut serves nothing. Every device keeps its own position in the state,
//!    so a run gives the same result however it is split. Eligible DMA is
//!    always granted by the event or access that made it eligible, so no
//!    scheduler cursor has to be saved.
//! 7. A DSPP program runs from its restart to its sleep in one go, within the
//!    clocks of its frame. Its FIFOs are served from RAM as it is at that
//!    service, with the addresses, reloads and interrupts of the audio DMA
//!    channels, and the bus time of the words is charged to ARM60. The noise
//!    and the frame counter keep to the clocks the program used, so ARM60 can
//!    read them, the output, the FIFO status and the semaphore up to a frame
//!    early. Its writes to the DSPP take effect in the next frame. FIFO
//!    requests at any other time use the bus. Without a restart source the
//!    program issues clock by clock.
//! 8. The dots of the current line are produced at the end of the line, at a
//!    field edge or before an access outside memory. Nothing else can see
//!    them.
//!
//! ## Known unknowns
//!
//! Rule 4 uses averages of the Exact schedule, not of hardware (U-1023).

use super::{
    CelPhase, EO_CRC_BASE, Exec, Execution, FULL_LINE, Hooks, PixelCode, Stage, TURN, Tap,
    TdoArmBus, TdoMachine, VideoOut, XBUS_DMA_MASTER_ID,
};
use crate::faults;
use top_bus::{Limit, Master};
use top_time::TdoTimebase;

/// Turn length in 25 MHz bus ticks.
pub(crate) const TURN_TICKS: u64 = 64;
/// ARM60 bus cycle that a CEL pause waits for, in 25 MHz bus ticks (U-1023).
const ARM_CYCLE_TICKS: u64 = 3;
/// One CEL pause in this many finds ARM60 off the bus (U-1023).
const ARM_IDLE_SLOT: u32 = 5;
/// Most DSPP clocks that a program runs ahead in one go. A 44.1 kHz frame has
/// 567. A longer frame goes on from the next service.
const MAX_PROGRAM_TICKS: u64 = 4096;
/// Behaviour epoch, in the range from 1000 that is reserved for Play.
pub(crate) const BEHAVIOUR_EPOCH: u32 = 1001;
/// Names the epoch, the schedule version and [`TURN_TICKS`].
pub(crate) const POLICY: &[u8] = b"tdo/play-1001/schedule-2/turn-64";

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

/// Longest time that the DSPP can stand ahead of a cut.
pub(crate) const fn max_dspp_lead(timebase: TdoTimebase) -> u64 {
    #[allow(clippy::cast_lossless, reason = "const integer widening")]
    let tick = timebase.dspp() as u64;
    tick * MAX_PROGRAM_TICKS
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
        let mut taken = 0;
        loop {
            taken += self.run_dspp_program(run, debug);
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
            let at = self
                .run_dspp_window(end, run.policy().hooks())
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
                self.flush_scanline_before(at, video, codes);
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

    /// Runs an awake DSPP program to its sleep, at most to the end of its
    /// frame, and serves its FIFOs from RAM as it goes. The DSPP then stands
    /// ahead of the other devices, at `dspp_next_tick`. Returns the bus time of
    /// the words moved.
    ///
    /// Without a frame to end (no restart source) it does nothing, and the
    /// program issues in the windows between device deadlines.
    #[inline]
    fn run_dspp_program<X: Exec, D: Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        debug: &mut D,
    ) -> u64 {
        if self.dspp_is_quiescent() {
            return 0;
        }
        let start = self.bus.audio.dspp_next_tick;
        let period = self.bus.dspp_period;
        let dspp = &self.bus.dspp;
        let frame_ticks = if dspp.audlock() {
            if !self.bus.clio.audout_enabled() {
                return 0;
            }
            // The clocks before the restart edge, which takes its own.
            let left = self.bus.audio.next_dac_tick.saturating_sub(start);
            left.div_ceil(period)
        } else if dspp.peek_eo(0x3EF) != 0 {
            u64::from(dspp.peek_counter())
        } else {
            return 0;
        };
        let mut ticks = frame_ticks.min(MAX_PROGRAM_TICKS);
        if ticks == 0 {
            return 0;
        }

        let hooks = run.policy().hooks();
        let _dspp = hooks.scope(Stage::TdoDspp);
        let madam = self.bus.madam.state();
        if madam.audio_beats_left() != 0 {
            // A granted beat has moved nothing yet. The program's own service
            // takes its word.
            let gap = madam.audio_gap_until();
            self.bus.madam.finish_audio_burst(gap);
        }
        let errors = self.bus.dspp.fifo_errors();
        let mut words = self.serve_dspp_fifos(run, debug, start);
        while ticks != 0 {
            let result = self.bus.dspp.run_to_sleep(ticks);
            hooks.work(Stage::TdoDspp, result.ticks);
            ticks -= result.ticks;
            let next = &mut self.bus.audio.dspp_next_tick;
            *next = next.saturating_add(result.ticks.saturating_mul(period));
            let Some(events) = result.event else {
                break;
            };
            let restarted = events.frame.is_some();
            self.apply_dspp_events(events);
            words += self.serve_dspp_fifos(run, debug, start);
            if restarted {
                // The program shortened its own frame.
                break;
            }
        }
        if D::FAULTS {
            let rising = self.bus.dspp.fifo_errors() & !errors;
            faults::fifo_faults(debug, start, rising);
        }
        self.bus.sync_dspp_to_clio();
        words * 2 * self.bus.bus_period
    }

    /// Moves audio words between RAM and every enabled FIFO that asks for a
    /// burst, in channel order, until none does. Returns the words moved.
    fn serve_dspp_fifos<X: Exec, D: Tap>(
        &mut self,
        run: &mut Execution<'_, X>,
        debug: &mut D,
        at: u64,
    ) -> u64 {
        let mut words = 0;
        let mut refused = 0;
        loop {
            let enabled = self.bus.clio.audio_dma_enables() & !refused;
            let eligible = self.bus.dspp.enabled_fifo_dma_requests(enabled);
            if eligible == 0 {
                return words;
            }
            let bit = eligible.trailing_zeros();
            let crc = u8::try_from(bit).unwrap_or(0);
            let burst = self.audio_burst_words(crc);
            if burst == 0 {
                refused |= 1 << bit;
            }
            for _ in 0..burst {
                let Some(beat) = self.bus.madam.take_audio_word(crc) else {
                    let output = crc >= EO_CRC_BASE;
                    self.bus.clio.latch_badbits_nfw(crc, output);
                    if output {
                        let channel = usize::from(crc - EO_CRC_BASE);
                        self.bus.dspp.clear_eo_flush(channel);
                    }
                    refused |= 1 << bit;
                    break;
                };
                let data = self.bus.apply_audio_dma_beat(beat);
                self.report_audio_beat(run, debug, beat, data, at);
                words += 1;
                if beat.eod {
                    break;
                }
            }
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

    /// Lets the engine wait as long as ARM60 makes it wait under Exact.
    pub(super) fn yield_cel(&mut self, at: u64) {
        let period = self.bus.bus_period;
        // Scrambled, because the engine has a rhythm of a few ticks itself.
        #[allow(clippy::cast_possible_truncation, reason = "only mixes low bits")]
        let mix = ((at / period) as u32).wrapping_mul(0x9E37_79B1) >> 16;
        let idle = mix % ARM_IDLE_SLOT == 0;
        self.bus
            .madam
            .yield_cel_to_cpu(at, ARM_CYCLE_TICKS * period, idle);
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
    ) {
        if self.defers_line() {
            self.flush_scanline_before(limit, video, codes);
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
//! X25M ticks, frame edges and the public chip interface.

use top_state::{MemBlock, StateError, Stateful};

use crate::state::{DEFAULT_RELOAD, FRAME_TAIL};
use crate::{CHUNK, DAC_CHANNELS, DsppState, PipelineState, VERSION};

/// A frame boundary's DAC output and overrun indication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The pair transferred out at the boundary, in left/right order.
    pub pcm: [i16; DAC_CHANNELS],
    /// Fetch had yet to reach `SLEEP`, so the pipeline hard-restarted.
    pub overrun: bool,
}

/// Events for the board to consume at the current X25M tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickEvents {
    /// Output at a frame-restart boundary, if one occurred.
    pub frame: Option<Frame>,
    /// Interrupt word written on this tick, if any.
    pub interrupt: Option<u16>,
    /// EI channels whose final queued sample was consumed with EOD set.
    pub ei_drained: u16,
    /// Whether EI was read or EO was written or flushed.
    pub fifo_activity: bool,
}

/// Result of a bounded X25M run with no external AUDWS edge.
pub struct TickRun {
    /// Number of edges advanced.
    pub ticks: u64,
    /// Whether pipeline or frame state could have changed.
    pub issued: bool,
    /// The event that ended the run early, if any.
    pub event: Option<TickEvents>,
}

/// Standalone DSPP. The board supplies X25M ticks and AUDWS edges and
/// processes DMA after issue when they share an edge.
pub struct Dspp {
    pub(crate) state: DsppState,
    // Derived from the saved promotion latches: the EI channels with one to
    // publish. Most ticks have none.
    pub(crate) promotions: u16,
    // Events of the current tick.
    pub(crate) ei_drained: u16,
    pub(crate) fifo_activity: bool,
    pub(crate) interrupt: Option<u16>,
    // Ends a run after the current tick: an event, or a new restart source.
    pub(crate) stop: bool,
    pub(crate) fifo_errors: u32,
    // Derived from the saved queues: the DMA request lines. Every write to a
    // queue or a flush flag refreshes its line.
    pub(crate) fifo_requests: u32,
}

impl Dspp {
    /// Initializes a cold chip with its run gate closed.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: DsppState::power_on(),
            promotions: 0,
            ei_drained: 0,
            fifo_activity: false,
            interrupt: None,
            stop: false,
            fifo_errors: 0,
            fifo_requests: crate::fifo::EMPTY_FIFO_REQUESTS,
        }
    }

    /// Borrows the complete snapshot without changing the execution frontier.
    #[must_use]
    pub const fn state(&self) -> &DsppState {
        &self.state
    }

    /// Constructs a chip at a saved tick boundary.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if validation of the snapshot fails.
    pub fn from_state(state: &DsppState) -> Result<Self, StateError> {
        state.validate()?;
        let mut chip = Self::power_on();
        chip.restore(state);
        Ok(chip)
    }

    /// Replaces the chip state after validation.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if validation fails. The running chip is preserved.
    pub fn load_state(&mut self, state: &DsppState) -> Result<(), StateError> {
        state.validate()?;
        self.restore(state);
        Ok(())
    }

    fn restore(&mut self, state: &DsppState) {
        self.state = *state;
        self.promotions = state
            .ei_fifo
            .iter()
            .enumerate()
            .fold(0, |mask, (channel, fifo)| {
                mask | u16::from(fifo.promotion.is_some()) << channel
            });
        self.clear_events();
        self.fifo_errors = state.fifo_error_mask();
        self.fifo_requests = state.fifo_request_mask();
    }

    /// Reads the current deterministic noise word.
    #[must_use]
    #[inline]
    pub const fn noise(&self) -> u16 {
        self.state.noise
    }

    /// Reads PC, instruction, operand and compute pipeline state passively.
    #[must_use]
    pub const fn peek_pipeline(&self) -> &PipelineState {
        &self.state.pipeline
    }

    /// Indicates whether the host has opened the DSPP run gate.
    #[must_use]
    pub const fn running(&self) -> bool {
        self.state.running
    }

    /// Opens or closes the run gate. A closed gate suspends the pipeline.
    pub fn set_running(&mut self, running: bool) {
        self.state.running = running;
    }

    /// Applies a host reset at the board's resolved reset edge. `reload_default`
    /// selects the reset that restores the stock `DSPPRLD`. Both close the
    /// run gate and reset the pipeline while retaining memory and queues.
    pub fn reset(&mut self, reload_default: bool) {
        if reload_default {
            self.state.reload = DEFAULT_RELOAD;
        }
        self.state.pipeline = PipelineState::power_on();
        self.reload_counter();
        self.state.running = false;
    }

    /// Selects AUDWS-driven restarts when locked.
    pub fn set_audlock(&mut self, locked: bool) {
        self.state.audlock = locked;
    }

    /// Reads the current restart source.
    #[must_use]
    pub const fn audlock(&self) -> bool {
        self.state.audlock
    }

    /// Updates `DSPPRLD` for the next counter reload.
    pub fn set_reload(&mut self, reload: u16) {
        self.state.reload = reload;
    }

    /// Reads `DSPPCNT`. Readback is zero through the three-tick restart tail.
    #[must_use]
    pub fn peek_counter(&self) -> u16 {
        let [lo, hi, _, _] = self
            .state
            .remaining
            .saturating_sub(FRAME_TAIL)
            .to_le_bytes();
        u16::from_le_bytes([lo, hi])
    }

    /// Reads the held, already transferred PCM pair without consuming a latch.
    ///
    /// # Panics
    /// Never panics; DAC indices `0` and `1` are always within `DAC_CHANNELS`.
    #[must_use]
    pub const fn peek_pcm(&self) -> [i16; DAC_CHANNELS] {
        [self.state.dac[0].held, self.state.dac[1].held]
    }

    /// Reads the number of pending DAC samples per side.
    ///
    /// # Panics
    /// Never panics; DAC indices `0` and `1` are always within `DAC_CHANNELS`.
    #[must_use]
    pub const fn peek_dac_depth(&self) -> [u8; DAC_CHANNELS] {
        [self.state.dac[0].count, self.state.dac[1].count]
    }

    /// Reads audio lock in the documented write-bit position. U-1054 tracks
    /// `AudioOutStatus` bit assignments. Inspect [`Self::peek_dac_depth`] for
    /// per-channel fullness until the guest-visible bits are resolved.
    #[must_use]
    pub fn peek_audio_status(&self) -> u16 {
        u16::from(self.state.audlock) << 15
    }

    /// Accepts an AUDWS right-to-left edge without advancing X25M. Call before
    /// any tied issue tick, or pass the edge directly to [`Self::tick`].
    pub fn audws_falling_edge(&mut self) -> Option<Frame> {
        self.state.audlock.then(|| self.restart_frame())
    }

    /// Advances one X25M tick, taking a tied AUDWS edge before issue.
    pub fn tick(&mut self, audws_falling: bool) -> TickEvents {
        self.tick_observed(audws_falling, &mut ())
    }

    /// Advances one tick with pipeline observations in strobe order.
    pub fn tick_observed<O: crate::DsppObserver>(
        &mut self,
        audws_falling: bool,
        observer: &mut O,
    ) -> TickEvents {
        let frame = if self.state.audlock {
            if audws_falling {
                self.audws_falling_edge()
            } else {
                None
            }
        } else if self.state.reload != 0 && self.state.remaining == 0 {
            Some(self.restart_frame())
        } else {
            None
        };
        if O::ENABLED {
            if let Some(frame) = frame {
                observer.frame(frame.overrun);
            }
        }
        self.clear_events();
        if self.promotions != 0 {
            self.issue_with_promotions(observer);
        } else if self.state.running {
            self.issue(1, observer);
        } else {
            self.advance_clock(1);
        }
        self.events(frame)
    }

    /// Moves the frame counter and the noise on by `ticks`.
    pub(crate) fn advance_clock(&mut self, ticks: u32) {
        self.state.remaining = self.state.remaining.saturating_sub(ticks);
        // U-1048: a deterministic provisional 16-bit generator advances on
        // each X25M tick. Reads and debug peeks observe the same latched word.
        self.state.noise = advance_noise(self.state.noise, ticks);
    }

    const fn clear_events(&mut self) {
        self.ei_drained = 0;
        self.fifo_activity = false;
        self.interrupt = None;
        self.stop = false;
    }

    const fn events(&self, frame: Option<Frame>) -> TickEvents {
        TickEvents {
            frame,
            interrupt: self.interrupt,
            ei_drained: self.ei_drained,
            fifo_activity: self.fifo_activity,
        }
    }

    /// Runs up to `ticks` X25M edges without an external AUDWS edge.
    /// Stops after the first frame or FIFO/interrupt event for board service.
    pub fn run_ticks(&mut self, mut ticks: u64) -> TickRun {
        let total = ticks;
        let mut issued = false;
        while ticks != 0 {
            // Ticks before a restart that this chip makes by itself.
            let to_restart = if self.state.audlock || self.state.reload == 0 {
                u32::MAX
            } else {
                self.state.remaining
            };
            let run = to_restart.min(u32::try_from(ticks).unwrap_or(u32::MAX));
            let quiet = self.promotions == 0 && run != 0;
            let pipeline = &self.state.pipeline;
            if quiet && (!self.state.running || (pipeline.sleeping && pipeline.at_rest())) {
                self.advance_clock(run);
                ticks -= u64::from(run);
                continue;
            }
            issued = true;
            let events = if quiet {
                self.clear_events();
                ticks -= u64::from(self.issue(run, &mut ()));
                self.events(None)
            } else {
                ticks -= 1;
                self.tick(false)
            };
            if events.frame.is_some()
                || events.interrupt.is_some()
                || events.ei_drained != 0
                || events.fifo_activity
            {
                return TickRun {
                    ticks: total - ticks,
                    issued,
                    event: Some(events),
                };
            }
        }
        TickRun {
            ticks: total,
            issued,
            event: None,
        }
    }

    fn issue_with_promotions<O: crate::DsppObserver>(&mut self, observer: &mut O) {
        // A pop strobes EI before the previous tick's refill is visible.
        let mut channels = core::mem::take(&mut self.promotions);
        let mut promoted = [None; crate::EI_CHANNELS];
        for (channel, value) in promoted.iter_mut().enumerate() {
            if channels & (1 << channel) != 0 {
                *value = self.state.ei_fifo[channel].promotion.take();
            }
        }
        if self.state.running {
            self.issue(1, observer);
        } else {
            self.advance_clock(1);
        }
        while channels != 0 {
            let channel = channels.trailing_zeros().to_le_bytes()[0];
            channels &= channels - 1;
            if let Some(value) = promoted[usize::from(channel)] {
                self.state.ei_fifo[usize::from(channel)].presented = value;
            }
        }
    }

    fn reload_counter(&mut self) {
        let reload = self.state.reload;
        self.state.remaining = if reload == 0 {
            0
        } else {
            u32::from(reload) + FRAME_TAIL
        };
    }

    fn restart_frame(&mut self) -> Frame {
        for dac in &mut self.state.dac {
            // U-1054: an empty side holds, and a full side keeps the oldest
            // two queued samples until the frame edges consume them.
            if dac.count != 0 {
                dac.held = dac.queued[0];
                dac.queued[0] = dac.queued[1];
                dac.queued[1] = 0;
                dac.count -= 1;
            }
        }
        let overrun = self.state.running && !self.state.pipeline.sleeping;
        if overrun {
            self.state.pipeline = PipelineState::power_on();
        } else if self.state.pipeline.sleeping {
            self.state.pipeline.pc = 0;
            self.state.pipeline.sleeping = false;
        }
        self.reload_counter();
        Frame {
            pcm: self.peek_pcm(),
            overrun,
        }
    }
}

const fn step_noise(value: u16) -> u16 {
    (value >> 1) ^ if value & 1 != 0 { 0xb400 } else { 0 }
}

// The low eight bits alone select the feedback for eight successive shifts.
const NOISE_BYTE: [u16; 256] = {
    let mut table = [0; 256];
    let mut i = 0u16;
    while i < 256 {
        let mut value = i;
        let mut bit = 0;
        while bit < 8 {
            value = step_noise(value);
            bit += 1;
        }
        table[i as usize] = value;
        i += 1;
    }
    table
};

fn advance_noise(mut value: u16, mut ticks: u32) -> u16 {
    while ticks >= 8 {
        value = (value >> 8) ^ NOISE_BYTE[usize::from(value.to_le_bytes()[0])];
        ticks -= 8;
    }
    for _ in 0..ticks {
        value = step_noise(value);
    }
    value
}

impl Stateful for Dspp {
    type Scalars = DsppState;
    type Config = ();

    const CHUNK: [u8; 4] = CHUNK;
    const VERSION: u16 = VERSION;

    fn config(&self) -> &Self::Config {
        &()
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.restore(src);
    }

    fn validate(scalars: &Self::Scalars, _config: &Self::Config) -> Result<(), StateError> {
        scalars.validate()
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

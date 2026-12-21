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
}

/// Standalone DSPP. The board supplies X25M ticks and AUDWS edges and
/// processes DMA after issue when they share an edge.
pub struct Dspp {
    pub(crate) state: DsppState,
}

impl Dspp {
    /// Initializes a cold chip with its run gate closed.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: DsppState::power_on(),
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
        Ok(Self { state: *state })
    }

    /// Replaces the chip state after validation.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if validation fails. The running chip is preserved.
    pub fn load_state(&mut self, state: &DsppState) -> Result<(), StateError> {
        state.validate()?;
        self.state = *state;
        Ok(())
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
        self.state.remaining = self.state.remaining.saturating_sub(1);
        // U-1048: a deterministic provisional 16-bit generator advances on
        // each X25M tick. Reads and debug peeks observe the same latched word.
        let noise = self.state.noise;
        self.state.noise = (noise >> 1) ^ if noise & 1 != 0 { 0xb400 } else { 0 };

        // A pop strobes EI before the previous tick's refill is visible.
        let promotions = self
            .state
            .ei_fifo
            .each_mut()
            .map(|fifo| fifo.promotion.take());
        let interrupt = if self.state.running {
            self.issue(observer)
        } else {
            None
        };
        for (fifo, promotion) in self.state.ei_fifo.iter_mut().zip(promotions) {
            if let Some(value) = promotion {
                fifo.presented = value;
            }
        }
        TickEvents { frame, interrupt }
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
        self.state = *src;
    }

    fn validate(scalars: &Self::Scalars, _config: &Self::Config) -> Result<(), StateError> {
        scalars.validate()
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

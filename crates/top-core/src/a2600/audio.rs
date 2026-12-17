// SPDX-License-Identifier: MPL-2.0
//! Board audio: the TIA channels, their closures and the 48 kHz mixer.
//!
//! The TIA block advances on the same colour clocks as the picture but
//! keeps its own phase (`top-tia` §10). A closure dates its new level at the
//! start of the clock that closed it. The mixer holds that level between
//! closures and projects it onto the power-on 48 kHz grid (`top-audio`).
//! Output is not state. Phase, divider and shift sections, partial sums,
//! the held level, the next frame index and its partial area are.

use top_audio::a2600::TiaMixer;
use top_bus::av::{FrameSink, PcmBatch};
use top_state::Pod;
use top_tia::audio::Audio;

use super::COLOUR_TICKS;

/// A read-only view of the audio block at the current cut, for debug
/// tools and presentation stems. It is not part of the canonical output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioView {
    /// Instantaneous amplitude of each channel (0..=15).
    pub amplitudes: [u8; 2],
    /// Each channel's truncated average at the last closure.
    pub stems: [u8; 2],
    /// The held mono level, as the canonical stream sees it.
    pub level: u16,
    /// The audio phase of the next colour clock, 0..228.
    pub phase: u8,
    /// Index of the next canonical 48 kHz frame.
    pub next_frame: u64,
}

/// Frames buffered before a batch reaches the sink.
const BATCH: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct TiaSound {
    #[id(1)]
    pub(super) chip: Audio,
    #[id(2)]
    pub(super) mixer: TiaMixer,
}

struct Batch<'a, O: FrameSink> {
    output: &'a mut O,
    first: u64,
    len: usize,
    frames: [[i16; 2]; BATCH],
}

impl<'a, O: FrameSink> Batch<'a, O> {
    fn new(output: &'a mut O) -> Self {
        Self {
            output,
            first: 0,
            len: 0,
            frames: [[0; 2]; BATCH],
        }
    }

    fn push(&mut self, index: u64, frame: [i16; 2]) {
        if self.len == 0 {
            self.first = index;
        }
        self.frames[self.len] = frame;
        self.len += 1;
        if self.len == BATCH {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.len != 0 {
            self.output.pcm(PcmBatch {
                first: self.first,
                rate: top_audio::RATE,
                frames: &self.frames[..self.len],
            });
            self.len = 0;
        }
    }
}

impl TiaSound {
    pub const COLD: Self = Self {
        chip: Audio::COLD,
        mixer: TiaMixer::SILENT,
    };

    #[must_use]
    pub fn valid(&self, hz: u64) -> bool {
        self.chip.valid() && self.mixer.valid(hz)
    }

    /// The tick up to which the held level is accounted.
    #[must_use]
    pub const fn at(&self) -> u64 {
        self.mixer.at()
    }

    #[must_use]
    pub const fn view(&self) -> AudioView {
        AudioView {
            amplitudes: self.chip.amplitudes(),
            stems: self.chip.stems(),
            level: self.mixer.level(),
            phase: self.chip.phase(),
            next_frame: self.mixer.index(),
        }
    }

    /// Power cycle: the channels restart and the output falls silent from
    /// the mixer's current tick. The grid index and partial area carry on.
    pub const fn power_cycle(&mut self) {
        self.chip = Audio::COLD;
        self.mixer.set_level(0);
    }

    /// Catch up the colour clocks that start in `[from, to)` and account
    /// the held level through `to`. A write applies on the first clock.
    pub fn run(
        &mut self,
        from: u64,
        to: u64,
        write: Option<(u8, u8)>,
        hz: u64,
        output: &mut impl FrameSink,
    ) {
        let first = from.div_ceil(COLOUR_TICKS);
        let count = to.div_ceil(COLOUR_TICKS).saturating_sub(first);
        let Self { chip, mixer } = self;
        let mut batch = Batch::new(output);
        chip.run(count, write, |k, closure| {
            mixer.advance((first + k) * COLOUR_TICKS, hz, true, |i, f| {
                batch.push(i, f);
            });
            mixer.set_level(closure.level);
        });
        mixer.advance(to, hz, false, |i, f| batch.push(i, f));
        batch.flush();
    }

    /// One colour clock starting at `at`, for the one-clock reference path.
    #[cfg(test)]
    pub fn clock(
        &mut self,
        at: u64,
        write: Option<(u8, u8)>,
        hz: u64,
        output: &mut impl FrameSink,
    ) {
        if let Some(closure) = self.chip.clock(write) {
            let mut batch = Batch::new(output);
            self.mixer.advance(at, hz, true, |i, f| batch.push(i, f));
            batch.flush();
            self.mixer.set_level(closure.level);
        }
    }

    /// Account the held level through `to` without a clock. A cut can fall
    /// after the last clock that started before it.
    pub fn sync(&mut self, to: u64, hz: u64, output: &mut impl FrameSink) {
        if self.mixer.at() < to {
            let mut batch = Batch::new(output);
            self.mixer.advance(to, hz, false, |i, f| batch.push(i, f));
            batch.flush();
        }
    }
}

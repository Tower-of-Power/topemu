// SPDX-License-Identifier: MPL-2.0
//! Exact 48 kHz box integration and fixed-point filters (ADR-0029 §5.2).

use top_bus::av::{AudioSink, PcmBatch};
use top_state::{Pod, StateError};
use top_time::{NesTimebase, NesTimingProfile};

const SCALE: i64 = 65_536;
const MIN_LEVEL: i32 = -32_768;
const MAX_LEVEL: i32 = 65_534;
const HISTORY_LIMIT: i64 = 131_072 * SCALE;

fn hpf(x: i64, old_x: &mut i64, old_y: &mut i64, coefficient: i64) -> i64 {
    let y = (coefficient * (*old_y + x - *old_x)) >> 16;
    *old_x = x;
    *old_y = y;
    y
}

fn pcm(y: i64) -> i16 {
    i16::try_from(y >> 16).unwrap_or(if y < 0 { i16::MIN } else { i16::MAX })
}

/// Persistent canonical PCM integrator, anchored at power-on tick zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Resampler {
    #[id(1)]
    index: u64,
    #[id(2)]
    at: u64,
    #[id(3)]
    phase: u64,
    #[id(4)]
    elapsed: u64,
    #[id(5)]
    area: i64,
    #[id(6)]
    held: i32,
    #[id(7)]
    old_x: i64,
    #[id(8)]
    old_y: i64,
}

impl Resampler {
    /// The empty sample interval at power-on.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            index: 0,
            at: 0,
            phase: 0,
            elapsed: 0,
            area: 0,
            held: 0,
            old_x: 0,
            old_y: 0,
        }
    }

    /// The half-master tick up to which held levels have been integrated.
    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    /// Clone the exact rational 48 kHz sample-grid phase with zeroed integrator
    /// and HPF history, for tool-only monitor remixing outside machine state.
    #[must_use]
    pub const fn align_silence(&self) -> Self {
        Self {
            index: self.index,
            at: self.at,
            phase: self.phase,
            elapsed: self.elapsed,
            area: 0,
            held: 0,
            old_x: 0,
            old_y: 0,
        }
    }

    /// Sets the input level for subsequent half-master ticks.
    pub fn hold(&mut self, level: i32) {
        self.held = level.clamp(MIN_LEVEL, MAX_LEVEL);
    }

    /// Integrate the held level up to `end` on the selected power-on grid.
    /// Use the same timing profile on every call.
    pub fn advance(&mut self, end: u64, timing: NesTimingProfile, sink: &mut impl AudioSink) {
        let (num, den) = NesTimebase::new(timing).audio_48k_period();
        while self.at < end {
            let width = (self.phase + num) / den;
            let ticks = (end - self.at).min(width - self.elapsed);
            self.area += i64::from(self.held) * i64::try_from(ticks).unwrap_or(0);
            self.elapsed += ticks;
            self.at += ticks;
            if self.elapsed == width {
                let x = (self.area / i64::try_from(width).unwrap_or(1)) * SCALE;
                let sample = pcm(hpf(x, &mut self.old_x, &mut self.old_y, 64_768));
                sink.push(PcmBatch {
                    first: self.index,
                    rate: 48_000,
                    frames: &[[sample; 2]],
                });
                self.index += 1;
                self.phase = (self.phase + num) % den;
                self.elapsed = 0;
                self.area = 0;
            }
        }
    }

    /// Verify that the fractional phase and saved filter history are in range.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] for an invalid continuation.
    pub fn validate(&self, timing: NesTimingProfile) -> Result<(), StateError> {
        if self.valid(timing) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn valid(&self, timing: NesTimingProfile) -> bool {
        let (num, den) = NesTimebase::new(timing).audio_48k_period();
        let ticks = u128::from(self.index) * u128::from(num);
        let denominator = u128::from(den);
        if u128::from(self.phase) != ticks % denominator {
            return false;
        }
        let width = (self.phase + num) / den;
        if self.elapsed >= width {
            return false;
        }
        let elapsed = i64::try_from(self.elapsed).unwrap_or(0);
        u128::from(self.at) == ticks / denominator + u128::from(self.elapsed)
            && (MIN_LEVEL..=MAX_LEVEL).contains(&self.held)
            && (i64::from(MIN_LEVEL) * elapsed..=i64::from(MAX_LEVEL) * elapsed)
                .contains(&self.area)
            && (i64::from(MIN_LEVEL) * SCALE..=i64::from(MAX_LEVEL) * SCALE).contains(&self.old_x)
            && self.old_x % SCALE == 0
            && (-HISTORY_LIMIT..=HISTORY_LIMIT).contains(&self.old_y)
            && (self.index != 0 || (self.old_x == 0 && self.old_y == 0))
    }
}

/// Optional NES-001 presentation stages following the canonical 90 Hz HPF.
/// The 440 Hz HPF and 14 kHz LPF retain Q16 history across batches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct NesOutputFilter {
    #[id(1)]
    old_x: i64,
    #[id(2)]
    old_y: i64,
    #[id(3)]
    low: i64,
}

impl NesOutputFilter {
    /// Start with empty presentation filter history.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            old_x: 0,
            old_y: 0,
            low: 0,
        }
    }

    /// Filter one canonical mono sample for presentation.
    #[must_use]
    pub fn filter(&mut self, sample: i16) -> i16 {
        let y = hpf(
            i64::from(sample) * SCALE,
            &mut self.old_x,
            &mut self.old_y,
            61_868,
        );
        self.low += (55_050 * (y - self.low)) >> 16;
        pcm(self.low)
    }
}

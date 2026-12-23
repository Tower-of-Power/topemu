// SPDX-License-Identifier: MPL-2.0
//! Digital cassette boundary for a board's logic-level input and output pins.
//!
//! The board supplies timestamped output levels and samples the comparator at
//! guest reads. Transport and packed media have independent state. This is the
//! waveform boundary described for SC-3000 in ADR-0015. The guest owns encoding.

use core::num::NonZeroU32;
use top_state::{MemBlock, Pod};

mod wav;
pub use wav::{ComparatorLevels, WavError, comparator_levels};

/// Timing of one sample in a packed, least-significant-bit-first image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CassetteRate {
    Hertz(NonZeroU32),
    /// Raw Family BASIC tape streams use one bit per 88 guest CPU cycles.
    CpuCycles88,
}

impl CassetteRate {
    #[must_use]
    pub const fn from_wire(rate: u32) -> Self {
        match NonZeroU32::new(rate) {
            Some(rate) => Self::Hertz(rate),
            None => Self::CpuCycles88,
        }
    }

    #[must_use]
    pub const fn wire(self) -> u32 {
        match self {
            Self::Hertz(rate) => rate.get(),
            Self::CpuCycles88 => 0,
        }
    }
}

/// Timestamped transport keys. Play and Record engage the motor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum CassetteKey {
    Play = 0,
    Record = 1,
    Stop = 2,
    Rewind = 3,
}

impl CassetteKey {
    #[must_use]
    pub const fn from_wire(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Play),
            1 => Some(Self::Record),
            2 => Some(Self::Stop),
            3 => Some(Self::Rewind),
            _ => None,
        }
    }
}

/// Clock periods for a board's timestamp grid.
#[derive(Clone, Copy)]
pub struct CassetteClock {
    pub ticks_per_second: (NonZeroU32, u32),
    pub raw_sample_ticks: NonZeroU32,
}

/// Serializable transport and tape head. The packed working image is a `MemBlock`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct CassetteState {
    #[id(1)]
    mode: u8,
    #[id(2)]
    anchor_tick: u64,
    #[id(3)]
    anchor_sample: u64,
    #[id(4)]
    len_samples: u64,
    #[id(5)]
    written_until: u64,
    #[id(6)]
    sample_rate: u32,
    #[id(7)]
    output: bool,
}

impl CassetteState {
    const STOPPED: u8 = 0;
    const PLAYING: u8 = 1;
    const RECORDING: u8 = 2;

    #[must_use]
    pub const fn cold(rate: CassetteRate, len_samples: u64) -> Self {
        Self {
            mode: Self::STOPPED,
            anchor_tick: 0,
            anchor_sample: 0,
            len_samples,
            written_until: 0,
            sample_rate: rate.wire(),
            output: false,
        }
    }

    #[must_use]
    pub const fn rate(&self) -> CassetteRate {
        CassetteRate::from_wire(self.sample_rate)
    }

    #[must_use]
    pub const fn len_samples(&self) -> u64 {
        self.len_samples
    }

    #[must_use]
    pub const fn recording(&self) -> bool {
        self.mode == Self::RECORDING
    }

    #[must_use]
    pub fn valid(&self, clock: CassetteClock, at: u64, capacity: u64) -> bool {
        self.mode <= Self::RECORDING
            && self.anchor_tick <= at
            && self.anchor_sample <= self.len_samples
            && self.len_samples <= capacity
            && self.written_until <= self.len_samples
            && if self.recording() {
                self.written_until == self.position(clock, at, capacity)
            } else {
                self.written_until == 0
            }
    }

    fn position(&self, clock: CassetteClock, at: u64, limit: u64) -> u64 {
        if self.mode == Self::STOPPED {
            return self.anchor_sample;
        }
        let ticks = at.saturating_sub(self.anchor_tick);
        let delta = match self.rate() {
            CassetteRate::Hertz(rate) => {
                let (num, den) = clock.ticks_per_second;
                u128::from(ticks) * u128::from(rate.get()) * u128::from(den) / u128::from(num.get())
            }
            CassetteRate::CpuCycles88 => {
                u128::from(ticks / u64::from(clock.raw_sample_ticks.get()))
            }
        };
        u64::try_from((u128::from(self.anchor_sample) + delta).min(u128::from(limit)))
            .unwrap_or(limit)
    }

    /// Digital comparator input at this tick, silent while stopped, recording or past the end.
    #[must_use]
    pub fn input(&self, image: &MemBlock, clock: CassetteClock, at: u64) -> bool {
        if self.mode != Self::PLAYING {
            return false;
        }
        let sample = self.position(clock, at, self.len_samples);
        sample < self.len_samples && sample_level(image.bytes(), sample)
    }

    /// Update the held output pin at a guest commit.
    pub fn output(&mut self, image: &mut MemBlock, clock: CassetteClock, at: u64, level: bool) {
        if self.output != level {
            self.flush(image, clock, at);
            self.output = level;
        }
    }

    /// Materialize held samples through a public cut or transport change.
    pub fn flush(&mut self, image: &mut MemBlock, clock: CassetteClock, at: u64) {
        if !self.recording() {
            return;
        }
        let end = self.position(clock, at, sample_capacity(image));
        fill_samples(image, self.written_until, end, self.output);
        self.written_until = end;
        self.len_samples = self.len_samples.max(end);
    }

    /// Apply a transport key at the supplied tick. Record overwrites from the head.
    pub fn transport(
        &mut self,
        image: &mut MemBlock,
        clock: CassetteClock,
        at: u64,
        key: CassetteKey,
    ) {
        let mode = match key {
            CassetteKey::Play => Self::PLAYING,
            CassetteKey::Record => Self::RECORDING,
            CassetteKey::Stop | CassetteKey::Rewind => Self::STOPPED,
        };
        if self.mode == mode && key != CassetteKey::Rewind {
            return;
        }

        self.flush(image, clock, at);
        self.anchor_sample = if key == CassetteKey::Rewind {
            0
        } else {
            self.position(clock, at, self.len_samples)
        };
        self.anchor_tick = at;
        self.mode = mode;
        self.written_until = if self.recording() {
            self.anchor_sample
        } else {
            0
        };
    }
}

fn sample_capacity(image: &MemBlock) -> u64 {
    u64::try_from(image.len())
        .unwrap_or(u64::MAX)
        .saturating_mul(8)
}

fn sample_level(bits: &[u8], sample: u64) -> bool {
    usize::try_from(sample / 8)
        .ok()
        .and_then(|byte| bits.get(byte))
        .is_some_and(|byte| byte & (1 << (sample % 8)) != 0)
}

fn fill_samples(image: &mut MemBlock, mut start: u64, end: u64, high: bool) {
    let fill = if high { u8::MAX } else { 0 };
    while start < end && start % 8 != 0 {
        set_sample(image, start, fill);
        start += 1;
    }
    let bytes = (end.saturating_sub(start)) / 8;
    if bytes != 0 {
        let byte = usize::try_from(start / 8).unwrap_or(image.len());
        let count = usize::try_from(bytes).unwrap_or(image.len());
        let ok = image.fill(byte, count, fill);
        debug_assert!(ok);
        start += bytes * 8;
    }
    while start < end {
        set_sample(image, start, fill);
        start += 1;
    }
}

fn set_sample(image: &mut MemBlock, sample: u64, fill: u8) {
    let byte = usize::try_from(sample / 8).unwrap_or(image.len());
    let previous = image.get(byte).unwrap_or(0);
    let mask = 1 << (sample % 8);
    let value = (previous & !mask) | (fill & mask);
    if value != previous {
        let ok = image.set(byte, value);
        debug_assert!(ok);
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU32;
    use top_state::{MemBlock, MemClass, MemId};

    use super::{CassetteClock, CassetteKey as Key, CassetteRate, CassetteState};

    #[test]
    fn raw_period_and_overwrite_preserve_surrounding_samples() {
        let clock = CassetteClock {
            ticks_per_second: (NonZeroU32::new(472_500_000).unwrap(), 11),
            raw_sample_ticks: NonZeroU32::new(2112).unwrap(),
        };
        let period = 2112;
        let mut tape = MemBlock::new(
            MemId {
                path: [0; 4],
                key: 1,
            },
            MemClass::Volatile,
            2,
        );
        assert!(tape.write(0, &[0xff, 0x5a]));
        let mut deck = CassetteState::cold(CassetteRate::CpuCycles88, 16);
        deck.transport(&mut tape, clock, 0, Key::Play);
        assert!(deck.input(&tape, clock, 8 * period - 1));
        assert!(!deck.input(&tape, clock, 8 * period));
        deck.transport(&mut tape, clock, 3 * period, Key::Record);
        // Existing high samples 3–9 are overwritten with a held low.
        deck.transport(&mut tape, clock, 10 * period, Key::Stop);
        assert_eq!(tape.bytes(), &[0x07, 0x58]);
        assert_eq!(deck.len_samples(), 16);
        assert!(!deck.input(&tape, clock, 10 * period));
        deck.transport(&mut tape, clock, 10 * period, Key::Play);
        assert!(deck.input(&tape, clock, 11 * period));
        assert!(!deck.input(&tape, clock, 16 * period));
    }
}

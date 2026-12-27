// SPDX-License-Identifier: MPL-2.0
//! P16 switches a unipolar mono level. P15 recharges the envelope.
//! The 100/101 ratio and immediate first step are single-source, per
//! `docs/research/tvboy/README.md:264–272` and MAME `801aa73f243cf457d6fb1b2c6e82e7b2387ebadd`
//! `src/mame/misc/ctvboy.cpp:121–164,167–190`. Actual bias, routing and
//! filtering remain Q9. Keep the integer area before any mixer gain.

use crate::{DECAY_TICKS, SAMPLE_TICKS};

/// Unit amplitude in Q24. Both a complete sample area and gain × 100 fit u64.
pub const FULL_GAIN: u64 = 1 << 24;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sound {
    gate: bool,
    wave: bool,
    gain: u64,
    decay: Option<u64>,
    sample: u64,
    area: u64,
}

top_state::pod_struct!(Sound {
    1 => gate: bool,
    2 => wave: bool,
    3 => gain: u64,
    4 => decay: Option<u64>,
    5 => sample: u64,
    6 => area: u64,
});

impl Sound {
    pub(crate) fn valid(&self, tick: u64, p1: u8) -> bool {
        // At the exclusive deadline the entire old sample is still pending.
        let sample = tick.max(1).next_multiple_of(SAMPLE_TICKS);
        let elapsed = tick - (sample - SAMPLE_TICKS);
        let envelope = if self.gate {
            self.gain == FULL_GAIN && self.decay.is_none()
        } else if self.gain == 0 {
            self.decay.is_none()
        } else {
            self.gain < FULL_GAIN
                && self
                    .decay
                    .is_some_and(|end| (tick..=tick + DECAY_TICKS).contains(&end))
        };
        envelope
            && self.gate == (p1 & 0x20 != 0)
            && self.wave == (p1 & 0x40 != 0)
            && self.sample == sample
            && self.area <= FULL_GAIN * elapsed
    }

    pub(crate) fn new() -> Self {
        Self {
            gate: false,
            wave: false,
            gain: 0,
            decay: None,
            sample: SAMPLE_TICKS,
            area: 0,
        }
    }

    #[must_use]
    pub const fn gain(&self) -> u64 {
        self.gain
    }

    #[must_use]
    pub const fn level(&self) -> u64 {
        if self.wave { self.gain } else { 0 }
    }

    pub(crate) fn drive(&mut self, tick: u64, p1: u8) {
        self.wave = p1 & 0x40 != 0;
        let gate = p1 & 0x20 != 0;
        if gate == self.gate {
            return;
        }
        self.gate = gate;
        if gate {
            self.gain = FULL_GAIN;
            self.decay = None;
        } else {
            self.attenuate(tick);
        }
    }

    fn attenuate(&mut self, tick: u64) {
        self.gain = self.gain * 100 / 101;
        self.decay = (self.gain != 0).then_some(tick + DECAY_TICKS);
    }

    pub(crate) fn next_event(&self) -> u64 {
        self.sample.min(self.decay.unwrap_or(u64::MAX))
    }

    pub(crate) fn integrate(&mut self, duration: u64) {
        self.area += self.level() * duration;
    }

    /// Finish the preceding sample independently of any simultaneous pin edge.
    pub(crate) fn clock(&mut self, tick: u64) -> Option<u64> {
        if self.decay == Some(tick) {
            self.attenuate(tick);
        }
        if tick != self.sample {
            return None;
        }
        self.sample += SAMPLE_TICKS;
        Some(core::mem::take(&mut self.area) / SAMPLE_TICKS)
    }
}

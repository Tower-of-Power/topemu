// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 board coupling and canonical PCM (ADR-0036 §5).
//!
//! Integrate the held, coupled mono level over exact 48 kHz intervals, then
//! saturate and duplicate it. The box average suppresses aliasing from
//! decimation of the POKEY pin holds. The coupling pole is a provisional
//! TopEmu profile, pending hardware measurements (U-1918).

use top_state::Pod;

const HZ: u64 = 161_079_525;
pub const RATE: u32 = 48_000;
pub const PROFILE: u8 = 1;
const SPEAKER_GAIN: i32 = 2_048;
const DC_SCALE: i64 = 1 << 24;
// A one-pole DC estimator at the 3,579,545 Hz half-clock rate.
// 589 / 2^24 places the pole at approximately 20 Hz.
const DC_COEFFICIENT: i64 = 589;
const LOW: i32 = -31_696;
const HIGH: i32 = SPEAKER_GAIN;
const RANGE: i32 = HIGH - LOW;

/// Coupling history, held level and open PCM box.
#[derive(Clone, Copy, Pod)]
pub struct Mixer {
    #[id(1)]
    dc: i64,
    #[id(2)]
    held: i32,
    #[id(3)]
    at: u64,
    #[id(4)]
    index: u64,
    #[id(5)]
    area: i64,
    #[id(6)]
    speaker: bool,
}

impl Mixer {
    pub const POWER_ON: Self = Self {
        dc: 0,
        held: 0,
        at: 0,
        index: 0,
        area: 0,
        speaker: false,
    };

    /// Apply the separate board source driven by a CONSOL write.
    pub const fn set_speaker(&mut self, enabled: bool) {
        self.speaker = enabled;
    }

    /// Whether the console speaker source is driven.
    #[must_use]
    pub const fn speaker(&self) -> bool {
        self.speaker
    }

    /// Update the coupled level after all bus and chip effects at a native
    /// POKEY edge. An output edge at the same time belongs to the old hold.
    ///
    /// # Panics
    /// Call in timestamp order with POKEY's signed pin excursion.
    pub fn clock(&mut self, at: u64, pin: i16, emit: impl FnMut(u64, [i16; 2])) {
        let input = i32::from(pin) + i32::from(self.speaker) * SPEAKER_GAIN;
        let error = i64::from(input) * DC_SCALE - self.dc;
        let level = i32::try_from(error / DC_SCALE).expect("bounded POKEY board excursion");
        self.dc += error * DC_COEFFICIENT / DC_SCALE;
        if level != self.held {
            self.advance(at, true, emit);
            self.held = level;
        }
    }

    /// Advance the held level to an exclusive cut and emit the closed boxes.
    pub fn finish(&mut self, cut: u64, emit: impl FnMut(u64, [i16; 2])) {
        self.advance(cut, false, emit);
    }

    fn advance(&mut self, to: u64, through: bool, mut emit: impl FnMut(u64, [i16; 2])) {
        let to_scaled = u128::from(to) * u128::from(RATE);
        let mut start = u128::from(self.at) * u128::from(RATE);
        let mut edge = u128::from(self.index) * u128::from(HZ);
        while edge < to_scaled || through && edge == to_scaled {
            self.integrate(edge - start);
            let mean = self.area / i64::try_from(HZ).expect("bounded box duration");
            let pcm = i16::try_from(mean).unwrap_or(if mean < 0 { i16::MIN } else { i16::MAX });
            emit(self.index, [pcm; 2]);
            self.index += 1;
            self.area = 0;
            start = edge;
            edge += u128::from(HZ);
        }
        self.integrate(to_scaled - start);
        self.at = to;
    }

    fn integrate(&mut self, duration: u128) {
        self.area += i64::from(self.held) * i64::try_from(duration).expect("within one PCM box");
    }

    #[must_use]
    pub fn valid_at(self, cut: u64) -> bool {
        let now = u128::from(cut) * u128::from(RATE);
        let start = u128::from(self.index.saturating_sub(1)) * u128::from(HZ);
        self.at == cut
            && (cut != 0 || (self.dc, self.held, self.speaker) == (0, 0, false))
            && u128::from(self.index) == now.div_ceil(u128::from(HZ))
            && (i64::from(LOW) * DC_SCALE..=i64::from(HIGH) * DC_SCALE).contains(&self.dc)
            && (-RANGE..=RANGE).contains(&self.held)
            && u128::from(self.area.unsigned_abs()) <= (now - start) * RANGE as u128
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn rational_projection_keeps_the_fractional_tail_of_a_native_edge() {
        let mut mixer = Mixer {
            held: 20_000,
            ..Mixer::POWER_ON
        };
        let mut frames = Vec::new();
        // One tick before floor(HZ / RATE), leave a negative step.
        mixer.advance(3_354, true, |i, p| frames.push((i, p)));
        mixer.held = -20_000;
        mixer.finish(3_355, |i, p| frames.push((i, p)));
        assert_eq!(frames, [(0, [0; 2])]);
        mixer.finish(3_356, |i, p| frames.push((i, p)));
        let old_area = 3_354 * i64::from(RATE) * 20_000;
        let new_area = (i64::try_from(HZ).unwrap() - 3_354 * i64::from(RATE)) * -20_000;
        let mean = i16::try_from((old_area + new_area) / i64::try_from(HZ).unwrap()).unwrap();
        assert_eq!(frames, [(0, [0; 2]), (1, [mean; 2])]);
        assert!(mixer.valid_at(3_356));
    }
}

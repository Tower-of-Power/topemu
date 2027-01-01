// SPDX-License-Identifier: MPL-2.0
//! The synthesizer: one sample at a time.

use crate::tables::{APPROACH, ENERGY, PITCH, PULSE, REFLECTION, REFLECTION_BITS};
use crate::{LAST_SLOT, SILENCE, Tms5220};

/// The noise register has 13 bits.
const NOISE: u16 = 0x1fff;
pub(crate) const NOISE_SEED: u16 = NOISE;

impl Tms5220 {
    /// The end of a sample: computes it and counts.
    pub(crate) fn sample(&mut self) {
        let talking = self.talking;
        self.output = if talking {
            if self.slot & 1 == 1 {
                self.move_parameter(usize::from(self.slot / 2));
            } else if self.slot == LAST_SLOT && self.period == 0 {
                self.load_frame();
            }
            let source = self.source();
            convert(self.filter(source))
        } else {
            SILENCE
        };
        if self.slot < LAST_SLOT {
            self.slot += 1;
        } else {
            self.slot = 0;
            if self.period == 7 {
                if talking {
                    self.pulse_reset |= self.hold;
                    self.was_silent = self.energy_index == 0;
                    self.was_unvoiced = self.pitch_index == 0;
                }
                self.next_frame();
            }
            self.period = (self.period + 1) % 8;
        }
        if talking {
            self.pulse += 1;
            if self.pulse_reset || i16::from(self.pulse) >= self.pitch {
                self.pulse = 0;
            }
        }
    }

    /// Reads the next frame and decides how to move to it.
    fn load_frame(&mut self) {
        self.zero_low = false;
        self.zero_high = false;
        self.read_frame();
        if self.energy_index == 15 {
            self.speak = false;
            self.talk = false;
        }
        let silent = self.energy_index == 0;
        let unvoiced = self.pitch_index == 0;
        self.hold = self.was_unvoiced != unvoiced
            || (self.was_silent && !silent)
            || (self.was_unvoiced && silent);
    }

    /// Stops in the middle when the FIFO runs out. What was read counts.
    fn read_frame(&mut self) {
        let rate = if self.rate & 4 == 0 {
            self.rate & 3
        } else {
            self.take(2)
        };
        self.period = 2 * rate;
        if self.starved() {
            return;
        }
        self.energy_index = self.take(4);
        if self.starved() || matches!(self.energy_index, 0 | 15) {
            return;
        }
        let repeat = self.take(1) == 1;
        self.pitch_index = self.take(6);
        let unvoiced = self.pitch_index == 0;
        self.zero_high = unvoiced;
        if repeat {
            return;
        }
        let stages = if unvoiced { 4 } else { 10 };
        for (stage, bits) in REFLECTION_BITS.into_iter().enumerate().take(stages) {
            if self.starved() {
                return;
            }
            self.k_index[stage] = self.take(bits);
        }
    }

    /// Moves loudness (0), pitch (1) or a coefficient (from 2) towards the
    /// target.
    fn move_parameter(&mut self, number: usize) {
        let period = usize::from(self.period);
        let held = self.hold && period != 0;
        let next = |now: i16, target: i16, zero: bool| {
            if zero {
                0
            } else if held {
                now
            } else {
                now + ((target - now) >> APPROACH[period])
            }
        };
        match number {
            0 => {
                if period == 0 {
                    self.pulse_reset = false;
                }
                let target = ENERGY[usize::from(self.energy_index)];
                self.energy = next(self.energy, target, self.zero_low);
            }
            1 => {
                let target = PITCH[usize::from(self.pitch_index)];
                self.pitch = next(self.pitch, target, self.zero_low);
            }
            _ => {
                let stage = number - 2;
                let target = REFLECTION[stage][usize::from(self.k_index[stage])];
                let zero = if stage < 4 {
                    self.zero_low
                } else {
                    self.zero_high
                };
                self.k[stage] = next(self.k[stage], target, zero);
            }
        }
    }

    /// The sound before the filter. The noise register runs all the time
    /// the chip talks, 20 steps in each sample.
    fn source(&mut self) -> i16 {
        let source = if !self.was_unvoiced {
            PULSE
                .get(usize::from(self.pulse))
                .copied()
                .unwrap_or_default()
        } else if self.noise & 1 == 0 {
            0x40
        } else {
            -0x40
        };
        for _ in 0..20 {
            let taps = self.noise & 0b1_0000_0000_1101;
            let bit = u16::from(taps.count_ones() % 2 == 1);
            self.noise = (self.noise << 1 | bit) & NOISE;
        }
        source
    }

    /// One pass through the ten stages, from K10 to K1.
    fn filter(&mut self, source: i16) -> i16 {
        let mut forward = wrap(product(self.filter_energy, source << 6));
        self.filter_energy = self.energy;
        for stage in (0..10).rev() {
            let k = self.k[stage];
            let back = self.delay[stage];
            forward = wrap(i32::from(forward) - product(k, back));
            if stage < 9 {
                self.delay[stage + 1] = wrap(i32::from(back) + product(k, forward));
            }
        }
        self.delay[0] = forward;
        forward
    }

    pub(crate) fn voice_is_valid(&self) -> bool {
        let wrapped = |value: i16| (-0x4000..0x4000).contains(&value);
        (0..=114).contains(&self.energy)
            && (0..=114).contains(&self.filter_energy)
            && (0..=159).contains(&self.pitch)
            && self.k.iter().all(|k| (-512..512).contains(k))
            && self.pulse < 160
            && self.noise != 0
            && self.noise <= NOISE
            && self.delay.iter().copied().all(wrapped)
    }
}

/// A fraction in 1/512 of a value.
fn product(fraction: i16, value: i16) -> i32 {
    (i32::from(fraction) * i32::from(value)) >> 9
}

/// Keeps the low 15 bits, with the top one as the sign.
fn wrap(value: i32) -> i16 {
    let [low, high, ..] = (value << 1).to_le_bytes();
    i16::from_le_bytes([low, high]) >> 1
}

/// The converter: clips to 12 bits, drops the lowest four and fills the
/// sample so that both ends of the range are reached.
pub(crate) fn convert(sample: i16) -> i16 {
    let level = sample.clamp(-0x800, 0x7ff) & !0x0f;
    (level << 4) | ((level & 0x7f0) >> 3) | ((level & 0x400) >> 10)
}

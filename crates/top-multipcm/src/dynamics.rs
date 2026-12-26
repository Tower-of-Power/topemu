// SPDX-License-Identifier: MPL-2.0
//! Fixed-point voice controls. See behaviour notes 4 and 5 in the crate spec.

use super::Voice;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage {
    #[default]
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}

top_state::pod_enum!(Stage: u8 { Off = 0, Attack = 1, Decay = 2, Sustain = 3, Release = 4 });

pub(super) const SILENCE: u32 = 1023 << 16;
pub(super) const LEVEL_UNIT: u32 = 6898;

// Q31 gain for 0.09375 dB of attenuation, rounded from 2^31 × 10^(-3/640).
// Combine all losses before converting to amplitude. 1023 envelope steps,
// 508 total level, 256 tremolo and 192 pan fit in 2048 entries.
const GAIN: [i64; 2048] = {
    let mut gain = [0; 2048];
    gain[0] = 1 << 31;
    let mut i = 1;
    while i < gain.len() {
        gain[i] = (gain[i - 1] * 2_124_429_706 + (1 << 30)) >> 31;
        i += 1;
    }
    gain
};

impl Voice {
    pub(super) fn target(&self) -> u32 {
        u32::from(self.registers[5] >> 1) * LEVEL_UNIT
    }

    pub(super) fn ramp(&mut self) {
        let target = self.target();
        self.level = if self.level < target {
            (self.level + 128).min(target)
        } else {
            self.level.saturating_sub(256).max(target)
        };
    }

    fn rate(&self, code: u8) -> u32 {
        match code {
            0 => 0,
            15 => 63,
            _ => {
                let correction = self.registers[9] >> 4;
                let mut rate = i32::from(code) * 4;
                if correction != 15 {
                    let octave = i32::from(i8::from_ne_bytes([self.registers[3]]) >> 4);
                    let top_bit = (self.registers[3] >> 3) & 1;
                    rate += 2 * (octave + i32::from(correction)) + i32::from(top_bit);
                }
                u32::try_from(rate.clamp(0, 63)).expect("six-bit rate")
            }
        }
    }

    pub(super) fn update_envelope(&mut self) {
        let code = match self.stage {
            Stage::Off => return,
            Stage::Attack => self.registers[7] >> 4,
            Stage::Decay => self.registers[7] & 15,
            Stage::Sustain => self.registers[8] & 15,
            Stage::Release => self.registers[9] & 15,
        };
        let rate = self.rate(code);
        let interval = if rate < 4 {
            None
        } else {
            let speed = (4 + rate % 4) << (rate / 4 - 1);
            Some((4 * 274_432 / speed).max(20))
        };
        if self.stage == Stage::Attack {
            if rate == 63 {
                self.envelope = 0;
            } else if let Some(frames) = interval {
                // Aim 12.5 steps above full scale to cross it in finite time.
                let delta = 4 * (self.envelope + (25 << 15)) / frames;
                self.envelope = self.envelope.saturating_sub(delta);
            }
            if self.envelope == 0 {
                self.stage = Stage::Decay;
            }
        } else {
            if let Some(frames) = interval {
                let delta = (1_u64 << 26) * 100 / (1433 * u64::from(frames));
                self.envelope =
                    (self.envelope + u32::try_from(delta).expect("bounded slope")).min(SILENCE);
            }
            let threshold = u32::from(self.registers[8] >> 4) << 22;
            if self.stage == Stage::Decay && self.envelope >= threshold {
                self.stage = Stage::Sustain;
            } else if self.stage == Stage::Release && self.envelope == SILENCE {
                self.stage = Stage::Off;
            }
        }
    }

    /// Return the Q18 playback increment and tremolo loss in envelope steps.
    pub(super) fn modulate(&mut self, hz: u32) -> (u64, u32) {
        let high = self.registers[3];
        let fns = u64::from(u16::from_be_bytes([high & 15, self.registers[2]]) >> 2);
        // Bias the signed exponent by eight, folding in the Q18 conversion.
        let shift = ((high >> 4) + 7) & 15;
        let mut step = (1024 + fns) << shift;
        let control = self.registers[6];
        let vibrato = control & 7;
        let tremolo = self.registers[10] & 7;
        if vibrato | tremolo == 0 {
            return (step, 0);
        }

        // Integral cycle counts per 2^18 nominal 44.1 kHz frames.
        let cycles = [1_u64, 12, 19, 25, 31, 35, 37, 42][usize::from(control >> 3 & 7)];
        let increment = ((cycles * 44100 * u64::from(super::DIVIDER)) << 14) / u64::from(hz);
        let delta = u32::try_from(increment & 0xffff_ffff).expect("one turn");
        if vibrato != 0 {
            self.phases[0] = self.phases[0].wrapping_add(delta);
            // Peak ratios in 1/1024 units. Interpolate the positive half
            // linearly and use its reciprocal on the negative half.
            let depth = match vibrato {
                1 => 2,
                2 => 3,
                3 => 4,
                n => 6_u64 << (n - 4),
            };
            let phase = u64::from(self.phases[0] >> 15);
            let height = 32768 - (phase & 65535).abs_diff(32768);
            let unity = 1024 * 32768;
            let ratio = unity + depth * height;
            step = if phase < 65536 {
                step * ratio / unity
            } else {
                step * unity / ratio
            };
        }
        let mut loss = 0;
        if tremolo != 0 {
            self.phases[1] = self.phases[1].wrapping_add(delta);
            let depth = 4_u32 << (tremolo - 1);
            loss = depth * (self.phases[1] >> 16).abs_diff(32768) / 32768;
        }
        (step, loss)
    }

    pub(super) fn pan(&self, sample: i64, tremolo: u32) -> [i32; 2] {
        let pan = self.registers[0] >> 4;
        if pan == 8 || self.stage == Stage::Off || self.envelope == SILENCE {
            return [0; 2];
        }
        let loss = (self.envelope >> 16) + 4 * (self.level / LEVEL_UNIT) + tremolo;
        let attenuate = |steps: u8| {
            if steps == 7 {
                return 0;
            }
            let index = loss as usize + 32 * usize::from(steps);
            i32::try_from((sample * GAIN[index]) >> 33).expect("attenuated 16-bit sample")
        };
        if pan < 8 {
            [attenuate(pan), attenuate(0)]
        } else {
            [attenuate(0), attenuate(16 - pan)]
        }
    }
}

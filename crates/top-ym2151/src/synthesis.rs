// SPDX-License-Identifier: MPL-2.0
use top_synth::fm::{EXPONENT, LOG_SINE};

use crate::{Channel, Lfo, Ym2151, envelope::Operator};

const PHASE_MASK: u32 = (1 << 26) - 1;

impl Ym2151 {
    pub(crate) fn synthesize<const LISTENING: bool>(
        &mut self,
        enabled: u8,
    ) -> ([i16; 2], [i16; 2]) {
        self.envelope_divider += 1;
        if self.envelope_divider == 3 {
            self.envelope_divider = 0;
            self.envelope_tick = self.envelope_tick.wrapping_add(1);
            for (channel, state) in self.channels.iter_mut().enumerate() {
                let kc = self.registers[0x28 + channel] & 127;
                for (slot, op) in state.operators.iter_mut().enumerate() {
                    let addr = slot * 8 + channel;
                    op.clock_envelope(
                        kc,
                        [
                            self.registers[0x80 + addr],
                            self.registers[0xa0 + addr],
                            self.registers[0xc0 + addr],
                            self.registers[0xe0 + addr],
                        ],
                        self.envelope_tick,
                    );
                }
            }
        }

        let mut mix = [0_i32; 2];
        let mut listening = [0_i32; 2];
        for (channel, state) in self.channels.iter_mut().enumerate() {
            let control = self.registers[0x20 + channel];
            let ams = self.registers[0x38 + channel] & 3;
            let am = if ams == 0 {
                0
            } else {
                self.lfo.am << (ams - 1)
            };
            let levels = core::array::from_fn(|slot| {
                let addr = slot * 8 + channel;
                let op_am = if self.registers[0xa0 + addr] & 128 != 0 {
                    am
                } else {
                    0
                };
                state.operators[slot].level
                    + 8 * u16::from(self.registers[0x60 + addr] & 127)
                    + op_am
            });
            let noise = (channel == 7 && self.registers[0x0f] & 128 != 0)
                .then_some(self.noise_history & (1 << 16) != 0);
            let sample = state.sample(control, levels, noise);
            let left = sample * i32::from(control & 64 != 0);
            let right = sample * i32::from(control & 128 != 0);
            mix[0] += left;
            mix[1] += right;
            if LISTENING && enabled & (1 << channel) != 0 {
                listening[0] += left;
                listening[1] += right;
            }
        }

        self.lfo.advance(
            self.registers[0x01] & 2 != 0,
            self.registers[0x18],
            self.registers[0x1b] & 3,
        );
        self.advance_noise();
        self.advance_phases();
        self.resolve_csm();
        let clip = |value: i32| {
            i16::try_from(value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)))
                .expect("clamped sample")
        };
        (mix.map(clip), listening.map(clip))
    }

    fn advance_noise(&mut self) {
        let divider = 32 - u32::from((self.registers[0x0f] & 31).min(30));
        let phase = u32::from(self.noise_fraction) + 64 * (2048 / divider);
        for _ in 0..(phase >> 16) {
            let bit = 1 ^ (self.noise_history & 1) ^ ((self.noise_history >> 3) & 1);
            self.noise_history = (self.noise_history >> 1) | (bit << 16);
        }
        let [lo, hi, ..] = phase.to_le_bytes();
        self.noise_fraction = u16::from_le_bytes([lo, hi]);
    }

    fn advance_phases(&mut self) {
        for (channel, state) in self.channels.iter_mut().enumerate() {
            let kc = self.registers[0x28 + channel] & 127;
            let kf = self.registers[0x30 + channel] >> 2;
            let pms = (self.registers[0x38 + channel] >> 4) & 7;
            let pm = i32::from(self.lfo.pm);
            let vibrato = match pms {
                0 => 0,
                1..=5 => pm >> (6 - pms),
                _ => pm << (pms - 5),
            };
            for (slot, op) in state.operators.iter_mut().enumerate() {
                let addr = slot * 8 + channel;
                let increment = phase_increment(
                    kc,
                    kf,
                    self.registers[0xc0 + addr] >> 6,
                    self.registers[0x40 + addr],
                    vibrato,
                );
                op.phase = op.phase.wrapping_add(increment) & PHASE_MASK;
            }
        }
    }

    fn resolve_csm(&mut self) {
        let next = core::mem::take(&mut self.csm_pending);
        if self.csm_key != next {
            for (channel, state) in self.channels.iter_mut().enumerate() {
                let kc = self.registers[0x28 + channel] & 127;
                for (slot, op) in state.operators.iter_mut().enumerate() {
                    let ar = self.registers[0x80 + slot * 8 + channel];
                    op.key_edge(
                        op.manual || self.csm_key,
                        op.manual || next,
                        kc,
                        ar,
                        self.envelope_tick,
                    );
                }
            }
            self.csm_key = next;
        }
    }
}

impl Channel {
    fn sample(&mut self, control: u8, levels: [u16; 4], noise: Option<bool>) -> i32 {
        let [m1, m2, c1, c2] = self.operators;
        let [m1_level, m2_level, c1_level, c2_level] = levels;
        let feedback = (control >> 3) & 7;
        let [previous_m1, older] = self.feedback;
        let phase = if feedback == 0 {
            0
        } else {
            (previous_m1 + older) >> (10 - feedback)
        };
        self.feedback = [operator_sample(m1, m1_level, phase), previous_m1];

        let algorithm = control & 7;
        let memory = self.memory;
        let m2_input = if matches!(algorithm, 0..=2 | 5) {
            memory
        } else {
            0
        };
        let c1_input = if matches!(algorithm, 0 | 3..=6) {
            previous_m1
        } else {
            0
        };
        let m2_sample = operator_sample(m2, m2_level, m2_input >> 1);
        let c1_sample = operator_sample(c1, c1_level, c1_input >> 1);
        let c2_input = match algorithm {
            0 | 1 | 4 => m2_sample,
            2 => previous_m1 + m2_sample,
            3 => memory + m2_sample,
            5 => previous_m1,
            _ => 0,
        };
        let c2_sample = if let Some(positive) = noise {
            let magnitude = 2 * i32::from(1023_u16.saturating_sub(c2_level));
            if positive { magnitude } else { -magnitude }
        } else {
            operator_sample(c2, c2_level, c2_input >> 1)
        };
        self.memory = match algorithm {
            0 | 2 | 3 => c1_sample,
            1 => previous_m1 + c1_sample,
            5 => previous_m1,
            _ => memory,
        };
        match algorithm {
            0..=3 => c2_sample,
            4 => c1_sample + c2_sample,
            5 | 6 => m2_sample + c1_sample + c2_sample,
            _ => previous_m1 + m2_sample + c1_sample + c2_sample,
        }
    }
}

fn operator_sample(op: Operator, attenuation: u16, modulation: i32) -> i32 {
    let index = ((op.phase >> 16).wrapping_add_signed(modulation) & 1023) as usize;
    let quarter = index & 255;
    let folded = if index & 256 == 0 {
        quarter
    } else {
        255 - quarter
    };
    let log = 4 * u32::from(attenuation) + u32::from(LOG_SINE[folded]);
    if log >= 13 * 256 {
        return 0;
    }
    let magnitude = (4 * i32::from(EXPONENT[(log & 255) as usize])) >> (log >> 8);
    if index & 512 == 0 {
        magnitude
    } else {
        -magnitude
    }
}

fn phase_increment(kc: u8, kf: u8, dt2: u8, dt_mul: u8, pm: i32) -> u32 {
    let note = 64 * i32::from(kc - (kc >> 2)) + i32::from(kf);
    let coarse = [0, 384, 500, 608][usize::from(dt2)];
    let x = usize::try_from((note + coarse + pm).clamp(0, 6143)).unwrap_or_default();
    let base = 64 * ((reference_step(x % 768) << (x / 768)) >> 2);

    let dt1 = (dt_mul >> 4) & 7;
    let k = usize::from((kc >> 2).min(28));
    let magnitude = match usize::from(dt1 & 3) {
        0 => 0,
        detune => {
            let h = (k >> 2) + [0, 9, 11, 12][detune];
            let value = [16, 17, 19, 20, 22, 24, 27, 29][4 * (h & 1) + (k & 3)];
            64 * (value >> (9 - (h >> 1)))
        }
    };
    let tuned = if dt1 & 4 == 0 {
        base + magnitude
    } else {
        base - magnitude
    };
    let multiplier = u32::from(dt_mul & 15);
    if multiplier == 0 {
        tuned / 2
    } else {
        tuned * multiplier
    }
}

fn reference_step(subnote: usize) -> u32 {
    const ANCHORS: [u32; 48] = [
        1299, 1318, 1337, 1356, 1376, 1396, 1416, 1437, 1458, 1479, 1501, 1523, 1545, 1567, 1590,
        1613, 1637, 1660, 1685, 1709, 1734, 1759, 1785, 1811, 1837, 1864, 1891, 1918, 1946, 1975,
        2003, 2032, 2062, 2092, 2122, 2153, 2185, 2216, 2249, 2281, 2315, 2348, 2382, 2417, 2452,
        2488, 2524, 2561,
    ];
    const SLOPES: [u32; 48] = [
        19, 19, 19, 20, 20, 20, 21, 20, 21, 21, 22, 22, 22, 22, 23, 23, 23, 24, 24, 24, 25, 25, 26,
        26, 26, 27, 27, 28, 28, 28, 29, 30, 30, 30, 31, 31, 31, 31, 31, 31, 31, 31, 30, 30, 30, 30,
        30, 30,
    ];
    let segment = subnote / 16;
    let bits = subnote & 15;
    let slope = SLOPES[segment];
    let (weights, correction) = if segment <= 36 {
        ([slope >> 3, slope >> 2, slope >> 1, slope], 0)
    } else {
        let odd = slope | 1;
        (
            [odd / 8 + 2, 8, odd / 2, odd + 1],
            4 * u32::from(slope & 1 == 0 && bits & 0b1100 == 0b1100),
        )
    };
    let sum = weights
        .into_iter()
        .enumerate()
        .fold(correction, |sum, (bit, weight)| {
            if bits & (1 << bit) == 0 {
                sum
            } else {
                sum + weight
            }
        });
    ANCHORS[segment] + sum / 2
}

impl Lfo {
    fn advance(&mut self, hold: bool, rate: u8, waveform: u8) {
        if hold {
            self.phase = 0;
        } else {
            self.frames += 1;
            let interval = 1 << (18 - (rate >> 4));
            if self.frames >= interval {
                self.frames -= interval;
                let fraction = self.fraction + 16 + (rate & 15);
                self.phase = self.phase.wrapping_add(fraction >> 4);
                self.fraction = fraction & 15;
            }
        }
        for _ in 0..2 {
            let shifted = self.noise_history << 1;
            let bit = 1 ^ ((shifted >> 17) & 1) ^ ((shifted >> 14) & 1);
            self.noise_history = (shifted | bit) & ((1 << 25) - 1);
        }
        self.noise_wave[usize::from(self.phase.wrapping_add(1))] =
            (self.noise_history >> 17).to_le_bytes()[0];
        let (am, pm) = self.waveform(waveform);
        self.am = am * u16::from(self.am_depth) / 128;
        self.pm = pm * i16::from(self.pm_depth) / 128;
    }

    fn waveform(&self, waveform: u8) -> (u16, i16) {
        let phase = u16::from(self.phase);
        let p = i16::from(self.phase);
        match waveform {
            0 => (255 - phase, if p < 128 { p } else { p - 255 }),
            1 if p < 128 => (255, 128),
            1 => (0, -128),
            2 => {
                let am = if p < 128 {
                    255 - 2 * phase
                } else {
                    2 * phase - 256
                };
                let pm = match p {
                    0..=63 => 2 * p,
                    64..=127 => 255 - 2 * p,
                    128..=191 => 256 - 2 * p,
                    _ => 2 * p - 511,
                };
                (am, pm)
            }
            _ => {
                let sample = self.noise_wave[usize::from(self.phase)];
                (u16::from(sample), i16::from(sample) - 128)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Operator, operator_sample, phase_increment, reference_step};

    #[test]
    fn pitch_interpolation_endpoints_and_gap_alias() {
        assert_eq!(reference_step(0), 1299);
        assert_eq!(reference_step(767), 2593);
        assert_eq!(
            phase_increment(3, 0, 0, 1, 0),
            phase_increment(4, 0, 0, 1, 0)
        );
        assert_eq!(
            phase_increment(15, 0, 0, 1, 0),
            phase_increment(16, 0, 0, 1, 0)
        );
        assert_eq!(phase_increment(0, 0, 0, 1, -128), 20_736);
    }

    #[test]
    fn sine_peak_quarters_and_attenuation() {
        let op = Operator::default();
        for (index, sample) in [
            (0, 25),
            (255, 8168),
            (256, 8168),
            (767, -8168),
            (768, -8168),
        ] {
            assert_eq!(operator_sample(op, 0, index), sample);
        }
        assert_eq!(operator_sample(op, 64, 255), 4084);
        assert_eq!(operator_sample(op, 832, 255), 0);
    }
}

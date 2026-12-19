// SPDX-License-Identifier: MPL-2.0
//! YM2610 SSG at one counter step per 32 input clocks, OPNB spec §3.
use top_state::pod_struct;

const LEVEL: [u16; 32] = [
    0, 32, 78, 141, 178, 222, 262, 306, 369, 441, 509, 585, 701, 836, 965, 1112, 1334, 1595, 1853,
    2146, 2576, 3081, 3576, 4135, 5000, 6006, 7023, 8155, 9963, 11976, 14132, 16382,
];

#[derive(Clone, Copy)]
pub(super) struct Ssg {
    regs: [u8; 14],
    tone_count: [u16; 3],
    tone_high: [bool; 3],
    noise_count: u8,
    noise: u32,
    env_count: u16,
    env_position: u8,
}

pod_struct!(Ssg {
    1 => regs: [u8; 14], 2 => tone_count: [u16; 3], 3 => tone_high: [bool; 3],
    4 => noise_count: u8 => 0..62, 5 => noise: u32 => 1..131_072,
    6 => env_count: u16, 7 => env_position: u8 => 0..64,
});

impl Ssg {
    pub(super) const RESET: Self = Self {
        regs: [0; 14],
        tone_count: [0; 3],
        tone_high: [false; 3],
        noise_count: 0,
        noise: 1,
        env_count: 0,
        env_position: 0,
    };

    pub(super) fn read(&self, addr: u8) -> u8 {
        self.regs[usize::from(addr)]
    }

    pub(super) fn write(&mut self, addr: u8, data: u8) {
        self.regs[usize::from(addr)] = data;
        if addr == 13 {
            self.env_position = 0;
        }
    }

    pub(super) fn clock(&mut self) -> [u16; 3] {
        for i in 0..3 {
            let period = u16::from_le_bytes([self.regs[2 * i], self.regs[2 * i + 1] & 15]).max(1);
            if tick(&mut self.tone_count[i], period) {
                self.tone_high[i] = !self.tone_high[i];
            }
        }
        self.noise_count += 1;
        if self.noise_count >= 2 * (self.regs[6] & 31).max(1) {
            self.noise_count = 0;
            self.noise = (self.noise >> 1) | (((self.noise ^ (self.noise >> 3)) & 1) << 16);
        }
        let period = u16::from_le_bytes([self.regs[11], self.regs[12]]).max(1);
        if tick(&mut self.env_count, period) {
            let shape = self.regs[13] & 15;
            self.env_position = if shape & 9 == 8 {
                (self.env_position + 1) & 63
            } else {
                (self.env_position + 1).min(32)
            };
        }

        core::array::from_fn(|i| {
            let amplitude = self.regs[8 + i];
            let tone = self.tone_high[i] || self.regs[7] & (1 << i) != 0;
            let noise = self.noise & 1 != 0 || self.regs[7] & (8 << i) != 0;
            let level = if !tone || !noise {
                0
            } else if amplitude & 16 != 0 {
                envelope_level(self.regs[13] & 15, self.env_position)
            } else {
                let fixed = amplitude & 15;
                if fixed == 0 { 0 } else { 2 * fixed + 1 }
            };
            LEVEL[usize::from(level)]
        })
    }

    pub(super) fn valid(&self) -> bool {
        self.tone_count.iter().all(|&count| count < 4095)
            && self.env_count < u16::MAX
            && (self.regs[13] & 9 == 8 || self.env_position <= 32)
    }

    pub(super) fn inspect(&self) -> crate::inspect::SsgSnapshot {
        let shape = self.regs[13] & 15;
        let env_level = envelope_level(shape, self.env_position);
        let noise_out = self.noise & 1 != 0;
        let channels = core::array::from_fn(|i| {
            let amplitude = self.regs[8 + i];
            let tone_enabled = self.regs[7] & (1 << i) == 0;
            let noise_enabled = self.regs[7] & (8 << i) == 0;
            let tone = self.tone_high[i] || !tone_enabled;
            let noise = noise_out || !noise_enabled;
            let envelope_mode = amplitude & 16 != 0;
            let volume = amplitude & 15;
            let level = if !tone || !noise {
                0
            } else if envelope_mode {
                env_level
            } else if volume == 0 {
                0
            } else {
                2 * volume + 1
            };
            crate::inspect::SsgChannelSnapshot {
                period: u16::from_le_bytes([self.regs[2 * i], self.regs[2 * i + 1] & 15]),
                counter: self.tone_count[i],
                tone_enabled,
                noise_enabled,
                envelope_mode,
                volume,
                polarity: self.tone_high[i],
                output: LEVEL[usize::from(level)],
            }
        });
        crate::inspect::SsgSnapshot {
            channels,
            mixer_reg: self.regs[7],
            noise_period: self.regs[6] & 31,
            noise_counter: self.noise_count,
            noise_lfsr: self.noise,
            noise_output: noise_out,
            env_period: u16::from_le_bytes([self.regs[11], self.regs[12]]),
            env_counter: self.env_count,
            env_shape: shape,
            env_position: self.env_position,
            env_level,
        }
    }
}

fn tick(counter: &mut u16, period: u16) -> bool {
    *counter += 1;
    if *counter < period {
        return false;
    }
    *counter = 0;
    true
}

fn envelope_level(shape: u8, pos: u8) -> u8 {
    if pos >= 32 && shape & 8 == 0 {
        return 0;
    }
    let attack = shape & 4 != 0;
    let alternate = shape & 2 != 0 && pos >= 32;
    if pos >= 32 && shape & 1 != 0 {
        return if attack ^ alternate { 31 } else { 0 };
    }
    let level = pos & 31;
    if attack ^ alternate {
        level
    } else {
        31 - level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_periods_tone_noise_and_gates_use_the_same_counter_tick() {
        let mut ssg = Ssg::RESET;
        ssg.write(8, 15);
        ssg.write(9, 15);
        ssg.write(10, 15);
        ssg.write(7, 0x3c); // A tone only, B tone only, C bypassed.
        assert_eq!(ssg.clock(), [16_382; 3]);
        assert_eq!(ssg.clock(), [0, 0, 16_382]);
        ssg.write(7, 0x35); // A noise only, B tone only, C bypassed.
        assert_eq!(ssg.clock(), [0, 16_382, 16_382]);
        assert_eq!(ssg.noise, 1 << 16);
        ssg.write(7, 0x24); // A/B both gated, C bypassed.
        assert_eq!(ssg.clock(), [0, 0, 16_382]);
        assert_eq!(ssg.clock(), [0, 0, 16_382]);
    }

    #[test]
    fn all_envelope_shapes_and_live_restart_without_resetting_subperiod() {
        let expected = [
            [31, 0, 0, 0, 0],
            [31, 0, 0, 0, 0],
            [31, 0, 0, 0, 0],
            [31, 0, 0, 0, 0],
            [0, 31, 0, 0, 0],
            [0, 31, 0, 0, 0],
            [0, 31, 0, 0, 0],
            [0, 31, 0, 0, 0],
            [31, 0, 31, 30, 0],
            [31, 0, 0, 0, 0],
            [31, 0, 0, 1, 31],
            [31, 0, 31, 31, 31],
            [0, 31, 0, 1, 31],
            [0, 31, 31, 31, 31],
            [0, 31, 31, 30, 0],
            [0, 31, 0, 0, 0],
        ];
        for (shape, expected) in expected.into_iter().enumerate() {
            let mut ssg = Ssg::RESET;
            ssg.write(7, 0x3f);
            ssg.write(8, 0x10);
            ssg.write(13, u8::try_from(shape).unwrap());
            ssg.env_count = 0;
            ssg.write(11, 2);
            let mut selected = [0; 5];
            for i in 0..127 {
                let level = ssg.clock()[0];
                if let Some(position) = [0, 62, 64, 66, 126].iter().position(|&n| n == i) {
                    selected[position] = level;
                }
            }
            assert_eq!(selected, expected.map(|level| LEVEL[level]));
            ssg.write(13, 0xc);
            assert_eq!(ssg.clock(), [32, 0, 0]);
        }
    }
}

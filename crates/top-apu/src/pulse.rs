// SPDX-License-Identifier: MPL-2.0
//! Pulse timers, envelopes, and sweep units (S-NES-APU §§1, 5).

use top_state::Pod;

const DUTY: [u8; 4] = [0x80, 0xc0, 0xf0, 0x3f];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct Envelope {
    #[id(1)]
    pub(crate) control: u8,
    #[id(2)]
    pub(crate) start: bool,
    #[id(3)]
    pub(crate) divider: u8,
    #[id(4)]
    pub(crate) decay: u8,
}

impl Envelope {
    pub(crate) const fn cold() -> Self {
        Self {
            control: 0,
            start: false,
            divider: 0,
            decay: 0,
        }
    }

    pub(crate) fn quarter(&mut self) {
        let volume = self.control & 15;
        if self.start {
            self.start = false;
            self.divider = volume;
            self.decay = 15;
        } else if self.divider != 0 {
            self.divider -= 1;
        } else {
            self.divider = volume;
            if self.decay != 0 {
                self.decay -= 1;
            } else if self.control & 0x20 != 0 {
                self.decay = 15;
            }
        }
    }

    pub(crate) const fn volume(self) -> u8 {
        if self.control & 0x10 != 0 {
            self.control & 15
        } else {
            self.decay
        }
    }

    pub(crate) const fn valid(self) -> bool {
        self.divider <= 15 && self.decay <= 15
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct Pulse {
    #[id(1)]
    pub(crate) envelope: Envelope,
    #[id(2)]
    pub(crate) period: u16,
    #[id(3)]
    pub(crate) timer: u16,
    #[id(4)]
    pub(crate) position: u8,
    #[id(5)]
    pub(crate) sweep: u8,
    #[id(6)]
    pub(crate) sweep_divider: u8,
    #[id(7)]
    pub(crate) sweep_reload: bool,
}

impl Pulse {
    pub(crate) const fn cold() -> Self {
        Self {
            envelope: Envelope::cold(),
            period: 0,
            timer: 0,
            position: 0,
            sweep: 0,
            sweep_divider: 0,
            sweep_reload: false,
        }
    }

    pub(crate) fn write(&mut self, index: u16, value: u8) {
        match index {
            0 => self.envelope.control = value,
            1 => {
                self.sweep = value;
                self.sweep_reload = true;
            }
            2 => self.period = (self.period & 0x700) | u16::from(value),
            _ => {
                self.period = (self.period & 0xff) | (u16::from(value & 7) << 8);
                self.position = 0;
                self.envelope.start = true;
            }
        }
    }

    pub(crate) fn tick(&mut self) {
        if self.timer == 0 {
            self.timer = self.period;
            self.position = self.position.wrapping_sub(1) & 7;
        } else {
            self.timer -= 1;
        }
    }

    pub(crate) fn target(self, first: bool) -> i32 {
        let period = i32::from(self.period);
        let delta = period >> (self.sweep & 7);
        if self.sweep & 8 == 0 {
            period + delta
        } else {
            period - delta - i32::from(first)
        }
    }

    pub(crate) fn half(&mut self, first: bool) {
        self.sweep_divider = self.sweep_divider.wrapping_sub(1);
        let expired = self.sweep_divider == 0;
        if expired && self.sweep & 0x80 != 0 && self.sweep & 7 != 0 && self.period >= 8 {
            let target = self.target(first);
            if target <= 0x7ff {
                self.period = u16::try_from(target).unwrap_or(0);
            }
        }
        if expired || self.sweep_reload {
            self.sweep_divider = ((self.sweep >> 4) & 7) + 1;
            self.sweep_reload = false;
        }
    }

    pub(crate) fn output(self, length: u8, first: bool, swapped: bool) -> u8 {
        if length == 0 || self.period < 8 || self.target(first) > 0x7ff {
            return 0;
        }
        let mut duty = self.envelope.control >> 6;
        if swapped {
            duty = ((duty & 1) << 1) | (duty >> 1);
        }
        let bit = (DUTY[usize::from(duty)] >> self.position) & 1;
        bit * self.envelope.volume()
    }

    pub(crate) const fn valid(self) -> bool {
        self.envelope.valid() && self.period <= 0x7ff && self.timer <= 0x7ff && self.position < 8
    }
}

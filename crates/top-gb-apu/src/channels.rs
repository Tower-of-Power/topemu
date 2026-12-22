// SPDX-License-Identifier: MPL-2.0

use top_state::pod_struct;

pub(super) const fn pace(value: u8) -> u8 {
    if value == 0 { 8 } else { value }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Voice {
    pub active: bool,
    pub length: u16,
}

pod_struct!(Voice { 1 => active: bool, 2 => length: u16 });

impl Voice {
    pub(super) const ZERO: Self = Self {
        active: false,
        length: 0,
    };

    pub fn clock_length(&mut self) {
        if self.length != 0 {
            self.length -= 1;
            self.active &= self.length != 0;
        }
    }

    pub fn control(&mut self, maximum: u16, old: u8, new: u8, extra: bool, dac: bool) {
        let enabled = new & 0x40 != 0;
        let trigger = new & 0x80 != 0;
        if extra && enabled && old & 0x40 == 0 && self.length != 0 {
            self.length -= 1;
            self.active &= self.length != 0 || trigger;
        }
        if trigger {
            if self.length == 0 {
                self.length = maximum - u16::from(enabled && extra);
            }
            self.active = dac;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Envelope {
    pub volume: u8,
    pub remaining: u8,
    pub locked: bool,
    pub clock_high: bool,
}

pod_struct!(Envelope {
    1 => volume: u8, 2 => remaining: u8, 3 => locked: bool, 4 => clock_high: bool,
});

impl Envelope {
    pub(super) const ZERO: Self = Self {
        volume: 0,
        remaining: 0,
        locked: false,
        clock_high: false,
    };

    pub fn trigger(&mut self, reg: u8) {
        *self = Self {
            volume: reg >> 4,
            remaining: pace(reg & 7),
            locked: false,
            clock_high: false,
        };
    }

    pub const fn count_down(&mut self) {
        self.remaining = self.remaining.saturating_sub(1);
    }

    pub fn rise(&mut self, reg: u8) {
        if self.remaining == 0 {
            self.remaining = pace(reg & 7);
            self.clock_high = !self.locked && reg & 7 != 0;
        }
    }

    pub fn clock(&mut self, reg: u8) {
        if !core::mem::take(&mut self.clock_high) || self.locked || reg.trailing_zeros() >= 3 {
            return;
        }
        if reg & 8 == 0 {
            self.volume = self.volume.saturating_sub(1);
            self.locked = self.volume == 0;
        } else {
            self.volume = (self.volume + 1).min(15);
            self.locked = self.volume == 15;
        }
    }

    fn live_transition(&mut self, old: u8, new: u8) {
        let mut step = !self.locked
            && ((old.trailing_zeros() >= 3 && new & 7 != 0) || (old & 15 == 8 && new & 15 == 8));
        if self.clock_high {
            self.remaining = pace(new & 7);
        }
        let up = new & 8 != 0;
        if (old ^ new) & 8 != 0 {
            self.volume = if up && step {
                step = false;
                14u8.wrapping_sub(self.volume) & 15
            } else if up {
                self.volume ^ 15
            } else {
                (16 - self.volume) & 15
            };
        }
        if step {
            self.volume = (self.volume + if up { 1 } else { 15 }) & 15;
        }
    }

    pub fn write_live(&mut self, old: u8, new: u8, early: bool) {
        if new & 15 == 8 {
            self.volume = (self.volume + 1) & 15;
            if self.clock_high {
                self.remaining = 8;
            }
        } else if early {
            self.live_transition(old, 0xff);
            self.live_transition(0xff, new);
        } else {
            self.live_transition(old, new);
        }
    }

    pub const fn valid(self) -> bool {
        self.volume <= 15 && self.remaining <= 8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Pulse {
    pub remaining: u16,
    pub position: u8,
    pub latch: bool,
}

pod_struct!(Pulse { 1 => remaining: u16, 2 => position: u8, 3 => latch: bool });

impl Pulse {
    pub(super) const ZERO: Self = Self {
        remaining: 0,
        position: 0,
        latch: false,
    };

    pub fn trigger(&mut self, period: u16, active: bool, phase: u8) {
        let alignment = if self.remaining == 0 {
            u16::from(phase & 1)
        } else {
            self.remaining & 1
        };
        self.remaining = period + alignment + 2 * u16::from(!active);
        self.latch &= active;
    }

    pub fn elapse(&mut self, ticks: u16, period: u16, duty: u8) {
        if self.remaining == 0 {
            return;
        }
        self.remaining -= ticks;
        if self.remaining == 0 {
            self.remaining = period;
            self.position = (self.position + 1) & 7;
            let pattern = [0x01u8, 0x81, 0x87, 0x7e][usize::from(duty)];
            self.latch = pattern & (0x80 >> self.position) != 0;
        }
    }

    pub const fn valid(self) -> bool {
        self.position <= 7 && self.remaining <= 4099
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Sweep {
    pub shadow: u16,
    pub remaining: u8,
    pub enabled: bool,
    pub subtracted: bool,
}

pod_struct!(Sweep {
    1 => shadow: u16, 2 => remaining: u8, 3 => enabled: bool, 4 => subtracted: bool,
});

impl Sweep {
    pub(super) const ZERO: Self = Self {
        shadow: 0,
        remaining: 0,
        enabled: false,
        subtracted: false,
    };

    fn calculate(&mut self, reg: u8) -> Option<u16> {
        let delta = self.shadow >> (reg & 7);
        let result = if reg & 8 != 0 {
            self.subtracted = true;
            self.shadow - delta
        } else {
            self.shadow + delta
        };
        (result < 2048).then_some(result)
    }

    pub fn trigger(&mut self, reg: u8, frequency: u16, voice: &mut Voice) {
        *self = Self {
            shadow: frequency,
            remaining: pace((reg >> 4) & 7),
            enabled: reg & 0x77 != 0,
            subtracted: false,
        };
        if reg & 7 != 0 && self.calculate(reg).is_none() {
            voice.active = false;
        }
    }

    pub fn clock(&mut self, reg: u8, voice: &mut Voice) -> Option<u16> {
        self.remaining = self.remaining.saturating_sub(1);
        if self.remaining != 0 {
            return None;
        }
        let control_pace = (reg >> 4) & 7;
        self.remaining = pace(control_pace);
        if !self.enabled || control_pace == 0 {
            return None;
        }
        let Some(frequency) = self.calculate(reg) else {
            voice.active = false;
            return None;
        };
        if reg.trailing_zeros() >= 3 {
            return None;
        }
        self.shadow = frequency;
        if self.calculate(reg).is_none() {
            voice.active = false;
        }
        Some(frequency)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Wave {
    pub remaining: u16,
    pub position: u8,
    pub latched_byte: u8,
    pub fetch_window: bool,
}

pod_struct!(Wave {
    1 => remaining: u16, 2 => position: u8, 3 => latched_byte: u8, 4 => fetch_window: bool,
});

impl Wave {
    pub(super) const ZERO: Self = Self {
        remaining: 0,
        position: 0,
        latched_byte: 0,
        fetch_window: false,
    };

    pub fn elapse(&mut self, ticks: u16, period: u16, ram: &[u8; 16]) {
        self.fetch_window = false;
        if self.remaining == 0 {
            return;
        }
        self.remaining -= ticks;
        if self.remaining == 0 {
            self.remaining = period;
            self.position = (self.position + 1) & 31;
            self.latched_byte = ram[self.byte_index()];
            self.fetch_window = true;
        }
    }

    pub const fn byte_index(self) -> usize {
        (self.position >> 1) as usize
    }

    pub const fn output(self, level: u8) -> u8 {
        if level == 0 {
            return 0;
        }
        let shift = if self.position & 1 == 0 { 4 } else { 0 };
        ((self.latched_byte >> shift) & 15) >> (level - 1)
    }

    pub fn corrupt_on_trigger(self, ram: &mut [u8; 16], pocket: bool) {
        let offset = usize::from(((self.position + 1) >> 1) & 15);
        if offset < 4 && !pocket {
            ram[0] = ram[offset];
        } else {
            let base = offset & !3;
            let (first, aligned, selected) = (ram[0], ram[base], ram[offset]);
            ram[base] = (first & aligned) | ((first | aligned) & selected);
            ram.copy_within(base..base + 4, 0);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Noise {
    pub remaining: u16,
    pub counter: u16,
    pub shift_register: u16,
    pub feedback: bool,
}

pod_struct!(Noise {
    1 => remaining: u16, 2 => counter: u16, 3 => shift_register: u16, 4 => feedback: bool,
});

impl Noise {
    pub(super) const ZERO: Self = Self {
        remaining: 0,
        counter: 0,
        shift_register: 0,
        feedback: false,
    };

    pub fn trigger(&mut self, reg: u8) {
        *self = Self {
            remaining: Self::divisor(reg),
            counter: 0,
            shift_register: 0,
            feedback: false,
        };
    }

    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    const fn divisor(reg: u8) -> u16 {
        let code = (reg & 7) as u16;
        if code == 0 { 2 } else { 4 * code }
    }

    /// Returns the bit shifted out when the LFSR clocks.
    pub fn elapse(&mut self, ticks: u16, reg: u8, latch_feedback: bool) -> Option<bool> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= ticks;
        if self.remaining != 0 {
            return None;
        }
        self.remaining = Self::divisor(reg);
        let bit = 1u16 << (reg >> 4);
        let was_high = self.counter & bit != 0;
        self.counter = (self.counter + 1) & 0x3fff;
        let high = self.counter & bit != 0;
        let feedback = (self.shift_register ^ (self.shift_register >> 1)) & 1 == 0;
        if was_high && !high {
            self.feedback = feedback;
        }
        if !was_high && high {
            let input = u16::from(if latch_feedback {
                self.feedback
            } else {
                feedback
            });
            let out = self.shift_register & 1 != 0;
            self.shift_register = (self.shift_register >> 1) | (input << 14);
            if reg & 8 != 0 {
                self.shift_register = (self.shift_register & !(1 << 6)) | (input << 6);
            }
            return Some(out);
        }
        None
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Triangle sequencer and linear counter (S-NES-APU §2).

use top_state::Pod;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct Triangle {
    #[id(1)]
    pub(crate) control: u8,
    #[id(2)]
    pub(crate) period: u16,
    #[id(3)]
    pub(crate) timer: u16,
    #[id(4)]
    pub(crate) linear: u8,
    #[id(5)]
    pub(crate) reload: bool,
    #[id(6)]
    pub(crate) position: u8,
    #[id(7)]
    pub(crate) level: u8,
}

impl Triangle {
    pub(crate) const fn cold() -> Self {
        Self {
            control: 0,
            period: 0,
            timer: 0,
            linear: 0,
            reload: false,
            position: 0,
            level: 0,
        }
    }

    pub(crate) fn write(&mut self, addr: u16, value: u8) {
        match addr {
            0x4008 => self.control = value,
            0x400a => self.period = (self.period & 0x700) | u16::from(value),
            0x400b => {
                self.period = (self.period & 0xff) | (u16::from(value & 7) << 8);
                self.reload = true;
            }
            _ => {}
        }
    }

    pub(crate) fn quarter(&mut self) {
        if self.reload {
            self.linear = self.control & 0x7f;
        } else {
            self.linear = self.linear.saturating_sub(1);
        }
        self.reload &= self.control & 0x80 != 0;
    }

    pub(crate) fn tick(&mut self, length: u8) {
        if self.timer == 0 {
            self.timer = self.period;
            if length != 0 && self.linear != 0 {
                self.position = (self.position + 1) & 31;
                self.level = if self.position < 16 {
                    15 - self.position
                } else {
                    self.position - 16
                };
            }
        } else {
            self.timer -= 1;
        }
    }

    pub(crate) const fn valid(self) -> bool {
        self.linear <= 127
            && self.position < 32
            && self.level <= 15
            && self.period <= 0x7ff
            && self.timer <= 0x7ff
    }
}

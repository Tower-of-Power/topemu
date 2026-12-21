// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

use crate::{Lines, TIMER_PERIOD_TICKS};

pub(crate) const TIMER_IRQ: u8 = 4;

/// On-chip timer, IRQ controller and I/O latches (specification notes 8–10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Io {
    #[id(1)]
    reload: u8,
    #[id(2)]
    count: u8,
    #[id(3)]
    prescale: u16,
    #[id(4)]
    enabled: bool,
    #[id(5)]
    timer_request: bool,
    #[id(6)]
    irq_disable: u8,
    #[id(7)]
    buffer: u8,
    #[id(8)]
    port_output: u8,
}

impl Default for Io {
    fn default() -> Self {
        Self {
            reload: 0,
            count: 0,
            prescale: TIMER_PERIOD_TICKS,
            enabled: false,
            timer_request: false,
            irq_disable: 0,
            buffer: 0,
            port_output: 0xff,
        }
    }
}

impl Io {
    #[must_use]
    pub const fn port_output(&self) -> u8 {
        self.port_output
    }

    #[must_use]
    pub const fn buffer(&self) -> u8 {
        self.buffer
    }

    #[must_use]
    pub const fn irq_disable(&self) -> u8 {
        self.irq_disable
    }

    #[must_use]
    pub fn raw_requests(&self, lines: Lines) -> u8 {
        lines.irq_bits() | if self.timer_request { TIMER_IRQ } else { 0 }
    }

    pub(crate) fn eligible(&self, lines: Lines) -> u8 {
        self.raw_requests(lines) & !self.irq_disable
    }

    pub(crate) fn timer_eligible(&self) -> bool {
        self.timer_request && self.irq_disable & TIMER_IRQ == 0
    }

    pub(crate) fn valid(&self) -> bool {
        self.reload < 128
            && self.count < 128
            && (1..=TIMER_PERIOD_TICKS).contains(&self.prescale)
            && self.irq_disable < 8
    }

    pub(crate) fn advance(&mut self, mut ticks: u32) {
        if !self.enabled {
            return;
        }
        let period = u32::from(TIMER_PERIOD_TICKS);
        if ticks >= u32::from(self.prescale) {
            ticks -= u32::from(self.prescale);
            let decrements = 1 + ticks / period;
            let count = u32::from(self.count);
            let next = if decrements > count {
                self.timer_request = true;
                let reload = u32::from(self.reload);
                reload - (decrements - count - 1) % (reload + 1)
            } else {
                count - decrements
            };
            self.count = next.to_le_bytes()[0];
            self.prescale = TIMER_PERIOD_TICKS;
            ticks %= period;
        }
        self.prescale -= u16::from_le_bytes([ticks.to_le_bytes()[0], ticks.to_le_bytes()[1]]);
    }

    pub(crate) fn read(&mut self, physical: u32, lines: Lines, port: impl FnOnce() -> u8) -> u8 {
        self.buffer = match physical {
            0x1f_ec00..=0x1f_efff => {
                let count = if self.count == 0 && self.prescale <= 15 {
                    0x7f
                } else {
                    self.count
                };
                (self.buffer & 0x80) | count
            }
            0x1f_f000..=0x1f_f3ff => port(),
            0x1f_f400..=0x1f_f7ff => match physical & 3 {
                2 => (self.buffer & 0xf8) | self.irq_disable,
                3 => (self.buffer & 0xf8) | self.raw_requests(lines),
                _ => self.buffer,
            },
            _ => self.buffer,
        };
        self.buffer
    }

    /// Returns whether the board also needs to receive the output write.
    pub(crate) fn write(&mut self, physical: u32, value: u8) -> bool {
        self.buffer = value;
        match physical {
            0x1f_e800..=0x1f_ebff => return true,
            0x1f_ec00..=0x1f_efff if physical & 1 == 0 => self.reload = value & 0x7f,
            0x1f_ec00..=0x1f_efff => {
                let enabled = value & 1 != 0;
                if self.enabled != enabled {
                    self.enabled = enabled;
                    self.count = self.reload;
                    self.prescale = TIMER_PERIOD_TICKS;
                }
            }
            0x1f_f000..=0x1f_f3ff => {
                self.port_output = value;
                return true;
            }
            0x1f_f400..=0x1f_f7ff => match physical & 3 {
                2 => self.irq_disable = value & 7,
                3 => self.timer_request = false,
                _ => {}
            },
            _ => {}
        }
        false
    }
}

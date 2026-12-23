// SPDX-License-Identifier: MPL-2.0
//! PC-FX interval timer, ports F00–FFF. See [board notes 11–12](super::board)
//! for the 15-clock divider, frozen count, reload and request semantics (U-1713).

use top_state::Pod;
use top_time::PcfxTimebase;

use super::board::PCFX_TIMER_DIVIDER;

const ENABLE_IRQ: u16 = 1;
const ENABLE_COUNT: u16 = 2;
const REQUEST: u16 = 4;
const DIV: u64 = PCFX_TIMER_DIVIDER as u64 * PcfxTimebase::CLOCK;
pub(super) const MAX_PERIOD: u64 = 65_536 * DIV;

#[derive(Clone, Copy, Pod)]
pub(super) struct Timer {
    #[id(1)]
    control: u16,
    #[id(2)]
    reload: u16,
    #[id(3)]
    frozen: u64,
    #[id(4)]
    deadline: Option<u64>,
}

impl Timer {
    /// Reset zeroes TCR, TMR and the count (board note 21), so the timer is
    /// stopped with its request clear and DWC reads 0 before the first start.
    pub const RESET: Self = Self {
        control: 0,
        reload: 0,
        frozen: 0,
        deadline: None,
    };

    const fn period(self) -> u64 {
        if self.reload == 0 {
            MAX_PERIOD
        } else {
            self.reload as u64 * DIV
        }
    }

    pub const fn next_edge(self) -> u64 {
        match self.deadline {
            Some(edge) => edge,
            None => u64::MAX,
        }
    }

    const fn remaining(self, at: u64) -> u64 {
        match self.deadline {
            Some(deadline) => deadline.saturating_sub(at),
            None => self.frozen,
        }
    }

    pub const fn irq(self) -> bool {
        self.control & REQUEST != 0
    }

    pub fn service(&mut self, at: u64) {
        if self.deadline == Some(at) {
            self.deadline = Some(at + self.period());
            if self.control & ENABLE_IRQ != 0 {
                self.control |= REQUEST;
            }
        }
    }

    pub fn read(self, port: u32, at: u64) -> u16 {
        match port & 0xc0 {
            0 => self.control,
            0x80 => self.reload,
            0xc0 => {
                let [lo, hi, ..] = self.remaining(at).div_ceil(DIV).to_le_bytes();
                u16::from_le_bytes([lo, hi])
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, port: u32, data: u16, at: u64) {
        match port & 0xc0 {
            0 => {
                match (self.deadline.is_some(), data & ENABLE_COUNT != 0) {
                    (false, true) => {
                        self.deadline = Some(at + self.period());
                        self.frozen = 0;
                    }
                    (true, false) => {
                        self.frozen = self.remaining(at);
                        self.deadline = None;
                    }
                    _ => {}
                }
                self.control = data & 7;
            }
            0x80 => self.reload = data,
            _ => {}
        }
    }

    pub fn valid(self, cut: u64) -> bool {
        self.control <= 7
            && self.frozen <= MAX_PERIOD
            && self.frozen % PcfxTimebase::CLOCK == 0
            && (self.control & ENABLE_COUNT != 0) == self.deadline.is_some()
            && self.deadline.is_none_or(|edge| {
                self.frozen == 0 && super::valid_clock_deadline(edge, cut, MAX_PERIOD)
            })
    }
}

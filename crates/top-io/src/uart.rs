// SPDX-License-Identifier: MPL-2.0
use top_state::pod_struct;

use crate::{NEVER, deadline};

pub(crate) const SIN: u8 = 0x20;
pub(crate) const SOUT: u8 = 0x10;
pub(crate) const RINT: u8 = 0x08;

#[derive(Clone, Copy)]
pub(crate) struct Uart {
    pub(crate) config: u8,
    pub(crate) tx: u8,
    pub(crate) rx: u8,
    ready: bool,
    error: bool,
    full: bool,
    // Bit 0 is start, 1..=8 are data, 9 is stop, 10 is idle.
    bit: u8,
    shift: u8,
    period: u32,
    pub(crate) next: u64,
}

pod_struct!(Uart {
    1 => config: u8, 2 => tx: u8, 3 => rx: u8,
    4 => ready: bool, 5 => error: bool, 6 => full: bool,
    7 => bit: u8 => 0..11, 8 => shift: u8, 9 => period: u32, 10 => next: u64,
});

impl Uart {
    pub(crate) const fn power() -> Self {
        Self {
            config: 0,
            tx: 0xff,
            rx: 0,
            ready: false,
            error: false,
            full: false,
            bit: 10,
            shift: 0,
            period: 0,
            next: NEVER,
        }
    }

    pub(crate) const fn status(self) -> u8 {
        self.config | (self.error as u8) << 2 | (self.ready as u8) << 1 | self.full as u8
    }

    pub(crate) const fn interrupt(self) -> bool {
        self.ready && self.config & RINT != 0
    }

    pub(crate) fn configure(&mut self, data: u8, at: u64, pal: bool, phase: u64) {
        let rate_changed = (self.config ^ data) & 0xc0 != 0;
        self.config = data & 0xf8;
        if rate_changed && self.bit == 10 && self.full {
            self.schedule_start(at, pal, phase);
        }
    }

    fn schedule_start(&mut self, at: u64, pal: bool, phase: u64) {
        let period = u64::from(self.bit_period(pal));
        let offset = (at % period + period - phase % period) % period;
        self.next = at.checked_add(period - offset).unwrap_or(NEVER);
    }

    pub(crate) fn write(&mut self, byte: u8, at: u64, pal: bool, phase: u64) {
        self.tx = byte;
        self.full = true;
        if self.bit == 10 && self.next == NEVER {
            self.schedule_start(at, pal, phase);
        }
    }

    fn bit_period(self, pal: bool) -> u32 {
        let base = if pal { 33_264 } else { 33_600 };
        base * [1, 2, 4, 16][usize::from(self.config >> 6)]
    }

    pub(crate) fn tick(&mut self, at: u64, pal: bool) {
        self.bit = self.bit.saturating_add(1).min(10);
        if self.bit == 10 && self.full {
            self.bit = 0;
            self.shift = self.tx;
            self.full = false;
            self.period = self.bit_period(pal);
        }
        self.next = if self.bit == 10 {
            NEVER
        } else {
            deadline(at, self.period)
        };
    }

    pub(crate) const fn tl(self) -> bool {
        match self.bit {
            0 => false,
            1..=8 => self.shift & (1 << (self.bit - 1)) != 0,
            _ => true,
        }
    }

    pub(crate) fn receive(&mut self, data: u8, error: bool) {
        if self.config & SIN != 0 {
            self.rx = data;
            self.ready = true;
            self.error = error;
        }
    }

    pub(crate) fn read_effect(&mut self) {
        self.ready = false;
        self.error = false;
    }

    pub(crate) fn valid(self) -> bool {
        self.config.trailing_zeros() >= 3 && (self.bit == 10 || self.period != 0)
    }
}

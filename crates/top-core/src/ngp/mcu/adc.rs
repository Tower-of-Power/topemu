// SPDX-License-Identifier: MPL-2.0
//! MCU §§12, 19. Full-scale battery and spare inputs (U-1315, U-1320).
use super::{Interrupts, Pod, Source};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Adc {
    #[id(1)]
    mode: u8,
    #[id(2)]
    channel: u8,
    #[id(3)]
    remaining: u16,
    #[id(4)]
    end: bool,
    #[id(5)]
    results: [u16; 4],
}

impl Adc {
    /// No conversion runs. The result registers are indeterminate at reset
    /// (register map, U-3695).
    pub const RESET: Self = Self {
        mode: 0,
        channel: 0,
        remaining: 0,
        end: false,
        results: [0; 4],
    };

    fn first(self) -> u8 {
        if self.mode & 16 == 0 {
            self.mode & 3
        } else {
            0
        }
    }
    fn period(self) -> u16 {
        if self.mode & 8 == 0 { 320 } else { 640 }
    }
    pub fn valid(self) -> bool {
        self.mode & !0x3b == 0
            && self.remaining <= self.period()
            && (self.first()..=self.mode & 3).contains(&self.channel)
            && self.results.iter().all(|&v| v <= 1023)
    }
    pub fn read(self, addr: u8) -> u8 {
        if addr == 0x6d {
            return self.mode | u8::from(self.remaining != 0) << 6 | u8::from(self.end) << 7;
        }
        let word = self.results[usize::from(addr >> 1 & 3)] << 6 | 63;
        word.to_le_bytes()[usize::from(addr & 1)]
    }
    pub fn commit_read(&mut self, irq: &mut Interrupts, addr: u8) {
        self.end = false;
        if addr & 1 != 0 && (self.first()..=self.mode & 3).contains(&(addr >> 1 & 3)) {
            irq.clear(Source::Ad);
        }
    }
    pub fn write(&mut self, v: u8) {
        if self.remaining != 0 {
            // Let the current sequence finish when repeat is cancelled.
            self.mode &= v | !0x20;
            return;
        }
        self.mode = v & 0x3b;
        self.channel = self.first();
        if v & 4 != 0 {
            self.remaining = self.period();
        }
    }
    pub fn next(self) -> u64 {
        if self.remaining == 0 {
            u64::MAX
        } else {
            u64::from(self.remaining)
        }
    }
    pub fn elapse(&mut self, irq: &mut Interrupts, delta: u64) {
        if self.remaining == 0 {
            return;
        }
        self.remaining -= u16::try_from(delta).expect("ADC deadline");
        if self.remaining != 0 {
            return;
        }
        self.results[usize::from(self.channel)] = 1023;
        if self.channel == self.mode & 3 {
            self.end = true;
            irq.request(Source::Ad);
            if self.mode & 32 == 0 {
                return;
            }
            self.channel = self.first();
        } else {
            self.channel += 1;
        }
        self.remaining = self.period();
    }
}

impl Adc {
    /// A read-only copy for the debugger's viewers.
    pub(super) fn view(self) -> super::view::AdcView {
        super::view::AdcView {
            mode: self.mode,
            channel: self.channel,
            remaining: self.remaining,
            end: self.end,
            results: self.results,
        }
    }
}

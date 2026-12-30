// SPDX-License-Identifier: MPL-2.0
use super::{Adsp21xx, Adsp21xxBus, Cycle, MASK, Model, TIMER};

const SCALE: usize = 27;
const COUNT: usize = 28;
const PERIOD: usize = 29;
const WAIT: usize = 30;
const SYS: usize = 31;

impl Adsp21xx {
    pub(super) fn boot_byte(&mut self, bus: &mut impl Adsp21xxBus, offset: u16) -> Cycle {
        let byte = bus.boot_rom_read(offset);
        if offset == 3 {
            let size = (u16::from(byte) + 1) * 32;
            if size > self.model.pm_words() * 4 {
                return Cycle::InvalidBoot;
            }
            self.s.boot_end = size;
        }
        if offset % 4 != 3 {
            let ok = self.ram.set(usize::from(offset - offset / 4), byte);
            debug_assert!(ok);
        }
        self.s.boot = (offset + 1 < self.s.boot_end).then_some(offset + 1);
        Cycle::Boot
    }
    fn delay(&mut self, cycles: u16) {
        self.s.wait = self.s.wait.saturating_add(cycles);
    }
    pub fn read_pm(&mut self, bus: &mut impl Adsp21xxBus, address: u16) -> u32 {
        let a = address & MASK;
        if a < self.model.pm_words() {
            let i = usize::from(a) * 3;
            let b = self.ram.bytes();
            u32::from_be_bytes([0, b[i], b[i + 1], b[i + 2]])
        } else {
            self.delay((self.s.control[WAIT] >> 12) & 7);
            bus.read_pm(a) & 0xff_ffff
        }
    }
    pub fn write_pm(&mut self, bus: &mut impl Adsp21xxBus, address: u16, value: u32) {
        let a = address & MASK;
        if a < self.model.pm_words() {
            let ok = self
                .ram
                .write(usize::from(a) * 3, &value.to_be_bytes()[1..]);
            debug_assert!(ok);
        } else {
            self.delay((self.s.control[WAIT] >> 12) & 7);
            bus.write_pm(a, value & 0xff_ffff);
        }
    }
    fn dm_wait(&mut self, a: u16) {
        self.delay((self.s.control[WAIT] >> (3 * (a >> 12))) & 7);
    }

    pub fn read_dm(&mut self, bus: &mut impl Adsp21xxBus, address: u16) -> u16 {
        match address & MASK {
            0x3900..=0x39ff if self.model == Model::Adsp2104 => 0,
            a @ 0x3800..=0x39ff => {
                let i = 3072 + usize::from(a - 0x3800) * 2;
                let b = self.ram.bytes();
                u16::from_be_bytes([b[i], b[i + 1]])
            }
            a @ 0x3fe0..=0x3fff => self.s.control[usize::from(a & 31)],
            a => {
                self.dm_wait(a);
                bus.read_dm(a)
            }
        }
    }

    pub fn write_dm(&mut self, bus: &mut impl Adsp21xxBus, address: u16, value: u16) {
        match address & MASK {
            0x3900..=0x39ff if self.model == Model::Adsp2104 => {}
            a @ 0x3800..=0x39ff => {
                let ok = self.ram.set16w(1536 + usize::from(a - 0x3800), value);
                debug_assert!(ok);
            }
            a @ 0x3fe0..=0x3fff => self.control(usize::from(a & 31), value),
            a => {
                self.dm_wait(a);
                bus.write_dm(a, value);
            }
        }
    }
    fn control(&mut self, reg: usize, value: u16) {
        if reg == SYS && value & 0x200 != 0 {
            self.restart();
            return;
        }
        if reg == SCALE {
            self.s.prescale = 0;
        }
        if reg == SYS {
            for p in 0..2 {
                if value & (0x1000 >> p) == 0 {
                    self.s.ports[p] = super::Port::RESET;
                }
            }
        }
        self.s.control[reg] = if reg == SCALE { value & 255 } else { value };
    }

    pub(super) fn tick_timer(&mut self) {
        if self.s.mstat & TIMER == 0 {
            return;
        }
        if self.s.prescale < self.s.control[SCALE] {
            self.s.prescale += 1;
        } else {
            self.s.prescale = 0;
            if self.s.control[COUNT] == 0 {
                self.s.control[COUNT] = self.s.control[PERIOD];
                self.s.pending |= 1;
            } else {
                self.s.control[COUNT] -= 1;
            }
        }
    }

    fn serial_period(&self, bus: &impl Adsp21xxBus, p: usize, base: usize) -> u64 {
        let ctrl = self.s.control[base + 3];
        if ctrl & 0x4000 == 0 {
            return u64::from(bus.external_period(u8::from(p == 1)));
        }
        let clocks = u64::from(self.s.control[base + 2]) + 1;
        let width = u64::from(ctrl & 15) + 1;
        let frame = if ctrl & 0x200 != 0 {
            width.max(u64::from(self.s.control[base + 1]) + 1)
        } else {
            width
        };
        2 * clocks * frame
    }

    fn transfer_address(&mut self, select: u16, irq: u16) -> u16 {
        let i = usize::from((select >> 2) & 7);
        let m = (i & 4) | usize::from(select & 3);
        let (a, wrap) = self.s.address(i, m);
        if wrap {
            self.s.pending |= irq;
        }
        a
    }

    pub(super) fn tick_ports(&mut self, bus: &mut impl Adsp21xxBus) {
        for p in 0..2 {
            if (p == 0 && self.model == Model::Adsp2105) || self.s.control[SYS] & (0x1000 >> p) == 0
            {
                continue;
            }
            let base = 19 - 4 * p;
            let auto = self.s.control[base];
            let period = self.serial_period(bus, p, base);
            if period == 0 {
                continue;
            }
            let number = u8::from(p == 1);
            let ctrl = self.s.control[base + 3];
            let width = u64::from(ctrl & 15) + 1;
            let port = &mut self.s.ports[p];
            port.phase += 1;
            if let Some(word) = port.tx_shift {
                // Frame padding follows the data. A supplied external
                // frame clock is divided evenly over the active bits.
                let clocks = if ctrl & 0x4000 == 0 {
                    period
                } else {
                    2 * (u64::from(self.s.control[base + 2]) + 1) * width
                };
                let first = (port.phase - 1) * width / clocks;
                let end = (port.phase * width / clocks).min(width);
                for n in first..end {
                    let bit = width - 1 - n;
                    bus.sport_tx_bit(number, word & (1 << bit) != 0, bit == 0);
                }
            }
            if port.phase < period {
                continue;
            }
            port.phase = 0;
            let tx_irq = 16 >> (2 * p);
            let rx_irq = tx_irq >> 1;
            if let Some(word) = port.tx_shift.take() {
                bus.sport_tx(number, word & (u16::MAX >> (16 - width)));
                port.tx_shift = port.tx_holding.take();
                if auto & 2 == 0 {
                    self.s.pending |= tx_irq;
                } else if port.tx_shift.is_none() {
                    // A queued TX write already supplies the next word.
                    let a = self.transfer_address(auto >> 7, tx_irq);
                    self.s.ports[p].tx_shift = Some(self.read_dm(bus, a));
                }
            }
            if let Some(word) = bus.sport_rx(number) {
                self.s.ports[p].rx = word;
                if auto & 1 != 0 {
                    let a = self.transfer_address(auto >> 2, rx_irq);
                    self.write_dm(bus, a, word);
                } else {
                    self.s.pending |= rx_irq;
                }
            }
        }
    }
}

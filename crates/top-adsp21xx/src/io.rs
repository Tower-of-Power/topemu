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
            self.pm_wait();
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
            self.pm_wait();
            bus.write_pm(a, value & 0xff_ffff);
        }
    }
    fn pm_wait(&mut self) {
        self.delay(self.s.control[SYS] & 7);
    }
    fn dm_wait(&mut self, a: u16) {
        let zone = match a {
            0..=0x03ff => 0,
            0x0400..=0x07ff => 1,
            0x0800..=0x2fff => 2,
            0x3000..=0x33ff => 3,
            0x3400..=0x37ff => 4,
            // Internal and reserved.
            _ => return,
        };
        self.delay((self.s.control[WAIT] >> (3 * zone)) & 7);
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
        if reg == SCALE {
            self.s.prescale = 0;
        }
        self.s.control[reg] = match reg {
            SCALE => value & 255,
            SYS => value & !0x200,
            _ => value,
        };
        if reg == SYS {
            for p in 0..2 {
                if !self.port_enabled(p) {
                    self.s.ports[p] = super::Port::RESET;
                }
            }
            if value & 0x200 != 0 {
                self.reboot();
            }
        }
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

    /// SPORT1 needs its enable and its serial configuration bit. With
    /// the latter clear the pins carry flags and interrupts instead.
    fn port_enabled(&self, p: usize) -> bool {
        let mask = if p == 0 { 0x1000 } else { 0x0c00 };
        self.s.control[SYS] & mask == mask && !(p == 0 && self.model == Model::Adsp2105)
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
            if !self.port_enabled(p) {
                continue;
            }
            let base = 19 - 4 * p;
            let ctrl = self.s.control[base + 3];
            let width = u64::from(ctrl & 15) + 1;
            // An external clock is supplied as one word period, divided
            // evenly over the active bits.
            let (word, frame) = if ctrl & 0x4000 == 0 {
                let period = u64::from(bus.external_period(u8::from(p == 1)));
                (period, period)
            } else {
                let bit = 2 * (u64::from(self.s.control[base + 2]) + 1);
                // RFSDIV spaces internally generated receive frames only.
                let slots = if ctrl & 0x2100 == 0x2100 {
                    width.max(u64::from(self.s.control[base + 1]) + 1)
                } else {
                    width
                };
                (bit * width, bit * slots)
            };
            if word != 0 {
                self.tick_tx(bus, p, width, word);
                self.tick_rx(bus, p, frame);
            }
        }
    }

    fn tick_tx(&mut self, bus: &mut impl Adsp21xxBus, p: usize, width: u64, clocks: u64) {
        let number = u8::from(p == 1);
        let port = &mut self.s.ports[p];
        let Some(word) = port.tx_shift else {
            return;
        };
        port.phase += 1;
        let phase = port.phase;
        let first = (phase - 1) * width / clocks;
        let end = (phase * width / clocks).min(width);
        for n in first..end {
            let bit = width - 1 - n;
            bus.sport_tx_bit(number, word & (1 << bit) != 0, bit == 0);
        }
        // The falling SCLK edge inside the second bit, 1.5 bits in. A new
        // divider can move it either way, but each word asks just once,
        // and before its successor is taken from TX.
        if !port.asked && phase >= (3 * clocks).div_ceil(2 * width).min(clocks) {
            port.asked = true;
            let irq = 16 >> (2 * p);
            let auto = self.s.control[19 - 4 * p];
            if auto & 2 == 0 {
                self.s.pending |= irq;
            } else {
                self.delay(1);
                let a = self.transfer_address(auto >> 7, irq);
                let next = self.read_dm(bus, a);
                self.s.ports[p].load_tx(next);
            }
        }
        if phase >= clocks {
            bus.sport_tx(number, word & (u16::MAX >> (16 - width)));
            let port = &mut self.s.ports[p];
            let next = port.tx_holding.take();
            port.start(next);
        }
    }

    fn tick_rx(&mut self, bus: &mut impl Adsp21xxBus, p: usize, frame: u64) {
        let port = &mut self.s.ports[p];
        port.rx_phase += 1;
        if port.rx_phase < frame {
            return;
        }
        port.rx_phase = 0;
        let Some(word) = bus.sport_rx(u8::from(p == 1)) else {
            return;
        };
        port.rx = word;
        let irq = 8 >> (2 * p);
        let auto = self.s.control[19 - 4 * p];
        if auto & 1 == 0 {
            self.s.pending |= irq;
        } else {
            // Charged first: a store to SYS can reboot and drop it.
            self.delay(1);
            let a = self.transfer_address(auto >> 2, irq);
            self.write_dm(bus, a, word);
        }
    }
}

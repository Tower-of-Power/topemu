// SPDX-License-Identifier: MPL-2.0
//! Tier-2 M2 and A12 IRQ counters. See the parent module §§1 and 3.1–3.5.

use top_state::Pod;

const ENABLED: u8 = 1;
const PENDING: u8 = 2;
const RELOAD: u8 = 4;
const A12_HIGH: u8 = 8;
const CPU_MODE: u8 = 16;
const FORCE_CLOCK: u8 = 32;

/// Side-effect-free peek snapshot of a Tier-2 mapper IRQ counter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tier2IrqDebug {
    pub counter: u16,
    pub latch: u16,
    /// `bit 0 = enabled`, `bit 1 = pending`, `bit 2 = reload pending`,
    /// `bit 3 = A12 high`, `bit 4 = CPU mode (RAMBO-1)`, `bit 5 = force clock (RAMBO-1)`.
    pub flags: u8,
    pub width: u8,
    pub delay: u8,
    pub low: u8,
    pub divider: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct Irq {
    #[id(1)]
    counter: u16,
    #[id(2)]
    latch: u16,
    #[id(3)]
    flags: u8,
    #[id(4)]
    width: u8,
    #[id(5)]
    delay: u8,
    #[id(6)]
    low: u8,
    #[id(7)]
    divider: u8,
}

impl Irq {
    pub(super) const fn cold() -> Self {
        Self {
            counter: 0,
            latch: 0,
            flags: 0,
            width: 0,
            delay: 0,
            low: 0,
            divider: 0,
        }
    }

    pub(super) fn valid(self, mapper: u16, submapper: u8) -> bool {
        let mask = match mapper {
            16 | 18 | 65 | 153 | 159 => ENABLED | PENDING,
            48 => ENABLED | PENDING | RELOAD | A12_HIGH,
            64 => ENABLED | PENDING | RELOAD | A12_HIGH | CPU_MODE | FORCE_CLOCK,
            _ => return self == Self::cold(),
        };
        self.flags & !mask == 0
            && self.width & if mapper == 18 { !0x0e } else { 0xff } == 0
            && self.delay
                <= match mapper {
                    48 if submapper == 0 => 22,
                    48 => 6,
                    64 => 2,
                    _ => 0,
                }
            && self.low
                <= match mapper {
                    48 => 3,
                    64 => 31,
                    _ => 0,
                }
            && self.divider <= if mapper == 64 { 3 } else { 0 }
            && (self.delay == 0 || self.has(ENABLED))
            && (!self.has(A12_HIGH) || self.low == 0)
            && (!matches!(mapper, 48 | 64) || self.latch <= 255)
            && (mapper != 48 || self.counter <= 255)
            && (mapper != 64 || self.counter <= 256)
    }

    const fn has(self, bits: u8) -> bool {
        self.flags & bits != 0
    }

    pub(super) const fn pending(self) -> bool {
        self.has(PENDING)
    }

    pub(super) const fn debug(self) -> Tier2IrqDebug {
        Tier2IrqDebug {
            counter: self.counter,
            latch: self.latch,
            flags: self.flags,
            width: self.width,
            delay: self.delay,
            low: self.low,
            divider: self.divider,
        }
    }

    pub(super) const fn a12_filter(self, mapper: u16) -> Option<(bool, u8, bool)> {
        match mapper {
            48 => Some((self.has(A12_HIGH), self.low, self.low == 3)),
            64 => Some((
                self.has(A12_HIGH),
                self.low,
                self.low == 31 && !self.has(CPU_MODE | FORCE_CLOCK),
            )),
            _ => None,
        }
    }

    fn acknowledge(&mut self) {
        self.flags &= !PENDING;
        self.delay = 0;
    }

    fn enable(&mut self, enable: bool) {
        if enable {
            self.flags |= ENABLED;
        } else {
            self.flags &= !ENABLED;
        }
    }

    pub(super) fn bandai_control(&mut self, value: u8, early: bool) {
        self.acknowledge();
        self.enable(value & 1 != 0);
        if !early {
            self.counter = self.latch;
        }
    }

    pub(super) fn bandai_byte(&mut self, high: bool, value: u8, early: bool) {
        let target = if early {
            &mut self.counter
        } else {
            &mut self.latch
        };
        set_byte(target, high, value);
    }

    pub(super) fn write_jaleco(&mut self, reg: u16, value: u8) {
        match reg {
            0xe000..=0xe003 => {
                let shift = (reg & 3) * 4;
                self.latch = (self.latch & !(15 << shift)) | (u16::from(value) << shift);
            }
            0xf000 => {
                self.counter = self.latch;
                self.acknowledge();
            }
            0xf001 => {
                self.acknowledge();
                self.width = value & 0x0e;
                self.enable(value & 1 != 0);
            }
            _ => {}
        }
    }

    pub(super) fn write_irem(&mut self, reg: u16, value: u8) {
        match reg {
            0x9003 => {
                self.acknowledge();
                self.enable(value & 0x80 != 0);
            }
            0x9004 => {
                self.counter = self.latch;
                self.acknowledge();
            }
            0x9005 | 0x9006 => set_byte(&mut self.latch, reg == 0x9005, value),
            _ => {}
        }
    }

    pub(super) fn write_tc0690(&mut self, reg: u16, value: u8, submapper: u8) {
        match reg {
            0xc000 => {
                self.latch = u16::from((!value).wrapping_add(u8::from(submapper == 1)));
                self.acknowledge();
            }
            0xc001 => {
                self.counter = 0;
                self.flags |= RELOAD;
                self.acknowledge();
            }
            0xc002 => self.enable(true),
            0xc003 => {
                self.enable(false);
                self.acknowledge();
            }
            _ => {}
        }
    }

    pub(super) fn write_rambo(&mut self, reg: u16, value: u8) {
        match reg {
            0xc000 => self.latch = u16::from(value),
            0xc001 => {
                self.flags |= RELOAD;
                if value & 1 != 0 {
                    self.divider = 0;
                    self.flags = (self.flags | CPU_MODE) & !FORCE_CLOCK;
                } else if self.has(CPU_MODE) {
                    self.flags = (self.flags & !CPU_MODE) | FORCE_CLOCK;
                }
            }
            0xe000 => {
                self.enable(false);
                self.acknowledge();
            }
            0xe001 => self.enable(true),
            _ => {}
        }
    }

    pub(super) fn observe(&mut self, mapper: u16, submapper: u8, addr: u16) {
        if addr & 0x1000 == 0 {
            self.flags &= !A12_HIGH;
        } else if !self.has(A12_HIGH) {
            self.flags |= A12_HIGH;
            let low = core::mem::take(&mut self.low);
            if mapper == 48 && low == 3 {
                self.counter = if self.counter == 0 || self.has(RELOAD) {
                    self.latch
                } else {
                    self.counter - 1
                };
                self.flags &= !RELOAD;
                self.schedule(if submapper == 1 { 6 } else { 22 });
            } else if mapper == 64 && low == 31 && !self.has(CPU_MODE | FORCE_CLOCK) {
                self.clock_rambo(2);
            }
        }
    }

    fn schedule(&mut self, delay: u8) {
        if self.counter == 0 && self.has(ENABLED) && self.delay == 0 {
            self.delay = delay;
        }
    }

    fn clock_rambo(&mut self, delay: u8) {
        if self.has(RELOAD) {
            self.counter = self.latch + if self.latch <= 1 { 1 } else { 2 };
            self.flags &= !RELOAD;
        } else if self.counter == 0 {
            self.counter = self.latch + 1;
        }
        self.counter -= 1;
        self.schedule(delay);
    }

    pub(super) fn tick_dot(&mut self) {
        if !self.has(A12_HIGH) {
            self.low = (self.low + 1).min(31);
        }
    }

    pub(super) fn tick(&mut self, mapper: u16) {
        if self.delay != 0 {
            self.delay -= 1;
            if self.delay == 0 {
                self.flags |= PENDING;
            }
        }
        match mapper {
            48 if !self.has(A12_HIGH) => self.low = (self.low + 1).min(3),
            64 if self.has(CPU_MODE | FORCE_CLOCK) => {
                self.divider = (self.divider + 1) & 3;
                if self.divider == 0 {
                    self.flags &= !FORCE_CLOCK;
                    self.clock_rambo(1);
                }
            }
            16 | 153 | 159 if self.has(ENABLED) => {
                if self.counter == 0 {
                    self.flags |= PENDING;
                }
                self.counter = self.counter.wrapping_sub(1);
            }
            18 if self.has(ENABLED) => self.tick_jaleco(),
            65 if self.has(ENABLED) => {
                self.counter = self.counter.wrapping_sub(1);
                if self.counter == 0 {
                    self.flags = (self.flags | PENDING) & !ENABLED;
                }
            }
            _ => {}
        }
    }

    fn tick_jaleco(&mut self) {
        let mask = if self.width & 8 != 0 {
            0x000f
        } else if self.width & 4 != 0 {
            0x00ff
        } else if self.width & 2 != 0 {
            0x0fff
        } else {
            0xffff
        };
        let next = (self.counter & mask).wrapping_sub(1) & mask;
        self.counter = (self.counter & !mask) | next;
        if next == 0 {
            self.flags |= PENDING;
        }
    }
}

fn set_byte(word: &mut u16, high: bool, value: u8) {
    let mut bytes = word.to_le_bytes();
    bytes[usize::from(high)] = value;
    *word = u16::from_le_bytes(bytes);
}

// SPDX-License-Identifier: MPL-2.0
//! Tier-2 M2 and A12 IRQ counters. See the parent module §§1 and 3.1–3.5.

use top_state::Pod;

const ENABLED: u8 = 1;
const PENDING: u8 = 2;
const RELOAD: u8 = 4;
const A12_HIGH: u8 = 8;
const CPU_MODE: u8 = 16;
const FORCE_CLOCK: u8 = 32;

/// `X1-017` interrupt flag, kept in `width` above the three control bits.
const X1_017_FLAG: u8 = 8;

/// `Irq::width` bit of the Sunsoft-3: the next `$C800` write loads the low byte.
const LOW_BYTE: u8 = 1;

/// `Irq::width` bit of the Yoko chip: PPU A12 clocks the counter, not M2.
const YOKO_A12: u8 = 1;

/// Rising edges of PPU `A12` that mapper `91` counts before a request.
const MAPPER_91_EDGES: u16 = 64;

/// `VRC3` control bits that [`Irq::width`] holds, at their register positions.
const VRC3_ENABLE_AFTER_ACK: u8 = 1;
const VRC3_BYTE_MODE: u8 = 4;

/// VRC4 control bits held in [`Irq::width`].
const VRC4_AFTER_ACK: u8 = 1;
const VRC4_CYCLE_MODE: u8 = 4;
const VRC4_PRESCALER_PERIOD: u16 = 341;
const WAIXING_253_DIVIDER: u8 = 114;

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

/// Largest register values that one mapper can reach. `flags` and `width` are
/// masks, the other fields are inclusive maxima.
struct Limits {
    flags: u8,
    width: u8,
    delay: u8,
    low: u8,
    divider: u8,
    latch: u16,
    counter: u16,
}

impl Limits {
    /// A 16-bit M2 counter with an enable bit and a pending bit.
    const M2: Self = Self {
        flags: ENABLED | PENDING,
        width: 0,
        delay: 0,
        low: 0,
        divider: 0,
        latch: u16::MAX,
        counter: u16::MAX,
    };
}

/// TF1201 acknowledges without consulting the after-ack bit.
const fn vrc4_width_mask(mapper: u16) -> u8 {
    if mapper == 298 {
        VRC4_CYCLE_MODE
    } else {
        VRC4_CYCLE_MODE | VRC4_AFTER_ACK
    }
}

/// Counter limits of a mapper, or `None` when the board has no counter here.
const fn limits(mapper: u16, submapper: u8) -> Option<Limits> {
    Some(match mapper {
        16 | 153 | 157 | 159 => Limits::M2,
        168 => Limits {
            latch: 0,
            counter: 0x07ff,
            ..Limits::M2
        },
        18 => Limits {
            width: 0x0e,
            ..Limits::M2
        },
        48 => Limits {
            flags: ENABLED | PENDING | RELOAD | A12_HIGH,
            width: 0,
            delay: if submapper == 0 { 22 } else { 6 },
            low: 3,
            divider: 0,
            latch: 255,
            counter: 255,
        },
        117 => Limits {
            flags: ENABLED | PENDING | A12_HIGH,
            low: 3,
            latch: 255,
            counter: 255,
            ..Limits::M2
        },
        64 | 158 => Limits {
            flags: ENABLED | PENDING | RELOAD | A12_HIGH | CPU_MODE | FORCE_CLOCK,
            width: 0,
            delay: 2,
            low: 31,
            divider: 3,
            latch: 255,
            counter: 256,
        },
        105 => Limits {
            flags: PENDING,
            latch: 0,
            counter: 0,
            ..Limits::M2
        },
        65 => Limits::M2,
        552 => Limits {
            width: 0x0f,
            latch: 255,
            counter: 4112,
            ..Limits::M2
        },
        67 => Limits {
            width: LOW_BYTE,
            latch: 0,
            ..Limits::M2
        },
        83 | 264 => Limits {
            flags: ENABLED | PENDING | A12_HIGH,
            width: YOKO_A12,
            latch: 0,
            ..Limits::M2
        },
        91 if submapper == 1 => Limits {
            divider: 3,
            ..Limits::M2
        },
        91 => Limits {
            flags: ENABLED | PENDING | A12_HIGH,
            latch: 0,
            counter: MAPPER_91_EDGES - 1,
            ..Limits::M2
        },
        547 => Limits {
            width: VRC3_ENABLE_AFTER_ACK,
            ..Limits::M2
        },
        73 => Limits {
            width: VRC3_BYTE_MODE | VRC3_ENABLE_AFTER_ACK,
            ..Limits::M2
        },
        252 | 298 | 542 | 544 => Limits {
            width: vrc4_width_mask(mapper),
            delay: (mapper == 544) as u8,
            low: 1,
            divider: u8::MAX,
            latch: 255,
            counter: 255,
            ..Limits::M2
        },
        253 => Limits {
            divider: WAIXING_253_DIVIDER - 1,
            latch: 255,
            counter: 255,
            ..Limits::M2
        },
        _ => return None,
    })
}

/// Whether the mapper uses the shared IRQ counter.
pub(super) const fn has_counter(mapper: u16) -> bool {
    limits(mapper, 0).is_some()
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
        let Some(limits) = limits(mapper, submapper) else {
            return self == Self::cold();
        };
        self.flags & !limits.flags == 0
            && self.width & !limits.width == 0
            && self.delay <= limits.delay
            && self.low <= limits.low
            && self.divider <= limits.divider
            && self.latch <= limits.latch
            && self.counter <= limits.counter
            && (self.delay == 0 || self.has(ENABLED))
            && (!self.has(A12_HIGH) || self.low == 0)
            && (!matches!(mapper, 252 | 298 | 542 | 544)
                || (u16::from(self.low) << 8 | u16::from(self.divider)) <= VRC4_PRESCALER_PERIOD)
            && (!matches!(mapper, 117 | 158 | 298 | 542 | 544 | 547)
                || !self.pending()
                || self.has(ENABLED))
            && ((mapper, submapper) != (91, 1)
                || !self.pending()
                || (!self.has(ENABLED) && self.counter == 0 && self.divider == 0))
            && (mapper != 552 || self.flags == x1_017_flags(self.width))
            && (mapper != 168
                || (self.pending() == (self.counter >= 0x0400)
                    && (self.has(ENABLED) || self.counter == 0)))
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
            48 | 117 => Some((self.has(A12_HIGH), self.low, self.low == 3)),
            64 | 158 => Some((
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

    /// `reg` is the register address with the low 12 bits clear.
    pub(super) fn write_vrc3(&mut self, reg: u16, value: u8) {
        match reg {
            0x8000..=0xb000 => {
                let shift = ((reg >> 12) & 3) * 4;
                self.latch = (self.latch & !(15 << shift)) | (u16::from(value & 15) << shift);
            }
            0xc000 => self.vrc_control(value),
            0xd000 => self.vrc_ack(),
            _ => {}
        }
    }

    pub(super) fn write_vrc5(&mut self, port: u16, value: u8) {
        match port {
            0xd6 | 0xd7 => set_byte(&mut self.latch, port == 0xd7, value),
            0xd8 => self.vrc_ack(),
            0xd9 => self.vrc_control(value & 3),
            _ => {}
        }
    }

    fn vrc_control(&mut self, value: u8) {
        self.acknowledge();
        self.width = value & (VRC3_BYTE_MODE | VRC3_ENABLE_AFTER_ACK);
        self.enable(value & 2 != 0);
        if self.has(ENABLED) {
            self.counter = self.latch;
        }
    }

    fn vrc_ack(&mut self) {
        self.acknowledge();
        self.enable(self.width & VRC3_ENABLE_AFTER_ACK != 0);
    }

    pub(super) fn power_racermate(&mut self) {
        *self = Self::cold();
        self.enable(true);
    }

    /// Update `RacerMate` IRQ disable latch (`D2`). Returns `true` on a `1 -> 0`
    /// edge, which clears battery CHR-RAM protection.
    pub(super) fn write_racermate(&mut self, disable: bool) -> bool {
        let was_disabled = !self.has(ENABLED);
        if disable {
            self.counter = 0;
            self.flags = 0;
            false
        } else {
            self.enable(true);
            was_disabled
        }
    }

    pub(super) fn write_future_media(&mut self, addr: u16, value: u8) {
        match addr {
            0xc001 => self.latch = u16::from(value),
            0xc002 => self.acknowledge(),
            0xc003 => self.counter = self.latch,
            0xe000 => {
                self.acknowledge();
                self.enable(value & 1 != 0);
            }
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

    /// `$7EFD-$7EFF` of the `X1-017`. See `x1_017.rs`, behaviour 7.
    pub(super) fn write_x1_017(&mut self, reg: u16, value: u8) {
        match reg {
            0x7efd => self.latch = u16::from(value),
            0x7efe => {
                self.width = (self.width & X1_017_FLAG) | (value & 7);
                if value & 1 == 0 {
                    self.counter = if self.latch == 0 {
                        17
                    } else {
                        (self.latch + 2) * 16
                    };
                }
            }
            0x7eff => {
                self.width &= !X1_017_FLAG;
                self.counter = if self.latch == 0 {
                    1
                } else {
                    (self.latch + 1) * 16
                };
            }
            _ => {}
        }
        self.flags = x1_017_flags(self.width);
    }

    fn tick_x1_017(&mut self) {
        if self.counter != 0 {
            self.counter -= 1;
            if self.counter == 0 {
                self.width |= X1_017_FLAG;
                self.flags = x1_017_flags(self.width);
            }
        }
    }

    /// Drive the request of the `NES-EVENT` timer, which has no other state
    /// here.
    pub(super) fn set_event(&mut self, pending: bool) {
        if pending {
            self.flags |= PENDING;
        } else {
            self.flags &= !PENDING;
        }
    }

    /// One byte of the Yoko counter. `count` is the enable bit that the high
    /// byte copies.
    pub(super) fn write_yoko(&mut self, high: bool, value: u8, count: bool) {
        set_byte(&mut self.counter, high, value);
        if high {
            self.enable(count);
        } else {
            self.acknowledge();
        }
    }

    pub(super) fn select_yoko_clock(&mut self, a12: bool) {
        self.width = if a12 { YOKO_A12 } else { 0 };
    }

    pub(super) fn tick_yoko(&mut self, down: bool) {
        if self.width & YOKO_A12 == 0 {
            self.clock_yoko(down);
        }
    }

    pub(super) fn observe_yoko(&mut self, addr: u16, down: bool) {
        if addr & 0x1000 == 0 {
            self.flags &= !A12_HIGH;
        } else if !self.has(A12_HIGH) {
            self.flags |= A12_HIGH;
            if self.width & YOKO_A12 != 0 {
                self.clock_yoko(down);
            }
        }
    }

    fn clock_yoko(&mut self, down: bool) {
        if !self.has(ENABLED) || self.counter == 0 {
            return;
        }
        self.counter = if down {
            self.counter - 1
        } else {
            self.counter.wrapping_add(1)
        };
        if self.counter == 0 {
            self.flags = (self.flags | PENDING) & !ENABLED;
        }
    }

    pub(super) fn stop_mapper91(&mut self) {
        self.acknowledge();
        self.enable(false);
    }

    pub(super) fn start_mapper91(&mut self) {
        self.acknowledge();
        self.counter = 0;
        self.enable(true);
    }

    pub(super) fn ej_byte(&mut self, high: bool, value: u8) {
        set_byte(&mut self.latch, high, value);
    }

    pub(super) fn start_ej(&mut self) {
        self.flags = ENABLED;
        self.counter = self.latch;
        self.divider = 0;
    }

    pub(super) fn tick_ej(&mut self) {
        if self.has(ENABLED) {
            self.divider = (self.divider + 1) & 3;
            if self.divider == 0 {
                self.counter = self.counter.saturating_sub(5);
                if self.counter == 0 {
                    self.flags = PENDING;
                }
            }
        }
    }

    pub(super) fn observe_mapper91(&mut self, addr: u16) {
        if addr & 0x1000 == 0 {
            self.flags &= !A12_HIGH;
        } else if !self.has(A12_HIGH) {
            self.flags |= A12_HIGH;
            if self.has(ENABLED) {
                self.counter = (self.counter + 1) % MAPPER_91_EDGES;
                if self.counter == 0 {
                    self.flags = (self.flags | PENDING) & !ENABLED;
                }
            }
        }
    }

    /// Sunsoft-3 IRQ registers. `reg` is the address masked with `$F800`.
    pub(super) fn write_sunsoft3(&mut self, reg: u16, value: u8) {
        match reg {
            0xc800 => {
                set_byte(&mut self.counter, self.width & LOW_BYTE == 0, value);
                self.width ^= LOW_BYTE;
            }
            0xd800 => {
                self.width = 0;
                self.enable(value & 0x10 != 0);
            }
            _ if reg & 0x0800 == 0 => self.acknowledge(),
            _ => {}
        }
    }

    pub(super) fn observe(&mut self, mapper: u16, submapper: u8, addr: u16) {
        if addr & 0x1000 == 0 {
            self.flags &= !A12_HIGH;
        } else if !self.has(A12_HIGH) {
            self.flags |= A12_HIGH;
            let low = core::mem::take(&mut self.low);
            if mapper == 117 && low == 3 && self.has(ENABLED) && self.counter != 0 {
                self.counter -= 1;
                if self.counter == 0 {
                    self.flags |= PENDING;
                }
            } else if mapper == 48 && low == 3 {
                self.counter = if self.counter == 0 || self.has(RELOAD) {
                    self.latch
                } else {
                    self.counter - 1
                };
                self.flags &= !RELOAD;
                self.schedule(if submapper == 1 { 6 } else { 22 });
            } else if matches!(mapper, 64 | 158) && low == 31 && !self.has(CPU_MODE | FORCE_CLOCK) {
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
            48 | 117 if !self.has(A12_HIGH) => self.low = (self.low + 1).min(3),
            64 | 158 if self.has(CPU_MODE | FORCE_CLOCK) => {
                self.divider = (self.divider + 1) & 3;
                if self.divider == 0 {
                    self.flags &= !FORCE_CLOCK;
                    self.clock_rambo(1);
                }
            }
            16 | 153 | 157 | 159 if self.has(ENABLED) => {
                if self.counter == 0 {
                    self.flags |= PENDING;
                }
                self.counter = self.counter.wrapping_sub(1);
            }
            168 if self.has(ENABLED) => {
                self.counter = (self.counter + 1) & 0x07ff;
                if self.counter & 0x0400 != 0 {
                    self.flags |= PENDING;
                } else {
                    self.flags &= !PENDING;
                }
            }
            18 if self.has(ENABLED) => self.tick_jaleco(),
            65 if self.has(ENABLED) => {
                self.counter = self.counter.wrapping_sub(1);
                if self.counter == 0 {
                    self.flags = (self.flags | PENDING) & !ENABLED;
                }
            }
            552 if self.has(ENABLED) => self.tick_x1_017(),
            67 if self.has(ENABLED) => {
                if self.counter == 0 {
                    self.flags = (self.flags | PENDING) & !ENABLED;
                }
                self.counter = self.counter.wrapping_sub(1);
            }
            73 | 547 if self.has(ENABLED) => self.tick_vrc3(),
            252 | 298 | 542 | 544 if self.has(ENABLED) => self.tick_vrc4(mapper == 544),
            253 if self.has(ENABLED) => self.tick_waixing_253(),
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

    fn tick_vrc3(&mut self) {
        let mask = if self.width & VRC3_BYTE_MODE != 0 {
            0x00ff
        } else {
            0xffff
        };
        if self.counter & mask == mask {
            self.counter = (self.counter & !mask) | (self.latch & mask);
            self.flags |= PENDING;
        } else {
            self.counter += 1;
        }
    }

    pub(super) fn vrc4_latch_nibble(&mut self, value: u8, high: bool, ack: bool) {
        let nibble = u16::from(value & 0x0f);
        self.latch = if high {
            (self.latch & 0x0f) | (nibble << 4)
        } else {
            (self.latch & 0xf0) | nibble
        };
        if ack {
            self.acknowledge();
        }
    }

    pub(super) fn vrc4_control(&mut self, value: u8, mapper: u16) {
        self.acknowledge();
        self.enable(value & 2 != 0);
        if mapper == 253 {
            self.counter = self.latch;
            self.divider = 0;
        } else {
            self.width = value & vrc4_width_mask(mapper);
            if value & 2 != 0 {
                self.counter = self.latch;
            }
            if mapper != 252 || value & 2 != 0 {
                let [low, high] = VRC4_PRESCALER_PERIOD.to_le_bytes();
                self.divider = low;
                self.low = high;
            }
        }
    }

    pub(super) fn vrc4_ack(&mut self, copy_enable: bool) {
        self.acknowledge();
        if copy_enable {
            self.enable(self.width & VRC4_AFTER_ACK != 0);
        }
    }

    fn tick_vrc4(&mut self, delayed: bool) {
        if self.width & VRC4_CYCLE_MODE == 0 {
            let mut prescaler = u16::from_le_bytes([self.divider, self.low]);
            if prescaler > 3 {
                prescaler -= 3;
                let [low, high] = prescaler.to_le_bytes();
                self.divider = low;
                self.low = high;
                return;
            }
            prescaler += VRC4_PRESCALER_PERIOD - 3;
            let [low, high] = prescaler.to_le_bytes();
            self.divider = low;
            self.low = high;
        }
        if self.counter == 0xff {
            self.counter = self.latch;
            if delayed {
                self.delay = 1;
            } else {
                self.flags |= PENDING;
            }
        } else {
            self.counter += 1;
        }
    }

    fn tick_waixing_253(&mut self) {
        self.divider += 1;
        if self.divider >= WAIXING_253_DIVIDER {
            self.divider = 0;
            if self.counter == 0xff {
                self.counter = self.latch;
                self.flags |= PENDING;
            } else {
                self.counter += 1;
            }
        }
    }
}

/// Counting and `/IRQ` state that the `X1-017` control bits and flag select.
const fn x1_017_flags(width: u8) -> u8 {
    let counting = if width & 5 == 1 { ENABLED } else { 0 };
    let asserted = if width & (X1_017_FLAG | 2) == X1_017_FLAG | 2 {
        PENDING
    } else {
        0
    };
    counting | asserted
}

fn set_byte(word: &mut u16, high: bool, value: u8) {
    let mut bytes = word.to_le_bytes();
    bytes[usize::from(high)] = value;
    *word = u16::from_le_bytes(bytes);
}

#[cfg(test)]
mod tests {
    use super::{Irq, VRC4_AFTER_ACK, VRC4_CYCLE_MODE};

    #[test]
    fn tf1201_discards_after_ack_on_write_and_rejects_it_in_state() {
        let mut irq = Irq::cold();
        irq.vrc4_control(7, 298);
        assert_eq!(irq.width, VRC4_CYCLE_MODE);
        assert!(irq.valid(298, 0));
        irq.width |= VRC4_AFTER_ACK;
        assert!(!irq.valid(298, 0));
        assert!(irq.valid(542, 0));
    }

    #[test]
    fn wired_boards_reject_pending_irq_with_counter_disabled() {
        for mapper in [158, 298, 542, 544] {
            let mut irq = Irq::cold();
            let cycles = if mapper == 158 {
                irq.write_rambo(0xc001, 1);
                irq.write_rambo(0xe001, 0);
                5
            } else {
                irq.vrc4_latch_nibble(14, false, false);
                irq.vrc4_latch_nibble(15, true, false);
                irq.vrc4_control(6, mapper);
                if mapper == 544 { 3 } else { 2 }
            };
            for _ in 0..cycles {
                irq.tick(mapper);
            }
            assert_eq!(irq.delay, 0);
            assert!(irq.pending());
            assert!(irq.valid(mapper, 0));
            irq.enable(false);
            assert!(!irq.valid(mapper, 0));
            irq.acknowledge();
            assert!(irq.valid(mapper, 0));
        }
    }
}

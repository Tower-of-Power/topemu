// SPDX-License-Identifier: MPL-2.0
use top_state::Pod;

#[path = "sprite.rs"]
mod sprite;
use sprite::Engine;
pub use sprite::{RamAccess, SpriteBusEvent, SpriteTrace, SpriteWork};

pub const CHUNK: [u8; 4] = *b"SUZY";
pub const VERSION: u16 = 2;

const SIGN: u8 = 0x80;
const ACCUMULATE: u8 = 0x40;
const STOP: u8 = 2;
const LEFT: u8 = 8;
const IDENTITY_PENS: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// Read/write strobes are kept separate from immutable debugger peeks.
#[derive(Clone, Copy)]
pub enum CartAccess {
    Read,
    Write(u8),
}

#[derive(Clone, Copy, Pod)]
struct Sprite {
    #[id(1)]
    go: u8,
    #[id(2)]
    bus_enabled: bool,
    #[id(3)]
    busy: bool,
    #[id(4)]
    scb: u16,
    #[id(5)]
    pens: [u8; 16],
    #[id(6)]
    lcd_debt: u64,
    #[id(7)]
    engine: Engine,
}

#[derive(Clone, Copy, Pod)]
#[allow(clippy::struct_excessive_bools)] // Independent math flags and sign latches.
struct Math {
    #[id(1)]
    remaining: u16,
    #[id(2)]
    a_negative: bool,
    #[id(3)]
    c_negative: bool,
    #[id(4)]
    warning: bool,
    #[id(5)]
    carry: bool,
    #[id(6)]
    unsafe_access: bool,
}

/// Suzy's shared register array and independent continuations.
#[derive(Clone, Copy, Pod)]
pub struct Suzy {
    #[id(1)]
    words: [u8; 48],
    #[id(2)]
    control: [u8; 4],
    #[id(3)]
    system: u8,
    #[id(4)]
    sprite: Sprite,
    #[id(5)]
    math: Math,
    #[id(6)]
    joystick: u8,
    #[id(7)]
    pause: bool,
}

/// Side-effect-free debug snapshot of Suzy's registers, math unit, sprite engine, and pen table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // Independent Suzy math, sprite, and input latches.
pub struct SuzyDebugView {
    pub words: [u8; 48],
    pub control: [u8; 4],
    pub sprsys: u8,
    pub sprsys_latch: u8,
    pub sprgo: u8,
    pub bus_enabled: bool,
    pub sprite_busy: bool,
    pub scb: u16,
    pub pens: [u8; 16],
    pub lcd_debt: u64,
    pub sprite_phase: u8,
    pub sprite_debt: u32,
    pub sprite_everon: bool,
    pub sprite_max_id: u8,
    pub math_remaining: u16,
    pub math_a_negative: bool,
    pub math_c_negative: bool,
    pub math_warning: bool,
    pub math_carry: bool,
    pub unsafe_access: bool,
    pub joystick: u8,
    pub pause: bool,
}

impl Suzy {
    /// Side-effect-free snapshot of Suzy state; never latches `UNSAFE`.
    #[must_use]
    pub fn debug_view(&self) -> SuzyDebugView {
        SuzyDebugView {
            words: self.words,
            control: self.control,
            sprsys: self.status(),
            sprsys_latch: self.system,
            sprgo: self.sprite.go,
            bus_enabled: self.sprite.bus_enabled,
            sprite_busy: self.sprite.busy,
            scb: self.sprite.scb,
            pens: self.sprite.pens,
            lcd_debt: self.sprite.lcd_debt,
            sprite_phase: self.sprite.engine.phase_tag(),
            sprite_debt: self.sprite.engine.debt(),
            sprite_everon: self.sprite.engine.everon(),
            sprite_max_id: self.sprite.engine.max_id(),
            math_remaining: self.math.remaining,
            math_a_negative: self.math.a_negative,
            math_c_negative: self.math.c_negative,
            math_warning: self.math.warning,
            math_carry: self.math.carry,
            unsafe_access: self.math.unsafe_access,
            joystick: self.joystick,
            pause: self.pause,
        }
    }

    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            words: [0; 48],
            control: [0; 4],
            system: 0,
            sprite: Sprite {
                go: 0,
                bus_enabled: false,
                busy: false,
                scb: 0,
                pens: IDENTITY_PENS,
                lcd_debt: 0,
                engine: Engine::COLD,
            },
            math: Math {
                remaining: 0,
                a_negative: false,
                c_negative: false,
                warning: false,
                carry: false,
                unsafe_access: false,
            },
            joystick: 0,
            pause: false,
        }
    }

    #[must_use]
    pub const fn eligible(&self) -> bool {
        self.sprite.bus_enabled && self.sprite.busy
    }

    /// Remaining ticks in the active LCD DMA grant + handshake stall window.
    #[must_use]
    pub const fn sprite_stolen(&self) -> u8 {
        self.sprite.engine.stolen()
    }

    /// Queued LCD DMA burst ticks not yet granted into `sprite_stolen`.
    #[must_use]
    pub const fn sprite_lcd_debt(&self) -> u64 {
        self.sprite.lcd_debt
    }

    #[must_use]
    pub const fn left_hand(&self) -> bool {
        self.system & LEFT != 0
    }

    pub const fn pad(&mut self, latched: u8, pause: bool) {
        self.joystick = latched;
        self.pause = pause;
    }

    fn status(&self) -> u8 {
        (u8::from(self.math.remaining != 0) << 7)
            | (u8::from(self.math.warning) << 6)
            | (u8::from(self.math.carry) << 5)
            | (self.system & (0x10 | LEFT | STOP))
            | (u8::from(self.math.unsafe_access) << 2)
            | u8::from(self.sprite.busy)
    }

    #[must_use]
    pub fn peek(&self, reg: u8) -> u8 {
        match reg {
            0..=0x2f | 0x40..=0x6f => self.words[usize::from(reg & 0x3f)],
            0x88 => 1,
            0x92 => self.status(),
            0xb0 => self.joystick,
            0xb1 => u8::from(self.pause),
            _ => 0xff,
        }
    }

    fn hazard(&mut self, reg: u8) {
        if reg <= 0x83 && (self.math.remaining != 0 || self.sprite.busy) {
            self.math.unsafe_access = true;
        }
    }

    pub fn read(&mut self, reg: u8, cart: impl FnOnce(u8, CartAccess) -> u8) -> u8 {
        self.hazard(reg);
        match reg {
            0xb2..=0xb3 => cart(reg - 0xb2, CartAccess::Read),
            _ => self.peek(reg),
        }
    }

    /// Returns true if this access completes or aborts a sprite run.
    pub fn write(&mut self, reg: u8, data: u8, cart: impl FnOnce(u8, CartAccess) -> u8) -> bool {
        self.hazard(reg);
        match reg {
            0..=0x2f | 0x40..=0x6f => self.write_word(reg, data),
            0x80..=0x83 => self.control[usize::from(reg - 0x80)] = data,
            0x90 => self.sprite.bus_enabled = data & 1 != 0,
            0x91 => return self.start_sprite(data),
            0x92 => {
                self.system = data & 0xfa;
                self.math.unsafe_access &= data & 4 == 0;
            }
            0xb2..=0xb3 => {
                cart(reg - 0xb2, CartAccess::Write(data));
            }
            _ => {}
        }
        false
    }

    fn start_sprite(&mut self, data: u8) -> bool {
        self.system &= !STOP;
        self.sprite.go = data & 5;
        self.sprite.engine = Engine::COLD;
        if data & 1 == 0 {
            self.sprite.lcd_debt = 0;
            return core::mem::take(&mut self.sprite.busy);
        }
        self.sprite.lcd_debt = 0;
        self.sprite.scb = self.word(0x10);
        self.sprite.busy = self.sprite.scb >= 0x100;
        self.sprite.go &= 4 | u8::from(self.sprite.busy);
        !self.sprite.busy
    }

    /// Queue the elapsed time of a display burst at its independent LCD read point.
    pub fn queue_lcd_ticks(&mut self, ticks: u8) {
        if self.eligible() {
            self.sprite.lcd_debt = self.sprite.lcd_debt.saturating_add(u64::from(ticks));
        }
    }

    /// The math clock is independent of sprite bus ownership.
    pub const fn tick_math(&mut self, triggered: bool) {
        if !triggered {
            self.math.remaining = self.math.remaining.saturating_sub(1);
        }
    }

    /// Advance the math countdown across `ticks` idle ticks.
    pub fn tick_math_n(&mut self, ticks: u64) {
        if self.math.remaining != 0 {
            let sub = u16::try_from(ticks.min(u64::from(u16::MAX))).unwrap_or(u16::MAX);
            self.math.remaining = self.math.remaining.saturating_sub(sub);
        }
    }

    #[must_use]
    pub const fn math_ticks(&self) -> u16 {
        self.math.remaining
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.words[at], self.words[at + 1]])
    }

    fn dword(&self, at: usize) -> u32 {
        u32::from_le_bytes([
            self.words[at],
            self.words[at + 1],
            self.words[at + 2],
            self.words[at + 3],
        ])
    }

    fn put_dword(&mut self, at: usize, value: u32) {
        self.words[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn condition(&mut self, at: usize) -> bool {
        if self.system & SIGN == 0 {
            return false;
        }
        let value = self.word(at);
        let negative = value == 0 || value > 0x8000;
        if negative {
            self.words[at..at + 2].copy_from_slice(&value.wrapping_neg().to_le_bytes());
        }
        negative
    }

    fn write_word(&mut self, reg: u8, data: u8) {
        let at = usize::from(reg & 0x3f);
        self.words[at] = data;
        if reg & 1 == 0 {
            self.words[at + 1] = 0;
        }
        match reg {
            0x53 => self.math.c_negative = self.condition(0x12),
            0x55 => {
                self.math.a_negative = self.condition(0x14);
                self.multiply();
            }
            0x63 => self.divide(),
            0x6c => self.math.warning = false,
            _ => {}
        }
    }

    fn multiply(&mut self) {
        let magnitude = u32::from(self.word(0x14)) * u32::from(self.word(0x12));
        let neg = self.system & SIGN != 0 && (self.math.a_negative ^ self.math.c_negative);
        let product = if neg {
            magnitude.wrapping_neg()
        } else {
            magnitude
        };
        self.math.carry = neg && magnitude != 0;
        self.put_dword(0x20, product);
        if self.system & ACCUMULATE != 0 {
            let (sum, carry) = self.dword(0x2c).overflowing_add(product);
            self.put_dword(0x2c, sum);
            self.math.carry = carry;
            self.math.warning = carry;
        }
        self.trigger(if self.system & (SIGN | ACCUMULATE) == 0 {
            44
        } else {
            54
        });
    }

    fn divide(&mut self) {
        let divisor = self.word(0x16);
        let dividend = self.dword(0x20);
        let (quotient, remainder, delay) = if divisor == 0 {
            (u32::MAX, 0, 400)
        } else {
            let ticks = 176 + 14 * divisor.leading_zeros();
            (
                dividend / u32::from(divisor),
                dividend % u32::from(divisor),
                u16::try_from(ticks).expect("divide delay"),
            )
        };
        self.put_dword(0x12, quotient);
        self.put_dword(0x2c, remainder);
        self.math.carry = divisor == 0 || remainder != 0;
        self.math.warning = divisor == 0;
        self.trigger(delay);
    }

    const fn trigger(&mut self, ticks: u16) {
        self.math.remaining = ticks;
        self.math.unsafe_access = true;
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.sprite.go & !5 == 0
            && self.sprite.busy == (self.sprite.go & 1 != 0)
            && (if self.sprite.busy {
                self.sprite.scb >= 0x100 && self.sprite.engine.valid()
            } else {
                self.sprite.lcd_debt == 0 && self.sprite.engine == Engine::COLD
            })
            && self.sprite.pens.iter().all(|&pen| pen < 16)
            && self.math.remaining <= 400
            && self.system & !0xfa == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(s: &mut Suzy, reg: u8, data: u8) {
        s.write(reg, data, |_, _| unreachable!());
    }

    #[test]
    fn lynx_suzy_math_sign_accumulate_divide_and_unsafe() {
        let mut s = Suzy::power_on();
        write(&mut s, 0x92, SIGN);
        write(&mut s, 0x52, 255);
        write(&mut s, 0x53, 255);
        write(&mut s, 0x52, 5);
        write(&mut s, 0x54, 3);
        write(&mut s, 0x55, 0);
        assert_eq!(s.dword(0x20), 0xffff_fff1);
        assert_eq!(s.math_ticks(), 54);
        assert_eq!(s.peek(0x92) & 0xa4, 0xa4);

        write(&mut s, 0x92, SIGN | 4);
        assert_eq!(s.peek(0x92) & 4, 0);
        s.read(0x40, |_, _| unreachable!());
        assert_eq!(s.peek(0x92) & 4, 4);
        for _ in 0..54 {
            s.tick_math(false);
        }
        assert_eq!(s.peek(0x92) & 0x84, 4);
        write(&mut s, 0x52, 2);
        write(&mut s, 0x53, 0);
        write(&mut s, 0x54, 0);
        write(&mut s, 0x55, 0x80);
        assert_eq!(s.dword(0x20), 0x0001_0000);

        s.put_dword(0x2c, u32::MAX);
        write(&mut s, 0x92, ACCUMULATE);
        write(&mut s, 0x54, 2);
        write(&mut s, 0x55, 0);
        assert_eq!(s.dword(0x2c), 3);
        assert_eq!(s.peek(0x92) & 0x60, 0x60);

        write(&mut s, 0x56, 0x34);
        write(&mut s, 0x57, 0x12);
        s.put_dword(0x20, 0x1234_5678);
        write(&mut s, 0x63, 0x12);
        assert_eq!(s.dword(0x12), 0x1234_5678 / 0x1234);
        assert_eq!(s.dword(0x2c), 0x1234_5678 % 0x1234);
        assert_eq!(s.math_ticks(), 218);
        write(&mut s, 0x56, 0);
        write(&mut s, 0x63, 0);
        assert_eq!(s.math_ticks(), 400);
        assert_eq!(s.dword(0x12), u32::MAX);
        assert_eq!(s.dword(0x2c), 0);
        assert_eq!(s.peek(0x92) & 0xe4, 0xe4);
    }

    #[test]
    fn zero_magnitude_latches_negative_through_low_byte_rewrite() {
        let mut s = Suzy::power_on();
        write(&mut s, 0x92, SIGN);
        write(&mut s, 0x53, 0);
        write(&mut s, 0x52, 4);
        write(&mut s, 0x54, 2);
        write(&mut s, 0x55, 0);
        assert_eq!(s.dword(0x20), 0xffff_fff8);
    }
}

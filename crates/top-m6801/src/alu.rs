// SPDX-License-Identifier: MPL-2.0
//! Register operations. Every helper preserves the flags outside its write mask.

pub(crate) const H: u8 = 0x20;
pub(crate) const I: u8 = 0x10;
pub(crate) const N: u8 = 8;
pub(crate) const Z: u8 = 4;
pub(crate) const V: u8 = 2;
pub(crate) const C: u8 = 1;

/// CPU registers at the current bus phase. PC advances as bytes are consumed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub a: u8,
    pub b: u8,
    pub x: u16,
    pub sp: u16,
    pub pc: u16,
    pub cc: u8,
}

top_state::pod_struct!(Registers {
    1 => a: u8,
    2 => b: u8,
    3 => x: u16,
    4 => sp: u16,
    5 => pc: u16,
    6 => cc: u8,
});

impl Registers {
    #[must_use]
    pub const fn d(self) -> u16 {
        u16::from_be_bytes([self.a, self.b])
    }

    fn set_d(&mut self, value: u16) {
        [self.a, self.b] = value.to_be_bytes();
    }

    pub(crate) fn set(&mut self, flag: u8, value: bool) {
        self.cc = (self.cc & !flag) | (u8::from(value) * flag);
    }

    fn has(self, flag: u8) -> bool {
        self.cc & flag != 0
    }

    pub(crate) fn nz8(&mut self, value: u8) {
        self.cc &= !(N | Z | V);
        self.set(N, value & 0x80 != 0);
        self.set(Z, value == 0);
    }

    pub(crate) fn nz16(&mut self, value: u16) {
        self.cc &= !(N | Z | V);
        self.set(N, value & 0x8000 != 0);
        self.set(Z, value == 0);
    }

    fn sum(&mut self, left: u8, right: u8, carry: u8) -> u8 {
        let wide = u16::from(left) + u16::from(right) + u16::from(carry);
        let result = wide.to_le_bytes()[0];
        self.nz8(result);
        self.set(H, (left ^ right ^ result) & 0x10 != 0);
        self.set(V, (left ^ result) & (right ^ result) & 0x80 != 0);
        self.set(C, wide > 255);
        result
    }

    fn difference(&mut self, left: u8, right: u8, borrow: u8) -> u8 {
        let result = left.wrapping_sub(right).wrapping_sub(borrow);
        self.nz8(result);
        self.set(V, (left ^ right) & (left ^ result) & 0x80 != 0);
        self.set(C, u16::from(left) < u16::from(right) + u16::from(borrow));
        result
    }

    pub(crate) fn byte(&mut self, op: u8, right: u8) {
        let left = self.accumulator(op);
        let carry = self.cc & C;
        let result = match op & 15 {
            0 => self.difference(left, right, 0),
            1 => {
                self.difference(left, right, 0);
                return;
            }
            2 => self.difference(left, right, carry),
            5 => return self.nz8(left & right),
            9 => self.sum(left, right, carry),
            11 => self.sum(left, right, 0),
            kind => {
                let value = match kind {
                    4 => left & right,
                    6 => right,
                    8 => left ^ right,
                    10 => left | right,
                    _ => unreachable!(),
                };
                self.nz8(value);
                value
            }
        };
        if op & 0x40 == 0 {
            self.a = result;
        } else {
            self.b = result;
        }
    }

    pub(crate) fn accumulator(self, op: u8) -> u8 {
        if op & 0x40 == 0 { self.a } else { self.b }
    }

    pub(crate) fn store_word(self, op: u8) -> u16 {
        match op & 0xcf {
            0x8f => self.sp,
            0xcd => self.d(),
            0xcf => self.x,
            _ => unreachable!(),
        }
    }

    pub(crate) fn word(&mut self, op: u8, right: u16) {
        let kind = op & 0xcf;
        self.nz16(right);
        match kind {
            0x8e => self.sp = right,
            0xcc => self.set_d(right),
            0xce => self.x = right,
            0xc3 => {
                let left = self.d();
                let (value, carry) = left.overflowing_add(right);
                self.nz16(value);
                self.set(C, carry);
                self.set(V, (left ^ value) & (right ^ value) & 0x8000 != 0);
                self.set_d(value);
            }
            0x83 | 0x8c => {
                let left = if kind == 0x83 { self.d() } else { self.x };
                let (value, borrow) = left.overflowing_sub(right);
                self.nz16(value);
                self.set(C, borrow);
                self.set(V, (left ^ right) & (left ^ value) & 0x8000 != 0);
                if kind == 0x83 {
                    self.set_d(value);
                }
            }
            _ => unreachable!(),
        }
    }

    fn shifted(&mut self, carry: bool) {
        self.set(C, carry);
        self.set(V, self.has(N) != carry);
    }

    pub(crate) fn unary(&mut self, op: u8, value: u8) -> u8 {
        let carry = self.cc & C;
        let result = match op & 15 {
            0 => value.wrapping_neg(),
            3 => !value,
            4 => value >> 1,
            6 => (value >> 1) | (carry << 7),
            7 => (value >> 1) | (value & 0x80),
            8 => value << 1,
            9 => (value << 1) | carry,
            10 => value.wrapping_sub(1),
            12 => value.wrapping_add(1),
            13 => value,
            15 => 0,
            _ => unreachable!(),
        };
        self.nz8(result);
        match op & 15 {
            0 => {
                self.set(V, value == 0x80);
                self.set(C, value != 0);
            }
            3 => self.cc |= C,
            4 | 6 | 7 => self.shifted(value & 1 != 0),
            8 | 9 => self.shifted(value & 0x80 != 0),
            10 => self.set(V, value == 0x80),
            12 => self.set(V, value == 0x7f),
            _ => self.cc &= !C,
        }
        result
    }

    fn adjust(&mut self) {
        let low = self.a & 15 > 9 || self.has(H);
        let high = self.a > 0x99 || self.has(C);
        let bias = u8::from(low) * 6 + u8::from(high) * 0x60;
        let (value, overflow) = self.a.overflowing_add(bias);
        self.a = value;
        self.nz8(value);
        self.set(C, high || overflow);
    }

    pub(crate) fn inherent(&mut self, op: u8) {
        match op {
            0x01 => {}
            0x04 | 0x05 => {
                let old = self.d();
                let (value, carry) = if op == 4 {
                    (old >> 1, old & 1 != 0)
                } else {
                    (old << 1, old & 0x8000 != 0)
                };
                self.set_d(value);
                self.nz16(value);
                self.shifted(carry);
            }
            0x06 => self.cc = self.a | 0xc0,
            0x07 => self.a = self.cc,
            0x08 | 0x09 => {
                self.x = self.x.wrapping_add_signed(if op == 8 { 1 } else { -1 });
                self.set(Z, self.x == 0);
            }
            0x0a..=0x0f => self.set([V, C, I][usize::from((op - 10) >> 1)], op & 1 != 0),
            0x10 => self.a = self.difference(self.a, self.b, 0),
            0x11 => {
                self.difference(self.a, self.b, 0);
            }
            0x16 => {
                self.b = self.a;
                self.nz8(self.b);
            }
            0x17 => {
                self.a = self.b;
                self.nz8(self.a);
            }
            0x19 => self.adjust(),
            0x1b => self.a = self.sum(self.a, self.b, 0),
            0x30 => self.x = self.sp.wrapping_add(1),
            0x31 => self.sp = self.sp.wrapping_add(1),
            0x34 => self.sp = self.sp.wrapping_sub(1),
            0x35 => self.sp = self.x.wrapping_sub(1),
            0x3a => self.x = self.x.wrapping_add(u16::from(self.b)),
            0x3d => {
                self.set_d(u16::from(self.a) * u16::from(self.b));
                self.set(C, self.b & 0x80 != 0);
            }
            0x40..=0x4f => self.a = self.unary(op, self.a),
            0x50..=0x5f => self.b = self.unary(op, self.b),
            _ => unreachable!(),
        }
    }

    pub(crate) fn branch(self, op: u8) -> bool {
        let less = self.has(N) != self.has(V);
        let positive = match (op & 15) >> 1 {
            0 => true,
            1 => !self.has(C | Z),
            2 => !self.has(C),
            3 => !self.has(Z),
            4 => !self.has(V),
            5 => !self.has(N),
            6 => !less,
            _ => !less && !self.has(Z),
        };
        positive == (op & 1 == 0)
    }
}

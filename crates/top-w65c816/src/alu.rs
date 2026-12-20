// SPDX-License-Identifier: MPL-2.0
use crate::{Registers, decode::Op};

pub(crate) const N: u8 = 0x80;
pub(crate) const V: u8 = 0x40;
pub(crate) const M: u8 = 0x20;
pub(crate) const X: u8 = 0x10;
pub(crate) const D: u8 = 8;
pub(crate) const I: u8 = 4;
pub(crate) const Z: u8 = 2;
pub(crate) const C: u8 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Width {
    Byte,
    Word,
}

impl Width {
    pub(crate) const fn narrow(self, value: u16) -> u16 {
        value & self.mask()
    }

    pub(crate) const fn mask(self) -> u16 {
        match self {
            Self::Byte => 0xff,
            Self::Word => 0xffff,
        }
    }

    pub(crate) const fn sign(self) -> u16 {
        match self {
            Self::Byte => 0x80,
            Self::Word => 0x8000,
        }
    }

    pub(crate) const fn bytes(self) -> usize {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
        }
    }
}

impl Registers {
    pub(crate) const fn flag(self, mask: u8) -> bool {
        self.p & mask != 0
    }

    pub(crate) const fn width(self, flag: u8) -> Width {
        if self.flag(flag) {
            Width::Byte
        } else {
            Width::Word
        }
    }

    pub(crate) fn set_flag(&mut self, mask: u8, value: bool) {
        self.p = (self.p & !mask) | if value { mask } else { 0 };
    }

    /// Return a copy normalized according to the `E` and `X` width rules.
    #[must_use]
    pub const fn normalized(mut self) -> Self {
        if self.e {
            self.p |= M | X;
            self.s = 0x100 | (self.s & 0xff);
        }
        if self.p & X != 0 {
            self.x &= 0xff;
            self.y &= 0xff;
        }
        self
    }

    pub(crate) fn normalize(&mut self) {
        *self = self.normalized();
    }

    pub(crate) fn nz(&mut self, value: u16, width: Width) {
        self.set_flag(N, value & width.sign() != 0);
        self.set_flag(Z, width.narrow(value) == 0);
    }

    pub(crate) fn load_a(&mut self, value: u16, width: Width) {
        self.a = (self.a & !width.mask()) | width.narrow(value);
        self.nz(value, width);
    }

    pub(crate) fn read_alu(&mut self, op: Op, width: Width, value: u16, immediate: bool) {
        let a = width.narrow(self.a);
        match op {
            Op::Lda => self.load_a(value, width),
            Op::Ldx => {
                self.x = value;
                self.nz(value, width);
            }
            Op::Ldy => {
                self.y = value;
                self.nz(value, width);
            }
            Op::Ora => self.load_a(a | value, width),
            Op::And => self.load_a(a & value, width),
            Op::Eor => self.load_a(a ^ value, width),
            Op::Adc | Op::Sbc => {
                let (result, carry, overflow) =
                    add(a, value, self.flag(C), self.flag(D), op == Op::Sbc, width);
                self.load_a(result, width);
                self.set_flag(C, carry);
                self.set_flag(V, overflow);
            }
            Op::Cmp | Op::Cpx | Op::Cpy => {
                let left = match op {
                    Op::Cpx => self.x,
                    Op::Cpy => self.y,
                    _ => a,
                };
                self.set_flag(C, left >= value);
                self.nz(left.wrapping_sub(value), width);
            }
            Op::Bit => {
                self.set_flag(Z, a & value == 0);
                if !immediate {
                    self.set_flag(N, value & width.sign() != 0);
                    self.set_flag(V, value & (width.sign() >> 1) != 0);
                }
            }
            _ => unreachable!("read ALU operation"),
        }
    }

    pub(crate) fn modify(&mut self, op: Op, width: Width, value: u16) -> u16 {
        let carry = u16::from(self.flag(C));
        let result = match op {
            Op::Asl | Op::Rol => {
                self.set_flag(C, value & width.sign() != 0);
                (value << 1) | if op == Op::Rol { carry } else { 0 }
            }
            Op::Lsr | Op::Ror => {
                self.set_flag(C, value & 1 != 0);
                (value >> 1)
                    | if op == Op::Ror {
                        carry * width.sign()
                    } else {
                        0
                    }
            }
            Op::Inc => value.wrapping_add(1),
            Op::Dec => value.wrapping_sub(1),
            Op::Tsb | Op::Trb => {
                self.set_flag(Z, value & self.a == 0);
                return width.narrow(if op == Op::Tsb {
                    value | self.a
                } else {
                    value & !self.a
                });
            }
            _ => unreachable!("RMW operation"),
        };
        self.nz(result, width);
        width.narrow(result)
    }
}

fn add(
    a: u16,
    b: u16,
    carry: bool,
    decimal: bool,
    subtract: bool,
    width: Width,
) -> (u16, bool, bool) {
    let b = if subtract { b ^ width.mask() } else { b };
    let (a, b) = (i32::from(a), i32::from(b));
    let mut result = a + b + i32::from(carry);
    let mut before_adjustment = result;
    if decimal {
        let mut carry = i32::from(carry);
        result = 0;
        for shift in (0..width.bytes() * 8).step_by(4) {
            let digit = ((a >> shift) & 15) + ((b >> shift) & 15) + carry;
            before_adjustment = result | (digit << shift);
            let digit = if subtract {
                digit - 6 * i32::from(digit <= 15)
            } else {
                digit + 6 * i32::from(digit > 9)
            };
            carry = i32::from(digit > 15);
            // Preserve the full top digit for the carry and borrow test.
            let digit = if shift + 4 == width.bytes() * 8 {
                digit
            } else {
                digit & 15
            };
            result |= digit << shift;
        }
    }
    let overflow = (!(a ^ b) & (a ^ before_adjustment)) & i32::from(width.sign()) != 0;
    let carry = result > i32::from(width.mask());
    let bytes = result.to_le_bytes();
    (
        u16::from_le_bytes([bytes[0], bytes[1]]) & width.mask(),
        carry,
        overflow,
    )
}

// SPDX-License-Identifier: MPL-2.0
//! Integer ALU and flags (R-SM83 §2).

use crate::Registers;

pub(crate) const Z: u8 = 0x80;
pub(crate) const N: u8 = 0x40;
pub(crate) const H: u8 = 0x20;
pub(crate) const C: u8 = 0x10;

#[inline]
fn flag(set: bool, mask: u8) -> u8 {
    if set { mask } else { 0 }
}

#[inline]
pub(crate) fn relative(base: u16, operand: u8) -> u16 {
    base.wrapping_add_signed(i16::from(i8::from_ne_bytes([operand])))
}

impl Registers {
    #[inline]
    pub(crate) fn alu(&mut self, op: u8, rhs: u8) {
        let lhs = self.a;
        let old_carry = u8::from(self.f & C != 0);
        let (result, flags) = match op {
            0 | 1 => {
                let carry = if op == 1 { old_carry } else { 0 };
                let (partial, carry1) = lhs.overflowing_add(rhs);
                let (result, carry2) = partial.overflowing_add(carry);
                let half = (lhs & 15) + (rhs & 15) + carry > 15;
                (result, flag(half, H) | flag(carry1 || carry2, C))
            }
            2 | 3 | 7 => {
                let carry = if op == 3 { old_carry } else { 0 };
                let (partial, borrow1) = lhs.overflowing_sub(rhs);
                let (result, borrow2) = partial.overflowing_sub(carry);
                let half = (lhs & 15) < (rhs & 15) + carry;
                (result, N | flag(half, H) | flag(borrow1 || borrow2, C))
            }
            4 => (lhs & rhs, H),
            5 => (lhs ^ rhs, 0),
            6 => (lhs | rhs, 0),
            _ => unreachable!("three-bit ALU selector"),
        };
        if op != 7 {
            self.a = result;
        }
        self.f = flag(result == 0, Z) | flags;
    }

    #[inline]
    pub(crate) fn inc_dec(&mut self, value: u8, dec: bool) -> u8 {
        let (result, half) = if dec {
            (value.wrapping_sub(1), value.trailing_zeros() >= 4)
        } else {
            (value.wrapping_add(1), value & 15 == 15)
        };
        self.f = (self.f & C) | flag(result == 0, Z) | flag(dec, N) | flag(half, H);
        result
    }

    #[inline]
    pub(crate) fn add_hl(&mut self, rhs: u16) {
        let lhs = self.pair(2);
        let (result, carry) = lhs.overflowing_add(rhs);
        let half = (lhs & 0x0fff) + (rhs & 0x0fff) > 0x0fff;
        self.f = (self.f & Z) | flag(half, H) | flag(carry, C);
        self.set_pair(2, result);
    }

    #[inline]
    pub(crate) fn sp_offset(&mut self, operand: u8) -> u16 {
        let [low, _] = self.sp.to_le_bytes();
        let half = (low & 15) + (operand & 15) > 15;
        let (_, carry) = low.overflowing_add(operand);
        self.f = flag(half, H) | flag(carry, C);
        relative(self.sp, operand)
    }

    #[inline]
    pub(crate) fn rotate(&mut self, op: u8, value: u8, set_zero: bool) -> u8 {
        let old_carry = u8::from(self.f & C != 0);
        let (result, carry) = match op {
            0 => (value.rotate_left(1), value >> 7),
            1 => (value.rotate_right(1), value & 1),
            2 => ((value << 1) | old_carry, value >> 7),
            3 => ((value >> 1) | (old_carry << 7), value & 1),
            4 => (value << 1, value >> 7),
            5 => ((value >> 1) | (value & 0x80), value & 1),
            6 => (value.rotate_left(4), 0),
            7 => (value >> 1, value & 1),
            _ => unreachable!("three-bit shift selector"),
        };
        self.f = flag(set_zero && result == 0, Z) | flag(carry != 0, C);
        result
    }

    #[inline]
    pub(crate) fn cb(&mut self, op: u8, value: u8) -> u8 {
        let select = (op >> 3) & 7;
        let mask = 1 << select;
        match op >> 6 {
            0 => self.rotate(select, value, true),
            1 => {
                self.f = (self.f & C) | H | flag(value & mask == 0, Z);
                value
            }
            2 => value & !mask,
            3 => value | mask,
            _ => unreachable!("two-bit CB selector"),
        }
    }

    #[inline]
    pub(crate) fn daa(&mut self) {
        let subtract = self.f & N != 0;
        let half = self.f & H != 0 || !subtract && (self.a & 15) > 9;
        let carry = self.f & C != 0 || !subtract && self.a > 0x99;
        let adjustment = flag(half, 0x06) | flag(carry, 0x60);
        self.a = if subtract {
            self.a.wrapping_sub(adjustment)
        } else {
            self.a.wrapping_add(adjustment)
        };
        self.f = flag(self.a == 0, Z) | flag(subtract, N) | flag(carry, C);
    }

    #[inline]
    pub(crate) fn condition(self, op: u8) -> bool {
        let flags = if op & 0x10 == 0 { Z } else { C };
        (self.f & flags != 0) == (op & 8 != 0)
    }
}

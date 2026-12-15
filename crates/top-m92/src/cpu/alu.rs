// SPDX-License-Identifier: MPL-2.0
use super::{AF, AX, CF, Cpu, DX, OF, PF, SF, ZF};

pub(super) fn mask(wide: bool) -> u16 {
    if wide { u16::MAX } else { 0xff }
}

fn sign(wide: bool) -> u16 {
    if wide { 0x8000 } else { 0x80 }
}

fn signed(value: u16, wide: bool) -> i32 {
    if wide {
        i32::from(i16::from_le_bytes(value.to_le_bytes()))
    } else {
        i32::from(i8::from_le_bytes([value.to_le_bytes()[0]]))
    }
}

impl Cpu {
    pub(super) fn flag(&mut self, bit: u16, value: bool) {
        if value {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
    }

    pub(super) fn szp(&mut self, value: u16, wide: bool) {
        let value = value & mask(wide);
        self.flag(ZF, value == 0);
        self.flag(SF, value & sign(wide) != 0);
        self.flag(PF, value.to_le_bytes()[0].count_ones() & 1 == 0);
    }

    pub(super) fn condition(&self, code: u8) -> bool {
        let flags = self.flags;
        let less = (flags & SF != 0) != (flags & OF != 0);
        let test = match (code >> 1) & 7 {
            0 => flags & OF != 0,
            1 => flags & CF != 0,
            2 => flags & ZF != 0,
            3 => flags & (CF | ZF) != 0,
            4 => flags & SF != 0,
            5 => flags & PF != 0,
            6 => less,
            _ => less || flags & ZF != 0,
        };
        test ^ (code & 1 != 0)
    }

    pub(super) fn alu(&mut self, kind: usize, lhs: u16, rhs: u16, wide: bool) -> u16 {
        let limit = mask(wide);
        let lhs = lhs & limit;
        let rhs = rhs & limit;
        let carry = u16::from(matches!(kind, 2 | 3) && self.flags & CF != 0);
        let value = match kind {
            0 | 2 => {
                let v = lhs.wrapping_add(rhs).wrapping_add(carry) & limit;
                self.flag(CF, v < lhs || (carry != 0 && v == lhs));
                self.flag(OF, (lhs ^ v) & (rhs ^ v) & sign(wide) != 0);
                self.flag(AF, (lhs ^ rhs ^ v) & 16 != 0);
                v
            }
            3 | 5 | 7 => {
                let v = lhs.wrapping_sub(rhs).wrapping_sub(carry) & limit;
                self.flag(CF, lhs < rhs || (carry != 0 && lhs == rhs));
                self.flag(OF, (lhs ^ v) & (lhs ^ rhs) & sign(wide) != 0);
                self.flag(AF, (lhs ^ rhs ^ v) & 16 != 0);
                v
            }
            _ => {
                self.flags &= !(CF | OF | AF);
                match kind {
                    1 => lhs | rhs,
                    4 => lhs & rhs,
                    _ => lhs ^ rhs,
                }
            }
        };
        self.szp(value, wide);
        value
    }

    pub(super) fn inc_dec(&mut self, value: u16, decrement: bool, wide: bool) -> u16 {
        let carry = self.flags & CF;
        let result = self.alu(if decrement { 5 } else { 0 }, value, 1, wide);
        self.flags = (self.flags & !CF) | carry;
        result
    }

    pub(super) fn adjust(&mut self, op: u8) {
        let low = self.reg(AX, false);
        let decimal = (low & 15) > 9 || self.flags & AF != 0;
        let subtract = op & 8 != 0;
        self.flag(AF, decimal);
        if op & 0x10 == 0 {
            let carry = low > 0x99 || self.flags & CF != 0;
            let correction = u16::from(decimal) * 6 + u16::from(carry) * 0x60;
            let result = if subtract {
                low.wrapping_sub(correction)
            } else {
                low.wrapping_add(correction)
            };
            self.flag(CF, carry || (subtract && decimal && low < 6));
            self.set_reg(AX, false, result);
            self.szp(result, false);
        } else {
            if decimal {
                self.regs[AX] = if subtract {
                    self.regs[AX].wrapping_sub(0x106)
                } else {
                    self.regs[AX].wrapping_add(0x106)
                };
            }
            self.regs[AX] &= 0xff0f;
            self.flag(CF, decimal);
        }
    }

    pub(super) fn shift(&mut self, kind: usize, mut value: u16, wide: bool, count: u8) -> u16 {
        let top = sign(wide);
        let original = value;
        for _ in 0..count {
            let cf = self.flags & CF;
            let high = value & top != 0;
            let low = value & 1 != 0;
            self.flag(CF, if kind & 1 == 0 { high } else { low });
            value = match kind {
                0 => (value << 1) | u16::from(high),
                1 => (value >> 1) | (u16::from(low) * top),
                2 => (value << 1) | cf,
                3 => (value >> 1) | (cf * top),
                4 | 6 => value << 1,
                5 => value >> 1,
                _ => (value >> 1) | (value & top),
            } & mask(wide);
        }
        if count == 1 {
            let overflow = match kind {
                0 | 2 | 4 | 6 => (value & top != 0) ^ (self.flags & CF != 0),
                1 | 3 => (value ^ (value << 1)) & top != 0,
                5 => original & top != 0,
                _ => false,
            };
            self.flag(OF, overflow);
        }
        if count > 0 && kind >= 4 {
            self.szp(value, wide);
        }
        value
    }

    pub(super) fn product(&mut self, lhs: u16, rhs: u16, wide: bool, negative: bool) -> u32 {
        let (bits, overflow) = if negative {
            let result = signed(lhs, wide) * signed(rhs, wide);
            let overflow = if wide {
                i16::try_from(result).is_err()
            } else {
                i8::try_from(result).is_err()
            };
            (u32::from_le_bytes(result.to_le_bytes()), overflow)
        } else {
            let result = u32::from(lhs) * u32::from(rhs);
            (result, result > u32::from(mask(wide)))
        };
        self.flag(OF | CF, overflow);
        bits
    }

    pub(super) fn multiply(&mut self, value: u16, wide: bool, negative: bool) {
        let result = self
            .product(self.reg(AX, wide), value, wide, negative)
            .to_le_bytes();
        self.regs[AX] = u16::from_le_bytes([result[0], result[1]]);
        if wide {
            self.regs[DX] = u16::from_le_bytes([result[2], result[3]]);
        }
    }

    /// Avoid host arithmetic traps, including signed MIN / -1. On error
    /// leave both architectural destination registers untouched.
    pub(super) fn divide(&mut self, value: u16, wide: bool, negative: bool) -> bool {
        let numerator = if wide {
            let pair = (u32::from(self.regs[DX]) << 16) | u32::from(self.regs[AX]);
            if negative {
                i64::from(i32::from_le_bytes(pair.to_le_bytes()))
            } else {
                i64::from(pair)
            }
        } else if negative {
            i64::from(signed(self.regs[AX], true))
        } else {
            i64::from(self.regs[AX])
        };
        let divisor = if negative {
            i64::from(signed(value, wide))
        } else {
            i64::from(value)
        };
        if divisor == 0 {
            return false;
        }
        let result = numerator / divisor;
        let lower = if negative { -i64::from(sign(wide)) } else { 0 };
        if !(lower..=lower + i64::from(mask(wide))).contains(&result) {
            return false;
        }
        let [a, b, ..] = result.to_le_bytes();
        let [c, d, ..] = (numerator % divisor).to_le_bytes();
        self.set_reg(AX, wide, u16::from_le_bytes([a, b]));
        self.set_reg(if wide { DX } else { 4 }, wide, u16::from_le_bytes([c, d]));
        true
    }
}

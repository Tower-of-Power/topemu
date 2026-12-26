// SPDX-License-Identifier: MPL-2.0
//! Width-limited integer operations (crate note 3).

use crate::{CY, OV, S, State, Z, decode::signed};

pub(super) fn mask(bytes: u8) -> u32 {
    match bytes {
        1 => 0xff,
        2 => 0xffff,
        _ => u32::MAX,
    }
}

fn sign(bytes: u8) -> u32 {
    (mask(bytes) >> 1) + 1
}

impl State {
    pub(super) fn flags(&mut self, value: u32, bytes: u8, carry: bool, overflow: bool) {
        let low = u32::from(value & mask(bytes) == 0)
            | (u32::from(value & sign(bytes) != 0) * S)
            | (u32::from(overflow) * OV)
            | (u32::from(carry) * CY);
        self.regs.psw = (self.regs.psw & !15) | low;
    }

    pub(super) fn arithmetic(
        &mut self,
        lhs: u32,
        rhs: u32,
        bytes: u8,
        subtract: bool,
        with_carry: bool,
    ) -> u32 {
        let carry = u64::from(with_carry && self.regs.psw & CY != 0);
        let right = u64::from(rhs) + carry;
        let left = u64::from(lhs);
        let (wide, carry_out) = if subtract {
            (left.wrapping_sub(right), left < right)
        } else {
            (left + right, left + right > u64::from(mask(bytes)))
        };
        let result = wide as u32 & mask(bytes);
        let input_signs_differ = (lhs ^ rhs) & sign(bytes) != 0;
        let changed_sign = (result ^ lhs) & sign(bytes) != 0;
        self.flags(
            result,
            bytes,
            carry_out,
            changed_sign && input_signs_differ == subtract,
        );
        result
    }

    fn shift(&mut self, group: u8, mut value: u32, count: i8, bytes: u8) -> u32 {
        let high = sign(bytes);
        let mut carry = count != 0 && self.regs.psw & CY != 0;
        let mut overflow = false;
        for _ in 0..count.unsigned_abs() {
            let negative = value & high != 0;
            let lost = if count > 0 { negative } else { value & 1 != 0 };
            let incoming = match group {
                0x89 => lost,
                0x99 => carry,
                0xb9 => count < 0 && negative,
                _ => false,
            };
            value = if count > 0 {
                ((value << 1) | u32::from(incoming)) & mask(bytes)
            } else {
                (value >> 1) | if incoming { high } else { 0 }
            };
            overflow |= group == 0xb9 && count > 0 && negative != (value & high != 0);
            carry = lost;
        }
        self.flags(value, bytes, carry, overflow);
        value
    }

    fn product_or_quotient(&mut self, group: u8, lhs: u32, rhs: u32, bytes: u8) {
        let unsigned = matches!(group, 0x51 | 0x91 | 0xb1);
        let extend = |v| {
            if unsigned {
                i64::from(v)
            } else {
                i64::from(signed(v, bytes) as i32)
            }
        };
        let left = extend(lhs);
        let right = extend(rhs);
        let mut overflow = false;
        let result = if matches!(group, 0x81 | 0x91) {
            let product = left.wrapping_mul(right);
            let low = product as u32 & mask(bytes);
            overflow = extend(low) != product;
            low
        } else if right == 0 {
            return self.stop();
        } else if group < 0x80 {
            (left % right) as u32 & mask(bytes)
        } else {
            let quotient = left / right;
            let low = quotient as u32 & mask(bytes);
            overflow = extend(low) != quotient;
            low
        };
        self.flags(result, bytes, self.regs.psw & CY != 0, overflow);
        self.write_result(u64::from(result));
    }

    pub(super) fn integer(&mut self, op: u8, lhs: u32, rhs: u32, bytes: u8) {
        let group = op & 0xf9;
        let result = match group {
            0x80 | 0x90 | 0x98 | 0xa8 | 0xb8 => {
                let difference =
                    self.arithmetic(lhs, rhs, bytes, group >= 0x98, matches!(group, 0x90 | 0x98));
                if group == 0xb8 {
                    return self.finish();
                }
                difference
            }
            0x88 | 0xa0 | 0xb0 => {
                let bits = match group {
                    0x88 => lhs | rhs,
                    0xa0 => lhs & rhs,
                    _ => lhs ^ rhs,
                };
                self.flags(bits, bytes, self.regs.psw & CY != 0, false);
                bits
            }
            0x89 | 0x99 | 0xa9 | 0xb9 => self.shift(group, lhs, rhs as i8, bytes),
            _ => return self.product_or_quotient(group, lhs, rhs, bytes),
        };
        self.write_result(u64::from(result));
    }

    pub(super) fn extended_math(&mut self, op: u8, lhs: u64, rhs: u32) {
        let value = match op {
            0x86 => (i64::from(lhs as i32) * i64::from(rhs as i32)) as u64,
            0x96 => u64::from(lhs as u32) * u64::from(rhs),
            _ if rhs == 0 => return self.stop(),
            0xa6 => {
                let dividend = lhs as i64;
                let divisor = i64::from(rhs as i32);
                let Some(quotient) = dividend.checked_div(divisor) else {
                    return self.stop();
                };
                if i32::try_from(quotient).is_err() {
                    return self.stop();
                }
                ((dividend % divisor) as u64) << 32 | u64::from(quotient as u32)
            }
            _ => {
                let divisor = u64::from(rhs);
                let quotient = lhs / divisor;
                if quotient > u64::from(u32::MAX) {
                    return self.stop();
                }
                ((lhs % divisor) << 32) | quotient
            }
        };
        let (negative, zero) = if op < 0xa0 {
            (value >> 63 != 0, value == 0)
        } else {
            (value & (1 << 31) != 0, value as u32 == 0)
        };
        self.regs.psw = (self.regs.psw & !(S | Z)) | (u32::from(negative) * S) | u32::from(zero);
        self.write_result(value);
    }

    pub(super) fn bit(&mut self, op: u8, lhs: u32, rhs: u32) {
        let bit = 1_u32.wrapping_shl(rhs);
        self.regs.psw = (self.regs.psw & !(Z | CY)) | if lhs & bit == 0 { Z } else { CY };
        let result = match op {
            0x87 => return self.finish(),
            0x97 => lhs | bit,
            0xa7 => lhs & !bit,
            _ => lhs ^ bit,
        };
        self.write_result(u64::from(result));
    }
}

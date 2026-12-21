// SPDX-License-Identifier: MPL-2.0

use crate::{
    cpu::{C, Cpu, H, N, Reg, V, Z},
    decode::{Binary, Bit, Modify, WordOp},
};

impl Cpu {
    pub(crate) fn nz(&mut self, value: u8) {
        self.set_flag(N, value & 0x80 != 0);
        self.set_flag(Z, value == 0);
    }

    pub(crate) fn nz_word(&mut self, value: u16) {
        self.set_flag(N, value & 0x8000 != 0);
        self.set_flag(Z, value == 0);
    }

    fn add(&mut self, left: u8, right: u8, carry: bool) -> u8 {
        let carry = u8::from(carry);
        let sum = u16::from(left) + u16::from(right) + u16::from(carry);
        let result = sum.to_le_bytes()[0];
        self.set_flag(C, sum > 0xff);
        self.set_flag(H, (left & 0x0f) + (right & 0x0f) + carry > 0x0f);
        self.set_flag(V, (!(left ^ right) & (left ^ result)) & 0x80 != 0);
        result
    }

    pub(crate) fn binary(&mut self, op: Binary, left: u8, right: u8) -> u8 {
        let result = match op {
            Binary::Or => left | right,
            Binary::And => left & right,
            Binary::Xor => left ^ right,
            Binary::Compare => {
                self.set_flag(C, left >= right);
                self.nz(left.wrapping_sub(right));
                return left;
            }
            Binary::Adc => self.add(left, right, self.flag(C)),
            Binary::Sbc => self.add(left, !right, self.flag(C)),
        };
        self.nz(result);
        result
    }

    pub(crate) fn modify(&mut self, op: Modify, input: u8) -> u8 {
        let carry = u8::from(self.flag(C));
        let result = match op {
            Modify::Asl | Modify::Rol => {
                self.set_flag(C, input & 0x80 != 0);
                (input << 1) | if matches!(op, Modify::Rol) { carry } else { 0 }
            }
            Modify::Lsr | Modify::Ror => {
                self.set_flag(C, input & 1 != 0);
                (input >> 1)
                    | if matches!(op, Modify::Ror) {
                        carry << 7
                    } else {
                        0
                    }
            }
            Modify::Dec => input.wrapping_sub(1),
            Modify::Inc => input.wrapping_add(1),
            Modify::Swap => input.rotate_left(4),
            Modify::Set(mask, true) => return input | mask,
            Modify::Set(mask, false) => return input & !mask,
            Modify::DecrementNoFlags => return input.wrapping_sub(1),
        };
        self.nz(result);
        result
    }

    pub(crate) fn bit(&mut self, op: Bit, byte: u8, mask: u8) -> u8 {
        let bit = byte & mask != 0;
        let carry = self.flag(C);
        let flag = match op {
            Bit::Or(invert) => carry || (bit ^ invert),
            Bit::And(invert) => carry && (bit ^ invert),
            Bit::Xor => carry ^ bit,
            Bit::Load => bit,
            Bit::Store => return (byte & !mask) | if carry { mask } else { 0 },
            Bit::Toggle => return byte ^ mask,
        };
        self.set_flag(C, flag);
        byte
    }

    fn set_ya(&mut self, value: u16) {
        let [a, y] = value.to_le_bytes();
        self.set_reg(Reg::A, a);
        self.set_reg(Reg::Y, y);
    }

    pub(crate) fn word(&mut self, op: WordOp, value: u16) {
        let registers = self.registers();
        let ya = u16::from_le_bytes([registers.a, registers.y]);
        let result = match op {
            WordOp::Compare => {
                self.set_flag(C, ya >= value);
                self.nz_word(ya.wrapping_sub(value));
                return;
            }
            WordOp::Load => value,
            WordOp::Add | WordOp::Sub => {
                let [lo, hi] = if matches!(op, WordOp::Sub) {
                    !value
                } else {
                    value
                }
                .to_le_bytes();
                let lo = self.add(registers.a, lo, matches!(op, WordOp::Sub));
                let hi = self.add(registers.y, hi, self.flag(C));
                u16::from_le_bytes([lo, hi])
            }
        };
        self.set_ya(result);
        self.nz_word(result);
    }

    pub(crate) fn mul(&mut self) {
        let registers = self.registers();
        let product = u16::from(registers.y) * u16::from(registers.a);
        self.set_ya(product);
        self.nz(product.to_le_bytes()[1]);
    }

    pub(crate) fn div(&mut self) {
        let registers = self.registers();
        let x = u16::from(registers.x);
        let y = u16::from(registers.y);
        let ya = u16::from_le_bytes([registers.a, registers.y]);
        self.set_flag(H, y & 0x0f >= x & 0x0f);
        self.set_flag(V, y >= x);
        let (quotient, remainder) = if y < 2 * x {
            (ya / x, ya % x)
        } else {
            // In this branch x <= 127 and YA >= x * 512, even for X = 0.
            let adjusted = ya - (x << 9);
            (255 - adjusted / (256 - x), x + adjusted % (256 - x))
        };
        let a = quotient.to_le_bytes()[0];
        self.set_reg(Reg::A, a);
        self.set_reg(Reg::Y, remainder.to_le_bytes()[0]);
        self.nz(a);
    }

    pub(crate) fn decimal(&mut self, add: bool) {
        let mut a = self.reg(Reg::A);
        if self.flag(C) == add || a > 0x99 {
            self.set_flag(C, add);
            a = if add {
                a.wrapping_add(0x60)
            } else {
                a.wrapping_sub(0x60)
            };
        }
        if self.flag(H) == add || a & 0x0f > 9 {
            a = if add {
                a.wrapping_add(6)
            } else {
                a.wrapping_sub(6)
            };
        }
        self.set_reg(Reg::A, a);
        self.nz(a);
    }
}

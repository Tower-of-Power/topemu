// SPDX-License-Identifier: MPL-2.0
//! Condition codes and integer data paths.

use crate::{Cause, Registers};

pub(crate) const T: u32 = 16;
const N: u32 = 8;
const Z: u32 = 4;
const C: u32 = 2;
const V: u32 = 1;

pub(crate) fn signed(word: u32) -> i32 {
    i32::from_ne_bytes(word.to_ne_bytes())
}

pub(crate) fn extend(value: u32, bits: u32) -> u32 {
    let sign = 1 << (bits - 1);
    (value & (sign - 1)).wrapping_sub(value & sign)
}

fn negative(word: u32) -> u32 {
    (word >> 31) * N
}

fn nz(word: u32) -> u32 {
    negative(word) | (u32::from(word == 0) * Z)
}

impl Registers {
    fn flags(&mut self, mask: u32, value: u32) {
        self.cr[1] = (self.cr[1] & !mask) | value;
    }

    pub(crate) fn condition(&self, code: usize) -> bool {
        let flags = self.cr[1];
        let ge = (flags & N != 0) == (flags & V != 0);
        let positive = match code & 0x0e {
            0 => flags & C != 0,
            2 => flags & (C | Z) == C,
            4 => flags & Z != 0,
            6 => flags & Z == 0 && ge,
            8 => ge,
            10 => flags & N != 0,
            12 => flags & V != 0,
            _ => return code & 1 != 0 || self.sr[0] != 0,
        };
        positive ^ (code & 1 != 0)
    }

    pub(crate) fn test(&mut self, code: usize) {
        self.flags(T, u32::from(self.condition(code)) * T);
    }

    pub(crate) fn compare(&mut self, left: u32, right: u32, test: usize) -> Result<(), Cause> {
        if !matches!(test, 0 | 1 | 3) {
            return Err(Cause::Reserved);
        }
        self.arithmetic(left, right, 2, true);
        match test {
            0 => self.test(4),
            1 => self.test(10),
            _ => {}
        }
        Ok(())
    }

    // Treat subtraction as addition of the complement with carry-in.
    pub(crate) fn arithmetic(&mut self, left: u32, right: u32, op: u32, update: bool) -> u32 {
        let subtract = op & 2 != 0;
        let operand = if subtract { !right } else { right };
        let carry = if op & 1 == 0 {
            subtract
        } else {
            self.cr[1] & C != 0
        };
        let (partial, first) = left.overflowing_add(operand);
        let (result, second) = partial.overflowing_add(u32::from(carry));
        if update {
            let overflow = (!(left ^ operand) & (left ^ result)) >> 31;
            self.flags(
                N | Z | C | V,
                nz(result) | (u32::from(first || second) * C) | overflow,
            );
        }
        result
    }

    pub(crate) fn logic(&mut self, left: u32, right: u32, op: u32, update: bool) -> u32 {
        let value = match op & 3 {
            0 => left & right,
            1 => left | right,
            2 => !left,
            _ => left ^ right,
        };
        if update {
            self.flags(N | Z, nz(value));
        }
        value
    }

    pub(crate) fn bit(&mut self, dst: usize, source: u32, index: u32, op: u32) {
        let mask = 1 << index;
        let value = match op & 3 {
            0 => source & !mask,
            1 => source | mask,
            2 => source,
            _ => source ^ mask,
        };
        if op & 3 != 2 {
            self.gpr[dst] = value;
        }
        self.flags(N | Z, negative(value) | (u32::from(source & mask == 0) * Z));
    }

    pub(crate) fn extension(&mut self, word: u32, op: u32, update: bool) -> u32 {
        let value = match op & 3 {
            0 => extend(word, 8),
            1 => extend(word, 16),
            2 => word & 255,
            _ => word & 65535,
        };
        if update {
            self.flags(N, negative(value));
        }
        value
    }

    pub(crate) fn shift(&mut self, word: u32, count: u32, op: u32, update: bool) -> u32 {
        let mut carry = u32::from(self.cr[1] & C != 0);
        let mut value = word;
        // A 33-bit rotate passes through the carry latch on each step.
        for _ in 0..(count & 31) {
            let left = matches!(op, 0 | 6 | 7);
            let out = if left { value >> 31 } else { value & 1 };
            value = match op {
                0 => value << 1,
                2 => value >> 1,
                3 => (value >> 1) | (value & 0x8000_0000),
                4 => value.rotate_right(1),
                5 => (value >> 1) | (carry << 31),
                6 => value.rotate_left(1),
                _ => (value << 1) | carry,
            };
            carry = out;
        }
        if update {
            let mask = if op < 4 { N | Z | C } else { N | C };
            self.flags(mask, (nz(value) & mask) | (carry * C));
        }
        value
    }

    pub(crate) fn engine(&mut self, left: u32, right: u32, op: u32) -> Result<(), Cause> {
        if op & 2 == 0 {
            let product = if op & 1 == 0 {
                (i64::from(signed(left)) * i64::from(signed(right))).to_le_bytes()
            } else {
                (u64::from(left) * u64::from(right)).to_le_bytes()
            };
            let [lo0, lo1, lo2, lo3, hi0, hi1, hi2, hi3] = product;
            self.cel = u32::from_le_bytes([lo0, lo1, lo2, lo3]);
            self.ceh = u32::from_le_bytes([hi0, hi1, hi2, hi3]);
        } else if right == 0 {
            return Err(Cause::Engine);
        } else if op & 1 == 0 {
            self.cel = u32::from_ne_bytes(signed(left).wrapping_div(signed(right)).to_ne_bytes());
            self.ceh = u32::from_ne_bytes(signed(left).wrapping_rem(signed(right)).to_ne_bytes());
        } else {
            self.cel = left / right;
            self.ceh = left % right;
        }
        Ok(())
    }
}

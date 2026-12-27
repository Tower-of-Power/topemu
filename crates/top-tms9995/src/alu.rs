// SPDX-License-Identifier: MPL-2.0
//! Status updates follow TI table 7. Byte inputs are right justified.

use crate::{Op, Width};

pub const LGT: u16 = 0x8000;
pub const AGT: u16 = 0x4000;
pub const EQ: u16 = 0x2000;
pub const CARRY: u16 = 0x1000;
pub const OV: u16 = 0x0800;
pub const PARITY: u16 = 0x0400;
pub const X: u16 = 0x0200;
pub const OV_ENABLE: u16 = 0x0020;
pub const MASK: u16 = 0x000f;

pub(crate) fn set(st: &mut u16, mask: u16, value: bool) {
    if value {
        *st |= mask;
    } else {
        *st &= !mask;
    }
}

fn sign(width: Width) -> u16 {
    match width {
        Width::Byte => 0x80,
        Width::Word => 0x8000,
    }
}

pub(crate) fn compare(st: &mut u16, left: u16, right: u16, width: Width) {
    let msb = sign(width);
    set(st, LGT, left > right);
    set(st, AGT, left ^ msb > right ^ msb);
    set(st, EQ, left == right);
    if width == Width::Byte {
        set(st, PARITY, left.count_ones() & 1 != 0);
    }
}

fn arithmetic(st: &mut u16, lhs: u16, rhs: u16, width: Width, subtract: bool) -> u16 {
    let msb = sign(width);
    let mask = msb | (msb - 1);
    let addend = if subtract { !rhs & mask } else { rhs };
    let (sum, carry) = lhs.overflowing_add(addend);
    let (sum, carry_in) = sum.overflowing_add(u16::from(subtract));
    set(st, CARRY, carry || carry_in || sum > mask);
    set(st, OV, (lhs ^ sum) & !(lhs ^ addend) & msb != 0);
    sum & mask
}

/// None means no writeback, including compares against a literal.
pub(crate) fn binary(st: &mut u16, op: Op, width: Width, src: u16, dst: u16) -> Option<u16> {
    let value = match op {
        Op::A | Op::Ab | Op::Ai => arithmetic(st, dst, src, width, false),
        Op::S | Op::Sb => arithmetic(st, dst, src, width, true),
        Op::Soc | Op::Socb | Op::Ori => dst | src,
        Op::Szc | Op::Szcb => dst & !src,
        Op::Andi => dst & src,
        Op::Xor => dst ^ src,
        Op::Mov | Op::Movb | Op::Li => src,
        Op::C | Op::Cb => {
            compare(st, src, dst, width);
            return None;
        }
        Op::Ci => {
            compare(st, dst, src, width);
            return None;
        }
        Op::Coc | Op::Czc => {
            set(st, EQ, src & dst == if op == Op::Coc { src } else { 0 });
            return None;
        }
        _ => unreachable!(),
    };
    compare(st, value, 0, width);
    Some(value)
}

pub(crate) fn unary(st: &mut u16, op: Op, value: u16) -> u16 {
    let result = match op {
        Op::Swpb => return value.swap_bytes(),
        Op::Abs => {
            compare(st, value, 0, Width::Word);
            set(st, CARRY, false);
            set(st, OV, value == 0x8000);
            return signed(value).unsigned_abs();
        }
        Op::Inv => !value,
        Op::Neg => arithmetic(st, 0, value, Width::Word, true),
        Op::Inc | Op::Inct | Op::Dec | Op::Dect => {
            let step = if matches!(op, Op::Inct | Op::Dect) {
                2
            } else {
                1
            };
            arithmetic(
                st,
                value,
                step,
                Width::Word,
                matches!(op, Op::Dec | Op::Dect),
            )
        }
        _ => unreachable!(),
    };
    compare(st, result, 0, Width::Word);
    result
}

pub(crate) fn shift(st: &mut u16, op: Op, mut value: u16, count: u16) -> u16 {
    if op == Op::Sla {
        *st &= !OV;
    }
    for _ in 0..count {
        let old = value;
        value = match op {
            Op::Sra => (old >> 1) | (old & 0x8000),
            Op::Srl => old >> 1,
            Op::Src => old.rotate_right(1),
            Op::Sla => old << 1,
            _ => unreachable!(),
        };
        if op == Op::Sla {
            set(st, CARRY, old & 0x8000 != 0);
            if (old ^ value) & 0x8000 != 0 {
                *st |= OV;
            }
        } else {
            set(st, CARRY, old & 1 != 0);
        }
    }
    compare(st, value, 0, Width::Word);
    value
}

fn signed(word: u16) -> i16 {
    i16::from_ne_bytes(word.to_ne_bytes())
}

pub(crate) fn multiply(st: &mut u16, op: Op, src: u16, dst: u16) -> (u16, u16) {
    let [a, b, c, d] = if op == Op::Mpys {
        let product = i32::from(signed(dst)) * i32::from(signed(src));
        set(st, LGT, product != 0);
        set(st, AGT, product > 0);
        set(st, EQ, product == 0);
        product.to_be_bytes()
    } else {
        (u32::from(dst) * u32::from(src)).to_be_bytes()
    };
    (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))
}

pub(crate) fn divide(st: &mut u16, op: Op, src: u16, high: u16, low: u16) -> Option<(u16, u16)> {
    let dividend = (u32::from(high) << 16) | u32::from(low);
    *st |= OV;
    let pair = if op == Op::Divs {
        let numerator = i32::from_ne_bytes(dividend.to_ne_bytes());
        let divisor = i32::from(signed(src));
        let quotient = i16::try_from(numerator.checked_div(divisor)?).ok()?;
        let remainder = i16::try_from(numerator % divisor).ok()?;
        let result = u16::from_ne_bytes(quotient.to_ne_bytes());
        compare(st, result, 0, Width::Word);
        (result, u16::from_ne_bytes(remainder.to_ne_bytes()))
    } else {
        let divisor = u32::from(src);
        let quotient = u16::try_from(dividend.checked_div(divisor)?).ok()?;
        (quotient, u16::try_from(dividend % divisor).ok()?)
    };
    *st &= !OV;
    Some(pair)
}

pub(crate) fn jump(word: u16, st: u16) -> bool {
    match word >> 8 {
        0x10 => true,
        0x11 => st & (AGT | EQ) == 0,
        0x12 => st & LGT == 0 || st & EQ != 0,
        0x13 => st & EQ != 0,
        0x14 => st & (LGT | EQ) != 0,
        0x15 => st & AGT != 0,
        0x16 => st & EQ == 0,
        0x17 => st & CARRY == 0,
        0x18 => st & CARRY != 0,
        0x19 => st & OV == 0,
        0x1a => st & (LGT | EQ) == 0,
        0x1b => st & (LGT | EQ) == LGT,
        0x1c => st & PARITY != 0,
        _ => unreachable!(),
    }
}

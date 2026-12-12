// SPDX-License-Identifier: MPL-2.0
// The MC68000 integer and CCR equations in spec §5.2.1 and §5.3.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use crate::Size;

pub(crate) const X: u16 = 0x10;
pub(crate) const N: u16 = 8;
pub(crate) const Z: u16 = 4;
pub(crate) const V: u16 = 2;
pub(crate) const C: u16 = 1;

impl Size {
    pub(crate) const fn mask(self) -> u32 {
        match self {
            Self::Byte => 0xff,
            Self::Word => 0xffff,
            Self::Long | Self::Unsized => u32::MAX,
        }
    }

    pub(crate) const fn sign(self) -> u32 {
        (self.mask() >> 1) + 1
    }

    pub(crate) const fn bytes(self) -> u32 {
        match self {
            Self::Byte => 1,
            Self::Word => 2,
            Self::Long | Self::Unsized => 4,
        }
    }
}

pub(crate) const fn sign_byte(value: u16) -> u32 {
    value as i8 as i32 as u32
}
pub(crate) const fn sign_word(value: u16) -> u32 {
    value as i16 as i32 as u32
}

fn flag(bit: u16, set: bool) -> u16 {
    if set { bit } else { 0 }
}

pub(crate) fn nz(value: u32, size: Size) -> u16 {
    flag(N, value & size.sign() != 0) | flag(Z, value & size.mask() == 0)
}

pub(crate) fn logic(sr: u16, value: u32, size: Size) -> u16 {
    (sr & !0xf) | nz(value, size)
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum Op {
    Add,
    Sub,
    Compare,
    And,
    Or,
    Xor,
    Neg,
    Negx,
    Not,
    Clr,
    Tst,
    Addx,
    Subx,
    Abcd,
    Sbcd,
}

pub(crate) fn binary(op: Op, size: Size, sr: u16, dst: u32, src: u32) -> (u32, u16) {
    let src = src & size.mask();
    let dst = dst & size.mask();
    let extend = op.is_addx_or_subx_or_negx();
    let carry_in = u32::from(extend && sr & X != 0);
    let (src, dst) = match op {
        Op::Neg | Op::Negx => (dst, 0),
        Op::Add
        | Op::Sub
        | Op::Compare
        | Op::And
        | Op::Or
        | Op::Xor
        | Op::Not
        | Op::Clr
        | Op::Tst
        | Op::Addx
        | Op::Subx
        | Op::Abcd
        | Op::Sbcd => (src, dst),
    };
    let value = match op {
        Op::Add | Op::Addx => dst.wrapping_add(src).wrapping_add(carry_in),
        Op::Sub | Op::Subx | Op::Compare | Op::Neg | Op::Negx => {
            dst.wrapping_sub(src).wrapping_sub(carry_in)
        }
        Op::And => return (dst & src, logic(sr, dst & src, size)),
        Op::Or => return (dst | src, logic(sr, dst | src, size)),
        Op::Xor => return (dst ^ src, logic(sr, dst ^ src, size)),
        Op::Not => return (!dst & size.mask(), logic(sr, !dst, size)),
        Op::Clr => return (0, logic(sr, 0, size)),
        Op::Tst => return (dst, logic(sr, dst, size)),
        Op::Abcd | Op::Sbcd => return bcd(op.is_abcd(), sr, dst, src),
    } & size.mask();
    let subtract = !op.is_add_or_addx();
    let carry = if subtract {
        u64::from(dst) < u64::from(src) + u64::from(carry_in)
    } else {
        u64::from(dst) + u64::from(src) + u64::from(carry_in) > u64::from(size.mask())
    };
    let signs = (dst ^ src) & size.sign() != 0;
    let overflow = signs == subtract && (dst ^ value) & size.sign() != 0;
    let mut flags = logic(sr, value, size) | flag(C, carry) | flag(V, overflow);
    if extend && sr & Z == 0 {
        flags &= !Z;
    }
    if !op.is_compare() {
        flags = (flags & !X) | flag(X, carry);
    }
    (value, flags)
}

fn bcd(add: bool, sr: u16, dst: u32, src: u32) -> (u32, u16) {
    let x = u32::from(sr & X != 0);
    let (result, carry, overflow) = if add {
        let raw = dst + src + x;
        let bin = raw & 0xff;
        let low = (dst ^ src ^ raw) & 0x10 != 0 || bin & 15 > 9;
        let temp = bin + if low { 6 } else { 0 };
        let high = raw & 0x100 != 0 || temp & 0xf0 > 0x90 || temp & 0x100 != 0;
        let result = temp + if high { 0x60 } else { 0 };
        (result, high, !bin & result & 0x80 != 0)
    } else {
        let raw = dst.wrapping_sub(src + x);
        let bin = raw & 0xff;
        let low = (dst ^ src ^ raw) & 0x10 != 0;
        let high = raw & 0x100 != 0;
        let result = bin
            .wrapping_sub(if low { 6 } else { 0 })
            .wrapping_sub(if high { 0x60 } else { 0 });
        (
            result,
            high || result & 0x100 != 0,
            bin & !result & 0x80 != 0,
        )
    };
    let result = result & 0xff;
    (
        result,
        (sr & !0x1f)
            | flag(X | C, carry)
            | flag(V, overflow)
            | flag(N, result & 0x80 != 0)
            | flag(Z, result == 0 && sr & Z != 0),
    )
}

pub(crate) fn condition(sr: u16, cc: u16) -> bool {
    let n = sr & N != 0;
    let z = sr & Z != 0;
    let v = sr & V != 0;
    let c = sr & C != 0;
    let yes = match (cc >> 1) & 7 {
        0 => true,
        1 => !c && !z,
        2 => !c,
        3 => !z,
        4 => !v,
        5 => !n,
        6 => n == v,
        _ => n == v && !z,
    };
    yes ^ (cc & 1 != 0)
}

/// Operation is the encoded AS, LS, ROX or RO group (0 through 3).
pub(crate) fn shift(size: Size, sr: u16, value: u32, count: u8, op: u16, left: bool) -> (u32, u16) {
    let mut value = value & size.mask();
    let mut x = sr & X != 0;
    let mut carry = op == 2 && x;
    let mut overflow = false;
    for _ in 0..count {
        let was_negative = value & size.sign() != 0;
        carry = if left { was_negative } else { value & 1 != 0 };
        let fill = match op {
            0 => !left && was_negative,
            1 => false,
            2 => x,
            _ => carry,
        };
        value = if left {
            ((value << 1) | u32::from(fill)) & size.mask()
        } else {
            (value >> 1) | if fill { size.sign() } else { 0 }
        };
        overflow |= op == 0 && left && was_negative != (value & size.sign() != 0);
        if op != 3 {
            x = carry;
        }
    }
    (
        value,
        (sr & !0x1f) | nz(value, size) | flag(X, x) | flag(C, carry) | flag(V, overflow),
    )
}

pub(crate) fn divide(sr: u16, dividend: u32, divisor: u16, signed: bool) -> (Option<u32>, u16, u8) {
    if divisor == 0 {
        let flag_operand = if signed { 0 } else { dividend >> 16 };
        return (None, logic(sr, flag_operand, Size::Word), 0);
    }
    let dividend_negative = signed && (dividend as i32) < 0;
    let divisor_negative = signed && (divisor as i16) < 0;
    let a = if signed {
        (dividend as i32).unsigned_abs()
    } else {
        dividend
    };
    let b = u32::from(if signed {
        (divisor as i16).unsigned_abs()
    } else {
        divisor
    });
    let overflow_flags = (sr & !0xf) | N | V;
    if a >> 16 >= b {
        let clocks = if signed {
            16 + 2 * u8::from(dividend_negative)
        } else {
            10
        };
        return (None, overflow_flags, (clocks - 4) / 2);
    }

    let magnitude = a / b;
    let clocks = if signed {
        let base = match (dividend_negative, divisor_negative) {
            (false, false) => 120,
            (false, true) => 122,
            (true, true) => 124,
            (true, false) => 126,
        };
        base + 2 * (15 - (magnitude >> 1).count_ones() as u8)
    } else {
        let mut clocks = 76;
        let mut partial = a;
        let threshold = b << 16;
        for _ in 0..15 {
            let top = partial & 0x8000_0000 != 0;
            partial <<= 1;
            if top || partial >= threshold {
                partial = partial.wrapping_sub(threshold);
                clocks += if top { 0 } else { 2 };
            } else {
                clocks += 4;
            }
        }
        clocks
    };
    let idles = (clocks - 4) / 2;
    let negative = dividend_negative ^ divisor_negative;
    if signed && magnitude > 32767 + u32::from(negative) {
        return (None, overflow_flags, idles);
    }
    let q = if negative {
        magnitude.wrapping_neg()
    } else {
        magnitude
    } & 0xffff;
    let r = a % b;
    let r = if dividend_negative {
        r.wrapping_neg()
    } else {
        r
    };
    (Some(r << 16 | q), logic(sr, q, Size::Word), idles)
}

impl Op {
    pub(crate) const fn is_abcd(self) -> bool {
        match self {
            Op::Abcd => true,
            Op::Add
            | Op::Sub
            | Op::Compare
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Neg
            | Op::Negx
            | Op::Not
            | Op::Clr
            | Op::Tst
            | Op::Addx
            | Op::Subx
            | Op::Sbcd => false,
        }
    }

    pub(crate) const fn is_compare(self) -> bool {
        match self {
            Op::Compare => true,
            Op::Add
            | Op::Sub
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Neg
            | Op::Negx
            | Op::Not
            | Op::Clr
            | Op::Tst
            | Op::Addx
            | Op::Subx
            | Op::Abcd
            | Op::Sbcd => false,
        }
    }

    pub(crate) const fn is_addx_or_subx_or_negx(self) -> bool {
        match self {
            Op::Addx | Op::Subx | Op::Negx => true,
            Op::Add
            | Op::Sub
            | Op::Compare
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Neg
            | Op::Not
            | Op::Clr
            | Op::Tst
            | Op::Abcd
            | Op::Sbcd => false,
        }
    }

    pub(crate) const fn is_add_or_addx(self) -> bool {
        match self {
            Op::Add | Op::Addx => true,
            Op::Sub
            | Op::Compare
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Neg
            | Op::Negx
            | Op::Not
            | Op::Clr
            | Op::Tst
            | Op::Subx
            | Op::Abcd
            | Op::Sbcd => false,
        }
    }

    pub(crate) const fn is_compare_or_tst(self) -> bool {
        match self {
            Op::Compare | Op::Tst => true,
            Op::Add
            | Op::Sub
            | Op::And
            | Op::Or
            | Op::Xor
            | Op::Neg
            | Op::Negx
            | Op::Not
            | Op::Clr
            | Op::Addx
            | Op::Subx
            | Op::Abcd
            | Op::Sbcd => false,
        }
    }
}

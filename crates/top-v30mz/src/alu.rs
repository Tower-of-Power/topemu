// SPDX-License-Identifier: MPL-2.0
//! Flag arithmetic. Operands of byte operations arrive already limited to
//! eight bits.
//!
//! The results the manuals leave undefined are measured per chip by \[6] and
//! not yet tabulated here (U-4372). Until then this module follows the
//! documented 80186 results and leaves an undefined flag unchanged, except
//! where a comment says otherwise.

use crate::regs::{AF, CF, OF, PF, Registers, SF, ZF};

pub(crate) const fn mask(wide: bool) -> u32 {
    if wide { 0xffff } else { 0xff }
}

pub(crate) const fn sign(wide: bool) -> u32 {
    if wide { 0x8000 } else { 0x80 }
}

/// Sign, zero and parity from a result.
pub(crate) fn set_szp(r: &mut Registers, value: u32, wide: bool) {
    let value = value & mask(wide);
    r.set_flag(ZF, value == 0);
    r.set_flag(SF, value & sign(wide) != 0);
    r.set_flag(PF, (value & 0xff).count_ones() % 2 == 0);
}

pub(crate) fn add(r: &mut Registers, a: u16, b: u16, carry: bool, wide: bool) -> u16 {
    let (a, b) = (u32::from(a), u32::from(b));
    let sum = a + b + u32::from(carry);
    r.set_flag(CF, sum > mask(wide));
    r.set_flag(AF, (a ^ b ^ sum) & 0x10 != 0);
    r.set_flag(OF, (a ^ sum) & (b ^ sum) & sign(wide) != 0);
    set_szp(r, sum, wide);
    (sum & mask(wide)) as u16
}

pub(crate) fn sub(r: &mut Registers, a: u16, b: u16, borrow: bool, wide: bool) -> u16 {
    let (a, b) = (u32::from(a), u32::from(b));
    let take = b + u32::from(borrow);
    let diff = a.wrapping_sub(take);
    r.set_flag(CF, take > a);
    r.set_flag(AF, (a ^ b ^ diff) & 0x10 != 0);
    r.set_flag(OF, (a ^ b) & (a ^ diff) & sign(wide) != 0);
    set_szp(r, diff, wide);
    (diff & mask(wide)) as u16
}

/// Result flags of `AND`, `OR`, `XOR` and `TEST`: carry and overflow clear.
/// The auxiliary carry is undefined in the manuals; it is cleared here
/// (U-4372).
pub(crate) fn logic(r: &mut Registers, value: u16, wide: bool) -> u16 {
    r.set_flag(CF | OF | AF, false);
    set_szp(r, u32::from(value), wide);
    value
}

/// The eight operations selected by bits 5..3 of opcodes `0x00-0x3F` and by
/// the register field of group `0x80-0x83`: `ADD OR ADC SBB AND SUB XOR CMP`.
/// Returns the result and whether it is stored.
pub(crate) fn binary(r: &mut Registers, op: u8, a: u16, b: u16, wide: bool) -> (u16, bool) {
    match op & 7 {
        0 => (add(r, a, b, false, wide), true),
        1 => (logic(r, a | b, wide), true),
        2 => {
            let carry = r.flag(CF);
            (add(r, a, b, carry, wide), true)
        }
        3 => {
            let borrow = r.flag(CF);
            (sub(r, a, b, borrow, wide), true)
        }
        4 => (logic(r, a & b, wide), true),
        5 => (sub(r, a, b, false, wide), true),
        6 => (logic(r, a ^ b, wide), true),
        _ => (sub(r, a, b, false, wide), false),
    }
}

/// `INC` and `DEC`: as `ADD` / `SUB` of one, with the carry flag kept.
pub(crate) fn step(r: &mut Registers, value: u16, down: bool, wide: bool) -> u16 {
    let carry = r.flag(CF);
    let result = if down {
        sub(r, value, 1, false, wide)
    } else {
        add(r, value, 1, false, wide)
    };
    r.set_flag(CF, carry);
    result
}

/// The shift and rotate group selected by the register field of opcodes
/// `0xC0`, `0xC1` and `0xD0-0xD3`: `ROL ROR RCL RCR SHL SHR SHL SAR`.
///
/// `count` is the count after the processor's masking. A count of zero
/// changes nothing. The overflow flag is defined by the manuals for a count
/// of one only; for larger counts the same rule is applied to the final
/// result (U-4372). The auxiliary carry is left unchanged.
pub(crate) fn shift(r: &mut Registers, op: u8, value: u16, count: u8, wide: bool) -> u16 {
    if count == 0 {
        return value;
    }
    let (mask, sign) = (mask(wide), sign(wide));
    let op = op & 7;
    let mut v = u32::from(value);
    let mut carry = r.flag(CF);
    for _ in 0..count {
        match op {
            0 => {
                carry = v & sign != 0;
                v = ((v << 1) | u32::from(carry)) & mask;
            }
            1 => {
                carry = v & 1 != 0;
                v = (v >> 1) | if carry { sign } else { 0 };
            }
            2 => {
                let out = v & sign != 0;
                v = ((v << 1) | u32::from(carry)) & mask;
                carry = out;
            }
            3 => {
                let out = v & 1 != 0;
                v = (v >> 1) | if carry { sign } else { 0 };
                carry = out;
            }
            4 | 6 => {
                carry = v & sign != 0;
                v = (v << 1) & mask;
            }
            5 => {
                carry = v & 1 != 0;
                v >>= 1;
            }
            _ => {
                carry = v & 1 != 0;
                v = (v >> 1) | (v & sign);
            }
        }
    }
    r.set_flag(CF, carry);
    let overflow = match op {
        0 | 2 | 4 | 6 => (v & sign != 0) != carry,
        7 => false,
        _ => (v ^ (v << 1)) & sign != 0,
    };
    r.set_flag(OF, overflow);
    if op >= 4 {
        set_szp(r, v, wide);
    }
    v as u16
}

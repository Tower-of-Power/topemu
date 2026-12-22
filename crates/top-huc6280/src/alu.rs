// SPDX-License-Identifier: MPL-2.0
use crate::tables::Operation;

pub(crate) const C: u8 = 0x01;
pub(crate) const Z: u8 = 0x02;
pub(crate) const I: u8 = 0x04;
pub(crate) const D: u8 = 0x08;
pub(crate) const B: u8 = 0x10;
pub(crate) const T: u8 = 0x20;
pub(crate) const V: u8 = 0x40;
pub(crate) const N: u8 = 0x80;

pub(crate) fn flag(p: u8, mask: u8, set: bool) -> u8 {
    if set { p | mask } else { p & !mask }
}

pub(crate) fn nz(p: u8, result: u8) -> u8 {
    flag((p & !N) | (result & N), Z, result == 0)
}

pub(crate) fn bit_test(p: u8, value: u8, zero: bool) -> u8 {
    flag((p & !(N | V)) | (value & (N | V)), Z, zero)
}

pub(crate) fn compare(p: u8, reg: u8, value: u8) -> u8 {
    nz(flag(p, C, reg >= value), reg.wrapping_sub(value))
}

pub(crate) fn accumulator(op: Operation, p: u8, a: u8, b: u8) -> (u8, u8) {
    use Operation::{Adc, And, Eor, Ora, Sbc};
    let (result, status) = match op {
        Adc | Sbc => arithmetic(p, a, b, op == Sbc),
        And => (a & b, p),
        Eor => (a ^ b, p),
        Ora => (a | b, p),
        _ => unreachable!("not an accumulator operation"),
    };
    (result, nz(status, result))
}

fn arithmetic(p: u8, a: u8, b: u8, subtract: bool) -> (u8, u8) {
    let c = i16::from(p & C);
    let addend = if subtract {
        -i16::from(b) - (1 - c)
    } else {
        i16::from(b) + c
    };
    let sum = i16::from(a) + addend;
    if p & D == 0 {
        let signed_a = i16::from(i8::from_ne_bytes([a]));
        let signed_b = i16::from(i8::from_ne_bytes([b]));
        let signed_sum = signed_a
            + if subtract {
                -signed_b - (1 - c)
            } else {
                signed_b + c
            };
        let carry = if subtract { sum >= 0 } else { sum > 255 };
        let overflow = !(-128..=127).contains(&signed_sum);
        return (sum.to_le_bytes()[0], flag(flag(p, C, carry), V, overflow));
    }
    let low_a = i16::from(a & 15);
    let low_b = i16::from(b & 15);
    let high_a = i16::from(a >> 4);
    let high_b = i16::from(b >> 4);
    let (low, high, carry) = if subtract {
        let low = low_a - low_b - (1 - c);
        let high = high_a - high_b - i16::from(low < 0);
        (
            low - 6 * i16::from(low < 0),
            high - 6 * i16::from(high < 0),
            high >= 0,
        )
    } else {
        let low = low_a + low_b + c;
        let high = high_a + high_b + i16::from(low >= 10);
        (
            low + 6 * i16::from(low >= 10),
            high + 6 * i16::from(high >= 10),
            high >= 10,
        )
    };
    let result = (high.to_le_bytes()[0] << 4) | (low.to_le_bytes()[0] & 15);
    (result, flag(p, C, carry))
}

pub(crate) fn modify(op: Operation, p: u8, a: u8, byte: u8, bit: u8) -> (u8, u8) {
    use Operation::{Asl, Dec, Inc, Lsr, Rmb, Rol, Ror, Smb, Trb, Tsb};
    let (result, status) = match op {
        Asl | Rol => {
            let input = if op == Rol { p & C } else { 0 };
            ((byte << 1) | input, flag(p, C, byte & 0x80 != 0))
        }
        Lsr | Ror => {
            let input = if op == Ror { (p & C) << 7 } else { 0 };
            ((byte >> 1) | input, flag(p, C, byte & 1 != 0))
        }
        Inc => (byte.wrapping_add(1), p),
        Dec => (byte.wrapping_sub(1), p),
        Rmb => return (byte & !(1 << bit), p),
        Smb => return (byte | (1 << bit), p),
        Trb | Tsb => {
            let result = if op == Trb { byte & !a } else { byte | a };
            return (result, bit_test(p, byte, byte & a == 0));
        }
        _ => unreachable!("not a modify operation"),
    };
    (result, nz(status, result))
}

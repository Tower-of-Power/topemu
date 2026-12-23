// SPDX-License-Identifier: MPL-2.0
//! Arithmetic unit and status computation (crate header §4).

/// W bit 0: set when bit 7 of the result is 0.
pub const SIGN: u8 = 0x01;
/// W bit 1: carry out of bit 7.
pub const CARRY: u8 = 0x02;
/// W bit 2: the result is zero.
pub const ZERO: u8 = 0x04;
/// W bit 3: carry into bit 7 differs from carry out of bit 7.
pub const OVERFLOW: u8 = 0x08;
/// W bit 4: interrupt control bit; set means requests are acknowledged.
pub const ICB: u8 = 0x10;
/// The four arithmetic status bits.
pub const ARITHMETIC: u8 = SIGN | CARRY | ZERO | OVERFLOW;

/// A result with the four status bits it produces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Outcome {
    pub value: u8,
    pub status: u8,
}

fn status(value: u8, carry: bool, overflow: bool) -> u8 {
    let mut bits = 0;
    if value & 0x80 == 0 {
        bits |= SIGN;
    }
    if carry {
        bits |= CARRY;
    }
    if value == 0 {
        bits |= ZERO;
    }
    if overflow {
        bits |= OVERFLOW;
    }
    bits
}

/// Binary addition with all four status bits (§4.1).
pub(crate) fn add(left: u8, right: u8, carry_in: bool) -> Outcome {
    let (partial, first) = left.overflowing_add(right);
    let (value, second) = partial.overflowing_add(u8::from(carry_in));
    let overflow = (left ^ value) & (right ^ value) & 0x80 != 0;
    Outcome {
        value,
        status: status(value, first || second, overflow),
    }
}

/// Logic results clear carry and overflow (§4.2).
pub(crate) fn logic(value: u8) -> Outcome {
    Outcome {
        value,
        status: status(value, false, false),
    }
}

/// `CI` and `CM`: operand minus accumulator as operand + !A + 1 (§4.3).
/// Only the status is kept by the caller.
pub(crate) fn compare(accumulator: u8, operand: u8) -> Outcome {
    add(operand, !accumulator, true)
}

/// `ASD` and `AMD` (§4.4). The status bits come from the binary sum. Each
/// nibble that produced no carry then gets ten added, without a carry between
/// the nibbles. What the sign and overflow bits mean after the correction is
/// U-4061; this follows the binary sum for all four.
pub(crate) fn add_decimal(left: u8, right: u8) -> Outcome {
    let binary = add(left, right, false);
    let low_carry = (left & 0x0f) + (right & 0x0f) > 0x0f;
    let high_carry = binary.status & CARRY != 0;
    let mut low = binary.value & 0x0f;
    let mut high = binary.value & 0xf0;
    if !low_carry {
        low = low.wrapping_add(0x0a) & 0x0f;
    }
    if !high_carry {
        high = high.wrapping_add(0xa0);
    }
    Outcome {
        value: high | low,
        status: binary.status,
    }
}

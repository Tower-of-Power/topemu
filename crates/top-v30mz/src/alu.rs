// SPDX-License-Identifier: MPL-2.0
//! Flag arithmetic on the register file: `top-x86` at this core's two operand
//! widths. Operands of byte operations arrive already limited to eight bits.
//!
//! The results the manuals leave undefined are those of \[6] and \[9],
//! `test-measured` (U-4372). Where they differ from the fixed rules of
//! `top-x86` they are corrected here.

use top_x86::{Flagged, Width};

use crate::regs::{AF, CF, OF, Registers};

const fn width(wide: bool) -> Width {
    if wide { Width::Word } else { Width::Byte }
}

pub(crate) const fn mask(wide: bool) -> u32 {
    width(wide).mask()
}

/// Store the flags of a result and return its value.
fn commit(r: &mut Registers, result: Flagged) -> u16 {
    r.flags = result.flags as u16;
    result.value as u16
}

/// Sign, zero and parity from a result.
pub(crate) fn set_szp(r: &mut Registers, value: u32, wide: bool) {
    r.flags = top_x86::szp(u32::from(r.flags), value, width(wide)) as u16;
}

pub(crate) fn add(r: &mut Registers, a: u16, b: u16, carry: bool, wide: bool) -> u16 {
    let flags = u32::from(r.flags);
    let result = top_x86::add(flags, u32::from(a), u32::from(b), carry, width(wide));
    commit(r, result)
}

pub(crate) fn sub(r: &mut Registers, a: u16, b: u16, borrow: bool, wide: bool) -> u16 {
    let flags = u32::from(r.flags);
    let result = top_x86::sub(flags, u32::from(a), u32::from(b), borrow, width(wide));
    commit(r, result)
}

/// Result flags of `AND`, `OR`, `XOR` and `TEST`.
pub(crate) fn logic(r: &mut Registers, value: u16, wide: bool) -> u16 {
    let result = top_x86::logic(u32::from(r.flags), u32::from(value), width(wide));
    commit(r, result)
}

/// The eight operations of the arithmetic group. Returns the result and
/// whether it is stored.
pub(crate) fn binary(r: &mut Registers, op: u8, a: u16, b: u16, wide: bool) -> (u16, bool) {
    let flags = u32::from(r.flags);
    let (result, store) = top_x86::binary(flags, op, u32::from(a), u32::from(b), width(wide));
    (commit(r, result), store)
}

/// `INC` and `DEC`.
pub(crate) fn step(r: &mut Registers, value: u16, down: bool, wide: bool) -> u16 {
    let result = top_x86::step(u32::from(r.flags), u32::from(value), down, width(wide));
    commit(r, result)
}

/// The shift and rotate group. `count` is the count after the processor's
/// masking. Beyond the manuals, this core \[9]
///
/// - answers zero for the undefined operation 6 and keeps the flags,
/// - computes the overflow flag for a count of zero too, and with it the
///   sign, zero and parity flags of a shift,
/// - clears the auxiliary carry in a shift.
pub(crate) fn shift(r: &mut Registers, op: u8, value: u16, count: u8, wide: bool) -> u16 {
    let op = op & 7;
    if op == 6 {
        return 0;
    }
    let flags = u32::from(r.flags);
    let result = top_x86::shift(flags, op, u32::from(value), count, width(wide));
    let value = commit(r, result);
    if count == 0 {
        let sign = width(wide).sign();
        let bits = result.value;
        let overflow = match op {
            0 | 2 | 4 => (bits & sign != 0) != r.flag(CF),
            _ => (bits ^ (bits << 1)) & sign != 0,
        };
        r.set_flag(OF, overflow);
    }
    if op >= 4 {
        set_szp(r, result.value, wide);
        r.set_flag(AF, false);
    }
    value
}

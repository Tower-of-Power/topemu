// SPDX-License-Identifier: MPL-2.0
//! Flag arithmetic at the three operand widths \[1].

use crate::{AF, CF, OF, PF, SF, Width, ZF};

/// A result and the whole flags word after it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Flagged {
    pub value: u32,
    pub flags: u32,
}

const fn with(flags: u32, bit: u32, on: bool) -> u32 {
    if on { flags | bit } else { flags & !bit }
}

/// Sign, zero and parity from a result. Parity looks at the low byte only,
/// at every width.
#[inline]
#[must_use]
pub const fn szp(flags: u32, value: u32, width: Width) -> u32 {
    let value = value & width.mask();
    let flags = with(flags, ZF, value == 0);
    let flags = with(flags, SF, value & width.sign() != 0);
    with(flags, PF, (value & 0xff).count_ones() % 2 == 0)
}

/// `a + b + carry`.
#[inline]
#[must_use]
pub const fn add(flags: u32, a: u32, b: u32, carry: bool, width: Width) -> Flagged {
    let (a, b) = (a & width.mask(), b & width.mask());
    let value = a.wrapping_add(b).wrapping_add(carry as u32) & width.mask();
    // Carry out of the top bit, from the bits alone: a compare would lose
    // the 33rd bit of a 32-bit sum.
    let out = (a & b) | ((a | b) & !value);
    let flags = with(flags, CF, out & width.sign() != 0);
    let flags = with(flags, AF, (a ^ b ^ value) & 0x10 != 0);
    let flags = with(flags, OF, (a ^ value) & (b ^ value) & width.sign() != 0);
    Flagged {
        value,
        flags: szp(flags, value, width),
    }
}

/// `a - b - borrow`. `CMP`, `NEG` (`0 - x`), `SCAS` and `CMPS` use it too.
#[inline]
#[must_use]
pub const fn sub(flags: u32, a: u32, b: u32, borrow: bool, width: Width) -> Flagged {
    let (a, b) = (a & width.mask(), b & width.mask());
    let value = a.wrapping_sub(b).wrapping_sub(borrow as u32) & width.mask();
    // Borrow of the top bit, from the bits alone: `b + borrow` can wrap to
    // zero at 32 bits, so a compare would miss it.
    let out = (!a & b) | ((!a | b) & value);
    let flags = with(flags, CF, out & width.sign() != 0);
    let flags = with(flags, AF, (a ^ b ^ value) & 0x10 != 0);
    let flags = with(flags, OF, (a ^ b) & (a ^ value) & width.sign() != 0);
    Flagged {
        value,
        flags: szp(flags, value, width),
    }
}

/// Result flags of `AND`, `OR`, `XOR` and `TEST`: carry and overflow clear.
/// The auxiliary carry is undefined in the manuals; it is cleared here.
#[inline]
#[must_use]
pub const fn logic(flags: u32, value: u32, width: Width) -> Flagged {
    Flagged {
        value: value & width.mask(),
        flags: szp(flags & !(CF | OF | AF), value, width),
    }
}

/// The eight operations selected by bits 5..3 of opcodes `0x00-0x3F` and by
/// the register field of group `0x80-0x83`: `ADD OR ADC SBB AND SUB XOR CMP`,
/// from the low three bits of `op`. The second result says whether the value
/// is stored: false for `CMP` only.
#[inline]
#[must_use]
pub const fn binary(flags: u32, op: u8, a: u32, b: u32, width: Width) -> (Flagged, bool) {
    let carry = flags & CF != 0;
    match op & 7 {
        0 => (add(flags, a, b, false, width), true),
        1 => (logic(flags, a | b, width), true),
        2 => (add(flags, a, b, carry, width), true),
        3 => (sub(flags, a, b, carry, width), true),
        4 => (logic(flags, a & b, width), true),
        5 => (sub(flags, a, b, false, width), true),
        6 => (logic(flags, a ^ b, width), true),
        _ => (sub(flags, a, b, false, width), false),
    }
}

/// `INC` and `DEC`: as `ADD` / `SUB` of one, with the carry flag kept.
#[inline]
#[must_use]
pub const fn step(flags: u32, value: u32, down: bool, width: Width) -> Flagged {
    let result = if down {
        sub(flags, value, 1, false, width)
    } else {
        add(flags, value, 1, false, width)
    };
    Flagged {
        value: result.value,
        flags: (result.flags & !CF) | (flags & CF),
    }
}

/// The shift and rotate group selected by the register field of opcodes
/// `0xC0`, `0xC1` and `0xD0-0xD3`: `ROL ROR RCL RCR SHL SHR SHL SAR`, from
/// the low three bits of `op`. The manuals leave encoding 6 out; it is taken
/// as a second `SHL`.
///
/// `count` is the count after the processor's own masking and may exceed the
/// width. A count of zero changes neither value nor flags. Rotates change
/// carry and overflow only. The manuals define overflow for a count of one;
/// for larger counts the same rule is applied to the last single step. The
/// auxiliary carry, undefined after a shift, is left unchanged.
#[inline]
#[must_use]
pub const fn shift(flags: u32, op: u8, value: u32, count: u8, width: Width) -> Flagged {
    let (mask, sign) = (width.mask(), width.sign());
    let mut v = value & mask;
    if count == 0 {
        return Flagged { value: v, flags };
    }
    let op = op & 7;
    let mut carry = flags & CF != 0;
    let mut left = count;
    while left != 0 {
        left -= 1;
        let out = match op {
            0 | 2 | 4 | 6 => v & sign != 0,
            _ => v & 1 != 0,
        };
        v = match op {
            0 => ((v << 1) | out as u32) & mask,
            1 => (v >> 1) | if out { sign } else { 0 },
            2 => ((v << 1) | carry as u32) & mask,
            3 => (v >> 1) | if carry { sign } else { 0 },
            4 | 6 => (v << 1) & mask,
            5 => v >> 1,
            _ => (v >> 1) | (v & sign),
        };
        carry = out;
    }
    let overflow = match op {
        0 | 2 | 4 | 6 => (v & sign != 0) != carry,
        7 => false,
        // The two top bits of the result. After `SHR` the first is zero and
        // the second is the top bit before the last step.
        _ => (v ^ (v << 1)) & sign != 0,
    };
    let flags = with(flags, CF, carry);
    let flags = with(flags, OF, overflow);
    Flagged {
        value: v,
        flags: if op >= 4 { szp(flags, v, width) } else { flags },
    }
}

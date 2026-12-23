// SPDX-License-Identifier: MPL-2.0
//! Arithmetic that sets flags (crate notes 1 and 2).

/// Result of an 8-bit addition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Sum {
    pub value: u8,
    /// Carry out of bit 7.
    pub carry: bool,
    /// Carry out of bit 3.
    pub aux: bool,
}

/// `ADD` and `ADDC`: one sum of both operands and the carry in.
///
/// The manual describes `ADDC` as two steps (add the carry, then the
/// operand) without saying how AC is formed across them; the single sum
/// is the natural reading (crate reference \[1] ch. 4, inferred).
pub(crate) fn add(a: u8, b: u8, carry_in: bool) -> Sum {
    let c = u8::from(carry_in);
    let aux = (a & 0x0f) + (b & 0x0f) + c > 0x0f;
    let (partial, first) = a.overflowing_add(b);
    let (value, second) = partial.overflowing_add(c);
    Sum {
        value,
        carry: first || second,
        aux,
    }
}

/// `DA A`: returns the adjusted accumulator and the new carry. AC is not
/// changed by the instruction (crate note 2, U-4200).
pub(crate) fn decimal_adjust(a: u8, carry: bool, aux: bool) -> (u8, bool) {
    let mut value = a;
    let mut carry_out = carry;
    if value & 0x0f > 9 || aux {
        let (adjusted, overflow) = value.overflowing_add(0x06);
        value = adjusted;
        carry_out |= overflow;
    }
    if value >> 4 > 9 || carry_out {
        value = value.wrapping_add(0x60);
        carry_out = true;
    }
    (value, carry_out)
}

// SPDX-License-Identifier: MPL-2.0
//! The four compares, the merge and the three clips (`hardware-verified`
//! \[2], `op_vector_arithmetic.rs`).
//!
//! A compare tests each element of `vs` against the selected element of
//! `vt` as signed 16-bit values, writes the outcome to the compare bit of
//! `vcc`, and stores `vs` where the outcome is true and `vt` where it is
//! false. The carry and not-equal flags left by a previous `VADDC` or
//! `VSUBC` take part, which is what lets two compares in a row order
//! 32-bit values:
//!
//! | operation | true when                                                  |
//! |-----------|------------------------------------------------------------|
//! | `VLT`     | less, or equal with both the not-equal and carry flags set |
//! | `VEQ`     | equal and the not-equal flag clear                         |
//! | `VNE`     | not equal, or the not-equal flag set                       |
//! | `VGE`     | greater, or equal unless both flags are set                |
//!
//! Every compare then clears `vco` and the clip half of `vcc`. `VMRG` picks
//! by the compare bits already in `vcc`, leaves them alone and clears `vco`.
//!
//! The clips limit `vs` to the range from `-vt` to `vt`. The compare bit
//! records "at or below the lower bound", the clip bit "at or above the
//! upper bound":
//!
//! - `VCH` tests the signed high halves. When the operands differ in sign
//!   only the lower bound can be crossed and the carry flag records that
//!   case; otherwise only the upper one. The not-equal flag says that the
//!   high halves did not decide, and `vce` that they missed the lower bound
//!   by exactly one, so a borrow from the low halves still matters.
//! - `VCL` finishes a 32-bit clip with the unsigned low halves. It renews
//!   only the bit `VCH` left open, and only when not-equal is clear, then
//!   clears `vco` and `vce`.
//! - `VCR` is a one-step 16-bit clip whose lower bound is the ones'
//!   complement of `vt`. It clears `vco` and `vce`.
//!
//! Flag layout: bit `n` of `vcc` is the compare bit of element `n` and bit
//! `8 + n` its clip bit; `vco` as in module `compute`; bit `n` of `vce`
//! belongs to element `n`.

use crate::{Vector, VectorUnit};

/// The flags of one element.
#[derive(Clone, Copy, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the hardware keeps five independent flag bits per element"
)]
struct Flags {
    carry: bool,
    not_equal: bool,
    compare: bool,
    clip: bool,
    extension: bool,
}

/// Runs `function` on every element with its flags, and stores the new
/// flags and the result (also in the low slice of the accumulator).
fn each(
    unit: &mut VectorUnit,
    left: Vector,
    right: Vector,
    function: impl Fn(u16, u16, Flags) -> (u16, Flags),
) -> Vector {
    let (vco, vcc, vce) = (unit.vco, unit.vcc, unit.vce);
    (unit.vco, unit.vcc, unit.vce) = (0, 0, 0);
    let out = core::array::from_fn(|index| {
        let old = Flags {
            carry: vco & (1 << index) != 0,
            not_equal: vco & (0x100 << index) != 0,
            compare: vcc & (1 << index) != 0,
            clip: vcc & (0x100 << index) != 0,
            extension: vce & (1 << index) != 0,
        };
        let (value, new) = function(left[index], right[index], old);
        unit.vco |= u16::from(new.carry) << index | u16::from(new.not_equal) << (8 + index);
        unit.vcc |= u16::from(new.compare) << index | u16::from(new.clip) << (8 + index);
        unit.vce |= u8::from(new.extension) << index;
        value
    });
    unit.accumulator.low = out;
    out
}

/// The four compares. `test` gets the signed operands, whether both `vco`
/// flags are set, and the not-equal flag. `vce` is not touched.
pub(crate) fn compare(
    unit: &mut VectorUnit,
    left: Vector,
    right: Vector,
    test: impl Fn(i16, i16, bool, bool) -> bool,
) -> Vector {
    each(unit, left, right, |a, b, old| {
        let both = old.carry && old.not_equal;
        let outcome = test(a as i16, b as i16, both, old.not_equal);
        let flags = Flags {
            compare: outcome,
            extension: old.extension,
            ..Flags::default()
        };
        (if outcome { a } else { b }, flags)
    })
}

/// `VMRG`.
pub(crate) fn merge(unit: &mut VectorUnit, left: Vector, right: Vector) -> Vector {
    each(unit, left, right, |a, b, old| {
        let flags = Flags {
            carry: false,
            not_equal: false,
            ..old
        };
        (if old.compare { a } else { b }, flags)
    })
}

/// `VCH`.
pub(crate) fn clip_high(unit: &mut VectorUnit, left: Vector, right: Vector) -> Vector {
    each(unit, left, right, |a, b, _| {
        let (value, bound) = (i32::from(a as i16), i32::from(b as i16));
        let negative = bound < 0;
        if (value < 0) == negative {
            let above = value - bound;
            let flags = Flags {
                not_equal: above != 0,
                compare: negative,
                clip: above >= 0,
                ..Flags::default()
            };
            (if flags.clip { b } else { a }, flags)
        } else {
            let sum = value + bound;
            let flags = Flags {
                carry: true,
                not_equal: sum != 0 && sum != -1,
                compare: sum <= 0,
                clip: negative,
                extension: sum == -1,
            };
            (if flags.compare { b.wrapping_neg() } else { a }, flags)
        }
    })
}

/// `VCL`.
pub(crate) fn clip_low(unit: &mut VectorUnit, left: Vector, right: Vector) -> Vector {
    each(unit, left, right, |a, b, old| {
        let mut flags = Flags {
            compare: old.compare,
            clip: old.clip,
            ..Flags::default()
        };
        if old.carry {
            if !old.not_equal {
                // `-vt` was hit exactly, or, with the extension flag, one
                // above it: then a sum without carry also counts.
                let sum = u32::from(a) + u32::from(b);
                let zero = sum as u16 == 0;
                let no_carry = sum <= 0xffff;
                flags.compare = if old.extension {
                    zero || no_carry
                } else {
                    zero && no_carry
                };
            }
            (if flags.compare { b.wrapping_neg() } else { a }, flags)
        } else {
            if !old.not_equal {
                flags.clip = a >= b;
            }
            (if flags.clip { b } else { a }, flags)
        }
    })
}

/// `VCR`.
pub(crate) fn clip_ones(unit: &mut VectorUnit, left: Vector, right: Vector) -> Vector {
    each(unit, left, right, |a, b, _| {
        let (value, bound) = (i32::from(a as i16), i32::from(b as i16));
        let negative = bound < 0;
        if (value < 0) == negative {
            let flags = Flags {
                compare: negative,
                clip: value >= bound,
                ..Flags::default()
            };
            (if flags.clip { b } else { a }, flags)
        } else {
            let flags = Flags {
                compare: value + bound < 0,
                clip: negative,
                ..Flags::default()
            };
            (if flags.compare { !b } else { a }, flags)
        }
    })
}

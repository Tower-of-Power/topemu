// SPDX-License-Identifier: MPL-2.0
//! Logic, add and subtract with carry, absolute value, accumulator read and
//! the reserved opcodes (`hardware-verified` \[2],
//! `op_vector_arithmetic.rs`, `op_vsar.rs`).
//!
//! Each operation works on the eight elements independently and also writes
//! its result, before any clamp, to the low slice of the accumulator.
//!
//! Flag layout: in `vco`, bit `n` is the carry of element `n` and bit
//! `8 + n` its not-equal flag.

use crate::{ELEMENTS, Vector, VectorUnit};

/// Signed clamp to 16 bits.
fn clamp(value: i32) -> u16 {
    value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as u16
}

/// An operation without flags or clamp: the result also goes to the low
/// slice.
pub(crate) fn plain(
    unit: &mut VectorUnit,
    left: Vector,
    right: Vector,
    function: impl Fn(u16, u16) -> u16,
) -> Vector {
    let out = core::array::from_fn(|index| function(left[index], right[index]));
    unit.accumulator.low = out;
    out
}

/// `VADD` and `VSUB`: signed with carry in. The result is clamped, the
/// accumulator keeps the unclamped low 16 bits, and `vco` is cleared.
pub(crate) fn add_with_carry(
    unit: &mut VectorUnit,
    left: Vector,
    right: Vector,
    function: impl Fn(i32, i32, i32) -> i32,
) -> Vector {
    let carries = core::mem::take(&mut unit.vco);
    core::array::from_fn(|index| {
        let carry = i32::from((carries >> index) & 1);
        let value = function(
            i32::from(left[index] as i16),
            i32::from(right[index] as i16),
            carry,
        );
        unit.accumulator.low[index] = value as u16;
        clamp(value)
    })
}

/// `VADDC`: unsigned add that leaves the carry in `vco`.
pub(crate) fn add_carry_out(unit: &mut VectorUnit, left: Vector, right: Vector) -> Vector {
    let mut carries = 0;
    let out = plain(unit, left, right, u16::wrapping_add);
    for index in 0..ELEMENTS {
        carries |= u16::from(left[index].checked_add(right[index]).is_none()) << index;
    }
    unit.vco = carries;
    out
}

/// `VSUBC`: unsigned subtract that leaves the borrow and the not-equal flag
/// in `vco`.
pub(crate) fn subtract_carry_out(unit: &mut VectorUnit, left: Vector, right: Vector) -> Vector {
    let mut flags = 0;
    let out = plain(unit, left, right, u16::wrapping_sub);
    for index in 0..ELEMENTS {
        flags |= u16::from(left[index] < right[index]) << index;
        flags |= u16::from(left[index] != right[index]) << (8 + index);
    }
    unit.vco = flags;
    out
}

/// `VABS`: `right` with the sign of `left`. Negating the most negative value
/// gives `0x7FFF` in the register and `0x8000` in the accumulator.
pub(crate) fn absolute(unit: &mut VectorUnit, left: Vector, right: Vector) -> Vector {
    let signed = plain(unit, left, right, |a, b| match a as i16 {
        i16::MIN..=-1 => b.wrapping_neg(),
        0 => 0,
        _ => b,
    });
    core::array::from_fn(|index| {
        if (left[index] as i16) < 0 && right[index] == 0x8000 {
            0x7fff
        } else {
            signed[index]
        }
    })
}

/// Reserved opcodes: the sum goes to the low slice and the result is zero.
pub(crate) fn reserved(unit: &mut VectorUnit, left: Vector, right: Vector) -> Vector {
    plain(unit, left, right, u16::wrapping_add);
    [0; ELEMENTS]
}

/// `VSAR`: one slice of the accumulator. Selector 8 reads the high slice,
/// 9 the middle, 10 the low; any other value gives zeros.
pub(crate) const fn read_accumulator(unit: &VectorUnit, selector: u32) -> Vector {
    match selector {
        8 => unit.accumulator.high,
        9 => unit.accumulator.middle,
        10 => unit.accumulator.low,
        _ => [0; ELEMENTS],
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Vector computations implemented so far: logic, add and subtract with
//! carry, absolute value and the accumulator read (`doc-recalled` \[1],
//! section "RSP CPU core"). The multiply families, compares, clips and
//! reciprocals are plan tickets RSP-07 to RSP-12.
//!
//! Each operation works on the eight elements independently. The second
//! operand passes through the element selector (quirk 2 of the crate
//! header). The result of every operation here is also written to the low
//! slice of the accumulator.
//!
//! Flag layout used here: in `vco`, bit `n` is the carry of element `n` and
//! bit `8 + n` its not-equal flag. Whether the hardware numbers the bits in
//! this order or the reverse is re-read by ticket RSP-04; it only matters to
//! the control-register moves.

use crate::{Vector, VectorOp, VectorUnit, select};

/// Result of one element.
struct Lane {
    result: u16,
    /// Value for the low slice of the accumulator.
    low: u16,
    /// New carry and not-equal flags, or `None` to leave them alone.
    flags: Option<(bool, bool)>,
}

/// Signed clamp to 16 bits.
fn clamp(value: i32) -> u16 {
    value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as u16
}

/// Computes one element. Returns `None` for operations not implemented yet.
fn lane(op: VectorOp, left: u16, right: u16, carry: bool) -> Option<Lane> {
    let plain = |value: u16| Lane {
        result: value,
        low: value,
        flags: None,
    };
    let signed_left = i32::from(left as i16);
    let signed_right = i32::from(right as i16);
    Some(match op {
        VectorOp::Vand => plain(left & right),
        VectorOp::Vnand => plain(!(left & right)),
        VectorOp::Vor => plain(left | right),
        VectorOp::Vnor => plain(!(left | right)),
        VectorOp::Vxor => plain(left ^ right),
        VectorOp::Vnxor => plain(!(left ^ right)),
        // Signed add with carry in; the result is clamped, the accumulator
        // keeps the unclamped low 16 bits, and the flags are cleared.
        VectorOp::Vadd => {
            let sum = signed_left + signed_right + i32::from(carry);
            Lane {
                result: clamp(sum),
                low: sum as u16,
                flags: Some((false, false)),
            }
        }
        VectorOp::Vsub => {
            let difference = signed_left - signed_right - i32::from(carry);
            Lane {
                result: clamp(difference),
                low: difference as u16,
                flags: Some((false, false)),
            }
        }
        // Unsigned add that produces the carry.
        VectorOp::Vaddc => {
            let sum = u32::from(left) + u32::from(right);
            Lane {
                result: sum as u16,
                low: sum as u16,
                flags: Some((sum > 0xffff, false)),
            }
        }
        // Unsigned subtract that produces the borrow and the not-equal flag.
        VectorOp::Vsubc => {
            let difference = i32::from(left) - i32::from(right);
            Lane {
                result: difference as u16,
                low: difference as u16,
                flags: Some((difference < 0, difference != 0)),
            }
        }
        // The second operand with the sign of the first. Negating the most
        // negative value gives 0x7FFF in the register and 0x8000 in the
        // accumulator.
        VectorOp::Vabs => {
            let value = match signed_left {
                i32::MIN..=-1 => right.wrapping_neg(),
                0 => 0,
                _ => right,
            };
            let result = if signed_left < 0 && right == 0x8000 {
                0x7fff
            } else {
                value
            };
            Lane {
                result,
                low: value,
                flags: None,
            }
        }
        _ => return None,
    })
}

/// Executes a vector computation with source registers `vs` and `vt`,
/// destination `vd` and element selector `selector`. Returns `false` and
/// changes nothing when the operation is not implemented yet.
pub fn compute(
    unit: &mut VectorUnit,
    op: VectorOp,
    vs: u32,
    vt: u32,
    vd: u32,
    selector: u32,
) -> bool {
    let left = unit.registers[(vs & 31) as usize];
    let right = select(unit.registers[(vt & 31) as usize], selector);
    let mut out: Vector = left;
    let mut vco = unit.vco;
    for (index, slot) in out.iter_mut().enumerate() {
        let carry_bit = 1u16 << index;
        let not_equal_bit = 0x100u16 << index;
        let Some(computed) = lane(op, left[index], right[index], vco & carry_bit != 0) else {
            return false;
        };
        *slot = computed.result;
        unit.accumulator.low[index] = computed.low;
        if let Some((carry, not_equal)) = computed.flags {
            vco &= !(carry_bit | not_equal_bit);
            if carry {
                vco |= carry_bit;
            }
            if not_equal {
                vco |= not_equal_bit;
            }
        }
    }
    unit.vco = vco;
    unit.registers[(vd & 31) as usize] = out;
    true
}

/// `VSAR`: copies one slice of the accumulator to `vd`. Selector 8 reads
/// the high slice, 9 the middle, 10 the low; any other value gives zeros.
pub fn read_accumulator(unit: &mut VectorUnit, vd: u32, selector: u32) {
    let value = match selector & 15 {
        8 => unit.accumulator.high,
        9 => unit.accumulator.middle,
        10 => unit.accumulator.low,
        _ => [0; crate::ELEMENTS],
    };
    unit.registers[(vd & 31) as usize] = value;
}

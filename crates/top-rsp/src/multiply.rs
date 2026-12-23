// SPDX-License-Identifier: MPL-2.0
//! The twelve fixed-point multiplies (`doc-recalled` \[1], section "RSP CPU
//! core"; quirk 3 of the crate header for the clamps).
//!
//! Each element is multiplied on its own and the product goes to its 48-bit
//! accumulator: replacing it in the `VMUL*` and `VMUD*` forms, added to it
//! in the `VMAC*` and `VMAD*` forms. The register receives one 16-bit slice
//! of the accumulator after a clamp.
//!
//! | form   | operands            | product placed       | result slice     |
//! |--------|---------------------|----------------------|------------------|
//! | F / U  | signed × signed     | doubled              | middle           |
//! | L      | unsigned × unsigned | shifted right 16     | low              |
//! | M      | signed × unsigned   | as is                | middle           |
//! | N      | unsigned × signed   | as is                | low              |
//! | H      | signed × signed     | shifted left 16      | middle           |
//!
//! `VMULF` and `VMULU` also add the rounding constant `0x8000`; the
//! accumulating forms `VMACF` and `VMACU` do not. The `U` forms use the
//! unsigned clamp. `VMULQ`, `VMACQ`, `VRNDP` and `VRNDN` are ticket RSP-08.

use crate::{Vector, VectorOp, VectorUnit, select};

/// Which clamp produces the result.
#[derive(Clone, Copy)]
enum Clamp {
    Signed,
    Unsigned,
    Low,
}

/// Executes a multiply with source registers `vs` and `vt`, destination
/// `vd` and element selector `selector`. Returns `false` and changes
/// nothing when `op` is not one of the twelve.
pub fn multiply(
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
    for (index, slot) in out.iter_mut().enumerate() {
        let left_unsigned = i64::from(left[index]);
        let left_signed = i64::from(left[index] as i16);
        let right_unsigned = i64::from(right[index]);
        let right_signed = i64::from(right[index] as i16);
        let fraction = left_signed * right_signed * 2;
        let low = (left_unsigned * right_unsigned) >> 16;
        let middle = left_signed * right_unsigned;
        let mixed = left_unsigned * right_signed;
        let high = (left_signed * right_signed) << 16;
        let previous = unit.accumulator.get(index);
        let (value, clamp) = match op {
            VectorOp::Vmulf => (fraction + 0x8000, Clamp::Signed),
            VectorOp::Vmulu => (fraction + 0x8000, Clamp::Unsigned),
            VectorOp::Vmudl => (low, Clamp::Low),
            VectorOp::Vmudm => (middle, Clamp::Signed),
            VectorOp::Vmudn => (mixed, Clamp::Low),
            VectorOp::Vmudh => (high, Clamp::Signed),
            VectorOp::Vmacf => (previous + fraction, Clamp::Signed),
            VectorOp::Vmacu => (previous + fraction, Clamp::Unsigned),
            VectorOp::Vmadl => (previous + low, Clamp::Low),
            VectorOp::Vmadm => (previous + middle, Clamp::Signed),
            VectorOp::Vmadn => (previous + mixed, Clamp::Low),
            VectorOp::Vmadh => (previous + high, Clamp::Signed),
            _ => return false,
        };
        unit.accumulator.set(index, value);
        *slot = match clamp {
            Clamp::Signed => unit.accumulator.clamp_signed(index),
            Clamp::Unsigned => unit.accumulator.clamp_unsigned(index),
            Clamp::Low => unit.accumulator.clamp_low(index),
        };
    }
    unit.registers[(vd & 31) as usize] = out;
    true
}

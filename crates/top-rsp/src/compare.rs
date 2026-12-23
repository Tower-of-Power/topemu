// SPDX-License-Identifier: MPL-2.0
//! The four compares and the merge (`doc-recalled` \[1], section "RSP CPU
//! core").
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
//! by the compare bits already in `vcc` and does not change them; that it
//! also clears `vco` is recalled and re-read by ticket RSP-10.
//!
//! Flag layout: bit `n` of `vcc` is the compare bit of element `n` and bit
//! `8 + n` its clip bit; `vco` as in module `compute`.

use crate::{Vector, VectorOp, VectorUnit, select};

/// Executes a compare or the merge. Returns `false` and changes nothing
/// when `op` is not one of the five.
pub fn compare(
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
    let mut outcome = 0u16;
    for (index, slot) in out.iter_mut().enumerate() {
        let bit = 1u16 << index;
        let both = unit.vco & bit != 0 && unit.vco & (bit << 8) != 0;
        let not_equal = unit.vco & (bit << 8) != 0;
        let a = left[index] as i16;
        let b = right[index] as i16;
        let pick = match op {
            VectorOp::Vlt => a < b || (a == b && both),
            VectorOp::Veq => a == b && !not_equal,
            VectorOp::Vne => a != b || not_equal,
            VectorOp::Vge => a > b || (a == b && !both),
            VectorOp::Vmrg => unit.vcc & bit != 0,
            _ => return false,
        };
        if pick {
            outcome |= bit;
        }
        *slot = if pick { left[index] } else { right[index] };
        unit.accumulator.low[index] = *slot;
    }
    if op != VectorOp::Vmrg {
        unit.vcc = outcome;
    }
    unit.vco = 0;
    unit.registers[(vd & 31) as usize] = out;
    true
}

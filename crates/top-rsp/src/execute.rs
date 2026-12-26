// SPDX-License-Identifier: MPL-2.0
//! Execution of the vector computations.

use crate::reciprocal::{self, Function};
use crate::{Accumulator as Acc, VectorOp as V, VectorUnit, compare, compute, multiply, select};
use crate::{decode_vector, element, vd, vs, vt};

/// Executes one vector computation: a row-18 word with bit 25 set. Every
/// value of the opcode field is defined.
pub fn execute_vector(unit: &mut VectorUnit, word: u32) {
    decoded(unit, decode_vector(word), word, false);
}

pub(crate) fn decoded(unit: &mut VectorUnit, op: V, word: u32, fast_multiplies: bool) {
    let (vs_field, selector) = (vs(word), element(word));
    let destination = vd(word) as usize;
    let source = unit.registers[vt(word) as usize];
    let a = unit.registers[vs_field as usize];
    let b = select(source, selector);
    if fast_multiplies && crate::fast_multiply::run(unit, op, destination, a, b) {
        return;
    }
    let input = source[(selector & 7) as usize];

    // The multiplies differ in the product and in the slice they return.
    // A macro and not a closure, so that each gets a loop of its own.
    macro_rules! mul {
        ($next:expr, $slice:expr $(,)?) => {
            multiply::accumulate(unit, a, b, $next, $slice)
        };
    }
    let result = match op {
        V::Vmulf => mul!(
            |a, b, _| multiply::fraction(a, b) + 0x8000,
            Acc::clamp_signed,
        ),
        V::Vmulu => mul!(
            |a, b, _| multiply::fraction(a, b) + 0x8000,
            Acc::clamp_unsigned,
        ),
        V::Vmulq => mul!(|a, b, _| multiply::quantised(a, b), Acc::clamp_quantised),
        V::Vmudl => mul!(|a, b, _| multiply::low(a, b), Acc::clamp_low),
        V::Vmudm => mul!(|a, b, _| multiply::middle(a, b), Acc::clamp_signed),
        V::Vmudn => mul!(|a, b, _| multiply::mixed(a, b), Acc::clamp_low),
        V::Vmudh => mul!(|a, b, _| multiply::high(a, b), Acc::clamp_signed),
        V::Vmacf => mul!(
            |a, b, old| old + multiply::fraction(a, b),
            Acc::clamp_signed,
        ),
        V::Vmacu => mul!(
            |a, b, old| old + multiply::fraction(a, b),
            Acc::clamp_unsigned,
        ),
        V::Vmacq => mul!(|_, _, old| multiply::oddify(old), Acc::clamp_quantised),
        V::Vmadl => mul!(|a, b, old| old + multiply::low(a, b), Acc::clamp_low),
        V::Vmadm => mul!(|a, b, old| old + multiply::middle(a, b), Acc::clamp_signed),
        V::Vmadn => mul!(|a, b, old| old + multiply::mixed(a, b), Acc::clamp_low),
        V::Vmadh => mul!(|a, b, old| old + multiply::high(a, b), Acc::clamp_signed),
        op @ (V::Vrndp | V::Vrndn) => multiply::accumulate(
            unit,
            a,
            b,
            |_, b, old| {
                if (old < 0) == (op == V::Vrndn) {
                    old + multiply::rounding(vs_field, b)
                } else {
                    old
                }
            },
            Acc::clamp_signed,
        ),
        V::Vadd => compute::add_with_carry(unit, a, b, |a, b, carry| a + b + carry),
        V::Vsub => compute::add_with_carry(unit, a, b, |a, b, carry| a - b - carry),
        V::Vaddc => compute::add_carry_out(unit, a, b),
        V::Vsubc => compute::subtract_carry_out(unit, a, b),
        V::Vabs => compute::absolute(unit, a, b),
        V::Vsar => compute::read_accumulator(unit, selector),
        V::Vand => compute::plain(unit, a, b, |a, b| a & b),
        V::Vnand => compute::plain(unit, a, b, |a, b| !(a & b)),
        V::Vor => compute::plain(unit, a, b, |a, b| a | b),
        V::Vnor => compute::plain(unit, a, b, |a, b| !(a | b)),
        V::Vxor => compute::plain(unit, a, b, |a, b| a ^ b),
        V::Vnxor => compute::plain(unit, a, b, |a, b| !(a ^ b)),
        V::Rsvd => compute::reserved(unit, a, b),
        V::Vlt => compare::compare(unit, a, b, |a, b, both, _| a < b || (a == b && both)),
        V::Veq => compare::compare(unit, a, b, |a, b, _, differ| a == b && !differ),
        V::Vne => compare::compare(unit, a, b, |a, b, _, differ| a != b || differ),
        V::Vge => compare::compare(unit, a, b, |a, b, both, _| a > b || (a == b && !both)),
        V::Vmrg => compare::merge(unit, a, b),
        V::Vcl => compare::clip_low(unit, a, b),
        V::Vch => compare::clip_high(unit, a, b),
        V::Vcr => compare::clip_ones(unit, a, b),
        V::Vmov => return reciprocal::move_element(unit, vs_field, destination, b),
        V::Vrcph | V::Vrsqh => return reciprocal::high(unit, vs_field, destination, input, b),
        op @ (V::Vrcp | V::Vrcpl | V::Vrsq | V::Vrsql) => {
            let function = if matches!(op, V::Vrcp | V::Vrcpl) {
                Function::Reciprocal
            } else {
                Function::InverseRoot
            };
            let low = matches!(op, V::Vrcpl | V::Vrsql);
            return reciprocal::full(unit, function, low, vs_field, destination, input, b);
        }
        V::Vnop | V::Vnull => return,
    };
    unit.registers[destination] = result;
}

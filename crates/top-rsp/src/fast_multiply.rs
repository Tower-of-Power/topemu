// SPDX-License-Identifier: MPL-2.0
//! Proved fast path for the F, U, L, M, N and H products of
//! [`crate::multiply::accumulate`]. The guard is [`crate::Program::fast_multiplies`]
//! and one of the twelve opcodes in [`run`]. Every other opcode returns to
//! the scalar model before a write. Source selection and the result clamps
//! are the model's, as are pair timing and every instruction boundary.
//!
//! A lane is an upper signed word and a low halfword. Adding the halfwords
//! supplies one carry to the wrapping word sum, which is exactly addition
//! modulo 2^48. This keeps the eight products and sums in 32-bit lanes
//! without assembling the old 48-bit values or allocating a temporary array
//! of 64-bit products.

use crate::{Accumulator, Vector, VectorOp as V, VectorUnit};

/// Signed product with the binary point moved one bit. Add the rounding
/// bias before doubling so even (-32768 * -32768) stays in range.
fn fraction<const ROUND: bool>(a: u16, b: u16) -> (i32, u16) {
    let product = i32::from(a as i16) * i32::from(b as i16);
    let biased = product + if ROUND { 0x4000 } else { 0 };
    (biased >> 15, (biased as u16) << 1)
}

fn low(a: u16, b: u16) -> (i32, u16) {
    (0, ((u32::from(a) * u32::from(b)) >> 16) as u16)
}

fn middle(a: u16, b: u16) -> (i32, u16) {
    let product = i32::from(a as i16) * i32::from(b);
    (product >> 16, product as u16)
}

fn high(a: u16, b: u16) -> (i32, u16) {
    (i32::from(a as i16) * i32::from(b as i16), 0)
}

fn lanes<const ADD: bool>(
    acc: &mut Accumulator,
    a: Vector,
    b: Vector,
    product: impl Fn(u16, u16) -> (i32, u16),
    slice: impl Fn(&Accumulator, usize) -> u16,
) -> Vector {
    core::array::from_fn(|i| {
        let (mut upper, mut lower) = product(a[i], b[i]);
        if ADD {
            let old = (i32::from(acc.high[i]) << 16) | i32::from(acc.middle[i]);
            let (sum, carry) = acc.low[i].overflowing_add(lower);
            lower = sum;
            upper = old.wrapping_add(upper).wrapping_add(i32::from(carry));
        }
        acc.low[i] = lower;
        acc.middle[i] = upper as u16;
        acc.high[i] = (upper >> 16) as u16;
        slice(acc, i)
    })
}

pub(crate) fn run(unit: &mut VectorUnit, op: V, destination: usize, a: Vector, b: Vector) -> bool {
    use Accumulator as Acc;

    let acc = &mut unit.accumulator;
    unit.registers[destination] = match op {
        V::Vmulf => lanes::<false>(acc, a, b, fraction::<true>, Acc::clamp_signed),
        V::Vmulu => lanes::<false>(acc, a, b, fraction::<true>, Acc::clamp_unsigned),
        V::Vmudl => lanes::<false>(acc, a, b, low, Acc::clamp_low),
        V::Vmudm => lanes::<false>(acc, a, b, middle, Acc::clamp_signed),
        V::Vmudn => lanes::<false>(acc, b, a, middle, Acc::clamp_low),
        V::Vmudh => lanes::<false>(acc, a, b, high, Acc::clamp_signed),
        V::Vmacf => lanes::<true>(acc, a, b, fraction::<false>, Acc::clamp_signed),
        V::Vmacu => lanes::<true>(acc, a, b, fraction::<false>, Acc::clamp_unsigned),
        V::Vmadl => lanes::<true>(acc, a, b, low, Acc::clamp_low),
        V::Vmadm => lanes::<true>(acc, a, b, middle, Acc::clamp_signed),
        V::Vmadn => lanes::<true>(acc, b, a, middle, Acc::clamp_low),
        V::Vmadh => lanes::<true>(acc, a, b, high, Acc::clamp_signed),
        _ => return false,
    };
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode_vector, execute_vector};

    #[test]
    fn multiply_guard_and_accumulator_edges_match_the_model() {
        let a = [0x8000, 0x7fff, 0xffff, 1, 0x8001, 0, 2, 0x4000];
        let mut initial = VectorUnit {
            vco: 0x5aa5,
            vcc: 0xff00,
            vce: 0x81,
            divide_in_loaded: true,
            ..VectorUnit::default()
        };
        initial.registers[1] = a;
        // Both extrema of the signed 48-bit sum, and both sides of each
        // clamp threshold. A low halfword of 0xffff tests a carry into bit 16.
        initial.accumulator.high = [0x7fff, 0x8000, 0, 0xffff, 0, 0xffff, 0x7fff, 0x8000];
        initial.accumulator.middle = [0xffff, 0, 0x7fff, 0x8000, 0x8000, 0x7fff, 0xffff, 0];
        initial.accumulator.low = [0xffff, 0, 0xffff, 0, 0xffff, 1, 0x8000, 0x7fff];
        for offset in 0..a.len() {
            let mut b = a;
            b.rotate_left(offset);
            initial.registers[2] = b;
            for function in 0..64 {
                // Overwrite the first source register.
                let word = 0x4a02_0840 | function;
                let mut actual = initial;
                let handled = run(&mut actual, decode_vector(word), 1, a, b);
                assert_eq!(handled, matches!(function, 0 | 1 | 4..=9 | 12..=15));
                let mut expected = initial;
                if handled {
                    execute_vector(&mut expected, word);
                }
                assert_eq!(actual, expected, "function {function}, offset {offset}");
            }
        }
    }
}

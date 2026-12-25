// SPDX-License-Identifier: MPL-2.0
//! Coefficient expansion, amplitude and the six filter stages.

/// Expands an eight-bit coefficient register to the multiplier value, in
/// units of 1/512 (lib.rs note 5).
#[must_use]
pub fn coefficient(code: u8) -> i16 {
    let positive = code & 0x80 != 0;
    let index = i16::from(if positive {
        code.wrapping_neg() & 0x7f
    } else {
        code
    });
    // Four linear pieces, with steps of 8, 4, 2 and 1.
    let magnitude = match index {
        0 => 0,
        1..=37 => 8 * index + 1,
        38..=69 => 297 + 4 * (index - 37),
        70..=97 => 425 + 2 * (index - 69),
        _ => 481 + (index - 97),
    };
    if positive { magnitude } else { -magnitude }
}

/// The source level of an amplitude register: a five-bit mantissa shifted
/// left by a three-bit exponent.
#[must_use]
pub fn amplitude(register: u8) -> i16 {
    i16::from(register & 0x1f) << (register >> 5)
}

fn wrap(value: i32) -> i16 {
    let bytes = value.to_le_bytes();
    i16::from_le_bytes([bytes[0], bytes[1]])
}

/// Runs one sample through the six stages. `coefficients` holds the B and F
/// registers in load order; `memory` the last two outputs of each stage,
/// newest first.
pub(crate) fn run(coefficients: &[u8], memory: &mut [i16; 12], input: i16) -> i16 {
    let mut value = input;
    for (codes, last) in coefficients.chunks_exact(2).zip(memory.chunks_exact_mut(2)) {
        let second = (i32::from(coefficient(codes[0])) * i32::from(last[1])) >> 9;
        let first = (i32::from(coefficient(codes[1])) * i32::from(last[0])) >> 8;
        value = wrap(i32::from(value) + second + first);
        last[1] = last[0];
        last[0] = value;
    }
    value
}

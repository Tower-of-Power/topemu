// SPDX-License-Identifier: MPL-2.0
//! Reciprocal, inverse square root and the element move
//! (`hardware-verified` \[2], `op_vmov_vrcp.rs`).
//!
//! # Tables
//!
//! Both read a 512-entry table with the nine bits below the leading one of
//! the input's magnitude. Entries are the 16 bits below the leading one of
//! the function value, so that leading one is implied:
//!
//! - reciprocal, entry `i`: `(floor(2^34 / (512 + i)) + 1) >> 8`, with the
//!   one entry that would need another bit (`i = 0`) held at all ones;
//! - inverse square root: `floor(sqrt((2^44 - 1) / a)) >> 1`, where `a` is
//!   `256 + i` for the first 256 entries and `2 * i` for the rest. The
//!   first half serves inputs whose leading one is at an even distance
//!   from bit 0 and the second half the odd ones, and the lowest of the
//!   nine input bits is not used.
//!
//! # Instructions
//!
//! One element is computed: element `e & 7` of `vt` is the input and element
//! `vs & 7` of `vd` receives the result, where `vs` is the field and not a
//! register. All of `vt` after the element selector goes to the low slice of
//! the accumulator.
//!
//! A 32-bit computation takes two steps. `VRCPH` latches the upper half of
//! the input and returns the upper half of the previous result. `VRCPL`
//! joins the latch with its own input as the lower half, computes, and
//! returns the lower half of the result; without a latched half it
//! sign-extends its input, as the 16-bit `VRCP` always does. `VRCP` and
//! `VRCPL` empty the latch. The `VRSQ` group shares latch and result
//! register with the `VRCP` group.

use crate::{Vector, VectorUnit};

const fn reciprocal_table() -> [u16; 512] {
    let mut table = [0xffff; 512];
    let mut index = 1;
    while index < table.len() {
        table[index] = (((1u64 << 34) / (512 + index as u64) + 1) >> 8) as u16;
        index += 1;
    }
    table
}

const fn inverse_root_table() -> [u16; 512] {
    let mut table = [0; 512];
    let mut index = 0;
    while index < table.len() {
        let argument = if index < 256 { 256 + index } else { 2 * index } as u64;
        table[index] = ((((1u64 << 44) - 1) / argument).isqrt() >> 1) as u16;
        index += 1;
    }
    table
}

static RECIPROCAL: [u16; 512] = reciprocal_table();
static INVERSE_ROOT: [u16; 512] = inverse_root_table();

/// The function a divide instruction computes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Function {
    Reciprocal,
    InverseRoot,
}

/// Computes the 32-bit result for a 32-bit input.
///
/// The magnitude of a negative input is its negation from -32767 up and its
/// ones' complement below -32768; -32768 itself has a fixed result, as zero
/// has.
#[must_use]
pub fn divide(function: Function, input: u32) -> u32 {
    let signed = input as i32;
    let magnitude = match signed {
        0 => return 0x7fff_ffff,
        -0x8000 => return 0xffff_0000,
        -0x7fff..=-1 => signed.unsigned_abs(),
        i32::MIN..=-0x8001 => !input,
        _ => input,
    };
    let zeros = magnitude.leading_zeros();
    let exponent = 31 - zeros;
    // Nine bits below the leading one.
    let fraction = ((magnitude << zeros) >> 22) & 0x1ff;
    let (entry, shift) = match function {
        Function::Reciprocal => (RECIPROCAL[fraction as usize], exponent),
        Function::InverseRoot => {
            let half = (exponent & 1) << 8;
            (INVERSE_ROOT[(half | fraction >> 1) as usize], exponent >> 1)
        }
    };
    let result = (1 << 30 | u32::from(entry) << 14) >> shift;
    if signed < 0 { !result } else { result }
}

/// Copies element `vs_field & 7` of the selected `vt` to `vd` (`VMOV`).
pub(crate) fn move_element(unit: &mut VectorUnit, vs_field: u32, vd: usize, right: Vector) {
    let element = (vs_field & 7) as usize;
    unit.accumulator.low = right;
    unit.registers[vd][element] = right[element];
}

/// `VRCPH` and `VRSQH`.
pub(crate) fn high(unit: &mut VectorUnit, vs_field: u32, vd: usize, input: u16, right: Vector) {
    unit.accumulator.low = right;
    unit.divide_in = input;
    unit.divide_in_loaded = true;
    unit.registers[vd][(vs_field & 7) as usize] = unit.divide_out;
}

/// `VRCP`, `VRSQ` and, with `low`, `VRCPL` and `VRSQL`.
pub(crate) fn full(
    unit: &mut VectorUnit,
    function: Function,
    low: bool,
    vs_field: u32,
    vd: usize,
    input: u16,
    right: Vector,
) {
    let value = if low && unit.divide_in_loaded {
        u32::from(unit.divide_in) << 16 | u32::from(input)
    } else {
        i32::from(input as i16) as u32
    };
    let result = divide(function, value);
    unit.accumulator.low = right;
    unit.divide_in_loaded = false;
    unit.divide_out = (result >> 16) as u16;
    unit.registers[vd][(vs_field & 7) as usize] = result as u16;
}

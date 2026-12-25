// SPDX-License-Identifier: MPL-2.0
//! The multiplies and the two accumulator roundings (`hardware-verified`
//! \[2], `op_vmul*.rs`, `op_vmac*.rs`, `op_vmud*.rs`, `op_vmad*.rs`,
//! `op_vrnd*.rs`; quirk 3 of the crate header for the clamps).
//!
//! Each element is multiplied on its own and the product goes to its 48-bit
//! accumulator: replacing it in the `VMUL*` and `VMUD*` forms, added to it
//! in the `VMAC*` and `VMAD*` forms. The register receives one 16-bit slice
//! of the accumulator after a clamp.
//!
//! | form   | operands (`vs`, `vt`) | product placed       | result slice |
//! |--------|-----------------------|----------------------|--------------|
//! | F / U  | signed × signed       | doubled              | middle       |
//! | L      | unsigned × unsigned   | shifted right 16     | low          |
//! | M      | signed × unsigned     | as is                | middle       |
//! | N      | unsigned × signed     | as is                | low          |
//! | H      | signed × signed       | shifted left 16      | middle       |
//! | Q      | signed × signed       | shifted left 16      | see below    |
//!
//! `VMULF` and `VMULU` also add the rounding constant `0x8000`; the
//! accumulating forms `VMACF` and `VMACU` do not. The `U` forms use the
//! unsigned clamp.
//!
//! The `Q` forms and the roundings serve MPEG inverse quantisation:
//!
//! - `VMULQ` adds 31 to a negative product before placing it. The result is
//!   half the upper 32 bits, clamped, with the low four bits cleared.
//! - `VMACQ` ignores both operands. When bit 5 of the upper 32 bits is
//!   clear it moves them 32 towards zero, unless they lie in 0..=63 already;
//!   the result is formed as in `VMULQ`.
//! - `VRNDP` adds `vt` to the accumulator when that is not negative, and
//!   `VRNDN` when it is negative. An odd `vs` field, which here is a number
//!   and not a register, shifts `vt` left by 16 first.

use crate::{Accumulator, ELEMENTS, Vector, VectorUnit};

/// Signed × signed, doubled.
pub(crate) const fn fraction(a: u16, b: u16) -> i64 {
    a as i16 as i64 * b as i16 as i64 * 2
}

/// Unsigned × unsigned, upper half.
pub(crate) const fn low(a: u16, b: u16) -> i64 {
    (a as i64 * b as i64) >> 16
}

/// Signed × unsigned.
pub(crate) const fn middle(a: u16, b: u16) -> i64 {
    a as i16 as i64 * b as i64
}

/// Unsigned × signed.
pub(crate) const fn mixed(a: u16, b: u16) -> i64 {
    a as i64 * b as i16 as i64
}

/// Signed × signed in the upper 32 bits.
pub(crate) const fn high(a: u16, b: u16) -> i64 {
    (a as i16 as i64 * b as i16 as i64) << 16
}

/// `VMULQ`: signed × signed in the upper 32 bits, negative products
/// raised by 31.
pub(crate) const fn quantised(a: u16, b: u16) -> i64 {
    let product = a as i16 as i64 * b as i16 as i64;
    let bias = if product < 0 { 31 } else { 0 };
    (product + bias) << 16
}

/// `VMACQ`: the new accumulator.
pub(crate) const fn oddify(accumulator: i64) -> i64 {
    let upper = accumulator >> 16;
    let step = if upper & 0x20 != 0 || (upper >= 0 && upper < 0x40) {
        0
    } else if upper < 0 {
        0x20
    } else {
        -0x20
    };
    accumulator + (step << 16)
}

/// `VRNDP` and `VRNDN`: the term added when the sign matches.
pub(crate) const fn rounding(vs_field: u32, b: u16) -> i64 {
    let term = b as i16 as i64;
    if vs_field & 1 != 0 { term << 16 } else { term }
}

/// Runs one multiply: `next` gives the new accumulator of an element from
/// the two operands and the old accumulator, `slice` the result.
pub(crate) fn accumulate(
    unit: &mut VectorUnit,
    left: Vector,
    right: Vector,
    next: impl Fn(u16, u16, i64) -> i64,
    slice: impl Fn(&Accumulator, usize) -> u16,
) -> Vector {
    // Step by step for all elements, which the compiler can do side by side.
    let accumulator = &mut unit.accumulator;
    let mut values: [i64; ELEMENTS] = core::array::from_fn(|index| accumulator.get(index));
    for (index, value) in values.iter_mut().enumerate() {
        *value = next(left[index], right[index], *value);
    }
    for (index, value) in values.into_iter().enumerate() {
        accumulator.set(index, value);
    }
    core::array::from_fn(|index| slice(accumulator, index))
}

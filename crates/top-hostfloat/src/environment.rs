// SPDX-License-Identifier: MPL-2.0
//! The canary of ADR-0068 section 2.3.

use core::hint::black_box;

use crate::{H32, H64};

/// Whether this thread rounds to nearest and keeps subnormal numbers now (crate note 6).
///
/// It computes six results that each wrong mode changes and compares their bits. The operands
/// pass through `black_box`, so that the compiler does not compute them itself. Rust defines
/// nothing under a wrong mode, so this is a good detector and not a proof.
#[must_use]
pub fn environment_holds() -> bool {
    let single = |bits| black_box(H32::from_bits(bits));
    let double = |bits| black_box(H64::from_bits(bits));
    let one = single(0x3F80_0000);
    let results = [
        // A subnormal operand read as zero.
        (single(0x0000_0001) * single(0x4B80_0000)).bits() == 0x0100_0000,
        // A subnormal result flushed to zero.
        (single(0x0080_0000) * single(0x3F00_0000)).bits() == 0x0040_0000,
        // Rounding up.
        (one + single(0x3380_0000)).bits() == 0x3F80_0000,
        // Rounding down or toward zero.
        (one + single(0x3440_0000)).bits() == 0x3F80_0002,
        (double(0x0000_0000_0000_0001) * double(0x4340_0000_0000_0000)).bits()
            == 0x0020_0000_0000_0000,
        (double(0x0010_0000_0000_0000) * double(0x3FE0_0000_0000_0000)).bits()
            == 0x0008_0000_0000_0000,
    ];
    black_box(results) == [true; 6]
}

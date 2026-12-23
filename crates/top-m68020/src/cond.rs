// SPDX-License-Identifier: MPL-2.0
//! Condition tests of `Bcc`, `DBcc`, `Scc` and `TRAPcc`.
//!
//! The four-bit condition field selects one of sixteen tests on the
//! condition codes. (Official \[2] section 3, the table "Conditional
//! tests".)
//!
//! ```text
//! 0000 T  true          1000 VC  !V
//! 0001 F  false         1001 VS  V
//! 0010 HI !C & !Z       1010 PL  !N
//! 0011 LS C | Z         1011 MI  N
//! 0100 CC !C            1100 GE  N == V
//! 0101 CS C             1101 LT  N != V
//! 0110 NE !Z            1110 GT  !Z & (N == V)
//! 0111 EQ Z             1111 LE  Z | (N != V)
//! ```

use crate::state::{CCR_C, CCR_N, CCR_V, CCR_Z};

/// Evaluates condition `condition` (the low four bits are used) against
/// the condition codes in `ccr`.
#[must_use]
pub const fn test(condition: u16, ccr: u16) -> bool {
    let carry = ccr & CCR_C != 0;
    let overflow = ccr & CCR_V != 0;
    let zero = ccr & CCR_Z != 0;
    let negative = ccr & CCR_N != 0;
    let base = match (condition >> 1) & 7 {
        0 => true,
        1 => !carry && !zero,
        2 => !carry,
        3 => !zero,
        4 => !overflow,
        5 => !negative,
        6 => negative == overflow,
        _ => !zero && negative == overflow,
    };
    base != (condition & 1 != 0)
}

// SPDX-License-Identifier: MPL-2.0
//! Waits between neighbouring instructions (`official` \[1] section 4.6).
//!
//! The processor has one pipeline, so most instructions take one clock. An
//! instruction waits one more clock in these cases:
//!
//! - It uses the register that the instruction just before it loaded from
//!   memory, or moved to the floating-point unit (sections 4.6.5, 7.5.2 and
//!   17.3). The wait of a data cache miss comes on top.
//! - It uses the data cache, and the instruction just before it stored to the
//!   data cache (section 4.6.7).
//!
//! The registers of the floating-point unit are compared after the layout
//! that `Status.FR` selects, which the manual does not state. It also does
//! not say whether a move from a coprocessor to a general register counts as
//! a load; here it does not. Both are part of U-5103.

use top_state::pod_struct;

use crate::{Op, decode, opcode, rd, rs, rt};

/// Clocks from an instruction that raises an exception to the fetch of the
/// first instruction of the handler (`official` \[1] section 4.7).
pub const EXCEPTION_CLOCKS: u32 = 2;

/// What the last instruction left behind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Interlock {
    /// General register that was loaded, as a bit mask.
    general: u32,
    /// Floating-point register that was loaded, as a bit mask.
    float: u32,
    /// The data cache was written.
    pub(crate) stored: bool,
}

impl Default for Interlock {
    fn default() -> Self {
        Self::blank()
    }
}

impl Interlock {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            general: 0,
            float: 0,
            stored: false,
        }
    }
}

pod_struct!(Interlock { 1 => general: u32, 2 => float: u32, 3 => stored: bool });

/// Bit of a floating-point register. Two numbers share one register when only
/// half of them are 64 bits wide.
const fn float_bit(full: bool, index: u32) -> u32 {
    1 << if full { index } else { index & !1 }
}

/// General registers that an instruction reads. Fields that the instruction
/// does not use are zero, and register 0 is never waited for.
const fn general_reads(word: u32) -> u32 {
    let (s, t) = (1 << rs(word), 1 << rt(word));
    match opcode(word) {
        // Branches that compare, loads that merge into the old value
        // (LDL, LDR, LWL, LWR), integer stores, SC, SCD and SD.
        0 | 4 | 5 | 20 | 21 | 26 | 27 | 34 | 38 | 40..=46 | 56 | 60 | 63 => s | t,
        // The other branches, immediates, loads, CACHE, and the stores of the
        // floating-point unit.
        1 | 6..=14 | 22..=25 | 32..=39 | 47..=49 | 52 | 53 | 55 | 57 | 61 => s,
        // Moves to a coprocessor.
        16 | 17 if matches!(rs(word), 4..=6) => t,
        _ => 0,
    }
}

/// Floating-point registers that an instruction reads.
const fn float_reads(word: u32, full: bool) -> u32 {
    let (first, second) = (float_bit(full, rd(word)), float_bit(full, rt(word)));
    match (opcode(word), rs(word)) {
        (57 | 61, _) => second,
        (17, 0 | 1) => first,
        (17, 16..=31) => match decode(word) {
            Op::FAdd | Op::FSub | Op::FMul | Op::FDiv | Op::FCmp => first | second,
            _ => first,
        },
        _ => 0,
    }
}

impl Interlock {
    /// The state after `word`; `stored` tells whether it wrote the data
    /// cache.
    #[must_use]
    pub const fn after(word: u32, full: bool, stored: bool) -> Self {
        let (mut general, mut float) = (0, 0);
        match (opcode(word), rs(word)) {
            (26 | 27 | 32..=39 | 48 | 52 | 55, _) => general = 1 << rt(word) & !1,
            (49 | 53, _) => float = float_bit(full, rt(word)),
            (17, 4 | 5) => float = float_bit(full, rd(word)),
            _ => {}
        }
        Self {
            general,
            float,
            stored,
        }
    }

    /// Whether `word` waits for the register that was loaded.
    #[must_use]
    pub const fn holds(&self, word: u32, full: bool) -> bool {
        // Most instructions do not follow a load.
        (self.general != 0 && self.general & general_reads(word) != 0)
            || (self.float != 0 && self.float & float_reads(word, full) != 0)
    }
}

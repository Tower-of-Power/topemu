// SPDX-License-Identifier: MPL-2.0
//! Interrupt control (crate header, quirk 3).
//!
//! `official (family)` \[1]: the scheme of the SM8502..SM8506. The
//! sources of the SM8521 and their order are U-4425.

use top_state::Pod;

/// Entries of the vector table at `1000h`.
pub const VECTORS: u8 = 16;
/// Maskable priority levels. Level 1 is the highest.
pub const MASKABLE_LEVELS: u8 = 14;
/// Vector index of the watchdog non-maskable interrupt on the family
/// parts.
pub const WATCHDOG_VECTOR: u8 = 14;
/// Vector index of the illegal-instruction non-maskable interrupt on the
/// family parts.
pub const ILLEGAL_INSTRUCTION_VECTOR: u8 = 15;

/// The lowest-priority level the PS0 interrupt mask lets through.
///
/// The data book's table gives codes `001` to `101` as 14, 12, 10, 8 and
/// 6 levels. It prints the last two rows with the same code; they are
/// taken as `110` = 4 and `111` = 2 from their order (`inferred`). The
/// row for `000` is blank in the copy read, so it gives `None` (U-4425).
#[must_use]
pub const fn recognised_levels(mask: u8) -> Option<u8> {
    match mask & 7 {
        1 => Some(14),
        2 => Some(12),
        3 => Some(10),
        4 => Some(8),
        5 => Some(6),
        6 => Some(4),
        7 => Some(2),
        _ => None,
    }
}

/// Enable and request bits, one per maskable source, as two registers
/// each. After reset the enables are zero. Which bit is which source on
/// the SM8521 is U-4425, so no request is dispatched from here yet.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct InterruptControl {
    #[id(1)]
    pub enable: [u8; 2],
    #[id(2)]
    pub request: [u8; 2],
}

impl InterruptControl {
    /// Whether an enabled request is pending in either register.
    #[must_use]
    pub const fn pending(self) -> bool {
        (self.enable[0] & self.request[0]) | (self.enable[1] & self.request[1]) != 0
    }
}

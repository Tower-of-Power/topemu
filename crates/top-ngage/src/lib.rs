// SPDX-License-Identifier: MPL-2.0
//! Nokia N-Gage and N-Gage QD clock and identity (ADR-0094).
//!
//! No registers at this boundary. Both decks share the 104 MHz grid.
//!
//! 1. One system timer tick takes exactly 1,625,000 processor clocks.
//! 2. The timer says nothing about panel refresh (U-5300). Neither the
//!    processor PLL setting nor the sleep clock is established (U-5302).
//!
//! # References
//!
//! - `docs/research/ngage/README.md:50-66` (CPU consensus, timer official).
//! - `docs/research/ngage/plan.md:75,128` (gap 9, F-11).
#![no_std]
#![forbid(unsafe_code)]

pub use top_time::NgageTimebase;

/// Machine tag for both decks. The first machine layout owns the lock.
pub const MACHINE_TAG: [u8; 4] = *b"NGAG";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deck_identity_and_timer() {
        assert_eq!(MACHINE_TAG, *b"NGAG");
        assert_eq!(NgageTimebase::REFERENCE_DOMAIN as u8, 31);
        assert_eq!(NgageTimebase::REVISION, 1);
        assert_eq!(
            NgageTimebase::SYSTEM_TICK * 64,
            NgageTimebase::TICKS_PER_SECOND
        );
    }
}

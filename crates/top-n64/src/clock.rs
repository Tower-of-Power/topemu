// SPDX-License-Identifier: MPL-2.0
//! Clock tree as exact rationals (quirks 1 and 2 of the crate header).
//!
//! A rational is `(numerator, denominator)` in hertz.

/// NTSC colour subcarrier: 315/88 MHz.
pub const NTSC_SUBCARRIER: (u64, u64) = (315_000_000, 88);

/// NTSC video clock: the subcarrier times 13.6, about 48 681 818.18 Hz
/// (`derived` from \[3]). The development kit's constant, 48 681 812, is a
/// rounded value (`doc-recalled`).
pub const NTSC_VIDEO: (u64, u64) = (535_500_000, 11);

/// PAL video clock: 4 433 618.75 Hz times 11.2, exactly 49 656 530 Hz
/// (`derived` from \[3]).
pub const PAL_VIDEO: (u64, u64) = (49_656_530, 1);

/// MPAL video clock: the PAL-M subcarrier (227.25 times the line rate of
/// 4 500 000 / 286 Hz) times 13.6, about 48 628 321.68 Hz (`derived` from
/// \[3]). The development kit's constant is 48 628 316 (`doc-recalled`).
pub const MPAL_VIDEO: (u64, u64) = (6_953_850_000, 143);

/// RCP clock (`doc-recalled` \[2]).
pub const RCP_HZ: u64 = 62_500_000;

/// Processor pipeline clock: the RCP clock times 3/2 (`doc-verified` \[2]).
pub const CPU_HZ: u64 = 93_750_000;

/// The smallest tick both clocks divide: one processor clock is 2 ticks and
/// one RCP clock is 3 (plan decision D13).
pub const MASTER_HZ: u64 = 187_500_000;

/// Master ticks per processor clock.
pub const TICKS_PER_CPU_CLOCK: u64 = MASTER_HZ / CPU_HZ;

/// Master ticks per RCP clock.
pub const TICKS_PER_RCP_CLOCK: u64 = MASTER_HZ / RCP_HZ;

const _: () = assert!(TICKS_PER_CPU_CLOCK == 2 && TICKS_PER_RCP_CLOCK == 3);

/// Television standard of a console.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Standard {
    #[default]
    Ntsc = 0,
    Pal = 1,
    Mpal = 2,
}

impl Standard {
    /// The video clock of the standard.
    #[must_use]
    pub const fn video_clock(self) -> (u64, u64) {
        match self {
            Self::Ntsc => NTSC_VIDEO,
            Self::Pal => PAL_VIDEO,
            Self::Mpal => MPAL_VIDEO,
        }
    }
}

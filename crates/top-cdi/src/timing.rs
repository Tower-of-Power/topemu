// SPDX-License-Identifier: MPL-2.0
//! Clock tree of a CD-i player as exact rationals.
//!
//! # Clock map
//!
//! ```text
//! video crystal ──► MCD212 CLK ──► pixel clocks (CLK/4, CLK/2)
//!                 └► SCC68070 oscillator input
//!                       ├─ /2   processor, MMU, DMA
//!                       ├─ /4   UART, I²C
//!                       └─ /192 timer tick
//! disc: 75 sectors per second, 44 100 Hz audio (its own crystal)
//! ```
//!
//! | Player | Crystal | Lines per field | Field rate without interlace |
//! |---|---|---|---|
//! | 50 Hz | 30 000 000 Hz | 312 | 15 625 / 312 Hz |
//! | 60 Hz | 4 320 000 000 / 143 Hz | 262 | 4 500 000 / (286 × 262) Hz |
//!
//! # Behaviour and quirks
//!
//! 1. **One line is 1920 crystal periods**: 960 processor clocks and exactly
//!    10 timer ticks, at either crystal. Inferred from the two datasheets.
//! 2. **60 Hz crystal.** The datasheets print 30.2097 MHz. The rational used
//!    here is the colour television line rate times 1920. Inferred; the real
//!    value per board is [U-4670].
//! 3. **Processor clock.** Measured as crystal / 2 on a later board \[3];
//!    assumed for Mono-I ([U-4670]).
//! 4. **Disc.** The disc side runs from its own crystal. Sector and sample
//!    rates are exact in disc time; the ratio between the disc crystal and
//!    the video crystal is not locked, and this model treats both as ideal.
//! 5. **ADPCM rates.** 37 800 Hz and 18 900 Hz are 6/7 and 3/7 of 44 100 Hz.
//!    Official rates \[4]; the ratios are arithmetic.
//!
//! # References
//!
//! - \[1] Motorola, *MCD212*, MCD212/D rev 0, 1995, §5.2–5.3.
//! - \[2] Philips, *SCC68070 Product specification*, April 1993, §5.13.
//! - \[3] Retrostuff, clock measurements on a CDI 470.
//!   <https://retrostuff.org/?p=3327>
//! - \[4] *CD-i Full Functional Specification* (Green Book), chapter IV.
//!
//! [U-4670]: ../../../docs/unknowns/U-4670-cdi-crystal-per-board.md

use top_mcd212::timing::{
    CLK_PER_LINE_30, CRYSTAL_30_60HZ_HZ, CRYSTAL_30_HZ, LINES_PER_FIELD_50HZ, LINES_PER_FIELD_60HZ,
};
use top_scc68070::timing::{OSC_PER_CPU_CLOCK, OSC_PER_TIMER_TICK};

/// Television standard of a player.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Standard {
    /// 625 lines, 50 Hz.
    Hz50,
    /// 525 lines, 60 Hz.
    Hz60,
}

impl Standard {
    /// Video crystal in hertz, numerator then denominator.
    #[must_use]
    pub const fn crystal_hz(self) -> (u64, u64) {
        match self {
            Self::Hz50 => CRYSTAL_30_HZ,
            Self::Hz60 => CRYSTAL_30_60HZ_HZ,
        }
    }

    /// Processor clock in hertz, numerator then denominator (quirk 3).
    #[must_use]
    pub const fn cpu_hz(self) -> (u64, u64) {
        let (numerator, denominator) = self.crystal_hz();
        (numerator, denominator * OSC_PER_CPU_CLOCK as u64)
    }

    /// Lines per field without interlace.
    #[must_use]
    pub const fn lines_per_field(self) -> u32 {
        match self {
            Self::Hz50 => LINES_PER_FIELD_50HZ,
            Self::Hz60 => LINES_PER_FIELD_60HZ,
        }
    }

    /// Crystal periods in one field without interlace.
    #[must_use]
    pub const fn crystal_periods_per_field(self) -> u32 {
        self.lines_per_field() * CRYSTAL_PERIODS_PER_LINE
    }
}

/// Quirk 1.
pub const CRYSTAL_PERIODS_PER_LINE: u32 = CLK_PER_LINE_30;
pub const CPU_CLOCKS_PER_LINE: u32 = CRYSTAL_PERIODS_PER_LINE / OSC_PER_CPU_CLOCK;
pub const TIMER_TICKS_PER_LINE: u32 = CRYSTAL_PERIODS_PER_LINE / OSC_PER_TIMER_TICK;

/// Disc sectors per second.
pub const SECTORS_PER_SECOND: u32 = 75;
/// Audio output rate in hertz.
pub const AUDIO_HZ: u32 = 44_100;
/// ADPCM sample rates in hertz: levels A and B, level C.
pub const ADPCM_HIGH_HZ: u32 = 37_800;
pub const ADPCM_LOW_HZ: u32 = 18_900;
/// Output samples per ADPCM sample, numerator then denominator (quirk 5).
pub const ADPCM_HIGH_RATIO: (u32, u32) = (7, 6);
pub const ADPCM_LOW_RATIO: (u32, u32) = (7, 3);
/// Stereo samples of CD audio in one sector.
pub const AUDIO_FRAMES_PER_SECTOR: u32 = AUDIO_HZ / SECTORS_PER_SECOND;

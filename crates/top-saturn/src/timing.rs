// SPDX-License-Identifier: MPL-2.0
//! Clock tree and raster constants of the Saturn board.
//!
//! The system clock drives both SH-2s, the SCU and both video chips. It has
//! two rates per video standard, selected by the SMPC clock change commands
//! so that a line has the same duration in the 320-dot and 352-dot modes:
//! 1708 or 1820 system clocks per line. The NTSC 352 clock is eight times
//! the colour subcarrier; the NTSC 320 clock is that times 61 / 65. The PAL
//! clocks are 1820 and 1708 times the 15,625 Hz line rate. Official \[3] p. 3
//! of the crate header for the rounded values; the exact rationals below are
//! derived and stay open as U-4800.
//!
//! The audio clock (22.5792 MHz = 512 x 44,100 Hz, the 68EC000 at half of
//! it) and the SMPC clocks are independent crystals. Official for the audio
//! values (SCSP manual); reading for the SMPC values.

/// A frequency in hertz as an exact rational.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Hertz {
    pub numerator: u64,
    pub denominator: u64,
}

/// Video standard of the console.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Standard {
    Ntsc,
    Pal,
}

/// The two system clock rates, named by the active width they give.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockMode {
    Dots320,
    Dots352,
}

/// A system clock selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemClock {
    pub standard: Standard,
    pub mode: ClockMode,
}

impl SystemClock {
    /// The clock after power-on: the 320-dot rate. Official \[3] p. 3.
    #[must_use]
    pub const fn power_on(standard: Standard) -> Self {
        Self {
            standard,
            mode: ClockMode::Dots320,
        }
    }

    /// Frequency of the system clock (U-4800 for the exactness).
    #[must_use]
    pub const fn frequency(self) -> Hertz {
        match (self.standard, self.mode) {
            (Standard::Ntsc, ClockMode::Dots352) => Hertz {
                numerator: 315_000_000,
                denominator: 11,
            },
            (Standard::Ntsc, ClockMode::Dots320) => Hertz {
                numerator: 3_843_000_000,
                denominator: 143,
            },
            (Standard::Pal, ClockMode::Dots352) => Hertz {
                numerator: 28_437_500,
                denominator: 1,
            },
            (Standard::Pal, ClockMode::Dots320) => Hertz {
                numerator: 26_687_500,
                denominator: 1,
            },
        }
    }

    /// System clocks per line.
    #[must_use]
    pub const fn clocks_per_line(self) -> u32 {
        match self.mode {
            ClockMode::Dots320 => 1708,
            ClockMode::Dots352 => 1820,
        }
    }

    /// Lines per field without interlace. With interlace a frame has one
    /// line less than two such fields.
    #[must_use]
    pub const fn lines_per_field(self) -> u32 {
        match self.standard {
            Standard::Ntsc => 263,
            Standard::Pal => 313,
        }
    }
}

/// System clocks per dot at the normal dot clock.
pub const CLOCKS_PER_DOT: u32 = 4;
/// System clocks per dot in the high-resolution modes.
pub const CLOCKS_PER_DOT_HIGH: u32 = 2;
/// System clocks per SCU DSP instruction. Reading of the SCU manual.
pub const CLOCKS_PER_DSP_STEP: u32 = 2;
/// SCSP master clock in hertz.
pub const SCSP_HZ: u32 = 22_579_200;
/// Sound processor clock in hertz.
pub const M68000_HZ: u32 = SCSP_HZ / 2;
/// Audio sample rate in hertz.
pub const SAMPLE_HZ: u32 = 44_100;
/// SMPC program clock in hertz. Reading of the SMPC manual.
pub const SMPC_HZ: u32 = 4_000_000;
/// SMPC real-time clock crystal in hertz.
pub const RTC_HZ: u32 = 32_768;
/// CD sectors per second at the drive's double speed.
pub const CD_SECTORS_PER_SECOND: u32 = 150;

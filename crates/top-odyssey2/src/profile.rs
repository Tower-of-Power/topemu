// SPDX-License-Identifier: MPL-2.0
//! Console models, video standards and the family clock grid. Note
//! numbers refer to the crate header.

/// Console models of milestone M1.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Model {
    /// Magnavox Odyssey², North America.
    #[default]
    Odyssey2,
    /// Philips Videopac G7000 and its rebadged relatives, Europe.
    VideopacG7000,
    /// Philips C52, France: the G7000 board with its own firmware.
    PhilipsC52,
    /// Philips Odyssey, Brazil (note 8, U-4180).
    OdysseyBrazil,
}

impl Model {
    /// The scanning standard of the model's board.
    #[must_use]
    pub const fn video_standard(self) -> VideoStandard {
        match self {
            Self::Odyssey2 => VideoStandard::Ntsc,
            Self::VideopacG7000 | Self::PhilipsC52 => VideoStandard::Pal,
            Self::OdysseyBrazil => VideoStandard::PalM,
        }
    }

    /// The firmware dump the model needs.
    #[must_use]
    pub const fn firmware(self) -> Firmware {
        match self {
            // The Brazilian firmware is assumed to be the North American
            // one (U-4180).
            Self::Odyssey2 | Self::VideopacG7000 | Self::OdysseyBrazil => Firmware::Standard,
            Self::PhilipsC52 => Firmware::C52,
        }
    }
}

/// Firmware dumps of milestone M1, each 1,024 bytes.
///
/// Their SHA-1 identities are pinned by plan ticket FW from dumps; no
/// hash is written here before that, because the only values on record
/// are unverified.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Firmware {
    /// Odyssey² and Videopac G7000.
    Standard,
    /// Philips C52.
    C52,
}

/// Scanning and colour standard.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VideoStandard {
    /// 262 lines, 8244.
    #[default]
    Ntsc,
    /// 312 lines, 8245.
    Pal,
    /// NTSC scanning with PAL colour encoding (Brazil). Timing as
    /// [`VideoStandard::Ntsc`] until U-4180 is settled.
    PalM,
}

impl VideoStandard {
    /// The clock grid of the standard.
    #[must_use]
    pub const fn clock(self) -> Clock {
        match self {
            Self::Ntsc | Self::PalM => Clock::NTSC,
            Self::Pal => Clock::PAL,
        }
    }
}

/// The family time grid for one standard (plan decision D4). All periods
/// are in ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Clock {
    /// Ticks per second as a fraction: numerator.
    pub ticks_per_second_numerator: u64,
    /// Ticks per second as a fraction: denominator.
    pub ticks_per_second_denominator: u64,
    /// One period of the 8048's oscillator input.
    pub oscillator: u32,
    /// One machine cycle: 15 oscillator periods.
    pub machine_cycle: u32,
    /// One video chip clock.
    pub video_clock: u32,
    /// One scan line: 228 video chip clocks.
    pub line: u32,
    /// Lines per frame.
    pub lines: u32,
}

impl Clock {
    /// NTSC: 3 ticks per period of the 315/44 MHz crystal, that is
    /// 945/44 MHz. The oscillator input is 3/4 of the crystal (U-4181).
    pub const NTSC: Self = Self {
        ticks_per_second_numerator: 945_000_000,
        ticks_per_second_denominator: 44,
        oscillator: 4,
        machine_cycle: 60,
        video_clock: 6,
        line: 1_368,
        lines: 262,
    };

    /// PAL: 1 tick per period of the 17.734475 MHz crystal.
    pub const PAL: Self = Self {
        ticks_per_second_numerator: 17_734_475,
        ticks_per_second_denominator: 1,
        oscillator: 3,
        machine_cycle: 45,
        video_clock: 5,
        line: 1_140,
        lines: 312,
    };

    /// Ticks per frame.
    #[must_use]
    pub const fn frame(self) -> u32 {
        self.line * self.lines
    }

    /// Video chip clocks per machine cycle: 10 on NTSC, 9 on PAL.
    #[must_use]
    pub const fn video_clocks_per_cycle(self) -> u32 {
        self.machine_cycle / self.video_clock
    }
}

const _: () = {
    assert!(Clock::NTSC.machine_cycle == 15 * Clock::NTSC.oscillator);
    assert!(Clock::PAL.machine_cycle == 15 * Clock::PAL.oscillator);
    assert!(Clock::NTSC.line == 228 * Clock::NTSC.video_clock);
    assert!(Clock::PAL.line == 228 * Clock::PAL.video_clock);
    assert!(Clock::NTSC.video_clocks_per_cycle() == 10);
    assert!(Clock::PAL.video_clocks_per_cycle() == 9);
};

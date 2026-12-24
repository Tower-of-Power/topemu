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
    /// The clock grid of the model.
    #[must_use]
    pub const fn clock(self) -> Clock {
        match self {
            Self::PhilipsC52 => Clock::C52,
            _ => self.video_standard().clock(),
        }
    }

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

/// Firmware dumps of milestone M1, each 1,024 bytes. Their identities are
/// those of the reference's machine definitions (crate reference 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Firmware {
    /// Odyssey² and Videopac G7000.
    Standard,
    /// Philips C52.
    C52,
}

impl Firmware {
    /// SHA-1 of the dump.
    #[must_use]
    pub const fn sha1(self) -> &'static str {
        match self {
            Self::Standard => "b2e1955d957a475de2411770452eff4ea19f4cee",
            Self::C52 => "a6120aed50831c9c0d95dbdf707820f601d9452e",
        }
    }
}

/// SHA-1 of the 512-byte character ROM inside the video chip.
pub const CHARACTER_ROM_SHA1: &str = "415382715455b47b69401b3d60bd8f0036dd7fef";

/// Scanning and colour standard.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VideoStandard {
    /// 263 lines, 8244.
    #[default]
    Ntsc,
    /// 313 lines, 8245.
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
    /// Half a video chip clock, the video chip's unit of time.
    pub half_dot: u32,
    /// One scan line: 455 (8244) or 456 (8245) half dots.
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
        half_dot: 3,
        line: 1_365,
        lines: 263,
    };

    /// PAL: 2 ticks per period of the 17.734475 MHz crystal.
    pub const PAL: Self = Self {
        ticks_per_second_numerator: 35_468_950,
        ticks_per_second_denominator: 1,
        oscillator: 6,
        machine_cycle: 90,
        half_dot: 5,
        line: 2_280,
        lines: 313,
    };

    /// The C52: PAL with a 17.812 MHz crystal.
    pub const C52: Self = Self {
        ticks_per_second_numerator: 35_624_000,
        ..Self::PAL
    };

    /// Ticks per frame.
    #[must_use]
    pub const fn frame(self) -> u32 {
        self.line * self.lines
    }

    /// Half dots per machine cycle: 20 on NTSC, 18 on PAL.
    #[must_use]
    pub const fn half_dots_per_cycle(self) -> u32 {
        self.machine_cycle / self.half_dot
    }
}

const _: () = {
    assert!(Clock::NTSC.machine_cycle == 15 * Clock::NTSC.oscillator);
    assert!(Clock::PAL.machine_cycle == 15 * Clock::PAL.oscillator);
    assert!(Clock::NTSC.line == 455 * Clock::NTSC.half_dot);
    assert!(Clock::PAL.line == 456 * Clock::PAL.half_dot);
    assert!(Clock::NTSC.half_dots_per_cycle() * Clock::NTSC.half_dot == 60);
    assert!(Clock::PAL.half_dots_per_cycle() * Clock::PAL.half_dot == 90);
};

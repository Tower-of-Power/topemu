// SPDX-License-Identifier: MPL-2.0
//! Console models, video standards and the family clock grid. Note
//! numbers refer to the crate header.
//!
//! ## Firmware map
//!
//! 1. Each 8048 executes 1,024 bytes at `$000–$3FF`. Odyssey² and G7000
//!    share a mask image. C52, G7400 and JO7400 each have a distinct one.
//!    Brazil follows Odyssey² provisionally (note 8, U-4180). \[1\]
//! 2. Every board needs the 512-byte 8244/8245 character generator.
//!    Both Plus boards also need the 2,560-byte EF9341 table. Neither
//!    table occupies processor addresses. \[2\]\[3\]
//! 3. Only a fitted Voice adds the two module ROMs on its speech bus
//!    (note 11). Cartridge speech is separate. \[4\]
//!
//! ## Evidence and known unknowns
//!
//! On 2026-12-27 the lengths, SHA-1 and CRC-32 were recomputed from
//! the owner's images. Loose and archived copies of all four processor
//! ROMs agree. For both generators and both Voice ROMs the owner's
//! archive members agree with the reference (single-source, MAME).
//! The 8244/8245 table differs from `O2Hawk`'s (U-4195). The EF9341 image
//! is a data-sheet reconstruction (U-4207). Neither establishes what
//! every silicon revision contains.
//!
//! ## References
//!
//! MAME at `43299ee947b34307404b8c726a19cefd1357d1ad`:
//!
//! 1. `src/mame/philips/odyssey2.cpp:908-932` (8048 images).
//! 2. `src/devices/video/i8244.cpp:105-109` (8244/8245 characters).
//! 3. `src/devices/video/ef9340_1.cpp:47-50` (EF9341 characters).
//! 4. `hash/videopac.xml:1686-1695` (The Voice).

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

/// Boards that require an additional character ROM (see [`crate::plus`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlusModel {
    VideopacG7400,
    Jopac,
}

impl PlusModel {
    /// Identity of the 8048 mask ROM.
    #[must_use]
    pub const fn firmware(self) -> Firmware {
        match self {
            Self::VideopacG7400 => Firmware::G7400,
            Self::Jopac => Firmware::Jopac,
        }
    }
}

/// A powered board. Only the base models can launch with two ROMs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleModel {
    Base(Model),
    Plus(PlusModel),
}

impl PartialEq<Model> for ConsoleModel {
    fn eq(&self, other: &Model) -> bool {
        *self == Self::Base(*other)
    }
}

impl ConsoleModel {
    #[must_use]
    pub const fn video_standard(self) -> VideoStandard {
        match self {
            Self::Base(model) => model.video_standard(),
            Self::Plus(_) => VideoStandard::Pal,
        }
    }

    #[must_use]
    pub const fn firmware(self) -> Firmware {
        match self {
            Self::Base(model) => model.firmware(),
            Self::Plus(model) => model.firmware(),
        }
    }
}

/// The four 1,024-byte processor images in the owner's collection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Firmware {
    /// Odyssey² and Videopac G7000 (`o2bios.rom`, CRC-32 `8016a315`).
    Standard,
    /// Philips C52 (`c52.rom`, CRC-32 `a318e8d6`).
    C52,
    /// Philips Videopac+ G7400 (`g7400.bin`, CRC-32 `e20a9f41`).
    G7400,
    /// Brandt Jopac JO7400 (`jopac.bin`, CRC-32 `11647ca5`).
    Jopac,
}

impl Firmware {
    /// Every known console firmware identity.
    pub const ALL: [Self; 4] = [Self::Standard, Self::C52, Self::G7400, Self::Jopac];

    /// SHA-1 of the uncompressed mask ROM.
    #[must_use]
    pub const fn sha1(self) -> &'static str {
        match self {
            Self::Standard => "b2e1955d957a475de2411770452eff4ea19f4cee",
            Self::C52 => "a6120aed50831c9c0d95dbdf707820f601d9452e",
            Self::G7400 => "5130243429b40b01a14e1304d0394b8459a6fbae",
            Self::Jopac => "54b8d2c1317628de51a85fc1c424423a986775e4",
        }
    }
}

/// SHA-1 of the 512-byte character ROM inside the video chip
/// (CRC-32 `b46a3f31`, U-4195).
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

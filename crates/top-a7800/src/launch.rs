// SPDX-License-Identifier: MPL-2.0
//! Boot firmware roles and the reasons a console refuses to power on.

use core::fmt;

use top_cart::a7800::BoardConfig;
use top_state::StateError;
use top_time::A7800TimingProfile;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BiosRole {
    Ntsc,
    Pal,
}

impl BiosRole {
    /// The role a console of this region boots from.
    #[must_use]
    pub const fn for_region(region: A7800TimingProfile) -> Self {
        match region {
            A7800TimingProfile::Ntsc => Self::Ntsc,
            A7800TimingProfile::Pal => Self::Pal,
        }
    }

    /// The firmware catalogue role.
    #[must_use]
    pub const fn slot(self) -> &'static str {
        match self {
            Self::Ntsc => "a7800-ntsc-bios",
            Self::Pal => "a7800-pal-bios",
        }
    }

    /// Bytes in the role's image.
    #[must_use]
    pub const fn image_len(self) -> usize {
        match self {
            Self::Ntsc => 4096,
            Self::Pal => 16384,
        }
    }

    pub(crate) const fn sha1(self) -> [u8; 20] {
        match self {
            Self::Ntsc => [
                0xd9, 0xd1, 0x34, 0xbb, 0x6b, 0x36, 0x90, 0x7c, 0x61, 0x5a, 0x59, 0x4c, 0xc7, 0x68,
                0x8f, 0x7b, 0xfc, 0xef, 0x5b, 0x43,
            ],
            Self::Pal => [
                0x5a, 0x14, 0x01, 0x36, 0xa1, 0x6d, 0x1d, 0x83, 0xe4, 0xff, 0x32, 0xa1, 0x94, 0x09,
                0xca, 0x37, 0x6a, 0x8d, 0xf8, 0x74,
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    BiosMissing(BiosRole),
    BiosWrong(BiosRole),
    BiosAmbiguous(BiosRole),
    UnsupportedScheme(BoardConfig),
    CartConfiguration(top_cart::a7800::Malformed),
    CompatibilityCart(top_cart::A2600MapperError),
    BatterySize {
        expected: Option<usize>,
        actual: usize,
    },
    EepromSize {
        expected: Option<usize>,
        actual: usize,
    },
    UnsupportedController {
        port: u8,
        controller: top_cart::a7800::Controller,
    },
    HscRomMissing,
    HscRomWrong,
    HscRomAmbiguous,
    HscSramSize(usize),
    State(StateError),
}

impl fmt::Display for PowerOnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BiosMissing(role) => write!(f, "BIOS missing: requires {}", role.slot()),
            Self::BiosWrong(role) => write!(
                f,
                "no candidate matches the {} length and SHA-1",
                role.slot()
            ),
            Self::BiosAmbiguous(role) => write!(f, "multiple candidates match {}", role.slot()),
            Self::UnsupportedScheme(config) => {
                write!(f, "unsupported Atari 7800 cartridge scheme: {config:?}")
            }
            Self::CartConfiguration(error) => {
                write!(f, "invalid Atari 7800 cartridge configuration: {error:?}")
            }
            Self::CompatibilityCart(error) => error.fmt(f),
            Self::BatterySize { expected, actual } => write!(
                f,
                "cartridge battery image has {actual} bytes, expected {expected:?}"
            ),
            Self::EepromSize { expected, actual } => write!(
                f,
                "controller EEPROM image has {actual} bytes, expected {expected:?}"
            ),
            Self::UnsupportedController { port, controller } => write!(
                f,
                "unsupported Atari 7800 controller on port {port}: {controller:?}"
            ),
            Self::HscRomMissing => f.write_str("HSC firmware missing: requires a7800-hsc-rom"),
            Self::HscRomWrong => {
                f.write_str("no candidate matches the a7800-hsc-rom length and SHA-1")
            }
            Self::HscRomAmbiguous => f.write_str("multiple candidates match a7800-hsc-rom"),
            Self::HscSramSize(actual) => {
                write!(f, "HSC SRAM image has {actual} bytes, expected 2048")
            }
            Self::State(error) => write!(f, "Atari 7800 state setup failed: {error:?}"),
        }
    }
}

impl core::error::Error for PowerOnError {}

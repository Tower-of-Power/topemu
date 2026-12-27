// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` models, field rates and firmware sockets.
//!
//! The console was sold in a 60 Hz version with a TMS9928A and in a 50 Hz
//! version with a TMS9929A and a different firmware image. Both have 1 KiB of
//! RAM, two controller ports, one cartridge slot and one expansion
//! connector. See the board specification in `lib.rs`.

use core::{fmt, str::FromStr};

use top_state::pod_enum;

use crate::cart::CartridgeError;

/// Physical console, independent of the field rate.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Model {
    #[default]
    ColecoVision,
}

impl FromStr for Model {
    type Err = LaunchError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        if name.eq_ignore_ascii_case("ColecoVision") {
            Ok(Self::ColecoVision)
        } else {
            Err(LaunchError::UnsupportedModel)
        }
    }
}

/// Field rate of the console, which fixes the video chip fitted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum VideoStandard {
    /// 60 Hz console with a TMS9928A: 262 lines per field.
    #[default]
    Ntsc = 0,
    /// 50 Hz console with a TMS9929A: 313 lines per field.
    Pal = 1,
}

pod_enum!(VideoStandard: u8 { Ntsc = 0, Pal = 1 });

/// Recorded console firmware identity for a given field rate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirmwareImage {
    /// Field rate this image is recorded for.
    pub video: VideoStandard,
    /// Required size in bytes.
    pub len: usize,
    /// SHA-1 digest of the image.
    pub sha1: [u8; 20],
    /// Human-readable description of the image revision.
    pub revision: &'static str,
}

/// Recorded firmware images accepted by the console profiles.
///
/// - 60 Hz original (OS 7): `consensus` of MAME and `openMSX`
///   (`docs/research/coleco/README.md` §1.9,
///   `crates/top-content/src/firmware.rs:702`).
/// - 50 Hz European firmware: `single-source` (MAME)
///   (`docs/research/coleco/README.md` §1.9).
pub const RECORDED_FIRMWARE: &[FirmwareImage] = &[
    FirmwareImage {
        video: VideoStandard::Ntsc,
        len: crate::memory::FIRMWARE_LEN,
        sha1: [
            0x45, 0xbe, 0xdc, 0x4c, 0xbd, 0xea, 0xc6, 0x6c, 0x7d, 0xf5, 0x9e, 0x9e, 0x59, 0x91,
            0x95, 0xc7, 0x78, 0xd8, 0x6a, 0x92,
        ],
        revision: "Original (60 Hz)",
    },
    FirmwareImage {
        video: VideoStandard::Pal,
        len: crate::memory::FIRMWARE_LEN,
        sha1: [
            0x16, 0x00, 0x77, 0xaf, 0xb1, 0x39, 0x94, 0x37, 0x25, 0xc6, 0x34, 0xd6, 0x53, 0x98,
            0x98, 0xdb, 0x59, 0xf3, 0x36, 0x57,
        ],
        revision: "European (50 Hz)",
    },
];

impl VideoStandard {
    /// Recorded firmware images for this field rate.
    pub fn recorded_firmware(self) -> impl Iterator<Item = &'static FirmwareImage> {
        RECORDED_FIRMWARE
            .iter()
            .filter(move |image| image.video == self)
    }

    /// Whether an image with the given SHA-1 digest is recorded for this
    /// field rate.
    #[must_use]
    pub fn accepts_firmware_sha1(self, sha1: [u8; 20]) -> bool {
        self.recorded_firmware().any(|image| image.sha1 == sha1)
    }
}

/// Firmware sockets of the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareRole {
    /// The 8 KiB console ROM at `$0000–1FFF`.
    Console,
}

/// Board-level launch errors after content resolution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    Cartridge(CartridgeError),
    /// The external A/V source needs its own powered cartridge board.
    MissingExpansionUnit,
    UnsupportedModel,
    MissingFirmware {
        role: FirmwareRole,
    },
    WrongFirmwareSize {
        role: FirmwareRole,
        actual: usize,
        expected: usize,
    },
}

impl fmt::Display for LaunchError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cartridge(error) => fmt::Display::fmt(error, out),
            Self::MissingExpansionUnit => out.write_str("missing Expansion Module #1 board"),
            Self::UnsupportedModel => out.write_str("unsupported ColecoVision model"),
            Self::MissingFirmware { role } => write!(out, "missing {role:?} firmware"),
            Self::WrongFirmwareSize {
                role,
                actual,
                expected,
            } => write!(
                out,
                "{role:?} firmware has {actual} bytes, expected {expected}"
            ),
        }
    }
}

impl core::error::Error for LaunchError {}

impl From<CartridgeError> for LaunchError {
    fn from(error: CartridgeError) -> Self {
        Self::Cartridge(error)
    }
}

/// Model and field rate for one power cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardProfile {
    model: Model,
    video: VideoStandard,
}

impl Default for BoardProfile {
    /// The 60 Hz console.
    fn default() -> Self {
        Self::new(Model::ColecoVision, VideoStandard::Ntsc)
    }
}

impl BoardProfile {
    #[must_use]
    pub const fn new(model: Model, video: VideoStandard) -> Self {
        Self { model, video }
    }

    #[must_use]
    pub const fn model(self) -> Model {
        self.model
    }

    #[must_use]
    pub const fn video(self) -> VideoStandard {
        self.video
    }

    /// Fitted static RAM in bytes.
    #[must_use]
    pub const fn ram_len(self) -> usize {
        crate::memory::RAM_LEN
    }

    #[must_use]
    pub const fn controller_ports(self) -> usize {
        2
    }

    /// Whether an image with the given SHA-1 digest is recorded for this
    /// profile's field rate.
    #[must_use]
    pub fn accepts_firmware_sha1(self, sha1: [u8; 20]) -> bool {
        self.video.accepts_firmware_sha1(sha1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NTSC_SHA1: [u8; 20] = [
        0x45, 0xbe, 0xdc, 0x4c, 0xbd, 0xea, 0xc6, 0x6c, 0x7d, 0xf5, 0x9e, 0x9e, 0x59, 0x91, 0x95,
        0xc7, 0x78, 0xd8, 0x6a, 0x92,
    ];
    const PAL_SHA1: [u8; 20] = [
        0x16, 0x00, 0x77, 0xaf, 0xb1, 0x39, 0x94, 0x37, 0x25, 0xc6, 0x34, 0xd6, 0x53, 0x98, 0x98,
        0xdb, 0x59, 0xf3, 0x36, 0x57,
    ];

    #[test]
    fn each_profile_accepts_only_its_recorded_firmware() {
        let ntsc = BoardProfile::new(Model::ColecoVision, VideoStandard::Ntsc);
        let pal = BoardProfile::new(Model::ColecoVision, VideoStandard::Pal);

        assert!(ntsc.accepts_firmware_sha1(NTSC_SHA1));
        assert!(!ntsc.accepts_firmware_sha1(PAL_SHA1));
        assert!(!ntsc.accepts_firmware_sha1([0; 20]));

        assert!(pal.accepts_firmware_sha1(PAL_SHA1));
        assert!(!pal.accepts_firmware_sha1(NTSC_SHA1));
        assert!(!pal.accepts_firmware_sha1([0; 20]));

        for image in RECORDED_FIRMWARE {
            assert_eq!(image.len, crate::memory::FIRMWARE_LEN);
        }
        assert_eq!(VideoStandard::Ntsc.recorded_firmware().count(), 1);
        assert_eq!(VideoStandard::Pal.recorded_firmware().count(), 1);
    }
}

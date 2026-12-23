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
}

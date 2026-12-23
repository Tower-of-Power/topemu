// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS board, video standards, boot choices and firmware sockets.
//! The console has 64 KiB of fitted RAM and two controller jacks.
//! See the board spec in `top-machine-a8/src/lib.rs`.

use core::{fmt, str::FromStr};

/// Physical motherboard, independent of TV standard and firmware.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Model {
    #[default]
    Xegs,
}

impl FromStr for Model {
    type Err = LaunchError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            name if name.eq_ignore_ascii_case("XEGS") => Ok(Self::Xegs),
            _ => Err(LaunchError::UnsupportedModel),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VideoStandard {
    #[default]
    Ntsc,
    Pal,
}

impl VideoStandard {
    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        match self {
            Self::Ntsc => 161_079_525,
            Self::Pal => 159_610_272,
        }
    }

    #[must_use]
    pub const fn field_ticks(self) -> u64 {
        match self {
            Self::Ntsc => 2_688_120,
            Self::Pal => 3_201_120,
        }
    }
}

/// What the built-in firmware should see on the console inputs at boot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Boot {
    #[default]
    BasicOff,
    Basic,
    Game,
}

/// Normalized firmware sockets. The self-test bytes are part of the OS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirmwareRole {
    Os,
    Basic,
    Game,
}

/// Board-level launch errors after content resolution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    Cartridge(top_cart::a8::CartridgeError),
    UnsupportedModel,
    InvalidRamProfile {
        model: Model,
        kib: u16,
    },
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
            Self::UnsupportedModel => out.write_str("unsupported Atari XEGS model"),
            Self::InvalidRamProfile { model, kib } => {
                write!(out, "{model:?} does not support {kib} KiB RAM")
            }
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

impl core::error::Error for LaunchError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Cartridge(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResetCircuit {
    HardwareReset,
}

/// Video standard and fixed motherboard wiring for the power cycle.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BoardProfile {
    video: VideoStandard,
}

impl BoardProfile {
    /// Resolve the console profile with its fixed 64 KiB of DRAM.
    ///
    /// # Errors
    ///
    /// Rejects an explicitly requested capacity other than 64 KiB.
    pub const fn new(
        model: Model,
        video: VideoStandard,
        kib: Option<u16>,
    ) -> Result<Self, LaunchError> {
        if let Some(kib) = kib
            && kib != 64
        {
            return Err(LaunchError::InvalidRamProfile { model, kib });
        }
        Ok(Self { video })
    }

    #[must_use]
    pub const fn model(self) -> Model {
        Model::Xegs
    }

    #[must_use]
    pub const fn video(self) -> VideoStandard {
        self.video
    }

    #[must_use]
    pub const fn ram_kib(self) -> u16 {
        64
    }

    #[must_use]
    pub const fn controller_ports(self) -> usize {
        2
    }
}

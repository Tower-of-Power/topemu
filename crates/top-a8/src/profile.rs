// SPDX-License-Identifier: MPL-2.0
//! Stock motherboard and fitted RAM selection for the eight A8 models.
//!
//! The model fixes the ROM sockets, controller jacks, reset circuit and bus
//! pull-ups. Video standard and fitted RAM are independent launch inputs.
//! See ADR-0039 §§1–3, 5 and the board table in `top-machine-a8/src/lib.rs`.
//! The 65XE and 800XE pull-up population remains provisional (U-3301).

use core::{fmt, str::FromStr};

use top_cart::a8::SlotConstraint;

use crate::expansion::{BankScheme, Expansion, STOCK_130XE};

/// Physical motherboard, independent of TV standard and firmware.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Model {
    Atari400,
    Atari800,
    Atari600Xl,
    #[default]
    Atari800Xl,
    Atari65Xe,
    Atari800Xe,
    Atari130Xe,
    Xegs,
}

impl FromStr for Model {
    type Err = LaunchError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "400" => Ok(Self::Atari400),
            "800" => Ok(Self::Atari800),
            name if name.eq_ignore_ascii_case("600XL") => Ok(Self::Atari600Xl),
            name if name.eq_ignore_ascii_case("800XL") => Ok(Self::Atari800Xl),
            name if name.eq_ignore_ascii_case("65XE") => Ok(Self::Atari65Xe),
            name if name.eq_ignore_ascii_case("800XE") => Ok(Self::Atari800Xe),
            name if name.eq_ignore_ascii_case("130XE") => Ok(Self::Atari130Xe),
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
    UnsupportedModel,
    InvalidRamProfile {
        model: Model,
        kib: u16,
    },
    WrongConnector {
        model: Model,
        required: SlotConstraint,
    },
    MissingFirmware {
        role: FirmwareRole,
    },
    WrongFirmwareSize {
        role: FirmwareRole,
        actual: usize,
        expected: usize,
    },
    IncompatibleFirmware {
        model: Model,
        role: FirmwareRole,
    },
}

impl fmt::Display for LaunchError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedModel => out.write_str("unsupported Atari 8-bit model"),
            Self::InvalidRamProfile { model, kib } => {
                write!(out, "{model:?} does not support {kib} KiB RAM")
            }
            Self::WrongConnector { model, required } => {
                write!(out, "{model:?} cartridge requires the {required:?} slot")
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
            Self::IncompatibleFirmware { model, role } => {
                write!(out, "{model:?} has no built-in {role:?} firmware socket")
            }
        }
    }
}

impl core::error::Error for LaunchError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResetCircuit {
    AnticRnmi,
    HardwareReset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenBus {
    PullUps,
    Main,
    Split800,
}

/// Fitted memory geometry. [`crate::expansion`] holds the decode tables.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RamLayout {
    Linear(u16),
    Stock130Xe,
    Expanded(Expansion),
}

/// Resolved board wiring and installed memory, fixed for the power cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardProfile {
    model: Model,
    video: VideoStandard,
    pub(crate) ram: RamLayout,
}

impl Default for BoardProfile {
    fn default() -> Self {
        Self {
            model: Model::default(),
            video: VideoStandard::default(),
            ram: RamLayout::Linear(64),
        }
    }
}

impl BoardProfile {
    /// Resolve fitted RAM, defaulting to the model's stock population.
    ///
    /// # Errors
    ///
    /// Rejects unsupported stock capacities. The 800 can fit up to three
    /// 8 or 16 KiB cards in a contiguous configuration.
    pub const fn new(
        model: Model,
        video: VideoStandard,
        kib: Option<u16>,
    ) -> Result<Self, LaunchError> {
        let stock = match model {
            Model::Atari400 | Model::Atari600Xl => 16,
            Model::Atari800 => 48,
            Model::Atari130Xe => 128,
            _ => 64,
        };
        let kib = match kib {
            Some(kib) => kib,
            None => stock,
        };
        let supported = match model {
            Model::Atari400 => matches!(kib, 8 | 16),
            Model::Atari800 => matches!(kib, 8 | 16 | 24 | 32 | 40 | 48),
            _ => kib == stock,
        };
        if !supported {
            return Err(LaunchError::InvalidRamProfile { model, kib });
        }
        let ram = match model {
            Model::Atari130Xe => RamLayout::Stock130Xe,
            _ => RamLayout::Linear(kib),
        };
        Ok(Self { model, video, ram })
    }

    /// Fit a RAM upgrade in place of the stock population.
    ///
    /// # Errors
    ///
    /// Refuses the 400, 800 and 600XL, which lack the MMU or the 64 KiB of
    /// base RAM, with the refused total size.
    pub const fn expanded(self, expansion: Expansion) -> Result<Self, LaunchError> {
        if matches!(
            self.model,
            Model::Atari400 | Model::Atari800 | Model::Atari600Xl
        ) {
            return Err(LaunchError::InvalidRamProfile {
                model: self.model,
                kib: expansion.ram_kib(),
            });
        }
        Ok(Self {
            ram: RamLayout::Expanded(expansion),
            ..self
        })
    }

    /// The fitted upgrade. Two schemes share a size, so boot identity will need
    /// this value as well as [`Self::ram_kib`].
    #[must_use]
    pub const fn expansion(self) -> Option<Expansion> {
        match self.ram {
            RamLayout::Expanded(expansion) => Some(expansion),
            _ => None,
        }
    }

    pub(crate) const fn bank_scheme(self) -> Option<&'static BankScheme> {
        match self.ram {
            RamLayout::Linear(_) => None,
            RamLayout::Stock130Xe => Some(&STOCK_130XE),
            RamLayout::Expanded(expansion) => Some(expansion.scheme()),
        }
    }

    #[must_use]
    pub const fn model(self) -> Model {
        self.model
    }

    #[must_use]
    pub const fn video(self) -> VideoStandard {
        self.video
    }

    #[must_use]
    pub const fn ram_kib(self) -> u16 {
        match self.ram {
            RamLayout::Linear(kib) => kib,
            RamLayout::Stock130Xe => 128,
            RamLayout::Expanded(expansion) => expansion.ram_kib(),
        }
    }

    #[must_use]
    pub(crate) const fn base_ram_bytes(self) -> usize {
        match self.ram {
            RamLayout::Linear(kib) => kib as usize * 1024,
            RamLayout::Stock130Xe | RamLayout::Expanded(_) => 64 * 1024,
        }
    }

    #[must_use]
    pub const fn has_mmu(self) -> bool {
        !matches!(self.model, Model::Atari400 | Model::Atari800)
    }

    #[must_use]
    pub const fn has_game_rom(self) -> bool {
        matches!(self.model, Model::Xegs)
    }

    #[must_use]
    pub const fn controller_ports(self) -> usize {
        if self.has_mmu() { 2 } else { 4 }
    }

    #[must_use]
    pub const fn reset_circuit(self) -> ResetCircuit {
        if self.has_mmu() {
            ResetCircuit::HardwareReset
        } else {
            ResetCircuit::AnticRnmi
        }
    }

    #[must_use]
    pub const fn open_bus(self) -> OpenBus {
        match self.model {
            Model::Atari600Xl | Model::Atari800Xl => OpenBus::PullUps,
            Model::Atari800 => OpenBus::Split800,
            _ => OpenBus::Main,
        }
    }
}

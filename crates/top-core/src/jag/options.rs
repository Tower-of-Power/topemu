// SPDX-License-Identifier: MPL-2.0
//! Immutable Jaguar machine options (ADR-0035, time grid and session options).

use top_time::{JagStandard, JagTimebase, Ratio};

use super::{Board, Console, Expansion, Firmware};

/// Host override for the data stream. Guest DSA mode and CD-DA are independent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CdSpeed {
    #[default]
    Native = 0,
    X1 = 1,
    X2 = 2,
}

impl CdSpeed {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::X1 => "1x",
            Self::X2 => "2x",
        }
    }

    pub(super) const fn double_data(self, mode: u8) -> bool {
        mode & 8 != 0
            && match self {
                Self::Native => mode & 7 == 2,
                Self::X1 => false,
                Self::X2 => true,
            }
    }
}

/// The only two console clock ratios admitted by ADR-0035.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClockScale {
    #[default]
    Stock,
    FiveFour,
}

impl ClockScale {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Stock => "1/1",
            Self::FiveFour => "5/4",
        }
    }

    pub(super) const fn ratio(self) -> Ratio {
        match self {
            Self::Stock => Ratio::IDENTITY,
            Self::FiveFour => JagTimebase::FAST,
        }
    }
}

/// Construction-time Jaguar scheduler profile. Each profile has its own state identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExecutionProfile {
    /// Exact board scheduling.
    #[default]
    Exact,
    /// Opt-in scheduling with 64-system-clock publication turns.
    Play,
}

/// Launch-time configuration. Non-stock choices require a new machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JagOptions {
    pub execution: ExecutionProfile,
    pub cd_speed: CdSpeed,
    pub clock_scale: ClockScale,
    pub idle_loop_skip: bool,
}

impl JagOptions {
    pub(super) const IDLE_RULES: u8 = 1;

    /// Rows with explicit data-transport coverage. The open NTSC CD row is
    /// authored fixture firmware, which the retail resolver never admits.
    /// Retail BIOS delivery and overrun qualification is still open (U-2860).
    #[must_use]
    pub const fn cd_override_available(firmware: &Firmware) -> bool {
        matches!(firmware.profile.board, Board::Cd)
            && matches!(firmware.profile.region, JagStandard::Ntsc)
            && matches!(firmware.console_class, Console::Open)
            && matches!(firmware.expansion_class, Expansion::Retail)
            && firmware.expansion.is_some()
    }
}

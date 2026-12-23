// SPDX-License-Identifier: MPL-2.0
//! Resolved HuCard compositions (ADR-0033 §1).
//!
//! The region strap is independent of cartridge dump bit order, which the
//! image loader resolves before construction.

use top_cart::pce::card;

use crate::input::PceController;

/// Base parts admitted to the HuCard profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PceBase {
    #[default]
    PcEngine = 0,
    TurboGrafx16 = 1,
    SuperGrafx = 2,
}

/// Fitted controller-port region strap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PceRegion {
    #[default]
    Japan = 1,
    UnitedStates = 0,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PceRevision {
    #[default]
    Huc6280 = 0,
    Huc6280A = 1,
}

/// Mapper fitted to the card in the slot, already resolved by the loader
/// (`top_cart::pce::Prepared::mapper`).
pub use top_cart::pce::Mapper as PceMapper;

/// Base settings for a HuCard board with a VCE and a controller topology. A CD
/// composition supplies its expansion and normalized firmware separately.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PceProfile {
    pub base: PceBase,
    pub region: PceRegion,
    pub revision: PceRevision,
    pub mapper: PceMapper,
    pub controller: PceController,
    pub boot_seed: u64,
}

impl PceProfile {
    /// Japanese SuperGrafx with its factory CPU revision and linear HuCard mapper.
    #[must_use]
    pub const fn supergrafx() -> Self {
        Self {
            base: PceBase::SuperGrafx,
            region: PceRegion::Japan,
            revision: PceRevision::Huc6280A,
            mapper: PceMapper::Linear,
            controller: PceController::Digital,
            boot_seed: 0,
        }
    }

    pub const fn dual_video(self) -> bool {
        matches!(self.base, PceBase::SuperGrafx)
    }

    pub const fn japanese(self) -> bool {
        matches!(self.region, PceRegion::Japan)
    }

    pub const fn identity(self) -> [u8; 9] {
        // Base/strap, CPU/PSG, decode, controller, expansion, firmware, fill.
        [
            self.base as u8,
            self.region as u8,
            self.revision as u8,
            self.revision as u8,
            card::code(self.mapper),
            self.controller.code(),
            0,
            0,
            0,
        ]
    }
}

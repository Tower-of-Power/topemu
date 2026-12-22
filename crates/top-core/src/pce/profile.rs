// SPDX-License-Identifier: MPL-2.0
//! Resolved, synthetic CORE1 compositions (ADR-0033 §1).
//!
//! The region strap is its own input. Dump bit order is settled by the image
//! loader and never reaches the profile.

use super::mapper;
use super::PceController;

/// Base parts admitted to the synthetic profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PceBase {
    #[default]
    PcEngine = 0,
    TurboGrafx16 = 1,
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

/// A synthetic HuCard fixture with a single VDC/VCE, a controller topology and
/// no expansion or firmware. Input bytes are already normalized to CPU order.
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
    pub(super) const fn japanese(self) -> bool {
        matches!(self.region, PceRegion::Japan)
    }

    pub(super) const fn identity(self) -> [u8; 9] {
        // Base/strap, CPU/PSG, decode, controller, expansion, firmware, fill.
        [
            self.base as u8,
            self.region as u8,
            self.revision as u8,
            self.revision as u8,
            mapper::code(self.mapper),
            self.controller.code(),
            0,
            0,
            0,
        ]
    }
}

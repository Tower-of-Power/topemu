// SPDX-License-Identifier: MPL-2.0
//! Resolved, synthetic CORE1 compositions (ADR-0033 §1).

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

/// Wiring of the linear HuCard aperture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PceLinear {
    #[default]
    Split = 0,
    Flat512K = 1,
}

/// A synthetic HuCard fixture with a single VDC/VCE, a controller topology and
/// no expansion or firmware. Input bytes are already normalized to CPU order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PceProfile {
    pub base: PceBase,
    pub region: PceRegion,
    pub revision: PceRevision,
    pub linear: PceLinear,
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
            self.linear as u8,
            self.controller.code(),
            0,
            0,
            0,
        ]
    }
}

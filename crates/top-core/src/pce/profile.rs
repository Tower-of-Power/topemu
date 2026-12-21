// SPDX-License-Identifier: MPL-2.0
//! Resolved, synthetic CORE1 compositions (ADR-0033 §1).

/// The admitted base part includes its physical region strap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PceBase {
    #[default]
    PcEngine = 0,
    TurboGrafx16 = 1,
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

/// A synthetic HuCard fixture with a single VDC/VCE, one digital pad and no
/// expansion or firmware. Input bytes are already normalized to CPU order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PceProfile {
    pub base: PceBase,
    pub revision: PceRevision,
    pub linear: PceLinear,
    pub boot_seed: u64,
}

impl PceProfile {
    pub(super) const fn japanese(self) -> bool {
        matches!(self.base, PceBase::PcEngine)
    }

    pub(super) const fn identity(self) -> [u8; 9] {
        // Base/strap, CPU/PSG, decode, controller, expansion, firmware, fill.
        [
            self.base as u8,
            self.japanese() as u8,
            self.revision as u8,
            self.revision as u8,
            self.linear as u8,
            1,
            0,
            0,
            0,
        ]
    }
}

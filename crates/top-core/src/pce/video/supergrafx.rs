// SPDX-License-Identifier: MPL-2.0
//! SuperGrafx second VDC and VPC, clocked from the shared VCE (ADR-0033).
//!
//! See the `HuC6202` register map and timing contract in `top_huc6270::vpc`.
//! The shared video path services VDC0 first, then VDC1, before the VPC
//! chooses a palette index. Each VDC keeps its own storage and IRQ latch.

use top_huc6270::{
    Vdc, VramGeometry,
    vpc::{Vpc, WINDOW_WIDTH_MASK},
};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::VdcImage;

pub(in crate::pce) const VDC1_PATH: [u8; 4] = *b"VDC1";
pub(in crate::pce) const VPC_PATH: [u8; 4] = *b"VPC0";
pub(in crate::pce) const VRAM1: MemId = MemId {
    path: VDC1_PATH,
    key: 1,
};
pub(in crate::pce) const SATB1: MemId = MemId {
    path: VDC1_PATH,
    key: 2,
};

#[derive(Clone, Copy, Pod)]
pub(in crate::pce) struct SavedSecondary {
    #[id(1)]
    pub vdc1: VdcImage,
    #[id(2)]
    pub vpc: Vpc,
}

impl Default for SavedSecondary {
    fn default() -> Self {
        Self {
            vdc1: [0; Vdc::SCALAR_BYTES],
            vpc: Vpc::default(),
        }
    }
}

pub(in crate::pce) struct Secondary {
    pub vdc: Vdc,
    pub vpc: Vpc,
    pub vram: MemBlock,
    pub satb: MemBlock,
}

impl Secondary {
    pub fn new() -> Self {
        Self {
            vdc: Vdc::new(VramGeometry::Pce),
            vpc: Vpc::default(),
            vram: MemBlock::new(VRAM1, MemClass::Volatile, 2 * top_huc6270::PCE_VRAM_WORDS),
            satb: MemBlock::new(SATB1, MemClass::Volatile, 2 * top_huc6270::SATB_WORDS),
        }
    }

    pub fn save(&self) -> SavedSecondary {
        let mut saved = SavedSecondary {
            vpc: self.vpc,
            ..SavedSecondary::default()
        };
        self.vdc
            .encode_scalar(&mut saved.vdc1)
            .expect("fixed second VDC scalar layout");
        saved
    }

    pub fn load(&mut self, saved: &SavedSecondary) {
        self.vpc = saved.vpc;
        super::single::restore_vdc(&mut self.vdc, &saved.vdc1, &self.vram, &self.satb);
    }
}

impl SavedSecondary {
    pub fn validate(&self, primary: top_huc6270::Beam) -> Result<bool, StateError> {
        let (beam, irq) = Vdc::inspect_scalar(VramGeometry::Pce, &self.vdc1)
            .map_err(|_| StateError::InvalidScalar)?;
        let x = self.vpc.next_x();
        if (beam.master, beam.h, beam.line) != (primary.master, primary.h, primary.line)
            || self
                .vpc
                .widths()
                .iter()
                .any(|&width| width > WINDOW_WIDTH_MASK)
            || if beam.master.is_some() {
                !(beam.h / 4..=beam.h / 2 + 1).contains(&x)
            } else {
                x != 0
            }
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(irq)
    }
}

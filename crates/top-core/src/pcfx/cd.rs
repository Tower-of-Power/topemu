// SPDX-License-Identifier: MPL-2.0
//! PC-FX CD target and mounted disc index. The target has no CPU port or IRQ
//! of its own. KING owns the initiator and observes its bus and subcode.

use alloc::boxed::Box;

use crate::{CdMedia, MediaFault};
use top_huc6272::{
    bus::ScsiBus,
    scsi::{CdDrive, DriveOutput, SectorRead},
};

pub(super) struct Drive {
    pub chip: CdDrive,
    pub discs: Box<[CdMedia]>,
    pub mounted: Option<u8>,
}

impl Drive {
    pub fn new(discs: Box<[CdMedia]>) -> Self {
        let mounted = (!discs.is_empty()).then_some(0);
        Self {
            chip: CdDrive::power_on(),
            discs,
            mounted,
        }
    }

    pub fn selection_changes(&self, disc: Option<u8>) -> bool {
        self.mounted != disc || self.chip.state().tray_open() != disc.is_none()
    }

    pub fn select(&mut self, disc: Option<u8>) -> bool {
        if self.selection_changes(disc) {
            self.mounted = disc;
            self.chip.media_changed(disc.is_none());
            return true;
        }
        false
    }

    pub fn bus(&mut self) -> impl ScsiBus + '_ {
        let disc = self
            .mounted
            .and_then(|index| self.discs.get(usize::from(index)));
        self.chip.bus(disc)
    }

    pub fn clock(
        &mut self,
        observe: Option<&mut impl FnMut(SectorRead)>,
    ) -> Result<DriveOutput, MediaFault> {
        let disc = self
            .mounted
            .and_then(|index| self.discs.get(usize::from(index)));
        self.chip.clock_with_sectors(disc, observe)
    }
}

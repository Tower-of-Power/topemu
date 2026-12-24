// SPDX-License-Identifier: MPL-2.0
//! PC-FX CD target and mounted disc index. The target has no CPU port or IRQ
//! of its own. KING owns the initiator and observes its bus and subcode.

use alloc::boxed::Box;

use crate::{CdMedia, Frame, MediaFault, SectorKind};
use top_huc6272::scsi::{CdDisc, CdDrive, DriveOutput, SectorRead};
use top_scsi::{bus::ScsiBus, cd::Track};

pub(super) struct Drive {
    pub chip: CdDrive,
    pub discs: Box<[CdMedia]>,
    /// The same immutable discs behind the target's media trait.
    targets: Box<[ScsiDisc]>,
    pub mounted: Option<u8>,
}

impl Drive {
    pub fn new(discs: Box<[CdMedia]>) -> Self {
        let mounted = (!discs.is_empty()).then_some(0);
        Self {
            chip: CdDrive::power_on(),
            targets: discs.iter().cloned().map(ScsiDisc).collect(),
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
            .and_then(|index| self.targets.get(usize::from(index)));
        self.chip.bus(disc)
    }

    pub fn clock(
        &mut self,
        observe: Option<&mut impl FnMut(SectorRead)>,
    ) -> Result<DriveOutput, MediaFault> {
        let disc = self
            .mounted
            .and_then(|index| self.targets.get(usize::from(index)));
        self.chip.clock_with_sectors(disc, observe)
    }
}

/// Shared disc as the SCSI target sees it. PC-FX uses logical block addresses;
/// the shared media timeline includes the 150-frame lead-in bias. The
/// normalized frame supplies PCM/raw and P–W together.
struct ScsiDisc(CdMedia);

impl CdDisc for ScsiDisc {
    type Fault = MediaFault;

    fn last_track(&self) -> u8 {
        u8::try_from(self.0.tracks().len()).unwrap_or_default()
    }

    fn track(&self, number: u8) -> Option<Track> {
        let track = self.0.tracks().get(usize::from(number.checked_sub(1)?))?;
        Some(Track {
            lba: track.index_one - 150,
            adr: 1,
            control: if track.data { 4 } else { 0 },
        })
    }

    fn lead_out(&self) -> u32 {
        self.0.lead_out().saturating_sub(150)
    }

    fn read(
        &self,
        lba: u32,
        raw: &mut [u8; 2352],
        subcode: &mut [u8; 96],
    ) -> Result<bool, MediaFault> {
        let mut frame = Frame::default();
        self.0
            .read_normalized(lba.saturating_add(150), &mut frame)?;
        *raw = frame.raw;
        *subcode = frame.subcode;
        Ok(frame.kind == SectorKind::Mode1)
    }
}

// SPDX-License-Identifier: MPL-2.0
//! A PC Engine CD machine resolved before it starts: the console, the drive
//! unit, the boot card and the disc.

use std::{num::NonZeroU64, sync::Arc};

use top_content::mmi::{self, LdSystem, MmiSet};
use top_core::{
    CdMedia, CdRegion,
    pce::{
        PceAccessories, PceBase, PceError, PceProfile, PceRegion, PceRevision,
        cd::{CdBoard, CdBoot, CdUnit, FirmwareRole},
        ld::{LdBoot, LdBootMedia, identify_nec_pac},
    },
};
use top_session::{PceSession, pce::PceLdVideo};

use crate::PceLiveOptions;

/// The parts of one PC Engine CD start. The backup RAM is not part of it: the
/// session's save store supplies it from the host's file.
#[derive(Clone)]
pub struct PreparedPceCd {
    profile: PceProfile,
    board: CdBoard,
    firmware: Arc<[u8]>,
    disc: CdMedia,
    live: PceLiveOptions,
    ld: Option<Arc<MmiSet>>,
}

impl PreparedPceCd {
    /// `firmware` is the boot image of `board`, headerless and in CPU order.
    #[must_use]
    pub fn new(
        profile: PceProfile,
        board: CdBoard,
        firmware: Vec<u8>,
        disc: CdMedia,
        live: PceLiveOptions,
    ) -> Self {
        Self {
            profile,
            board,
            firmware: firmware.into(),
            disc,
            live,
            ld: None,
        }
    }

    /// Prepare a LaserActive NEC PAC from an admitted LD-ROM² MMI set.
    ///
    /// # Errors
    /// Reports missing or wrong firmware and media for a different PAC.
    pub fn new_ld(
        firmware: Vec<u8>,
        media: Arc<MmiSet>,
        live: PceLiveOptions,
    ) -> Result<Self, PceError> {
        if firmware.is_empty() {
            return Err(PceError::LdFirmwareMissing);
        }
        let pac = identify_nec_pac(&firmware).ok_or(PceError::LdFirmwareInvalid)?;
        if media.system == LdSystem::MegaLd
            || media
                .sides()
                .iter()
                .any(|side| side.video.dimensions() != (910, 525))
        {
            return Err(PceError::LdMediaInvalid);
        }
        let disc = media
            .sides()
            .first()
            .ok_or(PceError::LdMediaMissing)?
            .digital
            .clone();
        let profile = if pac.region == CdRegion::Usa {
            PceProfile {
                base: PceBase::TurboGrafx16,
                region: PceRegion::UnitedStates,
                revision: PceRevision::Huc6280A,
                ..PceProfile::default()
            }
        } else {
            PceProfile::default()
        };
        Ok(Self {
            profile,
            board: CdBoard {
                unit: CdUnit::Duo,
                firmware: FirmwareRole::NecPac,
            },
            firmware: firmware.into(),
            disc,
            live,
            ld: Some(media),
        })
    }

    #[must_use]
    pub const fn ld(&self) -> Option<&Arc<MmiSet>> {
        self.ld.as_ref()
    }

    #[must_use]
    pub const fn profile(&self) -> PceProfile {
        self.profile
    }

    #[must_use]
    pub const fn board(&self) -> CdBoard {
        self.board
    }

    #[must_use]
    pub const fn disc(&self) -> &CdMedia {
        &self.disc
    }

    #[must_use]
    pub fn firmware(&self) -> &[u8] {
        &self.firmware
    }

    /// Build the machine with the disc in the tray.
    ///
    /// # Errors
    /// Refuses parts that cannot be put together or a disc the drive cannot
    /// read.
    pub fn boot_with_accessories(
        &self,
        accessories: PceAccessories,
        instance: NonZeroU64,
    ) -> Result<PceSession, PceError> {
        let mut session = if let Some(media) = &self.ld {
            let video = Arc::clone(media);
            let video: PceLdVideo = Arc::new(move |slot, index| {
                let side = video.sides().get(usize::from(slot))?;
                Some(mmi::decode(side, index).ok()?.pixels.into())
            });
            PceSession::boot_ld(
                LdBoot {
                    firmware: Some(&self.firmware),
                    media: LdBootMedia::LaserDisc(media.sides().iter().map(Into::into).collect()),
                },
                accessories,
                instance,
                Some(video),
            )?
        } else {
            PceSession::boot_cd(
                self.profile,
                CdBoot {
                    board: self.board,
                    firmware: &self.firmware,
                    discs: Box::new([self.disc.clone()]),
                    bram: None,
                },
                accessories,
                instance,
            )?
        };
        session.set_viewport(self.live.viewport);
        session.set_run_ahead(self.live.run_ahead);
        session.set_lcd(self.live.lcd);
        let _ = session.set_pad_switches(self.live.switches);
        Ok(session)
    }
}

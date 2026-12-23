// SPDX-License-Identifier: MPL-2.0
//! What a movie's manifest asks of a Mega Drive session (ADR-0042 §2.4).
//! Everything here reads the machine and changes nothing.
use sha2::{Digest as _, Sha256};
use top_core::{
    Board, Md,
    cartridge::{Mapper, Save},
};

use crate::NativeSession;

/// A medium or a firmware image, as the machine loaded it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MediumIdentity {
    /// Of a cartridge, the digest of the normalized image.
    pub sha256: [u8; 32],
    pub bytes: u64,
}

impl MediumIdentity {
    /// `None` for an image that is not there.
    pub(crate) fn of(image: &[u8]) -> Option<Self> {
        (!image.is_empty()).then(|| Self {
            sha256: Sha256::digest(image).into(),
            bytes: image.len() as u64,
        })
    }
}

/// The firmware a session was built with.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MdFirmwareIdentity {
    pub tmss: Option<MediumIdentity>,
    /// The internal ROM of the SVP.
    pub svp: Option<MediumIdentity>,
}

impl NativeSession<Md> {
    /// The digest of the machine's state schema.
    #[must_use]
    pub const fn schema_digest(&self) -> u64 {
        self.system.state().schema_digest()
    }

    /// The straps and board policies the machine was built with.
    #[must_use]
    pub fn board_straps(&self) -> Board {
        self.system.md_board()
    }

    /// Known for a machine that [`crate::MdSettings`] built from one cartridge.
    #[must_use]
    pub fn firmware(&self) -> MdFirmwareIdentity {
        self.staging.firmware
    }

    /// The cartridge, if [`Self::firmware`] names everything else the machine
    /// was built from and [`Self::persisted_save`] is everything it keeps.
    /// `None` for:
    ///
    /// - the converter, a modem or a lock-on unit, which hold another medium;
    /// - a machine that a caller built with firmware of its own;
    /// - an MD+ pack, whose tracks are media too;
    /// - a flash save, which lies over the image, and a flash cartridge, which
    ///   keeps more than its save;
    /// - a network cartridge, whose received bytes are in no log.
    #[must_use]
    pub fn sole_cartridge(&self) -> Option<MediumIdentity> {
        let firmware = self.firmware();
        if self.is_pbc() || (self.system.md_board().boot_tmss && firmware.tmss.is_none()) {
            return None;
        }
        let board = self.system.cartridge_board().ok()?;
        let alone = match board.mapper {
            // The coprocessor runs its firmware unless the workaround starts
            // it from the cartridge.
            Mapper::Svp => firmware.svp.is_some() || self.using_svp_cartridge_boot(),
            Mapper::Xband
            | Mapper::LockOnUnit { .. }
            | Mapper::MegaNet
            | Mapper::EverDriveX
            | Mapper::EverDriveV2
            | Mapper::EverDrivePro
            | Mapper::EverDriveCdRam128
            | Mapper::EverDriveCdRam256
            | Mapper::MegaSdSsf2
            | Mapper::MegaSdWritable => false,
            _ => true,
        };
        if !alone || board.megasd.is_some() || matches!(board.save, Save::Flash(_)) {
            return None;
        }
        Some(MediumIdentity {
            sha256: self.system.content_hash(),
            bytes: self.system.debug_cart_rom()?.len() as u64,
        })
    }
}

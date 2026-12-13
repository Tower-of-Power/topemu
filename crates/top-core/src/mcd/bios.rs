// SPDX-License-Identifier: MPL-2.0
//! Mega CD BIOS image, identity, boot configuration and cartridge-decode validation.
use alloc::{boxed::Box, sync::Arc};
use sha2::{Digest, Sha256};

use crate::{Board, MdLoadError, MdOptions, cartridge};

use super::{CdToc, WordRamProfile};

/// Expected byte length of an unmodified 128 KiB Mega CD / Sega CD boot ROM.
pub const CD_BIOS_LEN: usize = 131_072;

/// Non-strict physical Mega CD playable profile identity (mode1-attachment.md).
pub const MSU_MD_NONSTRICT_PROFILE: &str = "msu-md-physical-nonstrict-v14";

/// Disc-boot profile identity, including the line-slice Play scheduler contract.
pub const CD_BOOT_NONSTRICT_PROFILE: &str = "mcd-cd-boot-nonstrict-v14";

/// Regional Mega CD / Sega CD hardware slot corresponding to the MD board straps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CdRegion {
    Japan = 0,
    Usa = 1,
    Europe = 2,
}

impl CdRegion {
    /// Resolve the expected CD BIOS slot from the MD board's region straps.
    /// Returns `None` for the domestic-PAL strap combination, which has no
    /// regional Mega CD BIOS slot in the firmware catalog.
    #[must_use]
    pub const fn from_board(board: Board) -> Option<Self> {
        match (board.overseas, board.pal) {
            (false, false) => Some(Self::Japan),
            (true, false) => Some(Self::Usa),
            (true, true) => Some(Self::Europe),
            (false, true) => None,
        }
    }
}

/// Hardware class profile for the attached Mega CD unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CdModel {
    #[default]
    Model1 = 0,
    Model2 = 1,
}

/// Physical board fitted to the Mega CD attachment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CdBoard {
    #[default]
    MegaCd,
    SegaPac,
}

/// Catalog provenance of a supplied CD BIOS image.
/// Unknown-hash, size-valid images stay explicit candidates rather than
/// verified regional/model certifications.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CdBiosStatus {
    #[default]
    Candidate = 0,
    Verified = 1,
}

/// Identity bound to a user-supplied 128 KiB Mega CD boot ROM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CdBiosIdentity {
    pub region: CdRegion,
    pub model: CdModel,
    pub status: CdBiosStatus,
    pub sha256: [u8; 32],
}

impl CdBiosIdentity {
    // M1d: provenance and BIOS class are metadata. Bind the actual board
    // profile (currently always Model 1), region slot and immutable image.
    pub(super) fn identity_bytes(self) -> [u8; 34] {
        let mut out = [0; 34];
        out[0] = self.region as u8;
        out[1] = CdModel::Model1 as u8;
        out[2..].copy_from_slice(&self.sha256);
        out
    }
}

/// Why a CD BIOS image or its declared identity was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CdBiosError {
    InvalidLength {
        actual: usize,
        expected: usize,
    },
    HashMismatch {
        expected: [u8; 32],
        actual: [u8; 32],
    },
}

/// Validated, immutable 128 KiB Mega CD boot ROM plus its bound identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CdBios {
    bytes: Arc<[u8]>,
    identity: CdBiosIdentity,
}

impl CdBios {
    /// Validate an unmodified 128 KiB CD BIOS image and compute its SHA-256 identity.
    ///
    /// # Errors
    /// Rejects any image whose length is not [`CD_BIOS_LEN`] (131,072 bytes).
    pub fn new(
        bytes: Box<[u8]>,
        region: CdRegion,
        model: CdModel,
        status: CdBiosStatus,
    ) -> Result<Self, CdBiosError> {
        if bytes.len() != CD_BIOS_LEN {
            return Err(CdBiosError::InvalidLength {
                actual: bytes.len(),
                expected: CD_BIOS_LEN,
            });
        }
        let sha256: [u8; 32] = Sha256::digest(&bytes).into();
        Ok(Self {
            bytes: Arc::from(bytes),
            identity: CdBiosIdentity {
                region,
                model,
                status,
                sha256,
            },
        })
    }

    /// Validate a 128 KiB CD BIOS image against an explicit declared identity.
    ///
    /// # Errors
    /// Rejects a wrong byte length or a SHA-256 digest mismatch.
    pub fn with_identity(bytes: Box<[u8]>, identity: CdBiosIdentity) -> Result<Self, CdBiosError> {
        if bytes.len() != CD_BIOS_LEN {
            return Err(CdBiosError::InvalidLength {
                actual: bytes.len(),
                expected: CD_BIOS_LEN,
            });
        }
        let actual: [u8; 32] = Sha256::digest(&bytes).into();
        if actual != identity.sha256 {
            return Err(CdBiosError::HashMismatch {
                expected: identity.sha256,
                actual,
            });
        }
        Ok(Self {
            bytes: Arc::from(bytes),
            identity,
        })
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub(crate) fn shared_bytes(&self) -> Arc<[u8]> {
        Arc::clone(&self.bytes)
    }

    #[must_use]
    pub const fn identity(&self) -> CdBiosIdentity {
        self.identity
    }

    /// Read a big-endian 16-bit word from the 128 KiB boot ROM aperture.
    #[must_use]
    pub(crate) fn word(&self, address: u32) -> u16 {
        let offset = (address as usize & (CD_BIOS_LEN - 1)) & !1;
        u16::from_be_bytes([self.bytes[offset], self.bytes[offset + 1]])
    }
}

/// Why a cartridge board profile conflicts with Mode 1 Mega CD decode
/// (`$400000–$7FFFFF`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CdCartridgeConflict {
    /// Linear 64 Mbit (`Flatmap64`) maps `$000000–$7FFFFF`, overlapping CD.
    Flatmap64,
    /// CD-boot backup RAM cartridge decodes `$400000–$7FFFFF` (Mode 2 only).
    CdBackupCart,
    /// Realtec mappers decode control writes at `$400000–$404000`.
    RealtecExpansionRegisters,
    /// `EverDrive` Pro can swap cartridge and expansion apertures (`$400000–$7FFFFF`).
    ApertureSwapMapper,
    /// Parallel save window extends into `$400000–$7FFFFF`.
    SaveInExpansionWindow { start: u32, end: u32 },
    /// Flash aperture or upper-ROM decode extends into `$400000–$7FFFFF`.
    FlashInExpansionWindow { aperture: u32, upper_rom: bool },
}

/// Validate that a resolved cartridge PCB profile does not overlap the Mode 1
/// Mega CD expansion aperture (`$400000–$7FFFFF`).
///
/// # Errors
/// Returns the specific overlap reason when the cartridge decode conflicts with
/// Mode 1 CD attachment.
pub const fn check_cartridge_conflict(board: cartridge::Board) -> Result<(), CdCartridgeConflict> {
    use cartridge::{Mapper, Save};
    match board.mapper {
        Mapper::Flatmap64 => return Err(CdCartridgeConflict::Flatmap64),
        Mapper::EverDriveCdRam128 | Mapper::EverDriveCdRam256 => {
            return Err(CdCartridgeConflict::CdBackupCart);
        }
        Mapper::RealtecPins | Mapper::RealtecSpan => {
            return Err(CdCartridgeConflict::RealtecExpansionRegisters);
        }
        Mapper::EverDrivePro => return Err(CdCartridgeConflict::ApertureSwapMapper),
        _ => {}
    }
    match board.save {
        Save::Parallel(p) if p.end >= 0x40_0000 => {
            Err(CdCartridgeConflict::SaveInExpansionWindow {
                start: p.start,
                end: p.end,
            })
        }
        Save::Flash(f) if f.upper_rom || f.aperture > 0x40_0000 => {
            Err(CdCartridgeConflict::FlashInExpansionWindow {
                aperture: f.aperture,
                upper_rom: f.upper_rom,
            })
        }
        _ => Ok(()),
    }
}

/// Why Mega CD machine construction refused the supplied inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CdLoadError {
    Md(MdLoadError),
    Bios(CdBiosError),
    BiosRegionMismatch {
        board: Option<CdRegion>,
        bios: CdRegion,
    },
    CartridgeConflict(CdCartridgeConflict),
    InvalidProfile,
    IncompatibleBiosBoard,
    MissingDiscFingerprint,
}

impl From<MdLoadError> for CdLoadError {
    fn from(error: MdLoadError) -> Self {
        Self::Md(error)
    }
}

impl From<CdBiosError> for CdLoadError {
    fn from(error: CdBiosError) -> Self {
        Self::Bios(error)
    }
}

impl From<CdCartridgeConflict> for CdLoadError {
    fn from(error: CdCartridgeConflict) -> Self {
        Self::CartridgeConflict(error)
    }
}

/// Complete deterministic configuration for a Mode 1 (cartridge-boot) Mega CD.
#[derive(Clone)]
pub struct Mode1Config {
    pub board: Board,
    pub options: MdOptions,
    pub bios: CdBios,
    pub toc: CdToc,
    pub phase: u64,
    pub drive_phase: u64,
    pub strict: bool,
    pub word: WordRamProfile,
}

/// Deterministic disc-boot configuration, with no cartridge and no disc mounted.
#[derive(Clone)]
pub struct Mode2Config {
    pub board: Board,
    pub options: MdOptions,
    pub bios: CdBios,
    pub phase: u64,
    pub drive_phase: u64,
    pub strict: bool,
    pub word: WordRamProfile,
}

#[cfg(test)]
pub(crate) fn test_bios(board: Board) -> CdBios {
    let mut bytes = alloc::vec![0u8; CD_BIOS_LEN];
    bytes[0x70..0x72].copy_from_slice(&0x1234u16.to_be_bytes());
    bytes[0x100..0x104].copy_from_slice(b"SEGA");
    CdBios::new(
        bytes.into_boxed_slice(),
        CdRegion::from_board(board).expect("test board must have a valid CD region"),
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .expect("128 KiB authored test BIOS")
}

// SPDX-License-Identifier: MPL-2.0
//! Mega CD BIOS image, identity, boot configuration and cartridge-decode
//! validation: the core-side inputs every `MdCd` composition is built from.
//!
//! # Used in
//!
//! Both Mega CD boot modes. Mode 2 (disc boot) runs the BIOS as the Main
//! program with no cartridge; Mode 1 (cartridge boot, MSU-MD) maps the same
//! unmodified 128 KiB regional BIOS at the expansion aperture while the
//! cartridge's own code runs. The host catalog that identifies BIOS images
//! by hash, ranks automatic selection, and owns desktop/headless/libretro
//! launch policy is `crates/top-content/src/firmware.rs`; this module owns
//! what the machine identity binds and what a composition accepts.
//!
//! # Overview
//!
//! A supplied BIOS is validated for size (131,072 bytes), region slot and
//! cartridge-decode conflicts before any session is published. Machine
//! identity binds the BIOS SHA-256, the region slot, and the emulated board
//! profile actually used (Model 1 hardware in the current profiles);
//! catalog status (`Verified`/`Candidate`) and the BIOS's own model class
//! are session metadata, because the digest already determines both — that
//! is the adopted identity rule in the notes below. The non-strict profile
//! strings in this module (`CD_BOOT_NONSTRICT_PROFILE`,
//! `MSU_MD_NONSTRICT_PROFILE`) are part of that identity: adopting a further
//! behaviour row bumps the version and refuses older states with the usual
//! different-machine message (pre-release).
//!
//! # Register / port map
//!
//! ```text
//! BIOS image  131072 bytes; $FFFF stored at $70 and model string at $120
//!             are observations on catalogued images (host catalog notes)
//! Main map    Mode 2 base B=$000000; Mode 1 base B=$400000 (mod.rs notes)
//! Vector      $70 high word + $72 gate latch (word writes via $A12006)
//! Regions     CdRegion: Japan / USA / Europe from the MD board straps;
//!             the domestic-PAL strap has no CD slot and is refused
//! Profiles    mcd-cd-boot-nonstrict-* (Mode 2) and
//!             msu-md-physical-nonstrict-* (Mode 1), strict is diagnostic
//! ```
//!
//! # Behaviour and quirks
//!
//! ### 1.4 Identity
//!
//! `CdBiosIdentity` today hashes region, model, catalog status and SHA-256
//! (`bios.rs::identity_bytes`). With a larger catalog the status of an image
//! already in use can change from `Candidate` to `Verified`, which changes
//! the machine identity and makes existing MSU-MD savestates refuse to load.
//!
//! Adopted for M1d (owner decision, 2026-12-10):
//!
//! - The identity binds the **SHA-256** (the image), the **region slot** and
//!   the **board profile actually emulated** (Model 1 in M1).
//! - Catalog status and the BIOS's own model class are shown in the session
//!   status but kept out of the identity, because the SHA-256 already
//!   determines both.
//! - Making this change still bumps the Mode 1 identity once. Pre-release,
//!   refusing the older states with the existing "different machine"
//!   message is acceptable. The PR must say so.
//!
//!
//! ## 2. Core inputs for a no-disc machine
//!
//! The session needs a constructor for the Mode 2 machine with these inputs.
//! M1a decides the names. This spec fixes their meaning.
//!
//! ```text
//! | Input | Meaning |
//! | Board | MD board profile from the machine region setting, with **no cartridge**. The CD slot is `CdRegion::from_board(board)`. The domestic-PAL strap has no CD slot and is refused (existing rule). |
//! | BIOS | A validated `CdBios` for that slot (`firmware::cd_bios`). Region mismatch is refused (existing `BiosRegionMismatch`). |
//! | Media | `NoDisc`, with a closed tray (`crates/top-core/src/mcd/cdd.rs` §7). It is an explicit media identity constant, not an empty `CdToc` with no fingerprint. Today `new_cd` refuses a timeline without a fingerprint (`MissingDiscFingerprint`). The no-disc constructor never reaches that check. |
//! | BRAM | The persisted 8 KiB image or none (`crates/top-core/src/mcd/bram.rs`). |
//! | Profile | `mcd-cd-boot-nonstrict-v3` (default) or strict. |
//! | Clock phases, Word RAM profile | As Mode 1 (`Mode1Config`). |
//! ```
//!
//!
//! ## 2. H-INT vector words in Mode 2
//!
//! In Mode 2 the 68000 fetches its level-4 autovector from `$000070–$000073`,
//! which is the gate-array override location (B + `$70`). GA §3 and U-0222
//! record the dispute. The high word is either ROM data (G, Pi) or a forced
//! `$FFFF` (J, A). The low word is the `$A12006` latch, all ones at power-on
//! (H p. 58 `official`).
//!
//! **O:** each of the four BIOS images below stores `$FFFF` at `$70`. For
//! these images the two high-word models give the same read. Each also
//! stores `$FD0C` at `$72`, which the gate-array latch replaces.
//!
//! ```text
//! | Image (No-Intro name) | SHA-256 | Header region byte |
//! | Sega CD (USA) | `779b09a46c25ae2b1493e0ec7e1aaf4b5963aa2e13b3aa1378b2ce5ccccca2e9` | `U` |
//! | Mega-CD (Europe) | `16735df92fcc1d0fc6a1eced244867e95281c5006340926082b74e363e073dc4` | `E` |
//! | Mega-CD (Japan) (Rev A) | `ef286dc2a2f563f36f06c76c0e0628b3eadf18dd860d05f0cafa119f86f4fbdc` | `J` |
//! | Sega CD 2 (USA) | `fb477cdbf94c84424c2feca4fe40656d85393fe7b7b401911b45ad2eb991258c` | `U` |
//! ```
//!
//! Contract for M1:
//!
//! - A **read** of `$000070` returns the ROM word in the non-strict profile.
//!   This is the same model choice as Mode 1 (`mod.rs::main_effect`,
//!   `crates/top-core/src/mcd/mod.rs` H1). A read of `$000072` returns the latch.
//! - **Strict** mode stops with U-0222 only when the bound BIOS image's word
//!   at `$70` is not `$FFFF`, because only then do the two models disagree.
//!   For the four images above, strict mode does not stop on this read.
//! - The latch's power-on value is `$FFFF` (H p. 58 `official`; G writes all
//!   ones into its image at `scd.c:1801–1803`; A resets its 32-bit latch to
//!   all ones at `mcd.cpp:211–213`, `consensus`).
//!
//!
//! ## 8. BIOS identity and catalog
//!
//! The catalog, selection rules and launch contract are `crates/top-content/src/firmware.rs`.
//!
//! The machine identity binds the BIOS SHA-256, region slot and emulated
//! hardware profile (Model 1 in M1). Catalog status and the BIOS's model class
//! are session metadata, under the adopted M1d identity decision in
//! `crates/top-content/src/firmware.rs`. M1 extends the catalog in `top-content` from one SHA-1
//! per region to every Mega-CD, Sega CD, Multi-Mega, CDX, `WonderMega`,
//! X'Eye and `LaserActive` BIOS revision in the owner's No-Intro set. Each
//! entry gives region, model class (Model 1, Model 2, CDX/Multi-Mega,
//! `WonderMega`, `WonderMega` M2/X'Eye, `LaserActive`) and revision label.
//!
//! - Region comes from the console board, as in Mode 1. A BIOS whose region
//!   differs from the board is refused (`CdLoadError::BiosRegionMismatch`).
//! - An unknown-hash 128 KiB image stays a `Candidate` and boots. It is never
//!   treated as verified.
//! - Model-class behaviour differences (G's WonderMega/X'Eye fader chips,
//!   CDX/WonderMega M2 five-bit CDC selector, both noted in CD) are **out of
//!   M1**. M1 boots a non-Model-1 BIOS on the Model 1 board profile and says
//!   so in the session status. It never claims model accuracy.
//! - The catalog stores hashes and labels only, never bytes (corpus policy).
//!
//!
//! # Known unknowns
//!
//! - U-0222 — whether the `$70` high word is forced `$FFFF` by the gate array or is ROM data, and H-INT vector byte-write lanes.
//!
//! # References
//!
//! 1. **H** — Sega Mega-CD Hardware Manual v1.0 p. 58 (vector latch all-ones at power-on); `official`.
//! 2. **N/O** — No-Intro catalog identification and byte observations on the owner's corpus (hashes and 16-byte model strings only): every catalogued image stores `$FFFF` at `$70`. Full catalog in `crates/top-content/src/firmware.rs`.
//! 3. **G** — Genesis Plus GX at `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0`, `core/cd_hw/scd.c:1801-1803` (writes all-ones latch into its image), `core/loadrom.c` (CDX model-string profile).
//! 4. **A** — ares at `1875ec6ec4` / archived `f14ca405`, `mcd.cpp:211-213` (32-bit latch reset to all ones).
//! 5. Host firmware catalog, selection ranks and launch contract: `crates/top-content/src/firmware.rs` (References there).
use alloc::{boxed::Box, sync::Arc};
use sha2::{Digest, Sha256};

use crate::{Board, MdLoadError, MdOptions, cartridge};

use super::{CdToc, WordRamProfile};

/// Expected byte length of an unmodified 128 KiB Mega CD / Sega CD boot ROM.
pub const CD_BIOS_LEN: usize = 131_072;

/// Non-strict physical Mega CD playable profile identity (`crates/top-core/src/mcd/mod.rs`).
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

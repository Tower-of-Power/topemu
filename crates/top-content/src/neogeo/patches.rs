// SPDX-License-Identifier: MPL-2.0
//! Per-region IPS, BPS and UPS patching for normalized Neo Geo cartridges (F-NG-CHEATS, #954).
//!
//! # Used in
//!
//! Host-side content preparation for the Neo Geo AES/MVS cartridge family
//! (M-NG). Patches served from the `games` repository (`hacks/<system>/<base-sha1>/`)
//! run here, after static protection transforms and before session identity.
//!
//! # Overview
//!
//! Static protection transforms (`kof98-p`, `sma-p-*`, `pvc-p-*`, `k2k2-p-*`,
//! `pcm2-*`, `cmc-c-*`, `cmc50-m1`, `cmc-s`) run first in [`super::import`] and
//! satisfy the recipe's pinned base `norm_sha256` hashes. Each [`RegionPatch`]
//! then transforms one normalized [`Region`] (`P`, `S`, `M1`, `VA`, `VB` or
//! `C`) using the shared [`crate::patch`] engine (IPS, BPS and UPS). The
//! resulting [`PreparedImage`] is validated by [`Cartridge::from_image`]
//! (required regions and unit alignment), so [`Cartridge::identity`] reflects
//! the patched normalized regions before any session starts.
//!
//! Hacks distributed as full romsets remain catalogue rows in [`super::recipe`],
//! not region patches.
//!
//! # Behaviour and quirks
//!
//! 1. **Transform order.** Patches never run on raw encrypted set members.
//!    [`super::import::Importer::import_set_patched`] (and its `.neo` / file
//!    siblings) run identification, member assembly, all static transforms and
//!    base `norm_sha256` verification before calling [`apply_cartridge_patches`].
//! 2. **Atomic staging.** [`apply_region_patches`] clones the [`PreparedImage`]
//!    and applies patches in slice order; any failure returns a typed
//!    [`RegionPatchError`] without modifying the caller's image.
//! 3. **Missing regions.** Targeting an absent optional region (such as
//!    [`Region::VB`] when ADPCM-B shares `V-A`) returns
//!    [`RegionPatchError::MissingRegion`] instead of falling back silently.
//! 4. **Hash verification.** When [`RegionPatch::verification`] is `Some`,
//!    all-zero placeholder digests are refused with
//!    [`RegionPatchError::PlaceholderHash`], mismatched format magic returns
//!    [`PatchError::WrongMagic`], and [`crate::patch::apply_verified`] checks
//!    the patch, base and result SHA-1 digests.
//! 5. **Unit alignment.** After all patches apply, [`Cartridge::from_image`]
//!    re-checks required regions and word/tile alignment (`P` % 2, `S` % 32,
//!    `C` % 128).
//! 6. **Session gate.** A session booted with a patched cartridge must record
//!    it through the single session gate (`NeoGeoSession::mark_cartridge_patched`)
//!    so integrity claims refuse it and report `MachineAltering`.
//!
//! # Known unknowns
//!
//! None for this host-side patching boundary; patch wire formats follow
//! [`crate::patch`] (`single-source`).
//!
//! # References
//!
//! 1. `crates/top-content/src/patch.rs` — shared IPS, BPS and UPS engine.
//! 2. `Tower-of-Power/games`, `hacks/README.md` and `schema/hack-v1.schema.json`
//!    — verified patch/base/result SHA-1 contract.
//! 3. ADR-0021 "Content, catalogue and transforms" and "Integrity and claims".

use super::import::ImportError;
use super::load::{Cartridge, LoadError};
use super::prepared::{PreparedImage, Region};
use crate::patch::{self, PatchError, PatchFormat};
use std::fmt;

/// Expected SHA-1 digests for a verified `games`-repository region patch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegionPatchVerification {
    /// Expected SHA-1 of the patch file bytes.
    pub patch_sha1: [u8; 20],
    /// Expected SHA-1 of the base normalized region bytes.
    pub base_sha1: [u8; 20],
    /// Expected SHA-1 of the patched normalized region bytes.
    pub result_sha1: [u8; 20],
}

/// One IPS, BPS or UPS patch targeting a single normalized Neo Geo region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegionPatch<'a> {
    /// The normalized cartridge region to patch.
    pub region: Region,
    /// Declared patch format, checked against the patch header magic.
    pub format: PatchFormat,
    /// Raw patch bytes (IPS, BPS or UPS).
    pub bytes: &'a [u8],
    /// Optional SHA-1 verification triple from the `games` repository manifest.
    pub verification: Option<RegionPatchVerification>,
}

/// Why a per-region patch could not be applied to a prepared cartridge.
#[derive(Debug)]
pub enum RegionPatchError {
    /// The targeted region is absent from the prepared image (for example `VB`).
    MissingRegion(Region),
    /// Verification supplied the all-zero schema placeholder SHA-1.
    PlaceholderHash(Region),
    /// The shared [`crate::patch`] engine rejected or failed to verify the patch.
    Patch { region: Region, error: PatchError },
    /// The patched image failed [`Cartridge::from_image`] or container bounds checks.
    Image(LoadError),
}

impl fmt::Display for RegionPatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingRegion(region) => {
                write!(f, "cartridge has no {} region to patch", region.name())
            }
            Self::PlaceholderHash(region) => {
                write!(
                    f,
                    "patch for {} region uses a placeholder SHA-1 digest",
                    region.name()
                )
            }
            Self::Patch { region, error } => {
                write!(f, "patch for {} region failed: {error}", region.name())
            }
            Self::Image(error) => write!(f, "patched cartridge is invalid: {error}"),
        }
    }
}

impl std::error::Error for RegionPatchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Patch { error, .. } => Some(error),
            Self::Image(error) => Some(error),
            Self::MissingRegion(_) | Self::PlaceholderHash(_) => None,
        }
    }
}

/// Error from importing a Neo Geo cartridge and applying post-transform region patches.
#[derive(Debug)]
pub enum PatchedImportError {
    /// Identification, archive loading, transform or base hash verification failed.
    Import(ImportError),
    /// A region patch failed after the base normalized regions were built.
    Patch(RegionPatchError),
}

impl fmt::Display for PatchedImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Import(error) => fmt::Display::fmt(error, f),
            Self::Patch(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for PatchedImportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Import(error) => Some(error),
            Self::Patch(error) => Some(error),
        }
    }
}

impl From<ImportError> for PatchedImportError {
    fn from(error: ImportError) -> Self {
        Self::Import(error)
    }
}

impl From<RegionPatchError> for PatchedImportError {
    fn from(error: RegionPatchError) -> Self {
        Self::Patch(error)
    }
}

const fn is_placeholder(sha1: [u8; 20]) -> bool {
    let mut i = 0;
    while i < 20 {
        if sha1[i] != 0 {
            return false;
        }
        i += 1;
    }
    true
}

/// Apply one [`RegionPatch`] to a single normalized region's bytes without
/// mutating `base`.
///
/// # Errors
/// Returns [`RegionPatchError::PlaceholderHash`] if any verification SHA-1 is
/// all zero, or [`RegionPatchError::Patch`] when magic detection, embedded
/// checksums, SHA-1 verification or decoding fails.
pub fn apply_region_patch(
    base: &[u8],
    patch: &RegionPatch<'_>,
) -> Result<Vec<u8>, RegionPatchError> {
    if let Some(verify) = patch.verification {
        if is_placeholder(verify.patch_sha1)
            || is_placeholder(verify.base_sha1)
            || is_placeholder(verify.result_sha1)
        {
            return Err(RegionPatchError::PlaceholderHash(patch.region));
        }
        if let Some(detected) = patch::detect(patch.bytes)
            && detected != patch.format
        {
            return Err(RegionPatchError::Patch {
                region: patch.region,
                error: PatchError::WrongMagic,
            });
        }
        patch::apply_verified(
            base,
            patch.bytes,
            verify.patch_sha1,
            verify.base_sha1,
            verify.result_sha1,
        )
        .map_err(|error| RegionPatchError::Patch {
            region: patch.region,
            error,
        })
    } else {
        patch::apply(patch.format, base, patch.bytes).map_err(|error| RegionPatchError::Patch {
            region: patch.region,
            error,
        })
    }
}

/// Apply `patches` in slice order to the normalized regions of `image` and
/// return a validated [`Cartridge`].
///
/// Patches are staged on a clone of `image`, so a failure leaves the input
/// untouched. The returned cartridge's [`Cartridge::identity`] is computed from
/// the patched normalized regions.
///
/// # Errors
/// Returns [`RegionPatchError::MissingRegion`] for an absent region,
/// [`RegionPatchError::PlaceholderHash`] or [`RegionPatchError::Patch`] when a
/// patch fails, or [`RegionPatchError::Image`] if the result breaks region
/// requirements or unit alignment.
pub fn apply_region_patches(
    image: &PreparedImage,
    patches: &[RegionPatch<'_>],
) -> Result<Cartridge, RegionPatchError> {
    let mut staged = image.clone();
    for patch in patches {
        let base = staged
            .region(patch.region)
            .ok_or(RegionPatchError::MissingRegion(patch.region))?;
        let next = apply_region_patch(base, patch)?;
        staged
            .set_region(patch.region, next)
            .map_err(|error| RegionPatchError::Image(LoadError::Image(error)))?;
    }
    Cartridge::from_image(staged).map_err(RegionPatchError::Image)
}

/// Apply `patches` in slice order to the normalized regions of an already
/// prepared [`Cartridge`].
///
/// # Errors
/// Same as [`apply_region_patches`].
pub fn apply_cartridge_patches(
    cartridge: &Cartridge,
    patches: &[RegionPatch<'_>],
) -> Result<Cartridge, RegionPatchError> {
    apply_region_patches(cartridge.image(), patches)
}

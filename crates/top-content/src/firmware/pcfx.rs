// SPDX-License-Identifier: MPL-2.0
//! NEC PC-FX firmware identities (ADR-0037 §1, #703).
//!
//! Images are identified by exact length and SHA-1, never by name. The roles
//! are those of the board specification (`crates/top-core/src/pcfx/board.rs`,
//! notes 22 and 23); the digests are listed in `docs/process/CLEAN-ROOM.md`.
//! Console qualification is tracked per revision. The PC-FXGA requires its
//! card ROM. The FX-SCSI ROM is catalogued for identification (U-1720).
//! Board-specific admission delegates to `PcfxBios` in `top-core`.

use super::images;
use sha1::{Digest, Sha1};
use std::fmt;
use std::path::{Path, PathBuf};
pub use top_core::pcfx::PcfxBiosQualification;
use top_core::pcfx::board::{PCFX_BIOS_SHA1, PCFX_BIOS_SIZE, PCFX_FXGA_BIOS_SHA1};
use top_core::pcfx::{PcfxBios, PcfxBiosError, PcfxBiosRevision, PcfxBoard};

/// What a catalogued image is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxFirmwareRole {
    ConsoleV100,
    ConsoleV101,
    FxgaCard,
    FxScsi,
}

/// One catalogue row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxFirmware {
    pub role: PcfxFirmwareRole,
    pub size: usize,
    pub qualification: Option<PcfxBiosQualification>,
    pub sha1: &'static str,
}

pub const CATALOG: [PcfxFirmware; 4] = [
    PcfxFirmware {
        role: PcfxFirmwareRole::ConsoleV100,
        qualification: PcfxBiosRevision::V100.qualification(),
        size: PCFX_BIOS_SIZE,
        sha1: PCFX_BIOS_SHA1[0],
    },
    PcfxFirmware {
        role: PcfxFirmwareRole::ConsoleV101,
        qualification: PcfxBiosRevision::V101.qualification(),
        size: PCFX_BIOS_SIZE,
        sha1: PCFX_BIOS_SHA1[1],
    },
    PcfxFirmware {
        role: PcfxFirmwareRole::FxgaCard,
        qualification: PcfxBiosRevision::Fxga.qualification(),
        size: PCFX_BIOS_SIZE,
        sha1: PCFX_FXGA_BIOS_SHA1,
    },
    PcfxFirmware {
        role: PcfxFirmwareRole::FxScsi,
        qualification: None,
        size: 0x8_0000,
        sha1: "65482a23ac5c10a6095aee1db5824cca54ead6e5",
    },
];

/// Look up an image by its length and SHA-1.
#[must_use]
pub fn identify(size: u64, sha1: &str) -> Option<PcfxFirmware> {
    CATALOG
        .into_iter()
        .find(|entry| entry.size as u64 == size && entry.sha1 == sha1)
}

/// The catalogued images of the BIOS folder and its ZIP archives, loose files
/// first ([`images::visit`]).
#[must_use]
pub fn scan(folder: &Path) -> Vec<(PcfxFirmware, PathBuf)> {
    images::scan(
        folder,
        |len| CATALOG.iter().any(|entry| entry.size as u64 == len),
        |bytes| identify(bytes.len() as u64, &format!("{:x}", Sha1::digest(bytes))),
    )
}

/// Why the chosen file cannot boot the selected board.
#[derive(Debug, Eq, PartialEq)]
pub enum PcfxLoadError {
    Unreadable(String),
    /// The reason `PcfxBios::resolve` gives: no choice, wrong size, unknown
    /// image, unqualified image or the PC-FXGA card ROM.
    Refused(PcfxBiosError),
}

impl fmt::Display for PcfxLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => write!(f, "Cannot read the PC-FX BIOS. {error}"),
            Self::Refused(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for PcfxLoadError {}

/// Read the chosen console BIOS file and admit it through `PcfxBios::resolve`.
///
/// # Errors
/// Reports an unreadable file, or why the image is refused.
pub fn load(path: Option<&Path>) -> Result<PcfxBios, PcfxLoadError> {
    load_for_board(PcfxBoard::Console, path)
}

/// Admit the chosen firmware for the selected PC-FX board.
///
/// # Errors
/// Reports an unreadable file or a firmware refusal for the selected board.
pub fn load_for_board(board: PcfxBoard, path: Option<&Path>) -> Result<PcfxBios, PcfxLoadError> {
    let bytes = match path {
        None => None,
        Some(path) => {
            let unreadable = |error: std::io::Error| PcfxLoadError::Unreadable(error.to_string());
            let found = images::size(path).map_err(unreadable)?;
            // Bound the read: a wrong size is refused before reading.
            if found != PCFX_BIOS_SIZE as u64 {
                let found = usize::try_from(found).unwrap_or(usize::MAX);
                return Err(PcfxLoadError::Refused(PcfxBiosError::Size(found)));
            }
            let file = images::open(path).map_err(unreadable)?;
            Some(
                images::read_exact(file, found)
                    .map_err(unreadable)?
                    .into_boxed_slice(),
            )
        }
    };
    match board {
        PcfxBoard::Console => PcfxBios::resolve(bytes),
        PcfxBoard::Fxga => PcfxBios::resolve_fxga(bytes),
    }
    .map_err(PcfxLoadError::Refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_need_the_exact_size_and_digest() {
        for entry in CATALOG {
            assert_eq!(identify(entry.size as u64, entry.sha1), Some(entry));
            assert_eq!(identify(entry.size as u64 - 1, entry.sha1), None);
        }
    }

    #[test]
    fn no_choice_is_refused() {
        assert!(matches!(
            load(None),
            Err(PcfxLoadError::Refused(PcfxBiosError::Missing))
        ));
    }
}

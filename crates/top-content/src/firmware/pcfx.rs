// SPDX-License-Identifier: MPL-2.0
//! NEC PC-FX firmware identities (ADR-0037 §1, #703).
//!
//! Images are identified by exact length and SHA-1, never by name. The roles
//! are those of the board specification (`crates/top-core/src/pcfx/board.rs`,
//! notes 22 and 23); the digests are listed in `docs/process/CLEAN-ROOM.md`.
//! Only the two console rows boot a machine. The PC-FXGA card ROM is refused
//! as a console BIOS, and the FX-SCSI expansion ROM is neither required nor
//! loaded (U-1720).

use super::{image_size, open_image, read_image};
use sha1::{Digest, Sha1};
use std::fmt;
use std::path::Path;
use top_core::pcfx::board::{PCFX_BIOS_SHA1, PCFX_BIOS_SIZE};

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
    pub sha1: &'static str,
}

pub const CATALOG: [PcfxFirmware; 4] = [
    PcfxFirmware {
        role: PcfxFirmwareRole::ConsoleV100,
        size: PCFX_BIOS_SIZE,
        sha1: PCFX_BIOS_SHA1[0],
    },
    PcfxFirmware {
        role: PcfxFirmwareRole::ConsoleV101,
        size: PCFX_BIOS_SIZE,
        sha1: PCFX_BIOS_SHA1[1],
    },
    PcfxFirmware {
        role: PcfxFirmwareRole::FxgaCard,
        size: PCFX_BIOS_SIZE,
        sha1: "a9372202a5db302064c994fcda9b24d29bb1b41c",
    },
    PcfxFirmware {
        role: PcfxFirmwareRole::FxScsi,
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

/// Console BIOS revision, part of the machine identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxBiosRevision {
    V100,
    V101,
}

/// A verified console boot ROM of [`PCFX_BIOS_SIZE`] bytes.
pub struct PcfxBios {
    pub revision: PcfxBiosRevision,
    pub bytes: Box<[u8]>,
}

impl fmt::Debug for PcfxBios {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PcfxBios")
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

/// Why an image cannot be the console BIOS.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PcfxBiosError {
    Absent,
    Unreadable(String),
    WrongSize { found: u64 },
    Unknown { sha1: String },
    FxgaCardRom,
}

impl fmt::Display for PcfxBiosError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => f.write_str("A PC-FX console BIOS (v1.00 or v1.01) is required."),
            Self::Unreadable(error) => write!(f, "Cannot read the PC-FX BIOS. {error}"),
            Self::WrongSize { found } => write!(
                f,
                "The PC-FX BIOS must be {PCFX_BIOS_SIZE} bytes, not {found}."
            ),
            Self::Unknown { sha1 } => write!(f, "Unknown PC-FX BIOS SHA-1 {sha1}."),
            Self::FxgaCardRom => f.write_str(
                "This is the PC-FXGA card ROM. A PC-FX console BIOS (v1.00 or v1.01) is required.",
            ),
        }
    }
}

impl std::error::Error for PcfxBiosError {}

/// Admit an image as the console BIOS.
///
/// # Errors
/// Refuses a wrong size, an unknown image and the PC-FXGA card ROM.
pub fn console_bios(bytes: Vec<u8>) -> Result<PcfxBios, PcfxBiosError> {
    if bytes.len() != PCFX_BIOS_SIZE {
        return Err(PcfxBiosError::WrongSize {
            found: bytes.len() as u64,
        });
    }
    let sha1 = format!("{:x}", Sha1::digest(&bytes));
    let revision = match identify(bytes.len() as u64, &sha1).map(|entry| entry.role) {
        Some(PcfxFirmwareRole::ConsoleV100) => PcfxBiosRevision::V100,
        Some(PcfxFirmwareRole::ConsoleV101) => PcfxBiosRevision::V101,
        Some(PcfxFirmwareRole::FxgaCard) => return Err(PcfxBiosError::FxgaCardRom),
        Some(PcfxFirmwareRole::FxScsi) | None => return Err(PcfxBiosError::Unknown { sha1 }),
    };
    Ok(PcfxBios {
        revision,
        bytes: bytes.into_boxed_slice(),
    })
}

/// Read and admit the chosen console BIOS file.
///
/// # Errors
/// Reports no choice, an unreadable file or a refusal of [`console_bios`].
pub fn load(path: Option<&Path>) -> Result<PcfxBios, PcfxBiosError> {
    let path = path.ok_or(PcfxBiosError::Absent)?;
    let unreadable = |error: std::io::Error| PcfxBiosError::Unreadable(error.to_string());
    let found = image_size(path).map_err(unreadable)?;
    if found != PCFX_BIOS_SIZE as u64 {
        return Err(PcfxBiosError::WrongSize { found });
    }
    console_bios(
        open_image(path)
            .and_then(|file| read_image(file, found))
            .map_err(unreadable)?,
    )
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
    fn other_images_are_refused_with_a_reason() {
        assert_eq!(load(None).unwrap_err(), PcfxBiosError::Absent);
        assert_eq!(
            console_bios(vec![0; 16]).unwrap_err(),
            PcfxBiosError::WrongSize { found: 16 }
        );
        assert!(matches!(
            console_bios(vec![0; PCFX_BIOS_SIZE]),
            Err(PcfxBiosError::Unknown { .. })
        ));
    }
}

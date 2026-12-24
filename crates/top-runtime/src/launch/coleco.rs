// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` host cartridge launch: board choice and firmware image.
//!
//! The console starts nothing without its 8 KiB ROM, so there is no
//! replacement to fall back to. The 60 Hz console is the only one offered:
//! the European one waits for its firmware row (#3530).
//!
//! Both connectors hold a Hand Controller. Choosing another unit, and reading
//! the host's, wait for the declared controls of ADR-0065.

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::firmware::{Folder, Slot};
use top_core::coleco::Config;
pub use top_core::coleco::{BoardKind, Cartridge, CartridgeError};
use top_session::{ColecoSession, coleco::ColecoBoot};

/// Why the console's ROM is not ready.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    Missing,
    /// The file has the wrong size, is another image or cannot be read.
    Unusable(String),
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => out.write_str("ColecoVision BIOS missing"),
            Self::Unusable(detail) => write!(out, "ColecoVision BIOS: {detail}"),
        }
    }
}

impl std::error::Error for FirmwareError {}

/// The console's ROM and the file it came from.
#[derive(Clone, Debug)]
pub struct SelectedFirmware {
    pub bytes: Arc<[u8]>,
    pub path: PathBuf,
}

/// Read the chosen image, or the one found in the BIOS folder.
///
/// # Errors
/// Reports a missing image and one that is not the console's ROM.
pub fn firmware(
    explicit: Option<&Path>,
    bios_dir: &Path,
) -> Result<SelectedFirmware, FirmwareError> {
    let unusable = |error: io::Error| FirmwareError::Unusable(error.to_string());
    let folder = if explicit.is_some() {
        Folder::default()
    } else {
        match Folder::scan(bios_dir) {
            Ok(folder) => folder,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Folder::default(),
            Err(error) => return Err(unusable(error)),
        }
    };
    let path = folder
        .resolve(Slot::ColecoBios, explicit, None)
        .ok_or(FirmwareError::Missing)?;
    match Slot::ColecoBios.read(&path) {
        Ok(bytes) => Ok(SelectedFirmware {
            bytes: bytes.into(),
            path,
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(FirmwareError::Missing),
        Err(error) => Err(unusable(error)),
    }
}

/// Mount an image on the board its size and header ask for.
///
/// # Errors
/// Refuses an image that fits no known board.
pub fn cartridge(image: &[u8]) -> Result<Cartridge, CartridgeError> {
    Cartridge::from_image(image.into(), None)
}

/// Power the console on.
///
/// # Errors
/// Reports an image that fits no board, and a refused firmware image.
pub fn boot_session(
    image: &[u8],
    firmware: Arc<[u8]>,
    instance: NonZeroU64,
) -> io::Result<ColecoSession> {
    let cartridge = cartridge(image).map_err(io::Error::other)?;
    ColecoSession::boot(
        ColecoBoot {
            config: Config::default(),
            firmware: Some(firmware),
            cartridge,
        },
        instance,
    )
    .map_err(|error| io::Error::other(format!("ColecoVision launch: {error:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_and_a_wrong_image_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            firmware(None, dir.path()).unwrap_err(),
            FirmwareError::Missing
        );
        assert_eq!(
            firmware(None, &dir.path().join("absent")).unwrap_err(),
            FirmwareError::Missing
        );
        let path = dir.path().join("monitor");
        std::fs::write(&path, vec![0; 0x2000]).unwrap();
        assert!(matches!(
            firmware(Some(&path), dir.path()),
            Err(FirmwareError::Unusable(_))
        ));
    }
}

// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` host cartridge launch: board choice and firmware image.
//!
//! The console starts nothing without its 8 KiB ROM, so there is no
//! replacement to fall back to. Keep the chosen profile with its verified
//! image from staging through power-on.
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
pub use top_core::coleco::{BoardKind, BoardProfile, Cartridge, CartridgeError, VideoStandard};
use top_core::coleco::{Config, Model};
use top_session::{ColecoSession, coleco::ColecoBoot};

pub const VIDEO_KEY: &str = "coleco.video";

/// Existing settings without a selection keep the original 60 Hz board.
#[must_use]
pub fn profile(value: Option<&str>) -> BoardProfile {
    let video = match value {
        Some("pal") => VideoStandard::Pal,
        _ => VideoStandard::Ntsc,
    };
    BoardProfile::new(Model::ColecoVision, video)
}

/// Why the console's ROM is not ready.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    Missing(Slot),
    /// The file has the wrong size, is another image or cannot be read.
    Unusable(Slot, String),
}

impl FirmwareError {
    #[must_use]
    pub const fn slot(&self) -> Slot {
        match self {
            Self::Missing(slot) | Self::Unusable(slot, _) => *slot,
        }
    }
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(slot) => write!(out, "ColecoVision BIOS missing ({})", slot.key()),
            Self::Unusable(slot, detail) => {
                write!(out, "ColecoVision BIOS ({}): {detail}", slot.key())
            }
        }
    }
}

impl std::error::Error for FirmwareError {}

/// A ROM verified for one console. Only the resolver can pair the two.
#[derive(Clone, Debug)]
pub struct SelectedFirmware {
    profile: BoardProfile,
    bytes: Arc<[u8]>,
    pub path: PathBuf,
}

/// Read the chosen image, or the one found in the BIOS folder.
///
/// # Errors
/// Reports a missing image and one that is not the console's ROM.
pub fn firmware(
    profile: BoardProfile,
    explicit: Option<&Path>,
    bios_dir: &Path,
) -> Result<SelectedFirmware, FirmwareError> {
    let slot = Slot::for_coleco(profile.video());
    let unusable = |error: io::Error| FirmwareError::Unusable(slot, error.to_string());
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
        .resolve(slot, explicit, None)
        .ok_or(FirmwareError::Missing(slot))?;
    match slot.read(&path) {
        Ok(bytes) => Ok(SelectedFirmware {
            profile,
            bytes: bytes.into(),
            path,
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(FirmwareError::Missing(slot)),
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
    firmware: &SelectedFirmware,
    instance: NonZeroU64,
) -> io::Result<ColecoSession> {
    let cartridge = cartridge(image).map_err(io::Error::other)?;
    ColecoSession::boot(
        ColecoBoot {
            config: Config {
                profile: firmware.profile,
                ..Config::default()
            },
            firmware: Some(Arc::clone(&firmware.bytes)),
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
    fn selected_profile_reaches_the_session_with_262_or_313_lines() {
        let mut image = vec![0; 0x2000];
        image[..2].copy_from_slice(&[0xaa, 0x55]);
        for (setting, video, lines) in [
            (None, VideoStandard::Ntsc, 262),
            (Some("ntsc"), VideoStandard::Ntsc, 262),
            (Some("pal"), VideoStandard::Pal, 313),
        ] {
            let selected = SelectedFirmware {
                profile: profile(setting),
                bytes: vec![0; 0x2000].into(),
                path: "synthetic".into(),
            };
            let session = boot_session(&image, &selected, NonZeroU64::MIN).unwrap();
            assert_eq!(session.profile().video(), video);
            assert_eq!(session.profile().video().lines_per_field(), lines);
        }
    }

    #[test]
    fn a_missing_and_a_wrong_image_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("monitor");
        std::fs::write(&path, vec![0; 0x2000]).unwrap();
        for (board, slot) in [
            (profile(None), Slot::ColecoBios),
            (profile(Some("pal")), Slot::ColecoPalBios),
        ] {
            for folder in [dir.path().to_owned(), dir.path().join("absent")] {
                assert_eq!(
                    firmware(board, None, &folder).unwrap_err(),
                    FirmwareError::Missing(slot)
                );
            }
            assert!(matches!(
                firmware(board, Some(&path), dir.path()),
                Err(FirmwareError::Unusable(expected, _)) if expected == slot
            ));
        }
    }
}

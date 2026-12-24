// SPDX-License-Identifier: MPL-2.0
//! Game.com firmware selection for a desktop or headless launch (ADR-0052).
//! The console runs with its two own ROM images only.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use top_content::firmware::{Folder, Slot, gamecom::IMAGES};
use top_core::gamecom::Firmware;
use top_session::GamecomFirmware;

/// Why the firmware could not be read. The text names an image by its length
/// and digest and never by a file path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirmwareError {
    /// These images were not found.
    Missing(Vec<(Slot, Firmware)>),
    /// The file chosen for a slot is not its image, or cannot be read.
    Unusable {
        slot: Slot,
        image: Firmware,
        detail: String,
    },
}

impl fmt::Display for FirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = |f: &mut fmt::Formatter<'_>, slot: Slot, image: &Firmware| {
            write!(
                f,
                " {} ({} bytes, SHA-1 {})",
                slot.key(),
                image.len,
                image.sha1
            )
        };
        match self {
            Self::Missing(images) => {
                f.write_str("Missing Game.com firmware:")?;
                images
                    .iter()
                    .try_for_each(|(slot, image)| name(f, *slot, image))
            }
            Self::Unusable {
                slot,
                image,
                detail,
            } => {
                f.write_str("Unusable Game.com firmware:")?;
                name(f, *slot, image)?;
                write!(f, ": {detail}")
            }
        }
    }
}

impl std::error::Error for FirmwareError {}

/// Read both images: a file chosen for a slot, or else the BIOS folder's.
///
/// # Errors
/// Lists every image that is missing, or says why a chosen file is refused.
pub fn resolve_firmware<'a>(
    explicit: impl Fn(Slot) -> Option<&'a Path>,
    bios_dir: &Path,
) -> Result<(GamecomFirmware, [PathBuf; 2]), FirmwareError> {
    let folder = Folder::scan(bios_dir).unwrap_or_default();
    let mut missing = Vec::new();
    let mut found = Vec::new();
    for (slot, image) in IMAGES {
        let Some(path) = explicit(slot)
            .map(Path::to_owned)
            .or_else(|| folder.detected(slot).map(|dump| dump.path.clone()))
        else {
            missing.push((slot, image));
            continue;
        };
        let bytes = slot.read(&path).map_err(|error| FirmwareError::Unusable {
            slot,
            image,
            detail: error.to_string(),
        })?;
        found.push((bytes, path));
    }
    if !missing.is_empty() {
        return Err(FirmwareError::Missing(missing));
    }
    let paths = std::array::from_fn(|index| found[index].1.clone());
    let images = found.into_iter().map(|(bytes, _)| bytes.into_boxed_slice());
    // Each slot has verified its image, so both are there.
    GamecomFirmware::find(images)
        .map(|firmware| (firmware, paths))
        .map_err(|_| FirmwareError::Missing(IMAGES.to_vec()))
}

#[cfg(test)]
mod tests {
    use top_content::firmware::gamecom::SYSTEM_LEN;

    use super::*;

    #[test]
    fn a_refusal_names_images_by_length_and_digest() {
        let dir = tempfile::tempdir().unwrap();
        let error = resolve_firmware(|_| None, dir.path()).unwrap_err();
        assert_eq!(error, FirmwareError::Missing(IMAGES.to_vec()));
        for (_, image) in IMAGES {
            assert!(error.to_string().contains(image.sha1));
            assert!(error.to_string().contains(&image.len.to_string()));
        }

        // The right size with the wrong contents is no image of the console,
        // whether it was found or chosen.
        let path = dir.path().join("private-name.bin");
        std::fs::write(&path, vec![0; usize::try_from(SYSTEM_LEN).unwrap()]).unwrap();
        assert_eq!(
            resolve_firmware(|_| None, dir.path()).unwrap_err(),
            FirmwareError::Missing(IMAGES.to_vec())
        );
        let error = resolve_firmware(
            |slot| (slot == Slot::GamecomSystem).then_some(path.as_path()),
            dir.path(),
        )
        .unwrap_err();
        assert!(matches!(
            error,
            FirmwareError::Unusable {
                slot: Slot::GamecomSystem,
                ..
            }
        ));
        assert!(!error.to_string().contains("private-name"), "{error}");
    }
}

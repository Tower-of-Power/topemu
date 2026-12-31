// SPDX-License-Identifier: MPL-2.0
//! Firmware of the chips on SNES cartridges
//! (`corpus/firmware/snes-inventory.toml`, ADR-0028 §7).
//!
//! # Contract
//!
//! 1. A chip runs its own program or tables. There is no replacement for a
//!    missing image, so a game with such a chip does not start without it.
//! 2. Size, SHA-1 and SHA-256 identify an image; its name does not. An image
//!    is found under any name, loose or in a ZIP archive.
//! 3. A name is used for one thing: a file that has the expected name and is
//!    not the image is reported by that name, so that a bad dump is not
//!    reported as a missing one.
//! 4. Only names, sizes and digests live here.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_cart::snes::{BoardProfile, CANONICAL_CX4_DATA, Cx4FirmwareSpec, Mapper};

use crate::firmware::images;

/// A cartridge chip that needs an image from the player.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChipRom {
    /// Capcom Cx4: 1024 table words of 24 bits.
    Cx4,
}

/// One image of a chip.
struct Part {
    /// The name that the refusals ask for.
    name: &'static str,
    bytes: usize,
    sha1: [u8; 20],
    sha256: [u8; 32],
}

const CX4_DATA: Part = Part {
    name: "cx4.data.rom",
    bytes: CANONICAL_CX4_DATA.bytes,
    sha1: CANONICAL_CX4_DATA.sha1,
    sha256: CANONICAL_CX4_DATA.sha256,
};

impl Part {
    fn is(&self, bytes: &[u8]) -> bool {
        bytes.len() == self.bytes
            && Sha1::digest(bytes)[..] == self.sha1
            && Sha256::digest(bytes)[..] == self.sha256
    }

    fn check(&self, file: &Path, bytes: &[u8]) -> Result<(), ChipFirmwareError> {
        if self.is(bytes) {
            Ok(())
        } else {
            Err(ChipFirmwareError::Unverified {
                file: images::label(file),
                sha1: format!("{:x}", Sha1::digest(bytes)),
            })
        }
    }
}

impl ChipRom {
    pub const ALL: [Self; 1] = [Self::Cx4];

    /// The chip of `board` that needs an image, if it has one.
    #[must_use]
    pub const fn of(board: &BoardProfile) -> Option<Self> {
        match board.mapper {
            Mapper::Cx4 { .. } => Some(Self::Cx4),
            _ => None,
        }
    }

    /// The key of the row in Settings → BIOS.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Cx4 => "snes-cx4",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|chip| chip.key() == key)
    }

    /// The chip as a player knows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cx4 => "Capcom Cx4",
        }
    }

    /// The name of the row in Settings → BIOS.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cx4 => "Capcom Cx4 data ROM (SNES)",
        }
    }

    /// The files that a refusal asks for.
    #[must_use]
    pub const fn files(self) -> &'static str {
        match self {
            Self::Cx4 => "cx4.data.rom (3,072 bytes)",
        }
    }
}

/// The verified images of one chip, ready to boot with.
///
/// Boot checks the bytes against `expected` again. The lookup of this module
/// gives the canonical digests only; a test may give those of an image it made.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChipFirmware {
    Cx4 {
        expected: Cx4FirmwareSpec,
        data: Vec<u8>,
    },
}

impl ChipFirmware {
    /// Name and SHA-256 of each image.
    #[must_use]
    pub fn digests(&self) -> Vec<(&'static str, [u8; 32])> {
        match self {
            Self::Cx4 { expected, .. } => vec![("Capcom Cx4 data ROM", expected.sha256)],
        }
    }
}

/// Images and the files they came from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoundChip {
    pub firmware: ChipFirmware,
    pub files: Vec<PathBuf>,
}

/// Why a chip has no usable firmware.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChipFirmwareError {
    Missing {
        chip: ChipRom,
    },
    WrongSize {
        file: String,
        expected: usize,
        actual: u64,
    },
    Unverified {
        file: String,
        sha1: String,
    },
    Unreadable {
        file: String,
        message: String,
    },
}

impl fmt::Display for ChipFirmwareError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { chip } => write!(
                f,
                "{} firmware is missing. Put {} in the BIOS folder.",
                chip.name(),
                chip.files()
            ),
            Self::WrongSize {
                file,
                expected,
                actual,
            } => write!(
                f,
                "{file} has the wrong size: expected {expected} bytes, found {actual} bytes."
            ),
            Self::Unverified { file, sha1 } => {
                write!(f, "{file} is not a verified dump (SHA-1 {sha1}).")
            }
            Self::Unreadable { file, message } => write!(f, "Could not read {file}: {message}"),
        }
    }
}

impl std::error::Error for ChipFirmwareError {}

fn unreadable(path: &Path, error: &io::Error) -> ChipFirmwareError {
    ChipFirmwareError::Unreadable {
        file: images::label(path),
        message: error.to_string(),
    }
}

/// The chip images of one folder.
#[derive(Debug, Default)]
pub struct ChipFolder {
    found: Vec<(&'static str, PathBuf, Vec<u8>)>,
    refused: Vec<(&'static str, ChipFirmwareError)>,
}

impl ChipFolder {
    /// Read the images once, for every chip. A folder that cannot be opened
    /// has none.
    #[must_use]
    pub fn scan(folder: &Path) -> Self {
        Self::scan_parts(folder, &[&CX4_DATA])
    }

    fn scan_parts(folder: &Path, parts: &[&Part]) -> Self {
        let mut scan = Self::default();
        let wanted = |size| parts.iter().any(|part| part.bytes as u64 == size);
        let _ = images::visit(folder, wanted, |image| {
            for part in parts {
                if part.is(image.bytes) {
                    scan.found
                        .push((part.name, image.path.to_owned(), image.bytes.to_vec()));
                } else if image.path.file_name() == Some(part.name.as_ref())
                    && image.bytes.len() == part.bytes
                    && let Err(error) = part.check(image.path, image.bytes)
                {
                    scan.refused.push((part.name, error));
                }
            }
        });
        for part in parts {
            let path = folder.join(part.name);
            if let Ok(file) = fs::metadata(&path)
                && file.is_file()
                && file.len() != part.bytes as u64
            {
                scan.refused.push((
                    part.name,
                    ChipFirmwareError::WrongSize {
                        file: part.name.into(),
                        expected: part.bytes,
                        actual: file.len(),
                    },
                ));
            }
        }
        scan
    }

    /// The image of `part`. A file that has its name and is not the image is
    /// the reason when no other file is the image.
    fn part(&self, chip: ChipRom, part: &Part) -> Result<(PathBuf, Vec<u8>), ChipFirmwareError> {
        if let Some((_, path, bytes)) = self.found.iter().find(|(name, ..)| *name == part.name) {
            return Ok((path.clone(), bytes.clone()));
        }
        Err(self
            .refused
            .iter()
            .find(|(name, _)| *name == part.name)
            .map_or(ChipFirmwareError::Missing { chip }, |(_, error)| {
                error.clone()
            }))
    }

    /// The firmware of `chip`.
    ///
    /// # Errors
    /// Reports a missing image, or the file that has its name and is another.
    pub fn firmware(&self, chip: ChipRom) -> Result<FoundChip, ChipFirmwareError> {
        match chip {
            ChipRom::Cx4 => {
                let (path, data) = self.part(chip, &CX4_DATA)?;
                Ok(FoundChip {
                    firmware: ChipFirmware::Cx4 {
                        expected: CANONICAL_CX4_DATA,
                        data,
                    },
                    files: vec![path],
                })
            }
        }
    }
}

/// Read the file that the player chose for `chip`.
///
/// # Errors
/// Reports an unreadable file, or one that is not the image.
pub fn read_chip(chip: ChipRom, path: &Path) -> Result<FoundChip, ChipFirmwareError> {
    let read = |part: &Part| {
        let (bytes, size) =
            images::read(path, part.bytes as u64).map_err(|error| unreadable(path, &error))?;
        if size != part.bytes as u64 {
            return Err(ChipFirmwareError::WrongSize {
                file: images::label(path),
                expected: part.bytes,
                actual: size,
            });
        }
        part.check(path, &bytes)?;
        Ok(bytes)
    };
    match chip {
        ChipRom::Cx4 => Ok(FoundChip {
            firmware: ChipFirmware::Cx4 {
                expected: CANONICAL_CX4_DATA,
                data: read(&CX4_DATA)?,
            },
            files: vec![path.to_owned()],
        }),
    }
}

/// The firmware of `chip`: the file the player chose, else the images of
/// `folder`.
///
/// # Errors
/// Reports a missing or wrong image by its file name.
pub fn resolve_chip(
    chip: ChipRom,
    chosen: Option<&Path>,
    folder: Option<&Path>,
) -> Result<FoundChip, ChipFirmwareError> {
    match (chosen, folder) {
        (Some(path), _) => read_chip(chip, path),
        (None, Some(folder)) => ChipFolder::scan(folder).firmware(chip),
        (None, None) => Err(ChipFirmwareError::Missing { chip }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image this test made, under the name of the Cx4 data ROM.
    fn made_up(bytes: &[u8]) -> Part {
        Part {
            name: CX4_DATA.name,
            bytes: bytes.len(),
            sha1: Sha1::digest(bytes).into(),
            sha256: Sha256::digest(bytes).into(),
        }
    }

    #[test]
    fn a_missing_chip_image_is_asked_for_by_file_name() {
        let folder = tempfile::tempdir().unwrap();
        for folder in [Some(folder.path()), None] {
            let error = resolve_chip(ChipRom::Cx4, None, folder).unwrap_err();
            assert_eq!(error, ChipFirmwareError::Missing { chip: ChipRom::Cx4 });
            assert!(error.to_string().contains("cx4.data.rom"));
        }
    }

    #[test]
    fn a_wrong_chip_image_is_refused_by_its_file_name() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("cx4.data.rom");
        fs::write(&path, [0; 100]).unwrap();
        for chosen in [None, Some(path.as_path())] {
            let error = resolve_chip(ChipRom::Cx4, chosen, Some(folder.path())).unwrap_err();
            assert_eq!(
                error.to_string(),
                "cx4.data.rom has the wrong size: expected 3072 bytes, found 100 bytes."
            );
        }

        fs::write(&path, [0; 3072]).unwrap();
        for chosen in [None, Some(path.as_path())] {
            let error = resolve_chip(ChipRom::Cx4, chosen, Some(folder.path())).unwrap_err();
            assert!(matches!(error, ChipFirmwareError::Unverified { .. }));
            assert!(error.to_string().starts_with("cx4.data.rom is not"));
        }

        let absent = folder.path().join("absent.bin");
        let error = resolve_chip(ChipRom::Cx4, Some(&absent), None).unwrap_err();
        assert!(matches!(error, ChipFirmwareError::Unreadable { .. }));
    }

    #[test]
    fn an_image_is_found_by_its_digests_under_any_name() {
        let bytes: Vec<u8> = (0..=255).cycle().take(3072).collect();
        let part = made_up(&bytes);
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("a.bin"), &bytes).unwrap();
        // The bad dump under the expected name does not hide the good one.
        fs::write(folder.path().join(part.name), [0; 3072]).unwrap();
        let scan = ChipFolder::scan_parts(folder.path(), &[&part]);
        let (path, found) = scan.part(ChipRom::Cx4, &part).unwrap();
        assert_eq!(path, folder.path().join("a.bin"));
        assert_eq!(found, bytes);

        fs::remove_file(folder.path().join("a.bin")).unwrap();
        let scan = ChipFolder::scan_parts(folder.path(), &[&part]);
        assert!(matches!(
            scan.part(ChipRom::Cx4, &part),
            Err(ChipFirmwareError::Unverified { .. })
        ));
    }

    #[test]
    fn each_chip_has_its_own_key() {
        for chip in ChipRom::ALL {
            assert_eq!(ChipRom::from_key(chip.key()), Some(chip));
        }
        assert_eq!(ChipRom::from_key("snes-smp-ipl"), None);
    }
}

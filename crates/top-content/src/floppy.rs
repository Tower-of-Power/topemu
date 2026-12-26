// SPDX-License-Identifier: MPL-2.0
//! Floppy disk images as media (ADR-0066 §2.13).
//!
//! `top-floppy` reads the formats. This module says when a file counts as a
//! floppy image, and gives each floppy in it the identity of a medium. It names
//! no system: that comes from the drive the floppy is put in.

use std::{fmt, path::Path};

use sha2::{Digest, Sha256};
pub use top_floppy::{FloppyImage, ImageError};

use crate::{MediumId, MediumScheme};

/// Role of the first floppy drive of a machine. A second one is `floppy.2`.
pub const ROLE: &str = "floppy";

/// Extensions of D88 containers and sector dumps.
const EXTENSIONS: [&str; 7] = ["d77", "d88", "hdm", "ima", "img", "xdf", "2hd"];

/// One floppy of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Floppy {
    pub image: FloppyImage,
    /// SHA-256 and size of the bytes of this floppy alone.
    pub medium: MediumId,
}

/// Why a file is not taken as a floppy image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloppyError {
    /// `top-floppy` refuses the bytes.
    Image(ImageError),
    /// The size is that of a sector dump, and nothing else says floppy.
    OnlySize,
}

impl fmt::Display for FloppyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Image(ImageError::Unknown) => "not a known floppy image format",
            Self::Image(ImageError::Inconsistent) => "the floppy image is damaged",
            Self::OnlySize => "only the size of the file is that of a floppy image",
        })
    }
}

impl std::error::Error for FloppyError {}

#[must_use]
pub fn has_floppy_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// The floppies of a file, in its order.
///
/// A D88 container is known by its header. A sector dump has no mark, so it is
/// taken only if `expected` is set: the file has a floppy extension, or the
/// player chose it as a floppy.
///
/// # Errors
/// The bytes are not a floppy image, or only their size says so.
pub fn read_floppies(bytes: &[u8], expected: bool) -> Result<Vec<Floppy>, FloppyError> {
    let images = FloppyImage::open(bytes).map_err(FloppyError::Image)?;
    if !expected && !images[0].has_header() {
        return Err(FloppyError::OnlySize);
    }
    Ok(images.into_iter().map(Floppy::new).collect())
}

impl Floppy {
    fn new(image: FloppyImage) -> Self {
        let bytes = image.bytes();
        let medium = MediumId {
            role: ROLE.into(),
            scheme: MediumScheme::Sha256,
            digest: Sha256::digest(bytes).into(),
            size: bytes.len() as u64,
        };
        Self { image, medium }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: usize = 1_261_568;
    /// Where a D88 header has the size of its disk.
    const CONTAINER_SIZE: std::ops::Range<usize> = 0x1c..0x20;

    /// A container with one sector of 256 bytes on its first track.
    fn container(fill: u8) -> Vec<u8> {
        const TABLE_END: usize = 0x20 + 164 * 4;
        let mut disk = vec![0; TABLE_END];
        disk[0x20..0x24].copy_from_slice(&u32::try_from(TABLE_END).unwrap().to_le_bytes());
        disk.extend([0, 0, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        disk.extend([fill; 256]);
        let size = u32::try_from(disk.len()).unwrap().to_le_bytes();
        disk[CONTAINER_SIZE].copy_from_slice(&size);
        disk
    }

    fn sha256(bytes: &[u8]) -> [u8; 32] {
        Sha256::digest(bytes).into()
    }

    #[test]
    fn each_floppy_of_a_container_is_a_medium_of_its_own() {
        let (first, second) = (container(1), container(2));
        let mut file = [first.clone(), second.clone()].concat();
        let alone = read_floppies(&first, false).unwrap();
        file.extend([0; 100]);
        let both = read_floppies(&file, false).unwrap();
        assert_eq!(both.len(), 2);
        // The other floppy and the filler are not in the digest.
        assert_eq!(both[0], alone[0]);
        for (floppy, bytes) in both.iter().zip([&first, &second]) {
            assert_eq!(floppy.medium.role, "floppy");
            assert_eq!(floppy.medium.scheme, MediumScheme::Sha256);
            assert_eq!(floppy.medium.digest, sha256(bytes));
            assert_eq!(floppy.medium.size, bytes.len() as u64);
        }
        assert_ne!(both[0].medium, both[1].medium);
    }

    #[test]
    fn a_dump_needs_more_than_its_size() {
        let mut dump = vec![0xe5; DUMP];
        assert_eq!(read_floppies(&dump, false), Err(FloppyError::OnlySize));
        // Its bytes can look like the size in a header.
        let size = u32::try_from(DUMP).unwrap().to_le_bytes();
        dump[CONTAINER_SIZE].copy_from_slice(&size);
        assert_eq!(read_floppies(&dump, false), Err(FloppyError::OnlySize));
        let floppies = read_floppies(&dump, true).unwrap();
        assert_eq!(floppies.len(), 1);
        assert_eq!(floppies[0].medium.digest, sha256(&dump));
        assert_eq!(floppies[0].medium.size, DUMP as u64);
    }

    #[test]
    fn other_files_are_refused() {
        for expected in [false, true] {
            let unknown = Err(FloppyError::Image(ImageError::Unknown));
            assert_eq!(read_floppies(&[], expected), unknown);
            assert_eq!(read_floppies(&[0xe5; 1000], expected), unknown);
            let mut cut = container(1);
            cut.pop();
            assert_eq!(
                read_floppies(&cut, expected),
                Err(FloppyError::Image(ImageError::Inconsistent))
            );
        }
    }

    #[test]
    fn marty_floppy_identity_uses_the_first_readable_boot_sector_only() {
        use crate::marty::{Title, boot_floppy, floppy_title};

        let mut disk = container(0);
        let sector = disk.len() - 256;
        disk[sector + 3..sector + 7].copy_from_slice(b"IPL4");
        let mut data = container(0);
        data[..4].copy_from_slice(b"IPL4");
        let packed = [disk.clone(), data].concat();
        let floppies = read_floppies(&packed, false).unwrap();
        let title = Title::floppy(&floppies[0]).unwrap();
        assert!(title.key().starts_with("marty-floppy-"));
        assert!(!boot_floppy(&floppies[1]));
        assert_eq!(title.content(None).media, [floppies[0].medium.clone()]);
        assert_eq!(
            title.content(Some(&floppies[1])).media,
            [floppies[1].medium.clone()]
        );
        for (byte, value) in [(2, 2), (7, 0x10), (8, 0xb0)] {
            let mut bad = disk.clone();
            bad[sector - 16 + byte] = value;
            assert!(!boot_floppy(&read_floppies(&bad, true).unwrap()[0]));
        }
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("boot.d88");
        std::fs::write(&path, packed).unwrap();
        assert_eq!(floppy_title(&path).unwrap(), Some(title));
        let mut raw = vec![0; DUMP];
        raw[..4].copy_from_slice(b"IPL4");
        for (file, recognized) in [("boot.XDF", true), ("other.bin", false)] {
            let path = temp.path().join(file);
            std::fs::write(&path, &raw).unwrap();
            assert_eq!(floppy_title(&path).unwrap().is_some(), recognized);
        }
    }

    #[test]
    fn extensions_ignore_case() {
        for name in ["a.d88", "a.D77", "a.hdm", "a.XDF"] {
            assert!(has_floppy_extension(Path::new(name)), "{name}");
        }
        for name in ["a.bin", "a.iso", "d88", "a"] {
            assert!(!has_floppy_extension(Path::new(name)), "{name}");
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin plug-in ROM board
//!
//! # Used in
//!
//! Pippin Atmark, @WORLD and KMP 2000. The host chooses one revision
//! independently of the disc and the console's RAM configuration \[1]\[2].
//!
//! # Overview and memory map
//!
//! The processor sees 4 MiB at 0xFFC00000 through 0xFFFFFFFF. The reset
//! vector is at 0xFFF00100 \[1]. The machine takes the bytes in increasing
//! address order and includes their digest in the launch identity \[3].
//!
//! # Behaviour and quirks
//!
//! 1. Golden Master, 1.2 and 1.3 each have a complete image. The two
//!    listings of Golden Master have one digest and make one choice.
//!    Lengths and SHA-1 values are single-source (MAME) \[1].
//! 2. Retail 1.0 has four 1 MiB chips. Each gives two successive bytes of
//!    every eight, low byte first in the chip file. In bus order these are
//!    341s0254, 341s0253, 341s0252 and 341s0251 (single-source, MAME) \[1].
//! 3. Require all parts of the chosen revision by raw length and SHA-1.
//!    No name, duplicate chip or other revision can fill a missing lane.
//!    The ROM itself decides whether to start a disc \[2].
//!
//! # Known unknowns
//!
//! U-5082 covers possible regional differences in revision 1.2.
//!
//! # References
//!
//! - \[1] `docs/research/pippin/README.md:100-107,176-194,393` (R-ROM,
//!   MAME `43299ee947b34307404b8c726a19cefd1357d1ad`).
//! - \[2] `docs/research/pippin/plan.md:60` (D6), ADR-0058 §6.
//! - \[3] `crates/top-machine-pippin/src/state.rs:108-115`.

use std::{io, path::Path};

use sha1::{Digest, Sha1};
use top_core::pippin::ROM_BYTES;

use super::images;

/// One selectable board. Only the catalogue defines accepted digests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Revision {
    key: &'static str,
    sha1: &'static [&'static str],
}

pub const CATALOG: [Revision; 4] = [
    Revision {
        key: "golden-master",
        sha1: &["eb8739cab1807c6c7c51acc7f4a3afc1f9c6ddbb"],
    },
    Revision {
        key: "1.0",
        sha1: &[
            "7cbf5d6999e890f5e9ab2bc4b10ca897c4dc2016",
            "d46ce4d87ca1120dfe2cf2ba01451f035992b6f6",
            "e29c764816755662693b25f1fb3c24faef4e9470",
            "2f63e215260a42fb7c5f2364682d5e8c0604646f",
        ],
    },
    Revision {
        key: "1.2",
        sha1: &["3fa02e9b0fa702ac6e02edc08911eac8b50e2d1f"],
    },
    Revision {
        key: "1.3",
        sha1: &["8e512af6e34dd823f3defec77d43ecbff1ecad54"],
    },
];

impl Revision {
    #[must_use]
    pub const fn key(self) -> &'static str {
        self.key
    }

    /// One digest for a complete image, or four in bus order for 1.0.
    #[must_use]
    pub const fn sha1(self) -> &'static [&'static str] {
        self.sha1
    }

    /// Load this revision from loose files and ZIP members in the BIOS folder.
    ///
    /// # Errors
    /// Reports an unreadable folder or the missing parts of this revision.
    pub fn load(self, folder: &Path) -> io::Result<Box<[u8]>> {
        load_parts(folder, self.sha1)
    }
}

fn load_parts(folder: &Path, hashes: &[&str]) -> io::Result<Box<[u8]>> {
    let size = (ROM_BYTES / hashes.len()) as u64;
    let mut missing = hashes.iter().copied().enumerate().collect::<Vec<_>>();
    let mut rom = vec![0; ROM_BYTES].into_boxed_slice();
    images::visit(
        folder,
        |len| len == size,
        |image| {
            if missing.is_empty() {
                return;
            }
            let digest = format!("{:x}", Sha1::digest(image.bytes));
            let Some(index) = missing.iter().position(|&(_, hash)| hash == digest) else {
                return;
            };
            let (lane, _) = missing.remove(index);
            if hashes.len() == 1 {
                rom.copy_from_slice(image.bytes);
            } else {
                let (words, _) = rom.as_chunks_mut::<8>();
                let (pairs, _) = image.bytes.as_chunks::<2>();
                for (word, &[low, high]) in words.iter_mut().zip(pairs) {
                    word[2 * lane] = high;
                    word[2 * lane + 1] = low;
                }
            }
        },
    )?;
    if missing.is_empty() {
        Ok(rom)
    } else {
        let needed = missing
            .into_iter()
            .map(|(_, hash)| hash)
            .collect::<Vec<_>>();
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "Missing Pippin firmware ({size} bytes each, SHA-1 {}).",
                needed.join(", ")
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write as _};
    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    fn hash(bytes: &[u8]) -> String {
        format!("{:x}", Sha1::digest(bytes))
    }

    #[test]
    fn pippin_revisions_match_the_research_in_bus_order() {
        // Single-source (MAME). The research lists chips by part number.
        let research = include_str!("../../../../docs/research/pippin/README.md");
        let rows = research.split_once("### 2.9 Firmware").unwrap().1;
        let mut digests = rows.split('`').filter(|field| {
            field.len() == 40 && field.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
        assert_eq!(
            CATALOG.map(Revision::key),
            ["golden-master", "1.0", "1.2", "1.3"]
        );
        for (row, count) in CATALOG.into_iter().zip([1, 4, 1, 1]) {
            let mut expected = digests.by_ref().take(count).collect::<Vec<_>>();
            expected.reverse();
            assert_eq!(row.sha1(), expected);
        }
    }

    #[test]
    fn pippin_whole_rom_requires_exact_size_and_digest_and_keeps_byte_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unrelated-name.bin");
        let mut bytes = vec![0x56; ROM_BYTES];
        bytes[1] = 0x78;
        let wanted = hash(&bytes);
        let load = || load_parts(dir.path(), &[&wanted]);
        let short = &bytes[..ROM_BYTES - 1];
        fs::write(&path, short).unwrap();
        assert!(load_parts(dir.path(), &[&hash(short)]).is_err());
        fs::write(&path, &bytes).unwrap();
        assert_eq!(&*load().unwrap(), bytes.as_slice());
        bytes[ROM_BYTES - 1] ^= 1;
        fs::write(&path, bytes).unwrap();
        let error = load().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains(&wanted));
        assert!(!error.to_string().contains("unrelated-name"));
    }

    #[test]
    fn pippin_retail_chips_fill_distinct_lanes_across_files_and_zip_members() {
        // Single-source (MAME). Every chip changes at the second and last word.
        let dir = tempfile::tempdir().unwrap();
        let chips = [1, 3, 5, 7].map(|n| {
            let mut chip = vec![n; ROM_BYTES / 4];
            chip[1] = n - 1;
            chip[2] = n + 8;
            chip[3] = n + 7;
            chip[ROM_BYTES / 4 - 1] = n + 16;
            chip
        });
        let hashes = chips.each_ref().map(|chip| hash(chip));
        let load = || load_parts(dir.path(), &hashes.each_ref().map(String::as_str));
        let loose = |name, lane: usize| fs::write(dir.path().join(name), &chips[lane]).unwrap();
        loose("a", 3);
        loose("b", 1);
        loose("c", 1);
        let file = fs::File::create(dir.path().join("set.zip")).unwrap();
        let mut zip = ZipWriter::new(file);
        zip.start_file("sub/part", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&chips[0]).unwrap();
        zip.finish().unwrap();
        let error = load().unwrap_err().to_string();
        assert!(error.contains(&hashes[2]));
        assert!(!error.contains(&hashes[1]));
        loose("d", 2);
        let rom = load().unwrap();
        assert_eq!(
            &rom[..16],
            &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]
        );
        assert_eq!(&rom[ROM_BYTES - 8..], &[17, 1, 19, 3, 21, 5, 23, 7]);
    }
}

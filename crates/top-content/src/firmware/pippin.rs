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
//! 4. Every model takes every revision, so each has its own rows with the
//!    same digests in the shared firmware catalogue \[4].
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
//! - \[4] ADR-0091.

use std::{
    collections::BTreeMap,
    fmt, io,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use top_core::pippin::{Model, ROM_BYTES};

use super::catalogue::{
    self, Choice, Class, Diagnostic, Image, Inventory, Kind, Requirement, Role, Set, Target,
};
use super::identity::local_first;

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

    /// Load this revision for `model` from the loose files and ZIP members
    /// of the BIOS folder.
    ///
    /// # Errors
    /// Reports an unreadable folder or file, or the part this board lacks.
    pub fn load_for_model(self, model: Model, folder: &Path) -> Result<Box<[u8]>, LoadError> {
        load(sets(), target(model), self.key, folder)
    }

    /// Load this revision where no console model is at hand.
    ///
    /// # Errors
    /// Reports an unreadable folder or file, or every missing part.
    pub fn load(self, folder: &Path) -> io::Result<Box<[u8]>> {
        load_any(sets(), target(Model::default()), self.key, folder)
    }
}

/// Why a ROM board cannot be read.
#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    Catalogue(Box<Diagnostic>),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Catalogue(diagnostic) => diagnostic.fmt(f),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<io::Error> for LoadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// The catalogue key of a console.
#[must_use]
pub const fn target(model: Model) -> Target {
    let region = match model {
        Model::Atmark => "japan",
        Model::AtWorld => "usa",
        Model::Kmp2000 => "europe-canada",
    };
    Target {
        machine: "pippin",
        model: model.id(),
        region,
    }
}

/// The rows of every console, each in the order of [`CATALOG`].
#[must_use]
pub fn sets() -> &'static [Set] {
    static SETS: LazyLock<Vec<Set>> = LazyLock::new(|| {
        let boards = Model::ALL.into_iter().flat_map(|model| {
            CATALOG.map(|revision| set(target(model), revision.key, revision.sha1))
        });
        boards.collect()
    });
    &SETS
}

/// The chips of retail 1.0 in bus order.
const LANES: [&str; 4] = ["lane-1", "lane-2", "lane-3", "lane-4"];
/// The one part of the other revisions.
const WHOLE: [&str; 1] = ["image"];

fn set(target: Target, revision: &'static str, digests: &[&str]) -> Set {
    let keys: &[&'static str] = if digests.len() == 1 { &WHOLE } else { &LANES };
    let bytes = (ROM_BYTES / digests.len()) as u64;
    let role = |(&key, digest): (&&'static str, &&str)| Role {
        key,
        processor: None,
        requirement: Requirement::Required,
        accepted: vec![Image {
            kind: Kind::File,
            bytes,
            sha1: super::catalogue::digest_bytes(digest),
        }],
    };
    Set {
        target,
        revision,
        class: Class::Stock,
        roles: keys.iter().zip(digests).map(role).collect(),
        without_firmware_plan: None,
    }
}

fn load(
    rows: &[Set],
    target: Target,
    revision: &'static str,
    folder: &Path,
) -> Result<Box<[u8]>, LoadError> {
    let find = || {
        let mut inventory = Inventory::default();
        let paths = inventory.scan(folder, rows)?;
        assemble(rows, target, revision, &inventory, &paths)
    };
    local_first(find, Result::is_ok)
}

/// [`load`] that names every missing part and no console.
fn load_any(
    rows: &[Set],
    target: Target,
    revision: &'static str,
    folder: &Path,
) -> io::Result<Box<[u8]>> {
    let find = || {
        let mut inventory = Inventory::default();
        let paths = inventory.scan(folder, rows)?;
        let image = assemble(rows, target, revision, &inventory, &paths);
        Ok::<_, io::Error>((paths, image))
    };
    let (paths, image) = local_first(find, |found| {
        found.as_ref().is_ok_and(|(_, image)| image.is_ok())
    })?;
    image.map_err(|error| {
        if let LoadError::Io(error) = error {
            return error;
        }
        let missing: Vec<_> = rows
            .iter()
            .filter(|row| row.target == target && row.revision == revision)
            .flat_map(|row| &row.roles)
            .flat_map(|role| &role.accepted)
            .filter(|image| !paths.contains_key(image))
            .map(Image::to_string)
            .collect();
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("Missing Pippin firmware: {}.", missing.join("; ")),
        )
    })
}

fn assemble(
    rows: &[Set],
    target: Target,
    revision: &'static str,
    inventory: &Inventory,
    paths: &BTreeMap<Image, PathBuf>,
) -> Result<Box<[u8]>, LoadError> {
    let choice = Choice::Exact {
        class: Class::Stock,
        revision,
    };
    let board =
        catalogue::resolve(rows, target, choice, inventory).map_err(LoadError::Catalogue)?;
    let mut rom = vec![0; ROM_BYTES].into_boxed_slice();
    for (lane, part) in board.present.iter().enumerate() {
        let bytes = catalogue::read_verified(&paths[&part.image], part.image)?;
        if board.present.len() == 1 {
            rom.copy_from_slice(&bytes);
        } else {
            let (words, _) = rom.as_chunks_mut::<8>();
            let (pairs, _) = bytes.as_chunks::<2>();
            for (word, &[low, high]) in words.iter_mut().zip(pairs) {
                word[2 * lane] = high;
                word[2 * lane + 1] = low;
            }
        }
    }
    Ok(rom)
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write as _};
    use zip::{ZipWriter, write::SimpleFileOptions};

    use sha1::{Digest as _, Sha1};

    use super::*;
    use crate::firmware::catalogue::Cause;

    const ATMARK: Target = target(Model::Atmark);

    fn load_parts(folder: &Path, hashes: &[&str]) -> io::Result<Box<[u8]>> {
        load_any(&[set(ATMARK, "test", hashes)], ATMARK, "test", folder)
    }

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
        let chips = chips();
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

    /// Every chip changes at the second and last word.
    fn chips() -> [Vec<u8>; 4] {
        [1, 3, 5, 7].map(|n| {
            let mut chip = vec![n; ROM_BYTES / 4];
            chip[1] = n - 1;
            chip[2] = n + 8;
            chip[3] = n + 7;
            chip[ROM_BYTES / 4 - 1] = n + 16;
            chip
        })
    }

    /// Authored stand-ins for retail 1.0 and for 1.3 on every console.
    fn authored(chips: &[Vec<u8>; 4], whole: &[u8]) -> Vec<Set> {
        let lanes = chips.each_ref().map(|chip| hash(chip));
        let lanes = lanes.each_ref().map(String::as_str);
        let rows = Model::ALL.map(target).map(|target| {
            [
                set(target, "1.0", &lanes),
                set(target, "1.3", &[&hash(whole)]),
            ]
        });
        rows.into_iter().flatten().collect()
    }

    fn zipped(path: &Path, parts: &[Vec<u8>]) {
        let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
        for (n, part) in parts.iter().enumerate() {
            zip.start_file(format!("sub/{n}"), SimpleFileOptions::default())
                .unwrap();
            zip.write_all(part).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn pippin_sets_cover_every_console_with_the_catalogue_digests() {
        let consoles = [
            (Model::Atmark, "atmark", "japan"),
            (Model::AtWorld, "atworld", "usa"),
            (Model::Kmp2000, "kmp2000", "europe-canada"),
        ];
        let mut rows = sets().iter();
        for (model, id, region) in consoles {
            let expected = Target {
                machine: "pippin",
                model: id,
                region,
            };
            assert_eq!(target(model), expected);
            for revision in CATALOG {
                let row = rows.next().unwrap();
                assert_eq!((row.target, row.class), (expected, Class::Stock));
                assert_eq!(row.revision, revision.key());
                let keys: Vec<_> = row.roles.iter().map(|role| role.key).collect();
                if revision.key() == "1.0" {
                    assert_eq!(keys, ["lane-1", "lane-2", "lane-3", "lane-4"]);
                } else {
                    assert_eq!(keys, ["image"]);
                }
                for (role, sha1) in row.roles.iter().zip(revision.sha1()) {
                    let [image] = role.accepted[..] else {
                        panic!("one image for each part")
                    };
                    assert_eq!(image.bytes, (ROM_BYTES / keys.len()) as u64);
                    assert!(image.to_string().ends_with(sha1), "{image}");
                }
            }
        }
        assert!(rows.next().is_none());
    }

    #[test]
    fn pippin_loose_and_zipped_lanes_assemble_the_same_rom_on_every_console() {
        let chips = chips();
        let whole = vec![0x42; ROM_BYTES];
        let rows = authored(&chips, &whole);
        let mut expected = Vec::with_capacity(ROM_BYTES);
        for pair in (0..ROM_BYTES / 4).step_by(2) {
            for chip in &chips {
                expected.extend([chip[pair + 1], chip[pair]]);
            }
        }
        let loose = tempfile::tempdir().unwrap();
        for (n, chip) in chips.iter().enumerate() {
            fs::write(loose.path().join(format!("{}.bin", 9 - n)), chip).unwrap();
        }
        let archive = tempfile::tempdir().unwrap();
        zipped(&archive.path().join("set.zip"), &chips);
        for dir in [&loose, &archive] {
            for model in Model::ALL {
                let rom = load(&rows, target(model), "1.0", dir.path()).unwrap();
                assert!(*rom == expected[..], "{model:?}");
            }
        }
        fs::write(loose.path().join("whole"), &whole).unwrap();
        let rom = load(&rows, ATMARK, "1.3", loose.path()).unwrap();
        assert_eq!(*rom, whole[..]);
    }

    #[test]
    fn pippin_three_lanes_never_mix_with_or_fall_back_to_another_revision() {
        let chips = chips();
        let whole = vec![0x42; ROM_BYTES];
        let rows = authored(&chips, &whole);
        let dir = tempfile::tempdir().unwrap();
        for (n, chip) in chips[..3].iter().enumerate() {
            fs::write(dir.path().join(format!("chip-{n}")), chip).unwrap();
        }
        let check = || {
            let error = load(&rows, ATMARK, "1.0", dir.path()).unwrap_err();
            let text = error.to_string();
            let LoadError::Catalogue(diagnostic) = error else {
                panic!("{text}")
            };
            let pinned = Choice::Exact {
                class: Class::Stock,
                revision: "1.0",
            };
            assert_eq!(diagnostic.target, ATMARK);
            assert_eq!((diagnostic.requested, diagnostic.choice), (pinned, pinned));
            let lane = &rows[0].roles[3];
            assert_eq!(
                diagnostic.cause,
                Cause::Missing {
                    role: "lane-4",
                    expected: lane.accepted.clone(),
                }
            );
            for part in ["atmark", "japan", "1.0", "lane-4", &hash(&chips[3])] {
                assert!(text.contains(part), "{text}");
            }
            assert!(!text.contains(dir.path().to_str().unwrap()), "{text}");
            assert!(!text.contains("chip-"), "{text}");
        };
        check();
        fs::write(dir.path().join("whole"), &whole).unwrap();
        check();
        assert_eq!(*load(&rows, ATMARK, "1.3", dir.path()).unwrap(), whole[..]);
    }

    #[test]
    fn pippin_public_loaders_name_the_retail_parts() {
        let dir = tempfile::tempdir().unwrap();
        let revision = CATALOG[1];
        for model in Model::ALL {
            let error = revision.load_for_model(model, dir.path()).unwrap_err();
            let text = error.to_string();
            assert!(
                text.contains(model.id()) && text.contains("lane-1"),
                "{text}"
            );
        }
        let error = revision.load(dir.path()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        for sha1 in revision.sha1() {
            assert!(error.to_string().contains(sha1));
        }
        let absent = dir.path().join("absent");
        assert!(matches!(
            revision.load_for_model(Model::Atmark, &absent),
            Err(LoadError::Io(error)) if error.kind() == io::ErrorKind::NotFound
        ));
    }
}

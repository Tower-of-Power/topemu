// SPDX-License-Identifier: MPL-2.0
//! Flat per-game packs (the Darksoft and `MiSTer` layout) through the Neo Geo importer (#970).
//!
//! The evaluation is in the header of `top_content::neogeo::catalogue`, "Darksoft and
//! `MiSTer` layouts". These tests pin its conclusion: a flat folder or a zip without
//! folders, named after the set and holding one file per chip, is read by the existing
//! importer by hash. Every byte here comes from a counter pattern. No test reads a ROM,
//! a BIOS or a corpus file.

use sha1::{Digest as _, Sha1};
use std::fmt::Write as _;
use std::io::Write as _;
use top_content::neogeo::{
    Catalogue, Collection, DirStore, ImportError, Importer, MemberStore, Region, Via, ZipStore,
};

fn pattern(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add(u8::try_from(i % 251).unwrap().wrapping_mul(7)))
        .collect()
}

fn sha1_hex(bytes: &[u8]) -> String {
    Sha1::digest(bytes)
        .iter()
        .fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

fn step(name: &str, data: &[u8], op: &str) -> String {
    format!(
        "L\t{}\t{}\t{:08x}\t{name}\t\t{op}",
        sha1_hex(data),
        data.len(),
        crc32fast::hash(data)
    )
}

/// The chip files of one synthetic cartridge, under the names a pack might use.
struct Chips {
    p1: Vec<u8>,
    s1: Vec<u8>,
    m1: Vec<u8>,
    v1: Vec<u8>,
    c1: Vec<u8>,
    c2: Vec<u8>,
}

impl Chips {
    fn new() -> Self {
        Self {
            p1: pattern(1, 8),
            s1: pattern(3, 32),
            m1: pattern(4, 4),
            v1: pattern(5, 8),
            c1: pattern(6, 128),
            c2: pattern(7, 128),
        }
    }

    /// The pack's files: one per chip, role extensions, no folders.
    fn files(&self) -> [(&'static str, &Vec<u8>); 6] {
        [
            ("100-p1.p1", &self.p1),
            ("100-s1.s1", &self.s1),
            ("100-m1.m1", &self.m1),
            ("100-v1.v1", &self.v1),
            ("100-c1.c1", &self.c1),
            ("100-c2.c2", &self.c2),
        ]
    }

    /// The catalogue text of the set `packgame`, whose members are named as the pack names them.
    fn catalogue(&self) -> Catalogue {
        let lines = [
            "R\tneogeo.packgame.r1\tpackgame\t\t\trunnable\tstandard\t0\t\t\t\t\t\tdraft"
                .to_owned(),
            "G\tP\t8\t".to_owned(),
            step("100-p1.p1", &self.p1, "WordSwap:0:8"),
            "G\tS\t32\t".to_owned(),
            step("100-s1.s1", &self.s1, "Copy:0:32"),
            "G\tM1\t4\t".to_owned(),
            step("100-m1.m1", &self.m1, "Copy:0:4"),
            "G\tVA\t8\t".to_owned(),
            step("100-v1.v1", &self.v1, "Copy:0:8"),
            "G\tC\t256\t".to_owned(),
            step("100-c1.c1", &self.c1, "Lane2:0:128"),
            step("100-c2.c2", &self.c2, "Lane2:1:128"),
        ];
        Catalogue::parse(&lines.join("\n")).unwrap()
    }
}

/// Write a flat folder: the chip files, then `extra` neighbours a front end might leave.
fn write_folder(dir: &std::path::Path, chips: &Chips, extra: &[(&str, &[u8])]) {
    std::fs::create_dir(dir).unwrap();
    for (name, data) in chips.files() {
        std::fs::write(dir.join(name), data).unwrap();
    }
    for (name, data) in extra {
        std::fs::write(dir.join(name), data).unwrap();
    }
}

#[test]
fn a_flat_folder_named_after_its_set_imports_by_the_set_name() {
    let chips = Chips::new();
    let catalogue = chips.catalogue();
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("packgame");
    write_folder(&folder, &chips, &[]);
    let store = DirStore::open(&folder).unwrap();
    let got = Importer::new(&catalogue)
        .import_set(None, &Collection::new("packgame", &store))
        .unwrap();
    assert_eq!(got.via, Some(Via::SetName));
    assert_eq!(got.cartridge.recipe(), "neogeo.packgame.r1");
    let image = got.cartridge.image();
    // The pack's P is stored word-swapped like the dump it came from; the image holds it big-endian.
    let mut p = chips.p1.clone();
    for pair in p.as_chunks_mut::<2>().0 {
        pair.swap(0, 1);
    }
    assert_eq!(image.region(Region::P), Some(p.as_slice()));
    assert_eq!(image.region(Region::S), Some(chips.s1.as_slice()));
}

#[test]
fn a_folder_with_another_name_and_neighbour_files_is_found_by_its_member_hashes() {
    let chips = Chips::new();
    let catalogue = chips.catalogue();
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Some Game (renamed)");
    // A MiSTer game folder sits next to loader files. They are entries like any other.
    write_folder(
        &folder,
        &chips,
        &[("romsets.xml", b"<romsets/>"), ("notes.txt", b"not a rom")],
    );
    let store = DirStore::open(&folder).unwrap();
    assert_eq!(store.entries().len(), 8);
    let got = Importer::new(&catalogue)
        .import_set(None, &Collection::new("Some Game (renamed)", &store))
        .unwrap();
    assert_eq!(got.via, Some(Via::MemberHash));
    assert_eq!(got.cartridge.recipe(), "neogeo.packgame.r1");
}

#[test]
fn a_zip_without_folders_imports_the_same_cartridge_as_the_folder() {
    use zip::{ZipWriter, write::SimpleFileOptions};
    let chips = Chips::new();
    let catalogue = chips.catalogue();
    let root = tempfile::tempdir().unwrap();
    let zip_path = root.path().join("packgame.zip");
    let mut writer = ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
    for (name, data) in chips.files() {
        writer
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap();
    let zip = ZipStore::open(&zip_path).unwrap();
    let from_zip = Importer::new(&catalogue)
        .import_set(None, &Collection::new("packgame.zip", &zip))
        .unwrap();

    let folder = root.path().join("packgame");
    write_folder(&folder, &chips, &[]);
    let store = DirStore::open(&folder).unwrap();
    let from_folder = Importer::new(&catalogue)
        .import_set(None, &Collection::new("packgame", &store))
        .unwrap();

    assert_eq!(from_zip.cartridge.image(), from_folder.cartridge.image());
}

#[test]
fn a_chip_file_holding_other_bytes_is_a_typed_error_and_never_a_silent_import() {
    // A pre-decrypted dump of an encrypted title looks like this to the importer: the
    // right name and size, other bytes. Importing such a set needs the transforms (S-NG-PROT)
    // or a pinned normalized hash, so it is refused with the member's name.
    let chips = Chips::new();
    let catalogue = chips.catalogue();
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("packgame");
    let mut decrypted = Chips::new();
    decrypted.c2 = pattern(99, 128);
    write_folder(&folder, &decrypted, &[]);
    let store = DirStore::open(&folder).unwrap();
    let error = Importer::new(&catalogue)
        .import_set(None, &Collection::new("packgame", &store))
        .unwrap_err();
    assert!(
        matches!(&error, ImportError::HashMismatch { member, .. } if member == "100-c2.c2"),
        "{error:?}"
    );
}

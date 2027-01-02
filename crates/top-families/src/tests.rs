// SPDX-License-Identifier: MPL-2.0
extern crate std;

use std::{
    collections::BTreeSet,
    format, fs,
    path::{Path, PathBuf},
    string::String,
    vec::Vec,
};

use super::*;

/// Families older than the one-name rule of ADR-0064 §2.4. Nothing is added:
/// a new family has one name.
const OLDER: &[&str] = &[
    "atari2600",
    "atari5200",
    "atari7800",
    "atari8_bit",
    "fds",
    "game_boy",
    "game_boy_advance",
    "game_boy_color",
    "game_gear",
    "intellivision",
    "jaguar",
    "lynx",
    "master_system",
    "mega_drive",
    "neo_geo",
    "neo_geo_cd",
    "neo_geo_pocket",
    "neo_geo_pocket_color",
    "pc_engine",
    "s32x",
    "sc3000",
    "sg1000",
    "super_grafx",
    "virtual_boy",
];

/// The systems without a family. No file joins them.
const LISTED: &[&str] = &[
    "jaguar_cd",
    "mega_cd",
    "mega_ld",
    "pc_engine_cd",
    "pc_engine_ld",
    "x32_cd",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// File names without their ending, in the order of the build script.
fn stems(directory: &Path) -> Vec<String> {
    let mut stems: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| path.file_stem().unwrap().to_str().unwrap().into())
        .collect();
    stems.sort();
    stems
}

#[test]
fn rows_are_in_label_order_and_no_two_are_alike() {
    assert_eq!(System::ROWS[0], System::All);
    let labels: Vec<_> = System::ROWS[1..]
        .iter()
        .map(|system| system.info().label.to_ascii_lowercase())
        .collect();
    assert!(labels.is_sorted_by(|a, b| a < b), "{labels:?}");

    let keys: BTreeSet<_> = System::ROWS.iter().map(|row| row.info().key).collect();
    assert_eq!(keys.len(), System::ROWS.len());
    for &system in System::ROWS {
        assert_eq!(System::from_key(system.info().key), Some(system));
    }
    for &family in Family::ALL {
        assert_eq!(Family::from_key(family.key()), Some(family));
    }
}

#[test]
fn the_catalogue_is_the_rows_that_have_settings() {
    let expected: Vec<_> = System::ROWS
        .iter()
        .copied()
        // Pippin has a library row while firmware selection awaits M-3.
        .filter(|system| !matches!(system, System::All | System::Pippin))
        .collect();
    assert_eq!(System::CATALOG, expected);
}

#[test]
fn a_family_has_the_system_of_its_own_file() {
    for &family in Family::ALL {
        assert_eq!(format!("{family:?}"), format!("{:?}", family.system()));
        assert_eq!(family.system().family(), Some(family));
    }
    let without = System::ROWS.iter().filter(|row| row.family().is_none());
    assert_eq!(without.count(), 1 + LISTED.len());
}

#[test]
fn a_new_family_has_one_name() {
    let families = stems(&root().join("crates/top-families/src/family"));
    assert_eq!(families.len(), Family::ALL.len());
    let locales: Vec<_> = fs::read_dir(root().join("locales"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    let mut differ = Vec::new();
    for (stem, family) in families.iter().zip(Family::ALL) {
        let one_name = family.key() == stem
            && root().join(format!("schemas/{stem}.lock")).is_file()
            && locales
                .iter()
                .all(|locale| locale.join(format!("{stem}.ftl")).is_file());
        if !one_name && !OLDER.contains(&stem.as_str()) {
            differ.push(stem.as_str());
        }
    }
    assert!(
        differ.is_empty(),
        "{differ:?}: the file name, the key, `schemas/<name>.lock` and \
         `locales/<lang>/<name>.ftl` must be equal"
    );
}

#[test]
fn no_system_joins_the_listed_ones() {
    assert_eq!(
        stems(&root().join("crates/top-families/src/listed")),
        LISTED
    );
}

#[test]
fn execution_profiles_start_with_exact_and_may_omit_play() {
    use DeclaredProfile::{Exact, Fast, Play};
    for valid in [
        &[Exact][..],
        &[Exact, Play],
        &[Exact, Fast],
        &[Exact, Play, Fast],
    ] {
        assert!(valid_profiles(valid));
    }
    for invalid in [
        &[][..],
        &[Play],
        &[Play, Exact],
        &[Fast],
        &[Fast, Play],
        &[Exact, Fast, Fast],
        &[Exact, Exact],
        &[Exact, Play, Play],
        &[Exact, Fast, Play],
        &[Exact, Play, Fast, Fast],
    ] {
        assert!(!valid_profiles(invalid));
    }
}

/// The public games repository reads the same list and publishes a file for
/// each name, so the library finds the records of every system.
#[test]
fn the_list_of_database_systems_has_every_name() {
    let names: Vec<_> = System::ROWS
        .iter()
        .filter_map(|row| row.database())
        .collect();
    let expected: BTreeSet<_> = names.iter().copied().collect();
    assert_eq!(names.len(), expected.len(), "two rows share a name");
    for &family in Family::ALL {
        assert_eq!(family.system().database(), Some(family.database()));
    }

    let list = include_str!("../database-systems.txt");
    let listed: Vec<_> = list.lines().filter(|line| !line.starts_with('#')).collect();
    assert!(
        listed.iter().eq(&expected),
        "crates/top-families/database-systems.txt must be {expected:?}. \
         The games repository has to publish a new name first"
    );
}

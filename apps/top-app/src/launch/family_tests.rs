// SPDX-License-Identifier: MPL-2.0
//! Starting the Game.com, the first family that starts here.
use top_content::{FamilyProvenance, firmware::gamecom::IMAGES};
use top_ui::game_list::System;

use super::*;

use top_runtime::attachment::Attachment;
use top_session::GAMECOM_MODEL_KEY;

use crate::attached::{Slot, slots};

fn second_slot() -> &'static Slot {
    &slots(Some(Family::Gamecom))[0]
}

/// The stem of a game with what is attached to it.
fn stem(config: &Config, key: &str, first: MediumId) -> String {
    let attached = attached::stored(config, key, Family::Gamecom).unwrap();
    let attached = attached.into_iter().map(|attachment| attachment.medium);
    let media = [first].into_iter().chain(attached).collect();
    super::stem(Family::Gamecom, key, media)
}

fn stage_file(config: &Config, dir: &Path, bytes: Vec<u8>) -> Result<Staged, Refusal> {
    let path = dir.join("cart.tgc");
    std::fs::write(&path, &bytes).unwrap();
    let key = crate::game_key(&bytes);
    let resolution = FamilyResolution {
        family: Family::Gamecom,
        provenance: FamilyProvenance::Extension,
        conflicting_hints: false,
    };
    let folders = Folders::legacy(dir.to_path_buf());
    stage(
        config,
        &folders,
        Source::file(&path),
        key,
        bytes,
        resolution,
        top_runtime::family::of(Family::Gamecom).unwrap(),
    )
}

#[test]
fn a_launch_without_firmware_names_both_images() {
    let dir = tempfile::tempdir().unwrap();
    let refusal = stage_file(&Config::default(), dir.path(), vec![0; 0x8000])
        .err()
        .expect("no firmware in an empty folder");
    let problem = refusal.problem;
    assert!(problem.firmware);
    assert_eq!(problem.firmware_system, Some(System::Gamecom));
    for (_, image) in IMAGES {
        assert!(problem.summary.contains(image.sha1), "{}", problem.summary);
        assert!(problem.summary.contains(&image.len.to_string()));
    }
    let folder = dir.path().to_string_lossy();
    assert!(!problem.summary.contains(&*folder));
}

#[test]
fn an_odd_sized_cartridge_is_refused_before_the_firmware() {
    let dir = tempfile::tempdir().unwrap();
    let refusal = stage_file(&Config::default(), dir.path(), vec![0; 0x8001])
        .err()
        .expect("not a cartridge size");
    assert!(!refusal.problem.firmware);
    assert!(refusal.problem.summary.contains("32769"));
}

/// Synthetic cartridges: the slots read no program here.
static A: [u8; 0x8000] = [0xa1; 0x8000];
static B: [u8; 0x8000] = [0xb2; 0x8000];

fn attach(config: &mut Config, dir: &Path, first: &[u8], second: &[u8]) -> std::path::PathBuf {
    let path = dir.join("second.tgc");
    std::fs::write(&path, second).unwrap();
    let found = read_image(second_slot().role, &Source::file(&path)).unwrap();
    Attachment::new(found.medium, &found.source).store(config, &crate::game_key(first));
    path
}

fn file_name(files: &GameFiles) -> String {
    files.slots[0].file_name().unwrap().to_str().unwrap().into()
}

/// ADR-0066 §3.3: a game alone keeps its key and its slots. A second
/// cartridge gives other slots under the same key, so the same settings.
#[test]
fn a_second_cartridge_has_its_own_slots() {
    let dir = tempfile::tempdir().unwrap();
    let folders = Folders::legacy(dir.path().to_path_buf());
    let mut config = Config::default();
    let [a, b] = [&A, &B].map(|bytes| crate::game_key(bytes));
    let first = dir.path().join("first.tgc");
    std::fs::write(&first, A).unwrap();
    let source = Source::file(&first);
    let of = |config: &Config| {
        file_name(&library_files(
            &folders,
            config,
            Family::Gamecom,
            &a,
            Some(&source),
        ))
    };
    assert_eq!(of(&config), format!("gamecom-{a}.slot1.state"));
    assert_eq!(
        stem(&config, &a, image_medium(FIRST, &A)),
        format!("gamecom-{a}")
    );

    attach(&mut config, dir.path(), &A, &B);
    let with_b = stem(&config, &a, image_medium(FIRST, &A));
    let set = with_b.strip_prefix("gamecom-set-").expect("a set");
    assert_eq!(set.len(), 64);
    assert_eq!(of(&config), format!("{with_b}.slot1.state"));

    // The same two the other way round are another machine.
    attach(&mut config, dir.path(), &B, &A);
    assert_ne!(stem(&config, &b, image_medium(FIRST, &B)), with_b);
    // And without it the first slots are back.
    assert!(Attachment::remove(&mut config, &a, second_slot().role));
    assert_eq!(of(&config), format!("gamecom-{a}.slot1.state"));
}

/// Rule B7: the slot, the size and the hash, and no path.
#[test]
fn another_file_in_the_place_of_the_second_cartridge_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    let path = attach(&mut config, dir.path(), &A, &B);
    let refused = |config: &Config| {
        let refusal = stage_file(config, dir.path(), A.into()).err().unwrap();
        assert_eq!(refusal.key, Some(crate::game_key(&A)));
        refusal.problem
    };
    // It is there, so the next thing that is missing is the firmware.
    assert!(refused(&config).firmware);

    std::fs::write(&path, A).unwrap();
    let problem = refused(&config);
    assert!(!problem.firmware);
    assert_eq!(problem.attached_slots(), [second_slot()]);
    assert!(problem.attached_file_helps());
    let digest = crate::game_key(&B);
    for part in ["Second cartridge slot", "32768", "SHA-256", &digest] {
        assert!(problem.summary.contains(part), "{}", problem.summary);
    }
    let folder = dir.path().to_string_lossy();
    assert!(!problem.summary.contains(&*folder));
    assert!(!problem.detail.contains(&*folder));
}

#[test]
fn a_console_with_one_slot_refuses_a_second_cartridge() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    attach(&mut config, dir.path(), &A, &B);
    config
        .options
        .insert(GAMECOM_MODEL_KEY.into(), "pocket_pro".into());
    let problem = stage_file(&config, dir.path(), A.into())
        .err()
        .unwrap()
        .problem;
    assert!(problem.summary.contains("Second cartridge slot"));
    assert_eq!(problem.attached_slots(), [second_slot()]);
    assert!(!problem.attached_file_helps());
}

#[test]
fn the_settings_page_has_both_rows() {
    let (pages, rows) = crate::family::options(Family::Gamecom);
    assert_eq!(pages.len(), 1);
    let rows: Vec<_> = rows
        .iter()
        .map(|row| (row.key.as_str(), row.category.as_deref()))
        .collect();
    assert_eq!(
        rows,
        [
            (GAMECOM_MODEL_KEY, Some("general")),
            (top_session::GAMECOM_PALETTE_KEY, Some("video")),
        ]
    );
}

#[test]
fn only_the_memory_of_the_chosen_console_has_to_fit() {
    use top_session::gamecom::EXTENDED_RAM_LEN;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("gamecom-extended-ram-original.sav");
    assert!(UnfitSave::find(&file, EXTENDED_RAM_LEN).unwrap().is_none());
    std::fs::write(&file, [0; 12]).unwrap();
    assert!(UnfitSave::find(&file, EXTENDED_RAM_LEN).unwrap().is_some());
    let pocket = dir.path().join("gamecom-extended-ram-pocket-pro.sav");
    assert!(
        UnfitSave::find(&pocket, EXTENDED_RAM_LEN)
            .unwrap()
            .is_none()
    );
    std::fs::write(&file, [0; EXTENDED_RAM_LEN]).unwrap();
    assert!(UnfitSave::find(&file, EXTENDED_RAM_LEN).unwrap().is_none());
}

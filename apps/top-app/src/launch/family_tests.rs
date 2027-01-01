// SPDX-License-Identifier: MPL-2.0
//! Starting the families that start here.
use top_content::{
    FamilyProvenance,
    firmware::{Slot as FirmwareSlot, gamecom::IMAGES, odyssey2},
};
use top_ui::game_list::System;

use super::*;

use top_runtime::{
    attachment::Attachment,
    family::odyssey2::{ODYSSEY2_MODEL_KEY, ODYSSEY2_VOICE_KEY},
};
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
    stage_as(Family::Gamecom, "cart.tgc", config, dir, bytes)
}

fn stage_as(
    family: Family,
    name: &str,
    config: &Config,
    dir: &Path,
    bytes: Vec<u8>,
) -> Result<Staged, Refusal> {
    let path = dir.join(name);
    std::fs::write(&path, &bytes).unwrap();
    let key = crate::game_key(&bytes);
    let resolution = FamilyResolution {
        family,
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
        top_runtime::family::starting(family).unwrap(),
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

fn odyssey2_refusal(config: &Config, bytes: Vec<u8>) -> Problem {
    let dir = tempfile::tempdir().unwrap();
    let refusal = stage_as(Family::Odyssey2, "cart.o2", config, dir.path(), bytes);
    *refusal.err().expect("no console ROM here").problem
}

#[test]
fn an_odyssey2_without_the_console_rom_names_it_and_points_to_the_settings() {
    let mut config = Config::default();
    let dir = tempfile::tempdir().unwrap();
    let refusal = stage_as(
        Family::Odyssey2,
        "cart.o2",
        &config,
        dir.path(),
        vec![0; 2048],
    );
    let problem = *refusal.err().unwrap().problem;
    let saves = Folders::legacy(dir.path().to_owned()).path(DataFolder::Saves, &config);
    crate::load_error::assert_catalogue(
        &problem,
        Family::Odyssey2,
        &[
            "machine-odyssey2",
            "model-odyssey2-magnavox",
            "region-odyssey2-north-america",
            "role-odyssey2-odyssey2-firmware",
            "revision-odyssey2-stock",
        ],
    );
    assert!(!saves.exists());
    let sha1 = |slot| odyssey2::sha1(slot).unwrap();
    let text = &problem.detail;
    assert!(
        text.contains(sha1(FirmwareSlot::Odyssey2Firmware)),
        "{text}"
    );
    assert!(text.contains("1024") || text.contains("1,024"), "{text}");

    let model = ODYSSEY2_MODEL_KEY.into();
    config.options.insert(model, "c52".into());
    let problem = odyssey2_refusal(&config, vec![0; 2048]);
    assert!(problem.detail.contains(sha1(FirmwareSlot::C52Firmware)));
}

#[test]
fn an_odyssey2_dump_of_another_length_is_refused_before_the_console_rom() {
    let problem = odyssey2_refusal(&Config::default(), vec![0; 1000]);
    assert!(!problem.firmware);
    // The words are the whole message, as before the common start.
    assert_eq!(
        problem.message(),
        "No Odyssey² or Videopac cartridge has 1000 bytes."
    );
}

#[test]
fn the_line_of_an_odyssey2_cartridge_names_its_board_or_its_problem() {
    let config = Config::default();
    let line = |family, len: usize| medium_line(&config, "key", family, &vec![0; len]);
    assert_eq!(
        line(Family::Odyssey2, 2048),
        Some(("Standard cartridge · 2 KiB".into(), false))
    );
    assert!(line(Family::Odyssey2, 1000).unwrap().1);
    // No line of its own.
    assert_eq!(line(Family::Gamecom, 0x8000), None);
}

#[test]
fn the_roms_of_the_voice_are_shown_only_while_a_game_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    let shown = |config: &Config, system| {
        let page = crate::bios::page(config, dir.path());
        crate::bios::shown_page(&page, system, config)
            .rows
            .iter()
            .filter(|row| row.key.starts_with("odyssey2-voice"))
            .count()
    };
    assert_eq!(shown(&config, None), 0);
    assert_eq!(shown(&config, Some(System::Odyssey2)), 0);
    let game = config.game_options.entry("key".into()).or_default();
    game.insert(ODYSSEY2_VOICE_KEY.into(), "on".into());
    assert_eq!(shown(&config, None), 2);
    assert_eq!(shown(&config, Some(System::Odyssey2)), 2);
    assert_eq!(shown(&config, Some(System::Lynx)), 0);

    config.game_options.clear();
    let voice = ODYSSEY2_VOICE_KEY.into();
    config.options.insert(voice, "on".into());
    assert_eq!(shown(&config, None), 2);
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

#[test]
fn speech_refusal_names_role_length_and_sha1_without_a_path() {
    use top_runtime::family::odyssey2::{Odyssey2CartridgeError, SpeechRomError};

    let missing = Problem::family(
        Family::Odyssey2,
        StartError::Content(Box::new(Odyssey2CartridgeError::Speech(SpeechRomError {
            role: top_content::odyssey2::SPEECH_ROLE,
            expected_len: 16_384,
            expected_sha1: "37f33d79ffd1739d7c2f226b010a1eac28d74ca0",
            found: None,
        }))),
    );
    let text = missing.message();
    assert!(
        text.contains("speech")
            && text.contains("16384 bytes")
            && text.contains("37f33d79ffd1739d7c2f226b010a1eac28d74ca0"),
        "{text}"
    );

    let wrong = Problem::family(
        Family::Odyssey2,
        StartError::Content(Box::new(Odyssey2CartridgeError::Speech(SpeechRomError {
            role: top_content::odyssey2::SPEECH_ROLE,
            expected_len: 16_384,
            expected_sha1: "37f33d79ffd1739d7c2f226b010a1eac28d74ca0",
            found: Some((16, "060423bcda89ed565177ce4c0ec5b1e57bc284ed".into())),
        }))),
    );
    let text = wrong.message();
    assert!(
        text.contains("speech")
            && text.contains("16384 bytes")
            && text.contains("37f33d79ffd1739d7c2f226b010a1eac28d74ca0")
            && text.contains("16 bytes")
            && text.contains("060423bcda89ed565177ce4c0ec5b1e57bc284ed"),
        "{text}"
    );
}

#[test]
fn library_files_follow_the_speech_attachment() {
    let dir = tempfile::tempdir().unwrap();
    let program = vec![0xa1; 0x1000];
    let speech = vec![0xb2; 0x4000];
    let program_path = dir.path().join("cart.o2");
    let speech_path = dir.path().join("speech.bin");
    std::fs::write(&program_path, &program).unwrap();
    std::fs::write(&speech_path, &speech).unwrap();
    let source = Source::file(&program_path);
    let key = crate::game_key(&program);
    let folders = Folders::legacy(dir.path().to_path_buf());
    let mut config = Config::default();

    let plain = file_name(&library_files(
        &folders,
        &config,
        Family::Odyssey2,
        &key,
        Some(&source),
    ));
    assert_eq!(plain, format!("odyssey2-{key}.slot1.state"));

    let slot = &slots(Some(Family::Odyssey2))[0];
    let found = read_image(slot.role, &Source::file(&speech_path)).unwrap();
    assert!(Attachment::new(found.medium, &found.source).store(&mut config, &key));
    let attached = file_name(&library_files(
        &folders,
        &config,
        Family::Odyssey2,
        &key,
        Some(&source),
    ));
    assert_ne!(attached, plain);
    assert!(attached.starts_with("odyssey2-set-"), "{attached}");
}

// Replace only the externally verified firmware boundary. Trial boot and
// the desktop's save-name journal still run on the production staging path.
#[test]
fn arcade_mvs_launch_keeps_set_settings_and_allocates_a_valid_folder_identity() {
    use top_runtime::{
        BoxClock, FrameReceiver, NeoGeoBoard, NeoGeoFirmware, NeoGeoSession, Runtime,
        RuntimeOptions, save_media::SaveFolder, start::StartFacts,
    };
    struct Cabinet;
    impl FamilyStart for Cabinet {
        fn session(&self) -> io::Result<Box<dyn top_host_api::CoreSession>> {
            let board = NeoGeoBoard::Mvs;
            let firmware = NeoGeoFirmware::new(
                board,
                vec![0; 0x2_0000].into(),
                Some(vec![0; 0x2_0000].into()),
                Some(vec![0; 0x2_0000].into()),
                vec![0; 0x1_0000].into(),
            )
            .unwrap();
            Ok(Box::new(
                NeoGeoSession::boot(board, firmware, None).unwrap(),
            ))
        }

        fn spawn(
            &self,
            _: BoxClock,
            _: Option<SaveFolder>,
            _: RuntimeOptions,
        ) -> io::Result<(Runtime, FrameReceiver)> {
            unreachable!("staging only")
        }

        fn facts(&self) -> StartFacts {
            StartFacts {
                model: Some("Neo Geo MVS"),
                ..StartFacts::default()
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    crate::library::tests::pack(&root.join("samsho2.zip"), &[("fixture", vec![0])]);
    let found = crate::library::scan(
        &[root.to_owned()],
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let row = found.games.iter().find(|g| g.is_mvs_row()).unwrap();
    assert!(
        row.title().contains("Samurai Shodown II"),
        "{}",
        row.title()
    );
    let key = crate::launch::neogeo_key(&row.source).unwrap();
    assert_eq!(key, "neogeo-samsho2");
    let folders = Folders::load(root.join("data"), root.join("legacy")).unwrap();
    // Desktop startup creates the Config directory for the save-name journal.
    let (config, notes) = folders.start().unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let config = &config.settings;
    assert_eq!(
        folders.game(config, &key, None).unwrap_err().to_string(),
        "Invalid game identity"
    );
    let family = Family::Arcade;
    let resolution = FamilyResolution {
        family,
        provenance: FamilyProvenance::Declaration,
        conflicting_hints: false,
    };
    let content = Content::new(
        profile(family),
        [(image_medium("mvs", &[1]), Medium::Bytes(vec![1].into()))],
    );
    let staged = stage_prepared(
        config,
        &folders,
        row.source.clone(),
        key.clone(),
        Vec::new(),
        resolution,
        Ready {
            id: content.id,
            line: None,
            disc: None,
            start: Box::new(Cabinet),
        },
    )
    .unwrap();
    assert_eq!(staged.key, key);
    assert_eq!(staged.family, family);
    assert!(
        folders
            .library_save_names(config)
            .contains_key(&crate::game_key(key.as_bytes()))
    );
    assert!(folders.game(config, "../invalid", None).is_err());
}

#[test]
fn wswan_launch_uses_the_header_and_reports_short_images_in_the_current_language() {
    use top_host_api::wswan::{Orientation, Output};

    let dir = tempfile::tempdir().unwrap();
    let config = Config::default();
    let stage = |bytes| stage_as(Family::Wswan, "test.ws", &config, dir.path(), bytes);
    let problem = stage(vec![0; 65535]).err().unwrap().problem;
    assert!(!problem.firmware);
    for tag in ["en-US", "pt-BR", "es", "de", "ja"] {
        let locale = top_i18n::LocaleSnapshot::for_tag(tag);
        assert_eq!(
            problem.message_in(&locale),
            locale.t("error-wswan-cartridge")
        );
    }
    // Even with a .ws suffix, this cartridge asks for the colour console.
    let mut rom = vec![0; 0x1_0000];
    rom[0xfff7] = 1;
    rom[0xfffc] = 5;
    let staged = stage(rom).unwrap();
    assert_eq!(staged.board.full, "WonderSwan Color");
    let Launch::Family(launch) = staged.launch else {
        panic!("expected the declared launch path");
    };
    let panel = launch.start.session().unwrap().wswan_panel().unwrap();
    assert_eq!(panel.orientation, Orientation::Vertical);
    assert_eq!(panel.output, Output::Headphones);
}

#[test]
fn saturn_menu_start_requests_the_selected_regions_boot_rom() {
    let dir = tempfile::tempdir().unwrap();
    let folders = Folders::legacy(dir.path().to_owned());
    let mut config = Config::default();
    let source = Source::file("Saturn");
    for (region, slot) in [
        ("usa", FirmwareSlot::SaturnOverseas),
        ("europe", FirmwareSlot::SaturnOverseas),
        ("japan", FirmwareSlot::SaturnJapan),
    ] {
        config.options.insert("saturn.region".into(), region.into());
        let refusal = stage_empty(&config, &folders, &source, Family::Saturn)
            .err()
            .expect("no boot ROM");
        assert_eq!(refusal.key.as_deref(), Some("saturn-empty"));
        assert_eq!(refusal.problem.firmware_system, Some(System::Saturn));
        for image in top_content::firmware::saturn::images(slot) {
            assert!(refusal.problem.summary.contains(image.sha1));
        }
    }
}

/// A Saturn start with this disc in its drive. A firmware-free session stands
/// in for the trial start, so that no retail image is needed.
fn saturn_start(
    dir: &Path,
    disc: Option<top_runtime::mdcd::CdToc>,
) -> (Staged, Folders, top_runtime::config::ConfigFile) {
    let folders = Folders::load(dir.join("data"), dir.join("old")).unwrap();
    let (config, _) = folders.start().unwrap();
    let mut image = vec![0; 0x1_0000];
    image[0xfff0] = 0xf4;
    let trial = top_runtime::tool::prepare(Family::Wswan, &image, dir).unwrap();
    let family = Family::Saturn;
    let resolution = FamilyResolution {
        family,
        provenance: FamilyProvenance::Declaration,
        conflicting_hints: false,
    };
    let staged = stage_prepared(
        &config.settings,
        &folders,
        Source::file("Saturn"),
        top_runtime::content_key::empty_console(family),
        Vec::new(),
        resolution,
        Ready {
            id: top_runtime::tool::empty_console(family).id,
            line: None,
            disc,
            start: trial,
        },
    )
    .unwrap();
    (staged, folders, config)
}

#[test]
fn an_empty_drive_needs_no_cartridge_migration_or_attached_media() {
    let dir = tempfile::tempdir().unwrap();
    let (staged, folders, config) = saturn_start(dir.path(), None);
    assert!(staged.empty_console());
    assert_eq!(file_name(&staged.files), "saturn-empty.slot1.state");
    assert!(folders.library_save_names(&config.settings).is_empty());
    assert!(!staged.diagnostic_media(None).is_disc_boot);
}

#[test]
fn a_disc_is_logged_by_its_own_identity_and_never_as_empty_data() {
    use top_core::CdTrack;

    let dir = tempfile::tempdir().unwrap();
    let disc = top_runtime::mdcd::CdToc::new(
        vec![CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]
        .into_boxed_slice(),
        177,
    )
    .unwrap();
    let (staged, ..) = saturn_start(dir.path(), Some(disc));
    assert_eq!(staged.rom_sha1(), None);
    let media = staged.diagnostic_media(None);
    assert!(media.is_disc_boot);
    assert_eq!(media.discs.len(), 1);
    // No evidence names the data track of this disc.
    assert_eq!(media.content_sha1(), None);
}

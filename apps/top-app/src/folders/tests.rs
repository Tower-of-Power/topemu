// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{game_key, load_error::tests::synthetic_cartridge};
use std::time::{Duration, UNIX_EPOCH};

fn layout(dir: &Path) -> Folders {
    Folders::load(dir.join("Documents/TopEmu"), dir.join("legacy")).unwrap()
}

#[test]
fn preload_notices_expire_without_losing_migration_paths_or_warnings() {
    let mut files = GameFiles {
        save: "legacy.sav".into(),
        slots: GameFiles::numbered_slots(Path::new("legacy"), "cart"),
        notice: None,
    };
    files.set_preload_notice(Some("streaming".into()));
    assert_eq!(files.take_launch_notices(), ["streaming"]);
    assert!(files.notice.is_none());

    files.notice = Some("migration".to_owned().into());
    files.set_preload_notice(Some("streaming".into()));
    files.set_preload_notice(Some("streaming".into()));
    assert_eq!(files.take_launch_notices(), ["migration", "streaming"]);
    let mut reopened = files.clone();
    assert_eq!(reopened.take_launch_notices(), ["migration"]);
    reopened.set_preload_notice(None);
    assert_eq!(reopened.take_launch_notices(), ["migration"]);
    assert_eq!(reopened.save, files.save);
    assert_eq!(reopened.slots, files.slots);
}

#[test]
fn jaguar_cd_library_slots_accept_the_disc_fingerprint_key() {
    let temp = tempfile::tempdir().unwrap();
    let folders = layout(temp.path());
    // As at every launch: creates the Config folder that holds the name index.
    let (config, _) = folders.start().unwrap();
    let config = &config.settings;
    let key = format!("jag-disc-{}", "1a".repeat(32));
    let files = folders.game(config, &key, Some("Example")).unwrap();
    fs::create_dir_all(files.slots[0].parent().unwrap()).unwrap();
    fs::write(&files.slots[0], b"state").unwrap();
    let names = folders.library_save_names(config);
    assert!(folders.library_has_save(config, &key, names.get(&key).map(String::as_str)));
    assert!(folders.game(config, "jag-disc-../invalid", None).is_err());
}

#[test]
fn uses_each_platforms_documents_directory() {
    let home = || Some(PathBuf::from("Home"));
    let redirected = || Some(PathBuf::from("Redirected"));
    let root = |path: &str| Path::new(path).join("TopEmu");
    assert_eq!(
        documents_root("macos", home(), redirected()).unwrap(),
        root("Home/Documents")
    );
    assert_eq!(
        documents_root("linux", home(), redirected()).unwrap(),
        root("Redirected")
    );
    assert_eq!(
        documents_root("linux", home(), None).unwrap(),
        root("Home/Documents")
    );
    assert_eq!(
        documents_root("windows", None, redirected()).unwrap(),
        root("Redirected")
    );
    assert!(documents_root("windows", home(), None).is_err());
}

#[test]
fn product_directories_keep_using_existing_data_until_the_new_directory_exists() {
    for legacy_name in ["Tower of Power", "tower-of-power"] {
        let scratch = tempfile::tempdir().unwrap();
        let current = scratch.path().join("TopEmu");
        let legacy = scratch.path().join(legacy_name);
        let resolve = || product_directory(scratch.path(), legacy_name).unwrap();

        assert_eq!(resolve(), current);
        assert!(!current.exists());
        fs::create_dir(&legacy).unwrap();
        fs::write(legacy.join("config.toml"), "# existing settings\n").unwrap();
        assert_eq!(resolve(), legacy);
        assert!(!current.exists());

        fs::create_dir(&current).unwrap();
        assert_eq!(resolve(), current);
        assert_eq!(
            fs::read_to_string(legacy.join("config.toml")).unwrap(),
            "# existing settings\n"
        );
    }
}

#[test]
fn product_directories_keep_a_legacy_folder_with_settings_over_an_empty_new_one() {
    let scratch = tempfile::tempdir().unwrap();
    let current = scratch.path().join("TopEmu");
    let legacy = scratch.path().join("Tower of Power");
    let resolve = || product_directory(scratch.path(), "Tower of Power").unwrap();

    fs::create_dir_all(legacy.join("Config")).unwrap();
    fs::write(legacy.join("folders.toml"), "").unwrap();
    // An override that points into the new folder creates it while the
    // legacy folder still holds the settings.
    fs::create_dir_all(current.join("Saves")).unwrap();
    assert_eq!(resolve(), legacy);

    fs::create_dir_all(current.join("Config")).unwrap();
    fs::write(current.join("Config").join("layout-v1"), "1\n").unwrap();
    assert_eq!(resolve(), current);
    assert!(legacy.join("folders.toml").is_file());
}

#[test]
fn legacy_documents_locator_keeps_its_root_override() {
    let scratch = tempfile::tempdir().unwrap();
    let documents = scratch.path().join("Documents");
    let base = documents.join("Tower of Power");
    let remapped = scratch.path().join("Remapped");
    fs::create_dir_all(&base).unwrap();
    write_toml(
        &base.join("folders.toml"),
        &BTreeMap::from([("Tower of Power", &remapped)]),
    )
    .unwrap();

    let selected = documents_root("linux", None, Some(documents.clone())).unwrap();
    assert_eq!(selected, base);
    let folders = Folders::load(selected, scratch.path().join("legacy")).unwrap();
    assert_eq!(folders.root(), remapped);
    assert!(!documents.join("TopEmu").exists());
}

#[test]
fn creates_folders_once_and_remembers_overrides() {
    let scratch = tempfile::tempdir().unwrap();
    let mut folders = layout(scratch.path());
    let (mut config, notes) = folders.start().unwrap();
    assert!(notes.is_empty());
    for which in DataFolder::ALL {
        assert_eq!(
            folders.path(which, &config.settings).is_dir(),
            which != DataFolder::Logs
        );
    }
    let bios = folders.default_bios().join("README.txt");
    assert!(fs::read_to_string(&bios).unwrap().contains("content"));
    fs::write(&bios, "User notes").unwrap();
    let roms = folders.root().join("ROMs");
    assert_eq!(config.settings.content_paths, std::slice::from_ref(&roms));
    config.settings.remove_content_path(&roms);
    config.save().unwrap();
    for which in [
        DataFolder::Root,
        DataFolder::Config,
        DataFolder::Bios,
        DataFolder::Saves,
        DataFolder::States,
        DataFolder::Screenshots,
        DataFolder::Logs,
        DataFolder::Roms,
    ] {
        let dir = scratch.path().join("alternate").join(which.name());
        folders
            .remap(which, Some(dir.clone()), &mut config)
            .unwrap();
        let reread = layout(scratch.path());
        let (file, _) = reread.start().unwrap();
        assert_eq!(reread.path(which, &file.settings), dir);
        if which == DataFolder::Bios {
            assert_eq!(
                crate::bios::path(&file.settings, crate::bios::FOLDER),
                Some(dir.as_path())
            );
            assert!(!reread.overrides.contains_key(which.name()));
        }
        if which == DataFolder::Roms {
            assert!(file.settings.content_paths.contains(&dir));
        }
    }
    for which in DataFolder::ALL.into_iter().rev() {
        folders.remap(which, None, &mut config).unwrap();
    }
    let reread = layout(scratch.path());
    let (mut config, notes) = reread.start().unwrap();
    assert!(notes.is_empty());
    assert_eq!(reread.root(), folders.base);
    assert_eq!(fs::read_to_string(bios).unwrap(), "User notes");
    config.settings.remove_content_path(&roms);
    config.save().unwrap();
    assert!(reread.start().unwrap().0.settings.content_paths.is_empty());
}

#[test]
fn migrated_files_find_their_rom_after_a_rename_and_keep_slot_bytes() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let rom = synthetic_cartridge();
    let key = game_key(&rom);
    let game = folders.legacy.join("games").join(&key);
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("save.ram"), b"battery").unwrap();
    fs::write(game.join("slot-10.topstate"), b"original state bytes").unwrap();
    let library = scratch.path().join("library");
    fs::create_dir(&library).unwrap();
    let cart = library.join("My Cart.md");
    fs::write(&cart, &rom).unwrap();
    let config_file = folders.legacy.join("config.toml");
    let source = format!(
        "# migrated preferences\ncontent_paths = [{}]\n[game_options.{key}]\nmd_tmss = 'off'\n[game_boards]\n{key} = 'rom'\n",
        toml::Value::String(library.display().to_string())
    );
    fs::write(&config_file, &source).unwrap();
    let (mut config, notes) = folders.start().unwrap();
    assert!(notes.iter().any(|line| line.contains("1 game")));
    assert_eq!(fs::read_to_string(config_file).unwrap(), source);
    assert!(
        fs::read_to_string(folders.legacy.join("MIGRATED-TO.txt"))
            .unwrap()
            .contains(folders.root().to_str().unwrap())
    );
    assert_eq!(fs::read(game.join("save.ram")).unwrap(), b"battery");
    assert_eq!(
        fs::read(game.join("slot-10.topstate")).unwrap(),
        b"original state bytes"
    );
    let files = folders
        .game(&config.settings, &key, Some("My Cart"))
        .unwrap();
    assert_eq!(files.save, folders.root().join("Saves/My Cart.sav"));
    assert_eq!(
        files.slots[9],
        folders.root().join("States/My Cart.slot10.state")
    );
    assert_eq!(fs::read(&files.slots[9]).unwrap(), b"original state bytes");
    assert!(
        folders
            .root()
            .join("Config/Games")
            .join("My Cart.toml")
            .exists()
    );
    assert!(
        !fs::read_to_string(folders.root().join("Config/config.toml"))
            .unwrap()
            .contains(&key)
    );
    config.settings.game_boards.remove(&key);
    config.save().unwrap();
    fs::rename(cart, library.join("Later.md")).unwrap();
    fs::write(&files.save, b"more progress").unwrap();
    let (file, notices) = folders.start().unwrap();
    assert!(notices.is_empty());
    assert!(!file.settings.game_boards.contains_key(&key));
    assert_eq!(file.settings.game_options[&key]["md_tmss"], "off");
    let renamed = folders.game(&file.settings, &key, Some("Later")).unwrap();
    assert_eq!(fs::read(renamed.save).unwrap(), b"more progress");
}

#[test]
fn same_stems_and_unclaimed_files_are_never_overwritten() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let (config, _) = folders.start().unwrap();
    let key = game_key(b"first");
    let other = game_key(b"second");
    let first = folders.game(&config.settings, &key, Some("Game")).unwrap();
    fs::write(&first.save, b"first").unwrap();
    let second = folders
        .game(&config.settings, &other, Some("GAME"))
        .unwrap();
    assert_eq!(
        second.save.file_name().unwrap().to_str().unwrap(),
        format!("GAME [{}].sav", &other[..8])
    );
    assert_eq!(fs::read(first.save).unwrap(), b"first");
    let reserved = folders.root().join("States/Spare.slot9.state");
    fs::write(&reserved, b"unknown").unwrap();
    let third = folders
        .game(&config.settings, &game_key(b"third"), Some("Spare"))
        .unwrap();
    assert_ne!(third.slots[8], reserved);
    assert_eq!(fs::read(reserved).unwrap(), b"unknown");
    let composed = folders
        .game(&config.settings, &game_key(b"accent1"), Some("Café"))
        .unwrap();
    let decomposed = folders
        .game(&config.settings, &game_key(b"accent2"), Some("Cafe\u{301}"))
        .unwrap();
    assert_eq!(composed.save.file_name().unwrap(), "Café.sav");
    assert!(decomposed.save.to_string_lossy().contains('['));
    assert_eq!(migration::safe_stem("NUL.abc"), "_NUL.abc");
    assert_eq!(migration::safe_stem("bad/name:*."), "bad_name__");
}

#[test]
fn retries_partial_import_and_preserves_newer_progress_in_either_place() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let (config, _) = folders.start().unwrap();
    let key = game_key(b"partial");
    let game = folders.legacy.join("games").join(&key);
    fs::create_dir_all(&game).unwrap();
    let save = game.join("save.ram");
    let slot = game.join("slot-1.topstate");
    fs::write(&save, b"battery").unwrap();
    fs::create_dir(&slot).unwrap(); // An unreadable slot after the battery copy.
    let first = folders
        .game(&config.settings, &key, Some("Partial"))
        .unwrap();
    assert!(first.notice.is_some());
    let named = folders.root().join("Saves/Partial.sav");
    assert_eq!(first.save, named);
    fs::write(&save, b"fallback progress").unwrap();
    File::open(&named)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(10))
        .unwrap();
    fs::remove_dir(&slot).unwrap();
    fs::write(&slot, b"old slot").unwrap();
    File::open(&slot)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(10))
        .unwrap();
    let named_slot = folders.root().join("States/Partial.slot1.state");
    fs::write(&named_slot, b"newer slot").unwrap();
    let second = folders
        .game(&config.settings, &key, Some("Renamed"))
        .unwrap();
    assert!(second.notice.is_none());
    assert_eq!(fs::read(second.save).unwrap(), b"fallback progress");
    assert_eq!(fs::read(named_slot).unwrap(), b"newer slot");
    assert_eq!(fs::read(slot).unwrap(), b"old slot");
}

#[test]
fn missing_rom_gets_a_backup_then_a_readable_name() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let key = game_key(b"unavailable");
    let game = folders.legacy.join("games").join(&key);
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("save.ram"), b"progress").unwrap();
    let (config, notes) = folders.start().unwrap();
    assert!(notes.iter().any(|line| line.contains("hash filenames")));
    assert_eq!(
        fs::read(folders.root().join(format!("Saves/{key}.sav"))).unwrap(),
        b"progress"
    );
    let file = folders
        .game(&config.settings, &key, Some("Recovered"))
        .unwrap();
    assert_eq!(file.save, folders.root().join("Saves/Recovered.sav"));
    assert_eq!(fs::read(file.save).unwrap(), b"progress");
}

#[test]
fn screenshots_are_readable_pngs_and_a_second_press_preserves_the_first() {
    let scratch = tempfile::tempdir().unwrap();
    let mut presenter = crate::presenter::Presenter::new(top_gfx::reference::Reference::default());
    let mut bridge = top_ui::UiBridge::default();
    let size = [32, 24];
    let frame = bridge.run(
        top_ui::UiInput {
            time: 0.,
            size,
            scale: 1.,
            focused: true,
        },
        vec![],
        |_| {},
    );
    presenter
        .draw(size, None, frame, top_gfx::Vsync::Off, None, None)
        .unwrap();
    let png = presenter.screenshot_png().unwrap();
    let stamp = "2026-12-06 12-34-56";
    let first = save_screenshot(scratch.path(), "A game", stamp, &png).unwrap();
    let second = save_screenshot(scratch.path(), "A game", stamp, &png).unwrap();
    assert_eq!(first.file_name().unwrap(), "A game 2026-12-06 12-34-56.png");
    assert_ne!(first, second);
    let mut image = png::Decoder::new(io::BufReader::new(File::open(first).unwrap()))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; image.output_buffer_size().unwrap()];
    let info = image.next_frame(&mut pixels).unwrap();
    assert_eq!([info.width, info.height], size);
    let ppm = presenter.screenshot().unwrap();
    assert_eq!(pixels, ppm[ppm.len() - pixels.len()..]);
    assert_eq!(fs::read(second).unwrap(), png);
}

#[test]
fn unavailable_documents_keeps_the_legacy_config_and_its_game_paths() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    fs::create_dir_all(&folders.legacy).unwrap();
    fs::write(
        folders.legacy.join("config.toml"),
        "[options]\nmd_tmss = 'on'\n",
    )
    .unwrap();
    let blocked = scratch.path().join("not a directory");
    fs::write(&blocked, "untouched").unwrap();
    let (active, file, notes) =
        startup_at(Ok(blocked.join("Documents")), folders.legacy.clone()).unwrap();
    assert!(active.legacy_only);
    assert_eq!(file.settings.options["md_tmss"], "on");
    assert!(notes.iter().any(|n| n.contains("original desktop data")));
    let key = game_key(b"old");
    assert_eq!(
        active.game(&file.settings, &key, Some("Old")).unwrap().save,
        folders.legacy.join("games").join(key).join("save.ram")
    );
    assert!(!folders.legacy.join("MIGRATED-TO.txt").exists());
}

fn journal(folders: &Folders, key: &str, record: &str) {
    fs::write(
        folders.root().join("Config/game-names.toml"),
        format!("[{key}]\n{record}\n"),
    )
    .unwrap();
}

fn write_at(path: &Path, bytes: &[u8], seconds: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    File::open(path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

#[test]
fn retry_without_install_receipt_reconciles_even_ready_games() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let key = game_key(b"receipt");
    let old = folders.legacy.join("games").join(&key);
    write_at(&old.join("save.ram"), b"old", 100);
    let (_, notices) = folders
        .start_with_receipt(|_| Err(io::ErrorKind::StorageFull.into()))
        .unwrap();
    assert!(notices.iter().any(|n| n.contains("next start will retry")));
    assert!(!folders.root().join("Config/layout-v1").exists());
    let hash_save = folders.root().join(format!("Saves/{key}.sav"));
    assert_eq!(fs::read(&hash_save).unwrap(), b"old");
    write_at(&old.join("save.ram"), b"new legacy progress", 200);
    write_at(&old.join("slot-3.topstate"), b"new legacy slot", 210);
    folders.start().unwrap();
    assert_eq!(fs::read(hash_save).unwrap(), b"new legacy progress");
    assert_eq!(
        fs::read(folders.root().join(format!("States/{key}.slot3.state"))).unwrap(),
        b"new legacy slot"
    );
}

#[test]
fn recovery_before_reservation_does_not_claim_an_unindexed_copy() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let (cfg, _) = folders.start().unwrap();
    let key = game_key(b"unindexed");
    write_at(
        &folders.legacy.join("games").join(&key).join("save.ram"),
        b"verified",
        100,
    );
    let unclaimed = folders.root().join("Saves/Example.sav");
    write_at(&unclaimed, b"unknown owner", 200);
    let lock = folders.root().join("Config/game-names.lock");
    fs::create_dir(&lock).unwrap();
    let fallback = folders.game(&cfg.settings, &key, Some("Example")).unwrap();
    assert!(fallback.notice.is_some());
    assert_eq!(fs::read(fallback.save).unwrap(), b"verified");
    fs::remove_dir(lock).unwrap();
    let resolved = folders.game(&cfg.settings, &key, Some("Example")).unwrap();
    assert_ne!(resolved.save, unclaimed);
    assert_eq!(fs::read(resolved.save).unwrap(), b"verified");
    assert_eq!(fs::read(unclaimed).unwrap(), b"unknown owner");
}

#[test]
fn unavailable_index_writer_uses_hash_save_then_imports_its_progress() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let key = game_key(b"missing rom");
    let old = folders.legacy.join("games").join(&key);
    write_at(&old.join("save.ram"), b"old", 1);
    let (cfg, _) = folders.start().unwrap();
    let hash = folders.root().join(format!("Saves/{key}.sav"));
    write_at(&hash, b"hash progress", 2);
    let lock = folders.root().join("Config/game-names.lock");
    fs::remove_file(&lock).unwrap();
    fs::create_dir(&lock).unwrap();
    let fallback = folders
        .game(&cfg.settings, &key, Some("Recovered"))
        .unwrap();
    assert!(fallback.notice.is_some());
    assert_eq!(fallback.save, hash);
    write_at(&fallback.save, b"more progress", 3);
    fs::remove_dir(lock).unwrap();
    let recovered = folders
        .game(&cfg.settings, &key, Some("Recovered"))
        .unwrap();
    assert_eq!(fs::read(recovered.save).unwrap(), b"more progress");
}

#[test]
fn interrupted_identification_recovers_each_newest_file_without_the_lock() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let (cfg, _) = folders.start().unwrap();
    let key = game_key(b"partial rename");
    journal(
        &folders,
        &key,
        &format!("name='Cart'\nprevious_name='{key}'\nready=false"),
    );
    let old = folders.legacy.join("games").join(&key);
    let previous = folders.root().join(format!("Saves/{key}.sav"));
    let slot = folders.root().join("States/Cart.slot1.state");
    write_at(&previous, b"previous save", 200);
    write_at(&old.join("save.ram"), b"old", 100);
    write_at(&slot, b"new slot", 300);
    write_at(&old.join("slot-2.topstate"), b"legacy slot", 400);
    let tied = folders.root().join("States/Cart.slot3.state");
    write_at(&old.join("slot-3.topstate"), b"tied legacy slot", 500);
    write_at(&tied, b"tied destination slot", 500);
    let lock = folders.root().join("Config/game-names.lock");
    fs::create_dir(&lock).unwrap();
    let fallback = folders.game(&cfg.settings, &key, Some("Renamed")).unwrap();
    assert_eq!(fallback.save, previous);
    assert_eq!(fallback.slots[0], slot);
    assert_eq!(fallback.slots[1], old.join("slot-2.topstate"));
    assert_eq!(fallback.slots[2], tied);
    fs::remove_dir(lock).unwrap();
    let files = folders.game(&cfg.settings, &key, Some("Renamed")).unwrap();
    assert_eq!(fs::read(files.save).unwrap(), b"previous save");
    assert_eq!(fs::read(&files.slots[0]).unwrap(), b"new slot");
    assert_eq!(fs::read(&files.slots[1]).unwrap(), b"legacy slot");
    assert_eq!(fs::read(&files.slots[2]).unwrap(), b"tied destination slot");
}

#[test]
fn existing_root_keeps_its_hash_save_and_completed_imports() {
    let scratch = tempfile::tempdir().unwrap();
    let mut folders = layout(scratch.path());
    let other = Folders::load(scratch.path().join("Other"), folders.legacy.clone()).unwrap();
    let (mut cfg, _) = folders.start().unwrap();
    other.start().unwrap();
    let key = game_key(b"same cart");
    let second = game_key(b"ready");
    journal(
        &folders,
        &key,
        &format!("name='Sonic'\nready=true\n[{second}]\nname='Second'\nready=false"),
    );
    journal(
        &other,
        &key,
        &format!(
            "name='{key}'\nready=true\nunidentified=true\n[{second}]\nname='Second'\nready=true"
        ),
    );
    write_at(
        &other.root().join(format!("Saves/{key}.sav")),
        b"target hash",
        30,
    );
    write_at(&other.root().join("Saves/Second.sav"), b"target ready", 20);
    write_at(
        &folders.legacy.join("games").join(&second).join("save.ram"),
        b"stale source installation",
        40,
    );
    folders
        .remap(DataFolder::Root, Some(other.root().to_owned()), &mut cfg)
        .unwrap();
    for (key, name, data) in [
        (key, "Sonic", b"target hash".as_slice()),
        (second, "Second", b"target ready"),
    ] {
        let files = folders.game(&cfg.settings, &key, Some(name)).unwrap();
        assert_eq!(fs::read(files.save).unwrap(), data);
    }
}

#[test]
fn config_and_writer_switch_failures_precede_game_publication() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let key = game_key(b"writer");
    let source = folders.legacy.join("games").join(&key).join("save.ram");
    write_at(&source, b"source", 100);
    let config_file = folders.root().join("Config/config.toml");
    fs::create_dir_all(&config_file).unwrap();
    let (active, _, _) = startup_at(Ok(folders.base.clone()), folders.legacy.clone()).unwrap();
    assert!(active.legacy_only);
    fs::remove_dir(config_file).unwrap();
    let note = folders.legacy.join("MIGRATED-TO.txt");
    fs::create_dir(&note).unwrap();
    assert!(folders.start().is_err());
    assert!(!folders.root().join("Config/game-names.toml").exists());
    assert!(!folders.root().join("Config/layout-v1").exists());
    write_at(&source, b"latest", 200);
    fs::remove_dir(&note).unwrap();
    folders.start().unwrap();
    assert_eq!(
        fs::read(folders.root().join(format!("Saves/{key}.sav"))).unwrap(),
        b"latest"
    );
    // After committing the new writer, losing Documents must not silently
    // restart the old writer.
    let blocked = scratch.path().join("unavailable");
    fs::write(&blocked, b"file").unwrap();
    assert!(startup_at(Ok(blocked), folders.legacy.clone()).is_err());
}

#[test]
fn fully_copied_pending_game_finishes_the_index_commit() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let (cfg, _) = folders.start().unwrap();
    let key = game_key(b"copied");
    journal(&folders, &key, "name='Final'\nready=false");
    let dest = folders.root().join("Saves/Final.sav");
    write_at(&dest, b"copied", 100);
    let old = folders.legacy.join("games").join(&key).join("save.ram");
    write_at(&old, b"copied", 100);
    let files = folders.game(&cfg.settings, &key, Some("Later")).unwrap();
    assert_eq!(files.save, dest);
    assert_eq!(fs::read(&files.save).unwrap(), b"copied");
    let index = read_toml::<toml::Table>(&folders.root().join("Config/game-names.toml")).unwrap();
    assert_eq!(index[&key]["ready"].as_bool(), Some(true));
    write_at(&old, b"inactive writer", 200);
    assert_eq!(folders.game(&cfg.settings, &key, None).unwrap().save, dest);
}

#[test]
fn partial_config_remap_preserves_local_preferences_by_identity() {
    let scratch = tempfile::tempdir().unwrap();
    let mut folders = layout(scratch.path());
    let (mut cfg, _) = folders.start().unwrap();
    let key = game_key(b"prefs");
    cfg.settings
        .game_options
        .entry(key.clone())
        .or_default()
        .insert("md_tmss".into(), "on".into());
    cfg.save().unwrap();
    folders.game(&cfg.settings, &key, Some("First")).unwrap();
    folders.name_preferences(&mut cfg).unwrap();
    let new_config = scratch.path().join("partial");
    let games = new_config.join("Games");
    fs::create_dir_all(games.join("notes.toml")).unwrap();
    fs::write(
        games.join("Second.toml"),
        format!("sha256='{key}'\n[options]\nmd_tmss='off'\n"),
    )
    .unwrap();
    folders
        .remap(DataFolder::Config, Some(new_config), &mut cfg)
        .unwrap();
    assert_eq!(cfg.settings.game_options[&key]["md_tmss"], "off");
    assert!(games.join("First.toml").is_file());
    assert!(!games.join("Second.toml").exists());
    assert_eq!(
        layout(scratch.path())
            .start()
            .unwrap()
            .0
            .settings
            .game_options[&key]["md_tmss"],
        "off"
    );
}

#[test]
fn shared_save_folder_rejects_an_ambiguous_config_switch() {
    let scratch = tempfile::tempdir().unwrap();
    let mut folders = layout(scratch.path());
    let (mut cfg, _) = folders.start().unwrap();
    let key = game_key(b"conflict");
    let active = folders.root().join("Saves/First.sav");
    write_at(&active, b"active", 100);
    journal(&folders, &key, "name='First'\nready=true");
    let other = scratch.path().join("other-config");
    fs::create_dir_all(&other).unwrap();
    fs::write(
        other.join("game-names.toml"),
        format!("[{key}]\nname='Second'\nready=true"),
    )
    .unwrap();
    assert!(
        folders
            .remap(DataFolder::Config, Some(other), &mut cfg)
            .is_err()
    );
    let original = layout(scratch.path());
    assert_eq!(
        original
            .game(&cfg.settings, &key, Some("Second"))
            .unwrap()
            .save,
        active
    );
    assert_eq!(fs::read(active).unwrap(), b"active");
}

#[test]
fn preference_rename_failure_keeps_the_install_retriable() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    folders.start().unwrap();
    let dir = folders.root().join("Config");
    let receipt = dir.join("layout-v1");
    fs::remove_file(&receipt).unwrap();
    let key = game_key(b"persistent preferences");
    let other = game_key(b"user preferences");
    journal(&folders, &key, "name='Reserved'\nready=false");
    let prefs = dir.join("Games/Reserved.toml");
    fs::write(&prefs, format!("sha256='{other}'\n")).unwrap();
    fs::write(
        dir.join("Games").join(format!("{key}.toml")),
        format!("sha256='{key}'\n[options]\nmd_tmss='on'\n"),
    )
    .unwrap();
    let source = folders.legacy.join("games").join(&key).join("save.ram");
    write_at(&source, b"first", 10);
    let (_, notes) = folders.start().unwrap();
    assert!(
        notes
            .iter()
            .any(|n| n.contains("rename a game preferences"))
    );
    assert!(!receipt.exists());
    fs::rename(prefs, dir.join("Games/User.toml")).unwrap();
    write_at(&source, b"second", 20);
    folders.start().unwrap();
    assert!(receipt.is_file());
    assert_eq!(
        fs::read(folders.root().join("Saves/Reserved.sav")).unwrap(),
        b"second"
    );
}

#[test]
fn ready_and_new_games_with_an_unwritable_index() {
    let scratch = tempfile::tempdir().unwrap();
    let folders = layout(scratch.path());
    let (cfg, _) = folders.start().unwrap();
    let key = game_key(b"published");
    journal(&folders, &key, "name='Published'\nready=true");
    fs::create_dir(folders.root().join("Config/game-names.lock")).unwrap();
    // Model the visible journal after the final rename. Even an empty slot
    // belongs to the published writer when the game is next opened.
    let files = folders.game(&cfg.settings, &key, Some("Later")).unwrap();
    assert!(files.notice.is_none());
    assert_eq!(
        files.slots[0],
        folders.root().join("States/Published.slot1.state")
    );
    let fresh = game_key(b"new");
    assert!(folders.game(&cfg.settings, &fresh, Some("New")).is_err());
    assert!(!folders.legacy.join("games").join(fresh).exists());
}

#[test]
fn interrupted_hash_backup_recovers_with_or_without_a_title() {
    for title in [None, Some("Cart")] {
        let scratch = tempfile::tempdir().unwrap();
        let folders = layout(scratch.path());
        let (cfg, _) = folders.start().unwrap();
        let key = game_key(b"incomplete backup");
        journal(
            &folders,
            &key,
            &format!("name='{key}'\nready=false\nunidentified=true"),
        );
        let old = folders.legacy.join("games").join(&key);
        let hash_save = folders.root().join(format!("Saves/{key}.sav"));
        write_at(&hash_save, b"saved in backup", 30);
        write_at(&old.join("save.ram"), b"older", 20);
        write_at(&old.join("slot-1.topstate"), b"legacy slot", 40);
        let lock = folders.root().join("Config/game-names.lock");
        fs::create_dir(&lock).unwrap();
        let recovery = folders.game(&cfg.settings, &key, title).unwrap();
        assert!(recovery.notice.is_some());
        assert_eq!(recovery.save, hash_save);
        assert_eq!(recovery.slots[0], old.join("slot-1.topstate"));
        fs::remove_dir(lock).unwrap();
        let files = folders.game(&cfg.settings, &key, title).unwrap();
        let name = title.unwrap_or(&key);
        assert_eq!(files.save, folders.root().join(format!("Saves/{name}.sav")));
        assert_eq!(fs::read(files.save).unwrap(), b"saved in backup");
        assert_eq!(fs::read(&files.slots[0]).unwrap(), b"legacy slot");
    }
}

#[test]
fn remap_rejects_equivalent_names_for_different_roms() {
    let scratch = tempfile::tempdir().unwrap();
    let mut folders = layout(scratch.path());
    let other = Folders::load(scratch.path().join("Other"), folders.legacy.clone()).unwrap();
    let (mut cfg, _) = folders.start().unwrap();
    other.start().unwrap();
    journal(&folders, &game_key(b"one"), "name='Game'\nready=true");
    journal(&other, &game_key(b"two"), "name='ｇａｍｅ'\nready=true");
    let index = other.root().join("Config/game-names.toml");
    let before = fs::read(&index).unwrap();
    assert!(
        folders
            .remap(DataFolder::Root, Some(other.root().to_owned()), &mut cfg)
            .is_err()
    );
    assert_eq!(fs::read(index).unwrap(), before);
    assert_eq!(layout(scratch.path()).root(), folders.base);
}

#[test]
fn startup_prepares_empty_libretro_folder_under_active_root() {
    let dir = tempfile::tempdir().unwrap();
    for product in ["TopEmu", LEGACY_DOCUMENTS_NAME] {
        let root = dir.path().join("Documents").join(product);
        let folders = Folders::load(root.clone(), dir.path().join("legacy")).unwrap();
        let (_config, notes) = folders.start().unwrap();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(folders.default_cores(), root.join("Libretro"));
        assert_eq!(fs::read_dir(root.join("Libretro")).unwrap().count(), 0);
        assert!(!root.join("Cores").exists());
    }
}

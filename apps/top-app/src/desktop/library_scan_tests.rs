// SPDX-License-Identifier: MPL-2.0
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use top_gfx_sdl::SdlBackend;
use top_platform_sdl::SdlInput;
use top_runtime::config::ConfigFile;
use top_ui::settings::{DataFolder, FolderEdit};

use super::{Desktop, title};
use crate::{
    folders::Folders,
    game_key,
    library::tests::{UNRELATED_BINARY, mixed_library},
    load_error::tests::synthetic_cartridge,
};

fn layout(root: &Path) -> Folders {
    Folders::load(root.join("Documents/Tower of Power"), root.join("legacy")).unwrap()
}

fn desktop(folders: Folders, mut config: ConfigFile) -> Desktop {
    config
        .settings
        .library_view
        .entry("online_database")
        .or_insert(false.into());
    Desktop::new(
        config,
        folders,
        SdlBackend::default(),
        Err("no audio in tests".into()),
        SdlInput::default(),
    )
}

fn listed_after_scan(app: &mut Desktop) -> Vec<PathBuf> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.library.scanning() {
        assert!(Instant::now() < deadline, "library scan did not finish");
        app.poll_choices();
        thread::yield_now();
    }
    app.library
        .listed()
        .into_iter()
        .map(|(_, game)| game.source.path.clone())
        .collect()
}

#[test]
fn rescan_drops_a_game_whose_file_became_a_download() {
    let root = tempfile::tempdir().unwrap();
    let folders = layout(root.path());
    let (config, _) = folders.start().unwrap();
    let roms = folders.path(DataFolder::Roms, &config.settings);
    let games = mixed_library(&roms);
    let replaced = roms.join("replaced.bin");
    fs::rename(roms.join(UNRELATED_BINARY), &replaced).unwrap();
    let download = fs::read(&replaced).unwrap();
    fs::write(&replaced, synthetic_cartridge()).unwrap();

    let mut app = desktop(folders, config);
    app.scan();
    assert_eq!(
        listed_after_scan(&mut app),
        [games[0].clone(), games[1].clone(), replaced.clone()]
    );
    fs::write(replaced, download).unwrap();
    app.folder_edit(FolderEdit::Rescan, &[]);
    assert_eq!(listed_after_scan(&mut app), games);
}

#[test]
fn remapping_roms_scans_the_new_folder() {
    let root = tempfile::tempdir().unwrap();
    let folders = layout(root.path());
    let (config, _) = folders.start().unwrap();
    let old_roms = folders.path(DataFolder::Roms, &config.settings);
    let old = old_roms.join("old.md");
    fs::write(&old, synthetic_cartridge()).unwrap();
    let downloads = root.path().join("Downloads");
    let games = mixed_library(&downloads);

    let mut app = desktop(folders, config);
    app.scan();
    assert_eq!(listed_after_scan(&mut app), [old]);
    app.change_location(DataFolder::Roms, Some(downloads));
    assert_eq!(listed_after_scan(&mut app), games);
}

#[test]
fn migration_only_uses_cartridges_to_name_imports_and_fill_the_list() {
    let root = tempfile::tempdir().unwrap();
    let folders = layout(root.path());
    let downloads = root.path().join("Downloads");
    let games = mixed_library(&downloads);
    let legacy = root.path().join("legacy");
    let download = downloads.join(UNRELATED_BINARY);
    let paths = games.iter().chain(std::iter::once(&download));
    for path in paths {
        let key = game_key(&fs::read(path).unwrap());
        let game = legacy.join("games").join(key);
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("save.ram"), b"legacy save").unwrap();
    }
    let mut config = ConfigFile::open(legacy.join("config.toml")).unwrap();
    config.settings.add_content_path(downloads);
    config.save().unwrap();
    drop(config);

    let (config, _) = folders.start().unwrap();
    let saves = folders.path(DataFolder::Saves, &config.settings);
    for game in &games {
        assert!(saves.join(format!("{}.sav", title(game))).is_file());
    }
    let download_key = game_key(&fs::read(&download).unwrap());
    assert!(saves.join(format!("{download_key}.sav")).is_file());
    assert!(!saves.join(format!("{}.sav", title(&download))).exists());

    let mut app = desktop(folders, config);
    app.scan();
    assert_eq!(listed_after_scan(&mut app), games);
}

#[test]
fn reopening_with_an_old_name_index_scans_current_file_contents() {
    let root = tempfile::tempdir().unwrap();
    let folders = layout(root.path());
    let (config, _) = folders.start().unwrap();
    let roms = folders.path(DataFolder::Roms, &config.settings);
    let games = mixed_library(&roms);
    let stale = roms.join(UNRELATED_BINARY);
    let download = fs::read(&stale).unwrap();
    let mut previous_cart = synthetic_cartridge();
    previous_cart[0x1f0] = b'U';
    fs::write(&stale, &previous_cart).unwrap();
    let key = game_key(&previous_cart);
    let files = folders
        .game(&config.settings, &key, Some(&title(&stale)))
        .unwrap();
    fs::write(&files.save, b"keep save data").unwrap();
    drop(config);
    fs::write(&stale, download).unwrap();

    let folders = layout(root.path());
    let (config, _) = folders.start().unwrap();
    let index = folders
        .path(DataFolder::Config, &config.settings)
        .join("game-names.toml");
    assert!(fs::read_to_string(index).unwrap().contains(&key));
    let mut app = desktop(folders, config);
    app.scan();
    assert_eq!(listed_after_scan(&mut app), games);
    assert_eq!(fs::read(files.save).unwrap(), b"keep save data");
}

#[test]
fn desktop_publishes_the_first_row_while_the_next_file_is_still_scanning() {
    let root = tempfile::tempdir().unwrap();
    let folders = layout(root.path());
    let (mut config, _) = folders.start().unwrap();
    let roms = folders.path(DataFolder::Roms, &config.settings);
    let alpha = roms.join("Alpha.md");
    let beta = roms
        .join("Beta — A deliberately long synthetic cartridge filename for the library scan.md");
    let cart = synthetic_cartridge();
    fs::write(&alpha, &cart).unwrap();
    fs::write(&beta, cart).unwrap();
    config.settings.remove_content_path(&roms);
    let mut app = desktop(folders, config);
    let resume = app.library.pause_before(beta.clone());
    app.add_folders(vec![roms]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app
        .library
        .status()
        .is_some_and(|status| status.contains("2 of 2"))
    {
        assert!(Instant::now() < deadline, "second file was not reached");
        app.poll_choices();
        thread::yield_now();
    }
    assert!(app.library.scanning());
    assert_eq!(app.library.listed()[0].1.source.path, alpha);
    assert_eq!(app.library.listed().len(), 1);
    let scan = app.library.status().unwrap();
    assert!(scan.starts_with("Scanning Beta"));
    assert!(scan.contains('…'));
    assert!(scan.contains(".md · 2 of 2"));

    let dump = std::env::var_os("TOP_UI_DUMP").map(PathBuf::from);
    let mut reference = crate::presenter::Presenter::new(top_gfx::reference::Reference::default());
    let mut time = 0.0;
    let mut render = |app: &mut Desktop, filename: &str| {
        let input = top_ui::UiInput {
            time,
            size: [1152, 720],
            scale: 1.0,
            focused: true,
        };
        time += 0.1;
        let (mut frame, output, _) = app.layout(input, false, Vec::new());
        let tree = frame.accessibility.clone().unwrap();
        if let Some(dir) = &dump {
            reference
                .draw(
                    input.size,
                    output.video_rect,
                    frame,
                    top_gfx::Vsync::Off,
                    None,
                    None,
                )
                .unwrap();
            fs::write(dir.join(filename), reference.screenshot_png().unwrap()).unwrap();
        } else {
            frame.textures.clear();
        }
        tree
    };
    let scan_chip = |(_, node): &(top_ui::accesskit::NodeId, top_ui::accesskit::Node)| {
        node.description() == Some(scan.as_str())
    };
    let mid = render(&mut app, "library-mid-scan.png");
    assert!(mid.nodes.iter().any(scan_chip));
    let id = app.library.listed()[0].0;
    assert!(app.shell.library.visible_games().contains(&id));

    resume.send(()).unwrap();
    assert_eq!(listed_after_scan(&mut app), [alpha, beta]);
    assert!(app.library.status().is_none());
    let complete = render(&mut app, "library-after-scan.png");
    assert!(!complete.nodes.iter().any(scan_chip));
    assert!(
        complete
            .nodes
            .iter()
            .any(|(_, node)| node.description() == Some("No game is running."))
    );
}

#[test]
fn startup_uses_cache_and_folder_edits_leave_other_folders_unscanned() {
    let root = tempfile::tempdir().unwrap();
    let folders = layout(root.path());
    let (config, _) = folders.start().unwrap();
    let roms = folders.path(DataFolder::Roms, &config.settings);
    let old = roms.join("Old.md");
    let new = roms.join("New.md");
    let added = root.path().join("Added");
    fs::create_dir(&added).unwrap();
    let second = added.join("Second.md");
    let later = added.join("Later.md");
    let cart = synthetic_cartridge();
    fs::write(&old, &cart).unwrap();
    let mut app = desktop(folders, config);
    assert!(app.library.scanning());
    assert_eq!(listed_after_scan(&mut app), std::slice::from_ref(&old));
    let cache = app.library_cache_path();
    drop(app);
    assert!(cache.is_file());

    fs::rename(&old, &new).unwrap();
    fs::write(&second, &cart).unwrap();
    let folders = layout(root.path());
    let (config, _) = folders.start().unwrap();
    let mut app = desktop(folders, config);
    assert!(!app.library.scanning());
    assert_eq!(app.library.listed()[0].1.source.path, old);
    assert_eq!(app.library.listed().len(), 1);

    app.add_folders(vec![added.clone()]);
    let mut actual = listed_after_scan(&mut app);
    actual.sort();
    let mut expected = [old, second.clone()];
    expected.sort();
    assert_eq!(actual, expected);

    fs::write(&later, cart).unwrap();
    app.folder_edit(FolderEdit::Remove(0), &[roms]);
    assert!(!app.library.scanning());
    assert_eq!(listed_after_scan(&mut app), std::slice::from_ref(&second));

    app.refresh_library();
    assert_eq!(listed_after_scan(&mut app), [later, second]);
}

#[test]
fn startup_rebuilds_corrupt_or_old_cache() {
    let root = tempfile::tempdir().unwrap();
    let folders = layout(root.path());
    let (config, _) = folders.start().unwrap();
    let roms = folders.path(DataFolder::Roms, &config.settings);
    let cart = roms.join("Fixture.md");
    fs::write(&cart, synthetic_cartridge()).unwrap();
    let cache = folders
        .path(DataFolder::Root, &config.settings)
        .join("Cache/library.json");
    drop(config);
    fs::create_dir_all(cache.parent().unwrap()).unwrap();

    for bytes in [
        b"broken json".as_slice(),
        br#"{"version":0,"folders":[],"files":[]}"#,
    ] {
        fs::write(&cache, bytes).unwrap();
        let folders = layout(root.path());
        let (config, _) = folders.start().unwrap();
        let mut app = desktop(folders, config);
        assert!(app.library.listed().is_empty());
        assert!(app.library.scanning());
        assert_eq!(listed_after_scan(&mut app), std::slice::from_ref(&cart));
        drop(app);
        assert_ne!(fs::read(&cache).unwrap(), bytes);
    }
}

#[test]
fn startup_resumes_an_incomplete_scan_without_rewalking_a_completed_root() {
    let root = tempfile::tempdir().unwrap();
    let folders = layout(root.path());
    let (config, _) = folders.start().unwrap();
    let roms = folders.path(DataFolder::Roms, &config.settings);
    let old_name = roms.join("Complete.md");
    let cart = synthetic_cartridge();
    fs::write(&old_name, &cart).unwrap();
    let mut app = desktop(folders, config);
    assert_eq!(listed_after_scan(&mut app), std::slice::from_ref(&old_name));

    let added = root.path().join("uncovered");
    fs::create_dir(&added).unwrap();
    let first = added.join("Alpha.md");
    let last = added.join("Beta.md");
    fs::write(&first, &cart).unwrap();
    fs::write(&last, cart).unwrap();
    let resume = app.library.pause_before(last.clone());
    app.add_folders(vec![added.clone()]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app
        .library
        .status()
        .is_some_and(|status| status.contains("2 of 2"))
    {
        assert!(Instant::now() < deadline);
        app.poll_choices();
        thread::yield_now();
    }
    assert!(app.library.scanning());
    assert!(!app.library.covered(&added));
    let cache_path = app.library_cache_path();
    let roots = [roms.clone(), added];
    loop {
        let mut checkpoint = crate::library::Scanner::load(cache_path.clone(), &roots);
        if checkpoint
            .listed()
            .iter()
            .any(|(_, game)| game.source.path == first)
        {
            assert!(!checkpoint.covered(&roots[1]));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "partial cache checkpoint was not saved"
        );
        app.poll_choices();
        thread::sleep(Duration::from_millis(10));
    }
    drop(app);
    let _ = resume.send(());
    fs::rename(&old_name, roms.join("Renamed.md")).unwrap();

    let folders = layout(root.path());
    let (config, _) = folders.start().unwrap();
    let mut app = desktop(folders, config);
    assert!(app.library.scanning());
    let saved: Vec<_> = app
        .library
        .listed()
        .into_iter()
        .map(|(_, game)| game.source.path.clone())
        .collect();
    assert_eq!(saved, [old_name.clone(), first.clone()]);
    assert_eq!(listed_after_scan(&mut app), [old_name, first, last]);
}

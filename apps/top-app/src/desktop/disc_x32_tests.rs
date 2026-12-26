// SPDX-License-Identifier: MPL-2.0
// A disc on a plain Mega CD whose program looks for a 32X (#4461).

/// A disc that nothing marks as 32X CD, and a firmware double that looks for
/// the adapter when it runs. Returns the disc.
fn disc_that_seeks_x32(app: &mut Desktop, dir: &Path) -> PathBuf {
    crate::launch::no_disc_tests::x32cd_bios(&mut app.config.settings, dir);
    let mut bios = crate::launch::no_disc_tests::stand_in();
    // cmpi.l #'MARS',$a130ec ; bra.s *
    bios[0x200..0x20c].copy_from_slice(&[
        0x0c, 0xb9, 0x4d, 0x41, 0x52, 0x53, 0, 0xa1, 0x30, 0xec, 0x60, 0xfe,
    ]);
    fs::write(dir.join("cd-firmware"), bios).unwrap();
    crate::disc_target::tests::cue(dir, "Homebrew", false).0
}

fn open_disc(app: &mut Desktop, disc: &Path) {
    app.request_open(disc);
    settle_launch(app);
}

fn settle_launch(app: &mut Desktop) {
    wait_for("the disc", || {
        app.poll_load();
        app.poll_start();
        app.loading.is_none() && app.starting.is_none()
    });
}

/// Deliver events until the session's report was handled, one way or another.
fn deliver_until(app: &mut Desktop, what: &str, mut done: impl FnMut(&Desktop) -> bool) {
    wait_for(what, || {
        let mut events = Vec::new();
        if let Some(game) = &mut app.game {
            game.core.drain(&mut events);
        }
        for event in events {
            app.event(event);
        }
        done(app)
    });
}

fn plays_x32cd(app: &Desktop) -> bool {
    app.game.as_ref().unwrap().cd.as_ref().unwrap().x32cd
}

fn disc_member(disc: &Path) -> crate::disc_target::Member {
    crate::disc_target::Member::new(&fs::canonicalize(disc).unwrap(), None)
}

#[test]
fn a_disc_that_seeks_a_32x_starts_again_on_the_32x_cd() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let mut app = desktop(&root);
    let disc = disc_that_seeks_x32(&mut app, dir.path());
    open_disc(&mut app, &disc);
    assert!(!plays_x32cd(&app));
    assert_eq!(
        game(&mut app).board.source,
        top_ui::shell::BoardSource::Detected,
        "nobody chose the Mega CD"
    );

    deliver_until(&mut app, "the restart", |app| app.loading.is_some());
    assert!(app.notice.as_ref().unwrap().0.contains("looks for a 32X"));
    settle_launch(&mut app);
    assert!(app.dialog.is_none());
    assert!(plays_x32cd(&app));
    app.disc_seeks_x32(top_host_api::Time::md(1));
    assert!(app.loading.is_none(), "a report left over starts nothing");
    assert_eq!(
        game(&mut app).board.source,
        top_ui::shell::BoardSource::Detected
    );
    let member = disc_member(&disc);
    let targets = std::slice::from_ref(&member);
    assert!(!crate::disc_target::is_chosen(
        targets,
        &app.config.settings
    ));
    app.close().unwrap();
    drop(app);

    // The answer is on disk, so the next start is right from the first field.
    let mut app = desktop(&root);
    crate::launch::no_disc_tests::x32cd_bios(&mut app.config.settings, dir.path());
    assert!(member.is_32x_cd(&app.config.settings));
    open_disc(&mut app, &disc);
    assert!(plays_x32cd(&app));
    app.close().unwrap();
}

#[test]
fn the_restart_on_the_32x_cd_keeps_the_backup_ram() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let mut app = desktop(&root);
    crate::launch::no_disc_tests::x32cd_bios(&mut app.config.settings, dir.path());
    let (disc, _) = crate::disc_target::tests::cue(dir.path(), "Homebrew", false);
    open_disc(&mut app, &disc);
    let saved = vec![42; top_core::CD_BRAM_LEN];
    command(&mut game(&mut app).core, Command::Pause);
    command(
        &mut game(&mut app).core,
        Command::ImportCdBram(saved.clone()),
    );
    app.disc_seeks_x32(top_host_api::Time::md(1));
    settle_launch(&mut app);
    assert!(plays_x32cd(&app));
    let file = root.join("Saves/mega-cd-usa.brm");
    // The firmware double writes the first byte again when it runs.
    assert_eq!(fs::read(&file).unwrap()[1..], saved[1..]);
    let top_runtime::Reply::State(loaded) =
        command(&mut game(&mut app).core, Command::ExportCdBram)
    else {
        panic!("backup RAM reply");
    };
    assert_eq!(loaded[1..], saved[1..]);
    app.close().unwrap();
}

#[test]
fn a_chosen_mega_cd_stays_when_the_disc_seeks_a_32x() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    let disc = disc_that_seeks_x32(&mut app, dir.path());
    let source = top_content::Source::file(&disc);
    app.save_disc_target(&source, top_ui::game_list::DiscTargetChoice::MegaCd)
        .unwrap();
    open_disc(&mut app, &disc);
    assert_eq!(
        game(&mut app).board.source,
        top_ui::shell::BoardSource::Explicit
    );
    let options = app.config.settings.game_options.clone();
    // Opening the game may leave a notice of its own.
    app.notice = None;
    app.disc_seeks_x32(top_host_api::Time::md(1));
    assert!(app.loading.is_none() && app.notice.is_none());
    assert!(!plays_x32cd(&app));
    assert_eq!(app.config.settings.game_options, options);
    app.close().unwrap();
}

#[test]
fn a_disc_that_seeks_a_32x_names_the_missing_firmware() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    let disc = disc_that_seeks_x32(&mut app, dir.path());
    fs::remove_file(
        dir.path()
            .join(top_runtime::firmware::Slot::MarsMaster.key()),
    )
    .unwrap();
    open_disc(&mut app, &disc);
    deliver_until(&mut app, "the request", |app| app.loading.is_some());
    settle_launch(&mut app);
    let dialog = app.dialog.take().expect("the firmware dialog");
    assert!(dialog.lines[0].contains("32X"), "{:?}", dialog.lines);
    assert!(dialog.lines[0].contains("BIOS"), "{:?}", dialog.lines);
    assert!(dialog.mega_cd_retry.is_some());
    assert!(!plays_x32cd(&app), "the Mega CD keeps running");
    app.close().unwrap();
}

#[test]
fn a_late_search_for_a_32x_only_tells_the_player() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    crate::launch::no_disc_tests::x32cd_bios(&mut app.config.settings, dir.path());
    let (disc, _) = crate::disc_target::tests::cue(dir.path(), "Homebrew", false);
    open_disc(&mut app, &disc);
    app.disc_seeks_x32(top_host_api::Time::md(3 * 60 * 161_079_525));
    assert!(app.loading.is_none());
    assert!(app.notice.as_ref().unwrap().0.contains("Use 32X CD"));
    assert!(!disc_member(&disc).is_32x_cd(&app.config.settings));
    app.close().unwrap();
}

#[test]
fn pro_game_settings_persist_slot_protection_and_folder_independently() {
    use crate::launch::pro;
    use top_ui::settings::{ProBatteryPage, ProEdit};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let card = dir.path().join("Card with spaces");
    fs::create_dir(&card).unwrap();
    write(&card, "data", b"first");
    let mut app = desktop(&root);
    let game = top_runtime::content_key::x32cd_set([[1; 32]]);
    let other = top_runtime::content_key::x32cd_set([[2; 32]]);
    let disc = crate::disc_target::tests::cue(dir.path(), "Enhanced", true).0;
    app.known.insert(game.clone(), top_content::Source::file(disc));
    open_sms_game_settings(&mut app, &game);
    let edit = |edit| SettingsEdit::Pro { game: game.clone(), edit };
    app.settings_edits(vec![SettingsEdit::CartridgeBoard {
        game: game.clone(),
        choice: top_runtime::pro::KEY.into(),
    }]);
    app.refresh_cartridge_page();
    let page = &app.cartridge_page.as_ref().unwrap().2;
    assert!(page.pcb.is_none());
    assert_eq!(page.pro.as_ref().unwrap().battery, Some(ProBatteryPage { slot: Some(1), protected: false }));
    app.settings_edits(vec![edit(ProEdit::Slot(7)), edit(ProEdit::Protect(true))]);
    app.pro_choice(game.clone())(Ok(Some(card.clone())));
    wait_for("the virtual SD card", || app.poll_pro_picker());
    app.refresh_cartridge_page();
    let page = app.cartridge_page.as_ref().unwrap().2.pro.as_ref().unwrap();
    assert_eq!(page.battery, Some(ProBatteryPage { slot: Some(7), protected: true }));
    assert_eq!(page.folder.as_deref(), card.to_str());
    assert!(!page.inherited);
    let reopen = || ConfigFile::open(root.join("config.toml")).unwrap();
    let saved = &reopen().settings;
    assert_eq!(pro::folder(saved, &game), Some(card));
    assert_eq!(pro::battery(saved, &game), (top_session::PcbSlot::new(7), true));
    assert_eq!(pro::battery(saved, &other), (Some(top_session::PcbSlot::FIRST), false));
    assert_eq!(pro::folder(saved, &other), None);
    app.settings_edits(vec![edit(ProEdit::Clear), edit(ProEdit::Protect(false))]);
    let saved = &reopen().settings;
    assert_eq!(pro::folder(saved, &game), None);
    assert_eq!(pro::battery(saved, &game), (top_session::PcbSlot::new(7), false));
}

#[test]
fn pro_picker_reports_folder_and_file_errors_without_replacing_the_card() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    let key = "cartridge";
    let card = dir.path().join("good");
    fs::create_dir(&card).unwrap();
    let bad = dir.path().join("bad");
    fs::create_dir(&bad).unwrap();
    fs::File::create(bad.join("oversize.bin")).unwrap()
        .set_len(top_runtime::pro::SHARED_BYTES as u64 + 1).unwrap();
    let pick = |app: &mut Desktop, path| {
        app.pro_choice(key.into())(Ok(path));
        wait_for("the SD picker", || app.poll_pro_picker());
    };
    pick(&mut app, Some(card.clone()));
    pick(&mut app, None);
    assert!(app.dialog.is_none());
    for (path, name) in [(dir.path().join("missing"), "missing"), (bad, "oversize.bin")] {
        pick(&mut app, Some(path));
        let dialog = app.dialog.take().unwrap();
        assert_eq!(dialog.title, top_i18n::t!("md-pro-sd-error"));
        assert!(dialog.lines[0].contains(name));
        let page = app.pro_page(key);
        assert!(page.battery.is_none());
        assert_eq!(page.folder.as_deref(), card.to_str());
    }
    fs::rename(&card, dir.path().join("moved")).unwrap();
    assert!(app.pro_page(key).problem.unwrap().contains("good"));
}

// SPDX-License-Identifier: MPL-2.0
// Launch steps that used to end in a transient toast: each is now the
// failure dialog and a launch-log line (PR #97 review).

fn launches(app: &Desktop) -> String {
    fs::read_to_string(app.diagnostic_directory().join(crate::diagnostic_log::LAUNCH_LOG))
        .unwrap_or_default()
}

/// Make every later configuration save fail: the file's place is taken by
/// a folder with something in it.
fn block_config_saves(root: &Path) {
    let path = root.join("config.toml");
    let _ = fs::remove_file(&path);
    fs::create_dir_all(path.join("blocked")).unwrap();
}

fn assert_setup_failure(app: &mut Desktop, step: &str, file: &str) {
    let dialog = app.dialog.take().expect("a dialog, not a toast");
    assert!(
        dialog.lines[0].starts_with(&format!("TopEmu could not {step}")),
        "{:?}",
        dialog.lines
    );
    assert!(dialog.detail.is_some_and(|detail| !detail.is_empty()));
    let log = launches(app);
    assert!(
        log.lines().any(|line| {
            line.contains("Launch failed: ")
                && line.contains(file)
                && line.contains(" kind=")
                && line.contains(step)
        }),
        "{file}\n{log}"
    );
}

#[test]
fn mdplus_setup_failures_are_launch_dialogs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let rom = write(dir.path(), "Concert.md", &synthetic_cartridge());
    write(dir.path(), "Concert.cue", MDPLUS_CUE);
    write(dir.path(), "track.bin", &[7; 2352]);
    let mut app = desktop(&root);
    app.config.settings.save_diagnostic_logs = true;
    let key = game_key(&synthetic_cartridge());
    let open = |app: &mut Desktop| {
        app.request_open(&rom);
        wait_for("cartridge load", || {
            app.poll_load();
            app.loading.is_none()
        });
        assert!(app.mdplus_prompt.is_some());
    };

    // A firmware setting the import cannot use: before, `?` into a toast.
    app.config
        .settings
        .game_options
        .entry(key.clone())
        .or_default()
        .insert(super::mdplus::FIRMWARE.into(), "9.99".into());
    open(&mut app);
    app.answer_mdplus(top_ui::notice::MdPlusAnswer::Yes).unwrap();
    assert!(app.mdplus_import.is_none());
    assert_setup_failure(&mut app, "use this game's MegaSD firmware setting", "Concert.md");

    // The pack imports but its choice cannot be saved: before, the staged
    // game was dropped behind a toast.
    app.config
        .settings
        .game_options
        .get_mut(&key)
        .unwrap()
        .remove(super::mdplus::FIRMWARE);
    open(&mut app);
    block_config_saves(&root);
    app.answer_mdplus(top_ui::notice::MdPlusAnswer::Yes).unwrap();
    finish_mdplus(&mut app);
    assert!(app.game.is_none());
    assert_setup_failure(&mut app, "save the MD+ pack choice", "Concert.md");
}

#[test]
fn m92_play_only_refusal_explains_unavailable_profile() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(dir.path());
    app.config.settings.save_diagnostic_logs = true;
    let source = top_content::Source::file(dir.path().join("kit.32x"));
    let error = io::Error::other(top_session::ProLoadError::LiveM92PlayOnly);
    let problem = crate::load_error::from_start(&error, &source.path);
    app.refuse(&source, None, problem);

    let dialog = app.dialog.take().unwrap();
    assert!(dialog.lines[0].contains("Fastest profile"));
    assert!(dialog.detail.unwrap().contains("Accurate"));
    assert!(launches(&app).lines().any(|line| {
        line.contains("Launch failed: ") && line.contains("kit.32x") && line.contains("Accurate")
    }));
}

#[test]
fn live_m92_stop_keeps_the_host_reason_and_identifies_the_running_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(dir.path());
    app.config.settings.save_diagnostic_logs = true;
    let rom = write(dir.path(), "sample.md", &synthetic_cartridge());
    app.open(&rom).unwrap();
    // Inject the runtime event without loading external media.
    let running = game(&mut app);
    running.live_m92 = true;
    let cut = running.core.runtime.status().cut;
    let reason = "Synthetic M92 board failure";
    app.event(Event::Stopped(top_host_api::StopReason {
        cut,
        field_target: cut,
        stops: Vec::new(),
        step_pending: false,
        field_finalized: false,
        device_errors: vec![top_host_api::DeviceFault {
            source: top_session::M68K,
            code: 0,
            diagnostics: vec![top_host_api::Diagnostic::Media {
                frame: 0,
                container: "m92".into(),
                path: "Live Irem M92".into(),
                reason: reason.into(),
            }],
        }],
    }));

    assert!(game(&mut app).stop.is_some());
    assert_eq!(app.notice.as_ref().unwrap().0, reason);
    assert!(launches(&app).lines().any(|line| {
        line.contains("sample.md") && line.contains("kind=m92") && line.contains(reason)
    }));
    app.close().unwrap();
}

/// The message the desktop draws at `now`, without the notice covering it.
fn detached_message(app: &mut Desktop, now: f64, covered: bool) -> Option<(String, f64)> {
    let running = app.running_ids();
    app.detached_saves.update(now, covered, running);
    app.detached_saves
        .shown()
        .map(|(message, until)| (message.to_owned(), until))
}

fn detached_event(detached: top_session::save_set::DetachReason) -> Event {
    let id = top_host_api::SaveId {
        console: 0,
        decl: 0,
        at: top_host_api::DevicePath::CONSOLE,
    };
    Event::SaveDetached(top_session::save_set::SaveNotice { id, detached })
}

#[test]
fn a_detached_save_says_why_and_the_game_goes_on() {
    use top_session::save_set::DetachReason;
    let dir = tempfile::tempdir().unwrap();
    let rom = write(dir.path(), "sample.md", &synthetic_cartridge());
    for (detached, why) in [
        (DetachReason::Loaded, "The loaded state"),
        (DetachReason::Locked, "Another running game"),
        (DetachReason::Replaced, "Another program"),
        (DetachReason::Unfit, "wrong size or format"),
    ] {
        let mut app = desktop(dir.path());
        app.open(&rom).unwrap();
        app.event(detached_event(detached));
        let (message, until) = detached_message(&mut app, 100., false).unwrap();
        assert!(message.contains(why), "{message}");
        // A file that was left out was never written in this session.
        let written = match detached {
            DetachReason::Unfit => "are not written",
            _ => "no longer written",
        };
        assert!(message.contains(written), "{message}");
        assert!(until >= 110., "time to read");
        assert!(detached_message(&mut app, until, false).is_none(), "it ends");
        assert!(app.game.is_some());
        app.close().unwrap();
    }
}

/// A slot of another machine setup or of an earlier version of the emulator.
#[test]
fn a_slot_that_does_not_fit_the_machine_says_why() {
    use top_content::Family;
    use top_host_api::StateError;
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(dir.path());
    let rom = write(dir.path(), "sample.bin", &counter(b'A'));
    app.open(&rom).unwrap();
    let slot = SlotNumber::new(3).unwrap();
    // Inject the answer without a second machine of each family.
    let mut refuse = |family, error| {
        game(&mut app).family = family;
        game(&mut app).pending.insert(10_001, Pending::Load(slot));
        app.event(Event::Command {
            tag: 10_001,
            result: Err(top_runtime::CommandError::Load(
                top_session::GuardError::Load(error),
            )),
        });
        app.notice.take().unwrap().0
    };
    let message = refuse(Family::Arcade, StateError::Incompatible);
    assert!(message.starts_with("Slot 3 does not fit this cabinet."), "{message}");
    assert!(message.contains("another set, other DIP switches"), "{message}");
    // A system without its own message gets the general one.
    let message = refuse(Family::Snes, StateError::Incompatible);
    assert!(message.starts_with("Slot 3 does not fit this game"), "{message}");
    // Damage has another cause.
    let message = refuse(Family::Arcade, StateError::Invalid);
    assert!(!message.contains("does not fit"), "{message}");
    app.close().unwrap();
}

/// The core reports the lost file before it answers the load.
#[test]
fn a_detached_save_comes_back_after_the_loaded_slot_notice() {
    use top_session::save_set::DetachReason;
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(dir.path());
    // Screen 2 refuses the game that is already on screen 1.
    let first = write(dir.path(), "first.bin", &counter(b'A'));
    let second = write(dir.path(), "second.bin", &counter(b'B'));
    app.open(&first).unwrap();
    app.open_compare(&top_content::Source::file(second));
    assert!(app.compare.is_some(), "screen 2 started");
    let slot = SlotNumber::new(1).unwrap();
    let done = |tag| Event::Command {
        tag,
        result: Ok(top_runtime::Reply::Done),
    };

    app.event(detached_event(DetachReason::Loaded));
    app.event(detached_event(DetachReason::Loaded));
    app.event(detached_event(DetachReason::Unfit));
    game(&mut app).pending.insert(10_001, Pending::Load(slot));
    app.event(done(10_001));
    assert_eq!(app.notice.as_ref().unwrap().0, "Loaded slot 1");

    app.compare_event(detached_event(DetachReason::Replaced));
    let two = &mut app.compare.as_mut().unwrap().running;
    two.pending.insert(10_002, Pending::Load(slot));
    app.compare_event(done(10_002));
    assert_eq!(app.notice.as_ref().unwrap().0, "Screen 2: loaded slot 1");

    assert!(detached_message(&mut app, 100., true).is_none());
    let (message, until) = detached_message(&mut app, 102., false).unwrap();
    let lines: Vec<_> = message.lines().collect();
    assert_eq!(lines.len(), 3, "each reason once: {message}");
    assert!(lines[0].starts_with("The loaded state"), "{message}");
    assert!(lines[1].contains("wrong size or format"), "{message}");
    assert!(lines[2].starts_with("Screen 2: Another program"), "{message}");
    assert!(until >= 112., "the whole time to read, from when it shows");

    app.leave_compare().unwrap();
    let (message, _) = detached_message(&mut app, 103., false).unwrap();
    assert!(!message.contains("Screen 2"), "{message}");
    app.close().unwrap();
    assert!(detached_message(&mut app, 104., false).is_none());
}

#[test]
fn mode1_pairing_save_failure_shows_a_dialog_and_rolls_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let mut app = desktop(&root);
    app.config.settings.save_diagnostic_logs = true;
    crate::launch::no_disc_tests::x32cd_bios(&mut app.config.settings, dir.path());
    let rom = write(
        dir.path(),
        "cart.32x",
        &crate::launch::mars_fixture::cartridge(),
    );
    let (disc, _) = crate::disc_target::tests::cue(dir.path(), "Companion", false);
    block_config_saves(&root);

    app.request_mode1_edit(top_content::Source::file(&rom), Some(disc));
    wait_for("Mode 1 pairing", || {
        app.poll_load();
        app.loading.is_none()
    });

    assert_setup_failure(&mut app, "save the Mega CD pairing", "cart.32x");
    assert!(
        crate::pairing::Mode1::entries(&app.config.settings)
            .next()
            .is_none()
    );
}

#[test]
fn a_moved_paired_disc_is_searched_for_only_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    crate::launch::no_disc_tests::x32cd_bios(&mut app.config.settings, dir.path());
    let media = dir.path().join("media");
    fs::create_dir_all(media.join("moved")).unwrap();
    let rom = write(
        &media,
        "cart.32x",
        &crate::launch::mars_fixture::cartridge(),
    );
    let source = top_content::Source::file(&rom);
    let (disc, bin) = crate::disc_target::tests::cue(&media, "Companion", false);
    app.request_mode1_edit(source.clone(), Some(disc.clone()));
    wait_for("Mode 1 pairing", || {
        app.poll_load();
        app.loading.is_none()
    });
    for file in [&disc, &bin] {
        fs::rename(file, media.join("moved").join(file.file_name().unwrap())).unwrap();
    }
    app.library.start(vec![media.clone()]).unwrap();
    wait_for("library scan", || {
        app.library.poll();
        !app.library.scanning()
    });

    app.request_open(&rom);
    wait_for("refusal", || {
        app.poll_load();
        app.loading.is_none()
    });
    assert!(app.disc_search.is_none(), "nothing is searched unasked");
    let dialog = app.dialog.take().expect("the missing disc's dialog");
    assert_eq!(dialog.find_disc.as_ref(), Some(&source));

    app.find_moved_disc(source);
    wait_for("disc search", || {
        app.poll_disc_search();
        app.disc_search.is_none()
    });
    let (_, pair) = crate::pairing::Mode1::entries(&app.config.settings)
        .next()
        .unwrap();
    assert_eq!(
        pair.members()[0].path,
        std::path::Path::new("moved/Companion.cue")
    );
    wait_for("start", || {
        app.poll_load();
        app.poll_start();
        app.loading.is_none() && app.starting.is_none()
    });
    assert!(app.dialog.is_none(), "the cartridge starts with its disc");
    assert!(app.game.is_some());
    app.close().unwrap();
}

#[test]
fn disc_choice_failures_are_launch_dialogs() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    app.config.settings.save_diagnostic_logs = true;

    // Retry as Mega CD for a disc that is gone: before, a toast and not
    // even a "requested" line.
    app.request_mega_cd_retry(top_content::Source::file(dir.path().join("Gone.cue")));
    assert!(app.loading.is_none());
    assert_setup_failure(&mut app, "save Mega CD as this disc's system", "Gone.cue");

    // Attach a chosen disc to a cartridge that is gone: before, a toast.
    let cue = write(dir.path(), "Music.cue", MDPLUS_CUE);
    app.attach_disc(
        &top_content::Source::file(dir.path().join("Vanished.md")),
        &cue,
    );
    assert!(app.game.is_none());
    assert_setup_failure(&mut app, "attach", "Vanished.md");
}

#[test]
fn a_data_folder_change_keeps_the_launch_failure_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("data");
    let folders = Folders::load(root.clone(), dir.path().join("legacy")).unwrap();
    let (started, _) = folders.start().unwrap();
    // A setting that is not a string: the file opens with a warning, which
    // a Root change shows again from the copied file.
    let file = folders
        .path(top_ui::settings::DataFolder::Config, &started.settings)
        .join("config.toml");
    let mut text = fs::read_to_string(&file).unwrap_or_default();
    text.push_str("\n[options]\nunused_number = 5\n");
    fs::write(&file, text).unwrap();
    let config = ConfigFile::open(file).unwrap();
    assert!(!config.warnings().is_empty());
    let mut app = Desktop::new(
        config,
        folders,
        SdlBackend::default(),
        Err("no audio in tests".into()),
        SdlInput::default(),
    );
    let rom = write(dir.path(), "Pair.md", &synthetic_cartridge());
    // A pairing edit cannot be repeated on its own.
    app.request_mode1_edit(top_content::Source::file(&rom), None);
    app.change_location(top_ui::settings::DataFolder::Root, Some(dir.path().join("moved")));
    let dialog = app.dialog.as_ref().unwrap_or_else(|| {
        panic!("no dialog; notice {:?}, loading {}", app.notice, app.loading.is_some())
    });
    assert!(
        dialog.lines[0].starts_with("A data folder changed while this game was loading"),
        "{:?}",
        dialog.lines
    );
    assert!(dialog.lines.len() > 1, "the warnings follow: {:?}", dialog.lines);
}

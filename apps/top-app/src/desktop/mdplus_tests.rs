// SPDX-License-Identifier: MPL-2.0
const MDPLUS_CUE: &[u8] = b"FILE \"track.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n";
fn finish_mdplus(app: &mut Desktop) {
    wait_for("MD+ pack import", || {
        app.poll_mdplus();
        app.mdplus_import.is_none()
    });
}

#[test]
fn unrelated_cue_and_large_track_never_start_an_import() {
    let dir = tempfile::tempdir().unwrap();
    let rom = write(dir.path(), "cartridge.md", &synthetic_cartridge());
    let cue = dir.path().join("unrelated.cue");
    fs::File::create(dir.path().join("disc.bin")).unwrap().set_len(80 * 1024 * 1024).unwrap();
    for mode in ["MODE1/2352", "AUDIO"] {
        fs::write(&cue, format!("FILE \"disc.bin\" BINARY\n TRACK 01 {mode}\n INDEX 01 00:00:00\n")).unwrap();
        let mut app = desktop(&dir.path().join("config"));
        app.request_open(&rom).unwrap();
        wait_for("cartridge load", || { app.poll_load(); app.loading.is_none() });
        assert!(app.game.is_some());
        assert!(app.mdplus_prompt.is_none() && app.mdplus_import.is_none() && app.import.is_none());
        assert!(game(&mut app).cd.is_none() && game(&mut app).mdplus.is_none());
        app.close().unwrap();
    }
}

#[test]
fn mdplus_picker_launch_replaces_a_queued_load_even_when_refused() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let queued = write(dir.path(), "queued.md", &synthetic_cartridge());
    let selected = write(dir.path(), "selected.md", &synthetic_cartridge());
    let cue = write(dir.path(), "music.cue", MDPLUS_CUE);
    write(dir.path(), "track.bin", &[7; 2352]);
    let mut app = desktop(&root);
    for source in [selected.clone(), dir.path().join("missing.md")] {
        app.request_open(&queued).unwrap();
        app.loading.as_mut().unwrap().wait_until_prepared();
        app.mdplus_picker.0.send((super::mdplus::Pick {
            source: top_content::Source::file(&source),
            launch: true,
        }, Ok(Some(cue.clone())))).unwrap();
        assert!(app.poll_mdplus());
        assert!(app.loading.is_none());
        assert!(!app.poll_load(), "the replaced cartridge cannot publish");
        if source == selected {
            finish_mdplus(&mut app);
            assert_eq!(game(&mut app).source.path, selected);
            assert!(game(&mut app).mdplus.is_some());
        } else {
            assert!(app.dialog.is_some());
            assert!(app.mdplus_import.is_none());
            assert_eq!(game(&mut app).source.path, selected);
        }
    }
    app.close().unwrap();
}

#[test]
fn mdplus_answer_refreshes_companions_after_the_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let rom = write(dir.path(), "Concert.md", &synthetic_cartridge());
    write(dir.path(), "Concert.cue", MDPLUS_CUE);
    write(dir.path(), "track.bin", &[7; 2352]);
    let mut app = desktop(&root);
    app.request_open(&rom).unwrap();
    wait_for("cartridge load", || { app.poll_load(); app.loading.is_none() });
    let prompt = app.mdplus_prompt.as_ref().unwrap();
    assert!(prompt.staged.discovery.is_some());
    // The automatic CD candidate disappears while the question is open.
    fs::remove_file(dir.path().join("Concert.cue")).unwrap();
    app.answer_mdplus(top_ui::notice::MdPlusAnswer::No).unwrap();
    assert!(app.import.is_none());
    assert!(app.mdplus_failure.is_none());
    assert!(game(&mut app).cd.is_none());
    assert!(!app.disc_reports.contains_key(&top_content::Source::file(rom)), "the stale CUE must not produce an import failure");
    app.close().unwrap();
}
fn mdplus_tree(app: &mut Desktop) -> top_ui::accesskit::TreeUpdate {
    pass(app, vec![]);
    pass(app, vec![]).0.accessibility.unwrap()
}
fn mdplus_shot(app: &mut Desktop, name: &str) {
    let Some(dir) = std::env::var_os("TOP_UI_DUMP") else {
        return;
    };
    if app.game.is_some() {
        wait_for("MD+ picture", || {
            app.refresh_game();
            app.presenter.picture.is_some()
        });
    }
    let mut reference = Presenter::new(top_gfx::reference::Reference::default());
    app.bridge.reset_device(&mut reference.painter);
    app.vdp_viewers.reset_device();
    for _ in 0..3 {
        let input = top_ui::UiInput {
            time: app.clock.now().as_secs_f64(),
            size: [1152, 720],
            scale: 1.,
            focused: true,
        };
        let (frame, output, _) = app.layout(input, false, Vec::new());
        reference
            .draw(
                input.size,
                output.video_rect,
                frame,
                Vsync::Off,
                None,
                app.presenter
                    .picture
                    .as_ref()
                    .map(top_gfx::OwnedFrame::as_frame),
            )
            .unwrap();
    }
    fs::write(
        PathBuf::from(dir).join(name),
        reference.screenshot_png().unwrap(),
    )
    .unwrap();
}
#[test]
fn mdplus_pairing_prompt_choices_remember_failure_and_status_journey() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let bytes = synthetic_cartridge();
    let key = game_key(&bytes);
    let rom = write(dir.path(), "Concert.md", &bytes);
    let cue = write(dir.path(), "Concert.cue", MDPLUS_CUE);
    let track = write(dir.path(), "track.bin", &[7; 2352]);
    let mut app = desktop(&root);
    app.request_open(&rom).unwrap();
    wait_for("cartridge load", || {
        app.poll_load();
        app.loading.is_none()
    });
    assert!(app.game.is_none() && app.mdplus_prompt.is_some());
    let tree = mdplus_tree(&mut app);
    assert!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.label() == Some("Play Concert with MD+ music?"))
    );
    mdplus_shot(&mut app, "mdplus-prompt.png");
    pass(&mut app, sms_ui_click(&tree, "Play without"));
    finish_import(&mut app);
    assert!(app.mdplus_prompt.is_none() && game(&mut app).mdplus.is_none());
    assert_eq!(
        super::mdplus::option(&app.config.settings, &key, super::mdplus::OPTION),
        Some("off")
    );
    app.open(&rom).unwrap();
    assert!(app.mdplus_prompt.is_none() && app.mdplus_import.is_none());
    finish_import(&mut app);
    app.save_mdplus_choice(&key, None).unwrap();
    app.open(&rom).unwrap();
    let tree = mdplus_tree(&mut app);
    pass(&mut app, sms_ui_click(&tree, "Choose a different pack…"));
    assert_eq!(
        app.mdplus_browse.take().unwrap().source,
        top_content::Source::file(&rom)
    );
    app.mdplus_picker
        .0
        .send((
            super::mdplus::Pick {
                source: top_content::Source::file(&rom),
                launch: true,
            },
            Ok(Some(cue.clone())),
        ))
        .unwrap();
    app.poll_mdplus();
    finish_mdplus(&mut app);
    assert!(game(&mut app).cd.is_none());
    let mounted = game(&mut app).mdplus.as_ref().unwrap();
    assert!(!mounted.warning);
    assert_eq!(mounted.reading.short, "MD+ · MegaSD 1.04");
    let slot = game(&mut app).slot_path(SlotNumber::default());
    let tree = mdplus_tree(&mut app);
    assert!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.label().or(n.value()) == Some("MD+ · MegaSD 1.04"))
    );
    app.notice = None;
    mdplus_shot(&mut app, "mdplus-playing.png");
    app.close().unwrap();
    drop(app);
    let mut app = desktop(&root);
    app.open(&rom).unwrap();
    assert!(app.mdplus_prompt.is_none() && app.mdplus_import.is_some());
    finish_mdplus(&mut app);
    assert_eq!(game(&mut app).slot_path(SlotNumber::default()), slot);
    assert_mdplus_refusals_preserve_session(&mut app, &rom, &cue, &track, &key);
    app.close().unwrap();
    fs::write(&cue, MDPLUS_CUE).unwrap();
    write(dir.path(), "track.bin", &[7; 2352]);
    app.save_mdplus_choice(&key, None).unwrap();
    app.open(&rom).unwrap();
    let tree = mdplus_tree(&mut app);
    pass(&mut app, sms_ui_click(&tree, "Play with MD+ music"));
    finish_mdplus(&mut app);
    assert_eq!(
        game(&mut app).mdplus.as_ref().unwrap().reading.short,
        "MD+ · MegaSD 1.03"
    );
    app.notice = None;
    mdplus_shot(&mut app, "mdplus-firmware-103.png");
    assert_mdplus_firmware_setting_is_deferred(&mut app, &key);
    app.close().unwrap();
}

fn assert_mdplus_firmware_setting_is_deferred(app: &mut Desktop, key: &str) {
    let input = top_ui::UiInput {
        time: app.clock.now().as_secs_f64(),
        size: [1152, 720],
        scale: 1.,
        focused: true,
    };
    let mut opener_frame = app.bridge.run(input, [], |ui| {
        let opener = ui.button("Game settings");
        app.settings_window
            .open_cartridge(&opener, key.to_owned(), "Concert".into());
    });
    opener_frame.textures.clear();
    let tree = mdplus_tree(app);
    assert!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.label().or(n.value()) == Some("MegaSD firmware"))
    );
    mdplus_shot(app, "mdplus-settings.png");
    pass(app, sms_ui_click(&tree, "MegaSD firmware 1.04"));
    let edits = app.settings_window.take_edits();
    app.settings_edits(edits);
    assert_eq!(
        super::mdplus::option(&app.config.settings, key, super::mdplus::FIRMWARE),
        Some("1.04")
    );
    // Settings affect the next launch, not the running firmware.
    assert_eq!(
        game(app).mdplus.as_ref().unwrap().reading.short,
        "MD+ · MegaSD 1.03"
    );
}

fn assert_mdplus_refusals_preserve_session(
    app: &mut Desktop,
    rom: &Path,
    cue: &Path,
    track: &Path,
    key: &str,
) {
    let before = settle(app);
    let id = game(app).id;
    fs::remove_file(track).unwrap();
    app.open(rom).unwrap();
    finish_mdplus(app);
    assert_kept(app, id, &before);
    let failure = app.mdplus_failure.as_ref().unwrap();
    assert!(failure.lines[0].contains("Concert.cue needs track.bin"));
    assert!(!game(app).mdplus.as_ref().unwrap().warning);
    mdplus_shot(app, "mdplus-missing-track.png");
    fs::write(
        cue,
        "FILE \"music.mp3\" MP3\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
    )
    .unwrap();
    app.open(rom).unwrap();
    finish_mdplus(app);
    assert_kept(app, id, &before);
    let reason = &app.mdplus_failure.as_ref().unwrap().lines[0];
    assert!(reason.contains("MP3") && reason.contains("WAV or BIN"));
    mdplus_shot(app, "mdplus-unsupported.png");
    let tree = mdplus_tree(app);
    pass(app, sms_ui_click(&tree, "Cancel"));
    assert_kept(app, id, &before);
    // Settings can remove the pairing and change firmware without changing play.
    app.settings_edits(vec![
        SettingsEdit::MdPlus {
            game: key.to_owned(),
            action: "1.03".into(),
        },
        SettingsEdit::MdPlus {
            game: key.to_owned(),
            action: "off".into(),
        },
    ]);
    assert_kept(app, id, &before);
}

#[test]
fn mdplus_explicit_msu_choice_keeps_the_physical_disc_path() {
    let dir = tempfile::tempdir().unwrap();
    let rom = write(dir.path(), "Concert.md", &synthetic_cartridge());
    write(dir.path(), "Concert.cue", MDPLUS_CUE);
    let mut app = desktop(&dir.path().join("config"));
    app.set_disc_choice(&top_content::Source::file(&rom), Some("Concert.cue"))
        .unwrap();
    app.open(&rom).unwrap();
    assert!(app.mdplus_prompt.is_none() && app.mdplus_import.is_none());
    assert!(app.import.is_some());
    finish_import(&mut app);
    assert!(app.game.is_none());
    assert!(app.dialog.as_ref().unwrap().lines[0].contains("BIOS"));
}

#[test]
fn mdplus_escape_failure_recovery_and_settings_picker_keep_the_running_game() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let mut app = desktop(&root);
    let first = write(dir.path(), "First.md", &counter(b'Z'));
    app.open(&first).unwrap();
    let before = settle(&mut app);
    let id = game(&mut app).id;
    let bytes = synthetic_cartridge();
    let key = game_key(&bytes);
    let rom = write(dir.path(), "Concert.md", &bytes);
    let cue = write(dir.path(), "Concert.cue", MDPLUS_CUE);
    app.open(&rom).unwrap();
    let tree = mdplus_tree(&mut app);
    let node = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Play Concert with MD+ music?"))
        .unwrap();
    assert!(
        node.1
            .description()
            .unwrap()
            .contains("Concert.cue is next to the game.")
    );
    let escape = [true, false].map(|pressed| top_ui::UiEvent::Key {
        key: top_ui::Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: top_ui::Modifiers::NONE,
    });
    pass(&mut app, escape.to_vec());
    assert!(app.mdplus_prompt.is_none());
    assert_eq!(
        super::mdplus::option(&app.config.settings, &key, super::mdplus::OPTION),
        None
    );
    assert_kept(&mut app, id, &before);
    mdplus_shot(&mut app, "mdplus-escape.png");
    app.open(&rom).unwrap();
    let tree = mdplus_tree(&mut app);
    pass(&mut app, sms_ui_click(&tree, "Play with MD+ music"));
    finish_mdplus(&mut app);
    assert_eq!(
        super::mdplus::option(&app.config.settings, &key, super::mdplus::OPTION),
        None
    );
    assert_kept(&mut app, id, &before);
    assert!(game(&mut app).mdplus.is_none());
    let tree = mdplus_tree(&mut app);
    assert!(app.mdplus_failure.as_ref().unwrap().lines[0].contains("Concert.cue needs track.bin"));
    mdplus_shot(&mut app, "mdplus-failure-dialog.png");
    pass(&mut app, sms_ui_click(&tree, "Choose a different pack…"));
    let pick = app.mdplus_browse.take().unwrap();
    assert!(pick.launch);
    app.mdplus_picker
        .0
        .send((pick, Ok(Some(cue.clone()))))
        .unwrap();
    app.poll_mdplus();
    finish_mdplus(&mut app);
    assert_kept(&mut app, id, &before);
    let tree = mdplus_tree(&mut app);
    pass(&mut app, sms_ui_click(&tree, "Play without MD+ music"));
    assert_eq!(
        game(&mut app).mdplus.as_ref().unwrap().reading.short,
        "MD+ off"
    );
    assert!(
        game(&mut app)
            .mdplus
            .as_ref()
            .unwrap()
            .reading
            .detail
            .starts_with("MD+ music was not loaded: The MD+ pack")
    );
    assert_mdplus_settings_are_deferred(&mut app, dir.path(), &root, &key);
    app.close().unwrap();
    assert!(app.mdplus_failure.is_none());
    let tree = mdplus_tree(&mut app);
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, n)| n.label().or(n.value()) == Some("MD+ off"))
    );
}

fn assert_mdplus_settings_are_deferred(
    app: &mut Desktop,
    media_root: &Path,
    root: &Path,
    key: &str,
) {
    let before = settle(app);
    let id = game(app).id;
    // Settings can save even an unimportable pack for the next start.
    let other = write(media_root, "Next.cue", b"not a cue");
    app.browse_mdplus(key);
    let pick = app.mdplus_browse.take().unwrap();
    assert!(!pick.launch);
    app.mdplus_picker.0.send((pick, Ok(Some(other)))).unwrap();
    app.poll_mdplus();
    assert!(app.mdplus_import.is_none());
    assert_kept(app, id, &before);
    assert_eq!(
        super::mdplus::option(&app.config.settings, key, super::mdplus::OPTION),
        Some("Next.cue")
    );
    // Force an atomic config replacement failure and verify firmware rollback.
    let config = root.join("config.toml");
    fs::remove_file(&config).unwrap();
    fs::create_dir(&config).unwrap();
    assert!(
        app.save_mdplus_option(key, super::mdplus::FIRMWARE, Some("1.03"))
            .is_err()
    );
    assert_eq!(
        super::mdplus::option(&app.config.settings, key, super::mdplus::FIRMWARE),
        None
    );
    fs::remove_dir(&config).unwrap();
    app.config.save().unwrap();
}

#[test]
fn mdplus_unpaired_msu_data_cue_reaches_f1_import() {
    let dir = tempfile::tempdir().unwrap();
    let rom = write(dir.path(), "Concert.md", &synthetic_cartridge());
    write(dir.path(), "Concert.cue", CUE);
    let mut app = desktop(&dir.path().join("config"));
    app.open(&rom).unwrap();
    assert!(app.import.is_some() && app.mdplus_prompt.is_none());
    finish_import(&mut app);
    app.close().unwrap();
}

#[test]
fn mdplus_import_warning_is_named_and_session_refusal_uses_loader_sentences() {
    let dir = tempfile::tempdir().unwrap();
    let cue = write(dir.path(), "Concert.cue", MDPLUS_CUE);
    let mut raw = [0; 2352];
    raw[..4].copy_from_slice(b"RIFF");
    raw[8..12].copy_from_slice(b"WAVE");
    write(dir.path(), "track.bin", &raw);
    let media =
        top_runtime::megasd::MegaSdMedia::import(&cue, &top_content::ImportOptions::new()).unwrap();
    let mounted = super::mdplus::Mounted::new(&media, top_session::MegaSdFirmware::default());
    assert!(mounted.warning);
    assert_eq!(mounted.reading.short, "MD+ · MegaSD 1.04 · check pack");
    let mut settings = top_session::MdSettings::default();
    assert!(settings.set_cartridge_board("ssf"));
    let bytes = synthetic_cartridge();
    let error = media
        .session(
            top_runtime::mdcd::CartridgeLaunch {
                settings: &settings,
                rom: &bytes,
                format: Format::Raw,
                tmss: Box::default(),
                svp_path: None,
                save: None,
                instance: std::num::NonZeroU64::MIN,
            },
            top_session::MegaSdFirmware::default(),
        )
        .err()
        .unwrap();
    let problem = crate::load_error::from_start(
        &io::Error::other(crate::load_error::Refused(error)),
        Path::new("save.ram"),
    );
    assert!(!problem.summary.contains("Image(") && !problem.summary.contains("Cartridge("));
    assert!(problem.summary.contains("board"));
}

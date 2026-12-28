// SPDX-License-Identifier: MPL-2.0
const CUE: &[u8] = b"FILE \"track.bin\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n";

fn finish_import(app: &mut Desktop) {
    wait_for("companion import", || {
        app.poll_disc();
        app.import.is_none()
    });
}

fn stand_in(app: &mut Desktop, root: &Path) -> PathBuf {
    let path = write(root, "stand-in", &vec![0; top_core::CD_BIOS_LEN]);
    crate::bios::set_path(&mut app.config.settings, "mega_cd_usa", path.to_str());
    path
}

#[test]
fn companion_failures_off_and_cancellation_preserve_the_selected_machine() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    let rom = write(dir.path(), "Sound Test.md", &counter(b'F'));
    let source = top_content::Source::file(&rom);
    let cue = write(dir.path(), "Sound Test.CUE", CUE);
    app.request_open(&rom);
    wait_for("cartridge load", || {
        app.poll_load();
        app.loading.is_none()
    });
    finish_import(&mut app);
    assert!(game(&mut app).cd.is_none());
    assert!(app.notice.as_ref().unwrap().0.contains("BIOS"));
    assert!(app.dialog.is_none());
    let id = game(&mut app).id;
    let before = settle(&mut app);
    let bios = stand_in(&mut app, dir.path());

    // An explicit choice stages against the same ROM while its old session runs.
    app.attach_choice(&source, &cue).unwrap();
    finish_import(&mut app);
    let error = app.dialog.take().unwrap();
    assert!(error.lines[0].contains("track.bin"), "{:?}", error.lines);
    assert_kept(&mut app, id, &before);

    // Cancel even a completed worker before the next poll can publish it.
    write(dir.path(), "track.bin", &[0; 2352]);
    app.open(&rom).unwrap();
    app.import.take().unwrap();
    assert!(!app.poll_disc());
    assert_kept(&mut app, id, &before);

    let invalid = write(dir.path(), "Missing.cue", b"FILE \"absent.bin\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n");
    app.open(&invalid).unwrap();
    let error = app.dialog.take().unwrap();
    assert!(error.lines[0].contains("absent.bin"), "{:?}", error.lines);
    assert_kept(&mut app, id, &before);
    app.set_disc_choice(&source, Some("off")).unwrap();
    app.open(&rom).unwrap();
    assert!(app.import.is_none() && game(&mut app).cd.is_none());

    app.set_disc_choice(&source, None).unwrap();
    fs::remove_file(bios).unwrap();
    let collision = dir.path().join("SOUND TEST.cue");
    if !collision.exists() {
        fs::write(collision, CUE).unwrap();
        app.open(&rom).unwrap();
        // The direct same-stem .CUE path wins; the differently spelled stem
        // is not searched. Its missing BIOS is refused by the import worker.
        assert_eq!(app.import.as_ref().unwrap().cue, cue);
        finish_import(&mut app);
        assert!(game(&mut app).cd.is_none());
    }
    app.close().unwrap();
}

#[test]
fn companion_moves_variants_and_headless_share_prepared_content() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let mut app = desktop(&root);
    let pack = dir.path().join("pack");
    fs::create_dir(&pack).unwrap();
    let bytes = synthetic_cartridge();
    let carts = pack.join("Cartridges");
    fs::create_dir(&carts).unwrap();
    let rom = write(&carts, "Concert.md", &bytes);
    let source = top_content::Source::file(&rom);
    let cue = write(&pack, "Live mix.cue", CUE);
    write(&pack, "track.bin", &[7; 2352]);
    let bios = stand_in(&mut app, dir.path());
    app.open(&rom).unwrap();
    assert!(game(&mut app).cd.is_none() && app.import.is_none());
    let plain = game(&mut app).slot_path(SlotNumber::default());
    let save = game(&mut app).files.save.clone();
    app.attach_choice(&source, &cue).unwrap();
    finish_import(&mut app);
    app.events.open = true;
    app.refresh_game();
    pass(&mut app, vec![]);
    let (frame, _) = pass(&mut app, vec![]);
    let tree = frame.accessibility.unwrap();
    assert!(
        tree.nodes.iter().any(|(_, node)| {
            node.label().or(node.value()) == Some("Event viewer unavailable for Mega CD sessions")
        })
    );
    assert!(game(&mut app).event_feed.is_none());
    app.events.open = false;
    let (frame, _) = pass(&mut app, vec![]);
    pass(&mut app, sms_ui_click(&frame.accessibility.unwrap(), "Game"));
    let (frame, _) = pass(&mut app, vec![]);
    assert!(frame.accessibility.as_ref().unwrap().nodes.iter().any(|(_, node)| node.label() == Some("Companion disc")));
    pass(&mut app, sms_ui_click(&frame.accessibility.unwrap(), "Game"));
    let id = game(&mut app).core.media.unwrap();
    let variant = game(&mut app).slot_path(SlotNumber::default());
    assert_ne!(plain, variant);
    assert_eq!(game(&mut app).files.save, save);
    assert_eq!(game(&mut app).key, game_key(&bytes));
    assert_eq!(
        crate::pairing::saved(&app.config.settings, &game_key(&bytes)),
        Some(Path::new("..").join("Live mix.cue").to_str().unwrap())
    );

    let (_, cut) = settle(&mut app);
    let digests = game(&mut app).core.runtime.status().digests.unwrap();
    let (identity, received) = mpsc::channel();
    let headless =
        top_runtime::Runtime::spawn(top_runtime::MonotonicClock::default(), None, move |_| {
            let session = top_runtime::build_mdcd_session(top_runtime::MdCdLaunch {
                settings: &top_session::MdSettings::default(),
                rom: &bytes,
                format: Format::Auto,
                tmss: Box::default(),
                svp_path: None,
                save: None,
                cue: &cue,
                streaming: &top_content::StreamOptions::default(),
                bios: &bios,
                instance: std::num::NonZeroU64::MIN,
            })?
            .session;
            identity.send(session.mounted_media()).unwrap();
            Ok(session)
        })
        .unwrap();
    let mut reference = crate::GameRuntime::new(headless);
    while reference.runtime.status().cut.edge < cut.edge {
        command(&mut reference, Command::RunField);
    }
    assert_eq!(received.recv().unwrap(), id);
    assert_eq!(reference.runtime.status().cut, cut);
    assert_eq!(reference.runtime.status().digests, Some(digests));
    reference.runtime.shutdown().unwrap();
    app.close().unwrap();
    drop(app);
    let moved = dir.path().join("moved");
    fs::rename(pack, &moved).unwrap();
    let rom = moved.join("Cartridges/Concert.md");
    let mut app = desktop(&root);
    app.open(&rom).unwrap();
    finish_import(&mut app);
    assert_eq!(game(&mut app).core.media.unwrap(), id);
    assert_eq!(game(&mut app).slot_path(SlotNumber::default()), variant);
    write(&moved, "track.bin", &[8; 2352]);
    app.open(&rom).unwrap();
    finish_import(&mut app);
    assert_ne!(
        game(&mut app).core.media.unwrap().fingerprint,
        id.fingerprint
    );
    assert_ne!(game(&mut app).slot_path(SlotNumber::default()), variant);
    assert_eq!(game(&mut app).files.save, save);
    app.close().unwrap();
}

#[test]
fn legacy_companion_choice_reports_the_disc_beside_the_cartridge() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let bytes = synthetic_cartridge();
    let rom = write(dir.path(), "Concert.md", &bytes);
    let cue = write(dir.path(), "Other name.cue", CUE);
    write(dir.path(), "track.bin", &[7; 2352]);
    let disc = top_content::stream_disc(
        &cue,
        &top_content::ImportOptions::new(),
        &top_content::StreamOptions::default(),
    )
    .unwrap();
    let mut app = desktop(&root);
    stand_in(&mut app, dir.path());
    app.set_disc_choice(&top_content::Source::file(&rom), Some("Other name.cue"))
        .unwrap();
    drop(app);
    let mut app = desktop(&root);
    app.open(&rom).unwrap();
    finish_import(&mut app);
    let running = game(&mut app);
    let content = running.core.runtime.content_id().unwrap();
    assert_eq!(running.key, game_key(&bytes));
    assert_eq!(content.profile.key(), "sega.mcd");
    assert_eq!(content.media.len(), 2);
    assert_eq!(
        content.media[0],
        top_runtime::attachment::image_medium("cartridge", &bytes)
    );
    assert_eq!(content.disc(0).unwrap().digest, disc.fingerprint());
    app.close().unwrap();
}

#[test]
fn companion_library_override_requires_the_entire_rom_key() {
    let dir = tempfile::tempdir().unwrap();
    let pack = dir.path().join("pack");
    fs::create_dir(&pack).unwrap();
    let mut bytes = synthetic_cartridge();
    bytes.resize(top_content::HEAD + 2, 0);
    let first = top_content::Source::file(write(&pack, "First.md", &bytes));
    bytes[top_content::HEAD] = 1;
    write(&pack, "Second.md", &bytes);
    let mut app = desktop(&dir.path().join("config"));
    app.config.settings.add_content_path(pack);
    app.set_disc_choice(&first, Some("off")).unwrap();
    rescan(&mut app);
    let entries = app.library.listed();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].1.source, first);
    assert_eq!(entries[0].1.details.disc.as_ref().unwrap().label, "CD off");
    assert!(entries[1].1.details.disc.is_none());
}

#[test]
fn companion_library_notice_and_running_status() {
    let dir = tempfile::tempdir().unwrap();
    let pack = dir.path().join("Soundtrack");
    fs::create_dir(&pack).unwrap();
    let rom = write(&pack, "Sound Test.md", &synthetic_cartridge());
    write(&pack, "Sound Test.cue", CUE);
    write(&pack, "track.bin", &[0; 2352]);
    write(&pack, "song.flac", b"fLaC");
    let mut app = desktop(&dir.path().join("config"));
    app.config.settings.add_content_path(pack);
    rescan(&mut app);
    let entries = app.library.listed();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1.details.disc.as_ref().unwrap().label, "CD?");
    let mut reference = Presenter::new(top_gfx::reference::Reference::default());
    let mut render = |app: &mut Desktop, name: &str| {
        let Some(dir) = std::env::var_os("TOP_UI_DUMP") else {
            return;
        };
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
    };
    app.open(&rom).unwrap();
    finish_import(&mut app);
    assert!(game(&mut app).cd.is_none());
    wait_for("plain MD picture", || {
        app.refresh_game();
        app.presenter.picture.is_some()
    });
    assert!(app.notice.as_ref().unwrap().0.contains("CD not attached"));
    render(&mut app, "preflight.png");
    stand_in(&mut app, dir.path());
    app.open(&rom).unwrap();
    finish_import(&mut app);
    wait_for("Mode 1 picture", || {
        app.refresh_game();
        app.presenter.picture.is_some()
    });
    assert!(
        game(&mut app)
            .cd
            .as_ref()
            .unwrap()
            .reading
            .short
            .contains("Sound Test.cue")
    );
    app.refresh_library();
    wait_for("the refresh during Mode 1 play", || {
        app.poll_choices()
    });
    assert_eq!(
        app.disc_reports[&top_content::Source::file(&rom)].label,
        "CD"
    );
    app.notice = None; // Test backend has no audio device.
    app.about();
    assert!(
        app.dialog
            .as_ref()
            .unwrap()
            .lines
            .iter()
            .any(|s| s.contains("run-ahead"))
    );
    render(&mut app, "running.png");
    app.close().unwrap();
    app.dialog = None;
    assert_eq!(
        app.disc_reports[&top_content::Source::file(&rom)].label,
        "CD"
    );
    render(&mut app, "library.png");
}

#[test]
fn companion_uses_the_machine_region_and_enforces_import_admission() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    let bytes = synthetic_cartridge();
    let rom = write(dir.path(), "Region.md", &bytes);
    write(dir.path(), "Region.cue", CUE);
    write(dir.path(), "track.bin", &[0; 2352]);
    stand_in(&mut app, dir.path());
    app.config
        .settings
        .game_options
        .entry(game_key(&bytes))
        .or_default()
        .insert("md_region".into(), "pal".into());
    app.open(&rom).unwrap();
    finish_import(&mut app);
    assert!(app.notice.as_ref().unwrap().0.contains("Europe"));
    assert!(game(&mut app).cd.is_none());
    let bios = write(
        dir.path(),
        "Europe.fixture",
        &vec![3; top_core::CD_BIOS_LEN],
    );
    crate::bios::set_path(&mut app.config.settings, "mega_cd_europe", bios.to_str());
    app.open(&rom).unwrap();
    finish_import(&mut app);
    assert_eq!(
        game(&mut app).core.media.unwrap().bios.region,
        top_core::CdRegion::Europe
    );
    // Raw BINARY no longer has the resident cap. Decoded PCM still does:
    // a sparse authored stereo WAVE lets admission fail before payload I/O.
    let payload = 2352_u32 * 120_000;
    let mut wave = b"RIFF".to_vec();
    wave.extend((payload + 36).to_le_bytes());
    wave.extend(b"WAVEfmt ");
    wave.extend(16_u32.to_le_bytes());
    wave.extend([1, 0, 2, 0]);
    wave.extend(44_100_u32.to_le_bytes());
    wave.extend(176_400_u32.to_le_bytes());
    wave.extend([4, 0, 16, 0]);
    wave.extend(b"data");
    wave.extend(payload.to_le_bytes());
    let track = dir.path().join("large.wav");
    fs::write(&track, wave).unwrap();
    fs::OpenOptions::new().write(true).open(track).unwrap()
        .set_len(u64::from(payload) + 44).unwrap();
    write(dir.path(), "Region.cue", b"FILE track.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\nFILE large.wav WAVE\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n");
    app.open(&rom).unwrap();
    finish_import(&mut app);
    assert!(game(&mut app).cd.is_none());
    assert!(app.notice.as_ref().unwrap().0.contains("268435456"));
    app.close().unwrap();
}

#[test]
fn companion_paused_import_survives_switch_and_failed_flush_names_bram() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("config");
    let mut app = desktop(&root);
    let rom = write(dir.path(), "Battery.md", &synthetic_cartridge());
    let other = write(dir.path(), "Other.md", &counter(b'B'));
    write(dir.path(), "Battery.cue", CUE);
    write(dir.path(), "track.bin", &[0; 2352]);
    stand_in(&mut app, dir.path());
    app.open(&rom).unwrap();
    finish_import(&mut app);
    assert!(game(&mut app).cd.is_some());
    command(&mut game(&mut app).core, Command::Pause);
    let cut = game(&mut app).core.runtime.status().cut;
    command(&mut game(&mut app).core, Command::ImportCdBram(vec![42; top_core::CD_BRAM_LEN]));
    assert_eq!(game(&mut app).core.runtime.status().cut, cut);
    app.open(&other).unwrap();
    let bram = root.join("Saves/mega-cd-usa.brm");
    assert_eq!(fs::read(&bram).unwrap(), vec![42; top_core::CD_BRAM_LEN]);
    app.open(&rom).unwrap();
    finish_import(&mut app);
    command(&mut game(&mut app).core, Command::Pause);
    fs::remove_file(&bram).unwrap();
    fs::create_dir(&bram).unwrap();
    command(&mut game(&mut app).core, Command::ImportCdBram(vec![43; top_core::CD_BRAM_LEN]));
    let id = game(&mut app).id;
    app.open(&other).unwrap();
    assert_eq!(game(&mut app).id, id);
    let dialog = app.dialog.take().unwrap();
    assert!(dialog.detail.as_deref().unwrap().contains(bram.to_str().unwrap()));
    fs::remove_dir(&bram).unwrap();
    app.close().unwrap();
}

fn switch_empty_mega_cd_for_test(app: &mut Desktop) {
    let staged = crate::launch::stage_no_disc(&app.config.settings, &app.folders, None, None).unwrap();
    app.switch(staged, None, None).unwrap();
}

#[test]
fn no_disc_bram_first_write_reload_import_export_and_picker_binding() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(dir.path());
    let bios = write(dir.path(), "writer.bin", &crate::launch::no_disc_tests::writing_stand_in());
    crate::bios::set_path(&mut app.config.settings, "mega_cd_usa", bios.to_str());
    let bram = dir.path().join("Saves").join(top_core::CdRegion::Usa.bram_filename());
    assert!(!bram.parent().unwrap().exists());
    switch_empty_mega_cd_for_test(&mut app);
    // Hold waits for the retained field and commits the confirmed Sub write.
    let core = &mut game(&mut app).core;
    crate::launch::tests::command(core, Command::Pause);
    crate::launch::tests::command(core, Command::RunField);
    core.runtime
        .hold()
        .unwrap()
        .recv()
        .expect("core thread closed before answering hold")
        .unwrap();
    app.close().unwrap();
    let mut expected = vec![0; top_core::CD_BRAM_LEN];
    expected[0] = 0x5a;
    assert_eq!(fs::read(&bram).unwrap(), expected);
    write(dir.path(), "writer.bin", &crate::launch::no_disc_tests::stand_in());
    switch_empty_mega_cd_for_test(&mut app);
    let id = game(&mut app).id;
    let imported = write(dir.path(), "import.brm", &vec![0x42; top_core::CD_BRAM_LEN]);
    app.bram_choice(id, false, imported).unwrap();
    let export = dir.path().join("export.brm");
    app.bram_choice(id, true, export.clone()).unwrap();
    wait_for("BRAM export", || {
        let mut events = Vec::new();
        game(&mut app).core.drain(&mut events);
        for event in events { app.event(event); }
        export.exists()
    });
    assert_eq!(fs::read(&export).unwrap(), vec![0x42; top_core::CD_BRAM_LEN]);
    app.close().unwrap();
    assert_eq!(fs::read(&bram).unwrap(), vec![0x42; top_core::CD_BRAM_LEN]);
    switch_empty_mega_cd_for_test(&mut app);
    let other = dir.path().join("stale.brm");
    app.bram_choice(id, true, other.clone()).unwrap();
    barrier(&mut app);
    assert!(!other.exists());
    let top_runtime::Reply::State(bytes) = command(&mut game(&mut app).core, Command::ExportCdBram) else { panic!("BRAM reply"); };
    assert_eq!(bytes, vec![0x42; top_core::CD_BRAM_LEN]);
    app.close().unwrap();
}

#[test]
fn mdcd_desktop_reset_restarts_main_cpu_from_bios_vectors() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(dir.path());
    let mut bios = crate::launch::no_disc_tests::stand_in();
    bios[0x200..0x208].copy_from_slice(&[
        0x52, 0x39, 0x00, 0xff, 0x00, 0x00, // addq.b #1,$ff0000
        0x60, 0xfe, // bra.s *
    ]);
    let bios = write(dir.path(), "reset.bin", &bios);
    crate::bios::set_path(&mut app.config.settings, "mega_cd_usa", bios.to_str());
    let staged =
        crate::launch::stage_no_disc(&app.config.settings, &app.folders, None, None).unwrap();
    let mut readback = staged.no_disc().unwrap().session(None).unwrap();
    switch_empty_mega_cd_for_test(&mut app);

    crate::launch::tests::command(&mut game(&mut app).core, Command::Pause);
    let mut boot_count = |app: &mut Desktop| {
        let core = &mut game(app).core;
        crate::launch::tests::command(core, Command::RunField);
        readback
            .load_slot(&crate::launch::tests::state(core))
            .unwrap();
        readback
            .memory_region(top_core::MdMemoryRegion::WorkRam)
            .unwrap()[0]
    };
    let before = boot_count(&mut app);
    assert_eq!(boot_count(&mut app), before);
    app.game_command(ShellCommand::Reset).unwrap();
    assert_eq!(boot_count(&mut app), before.wrapping_add(1));
    app.close().unwrap();
}

#[test]
fn disc_identity_cache_follows_the_configured_root_and_reports_progress() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("data");
    let folders = Folders::load(root.clone(), dir.path().join("legacy")).unwrap();
    let (config, _) = folders.start().unwrap();
    let mut app = Desktop::new(
        config, folders, SdlBackend::default(), Err("no audio in tests".into()), SdlInput::default(),
    );
    let remapped = dir.path().join("remapped");
    app.change_location(top_ui::settings::DataFolder::Root, Some(remapped.clone()));
    assert_eq!(app.folders.path(top_ui::settings::DataFolder::Root, &app.config.settings), remapped);
    let rom = write(dir.path(), "concert.md", &synthetic_cartridge());
    write(dir.path(), "concert.cue", CUE);
    write(dir.path(), "track.bin", &vec![0; 2352 * 128]);
    stand_in(&mut app, dir.path());
    app.open(&rom).unwrap();
    wait_for("identity progress", || {
        app.import.as_ref().is_some_and(|import| import.label().ends_with("100%"))
    });
    finish_import(&mut app);
    assert!(game(&mut app).cd.is_some());
    assert!(!root.join("disc-identities").exists());
    assert_eq!(fs::read_dir(remapped.join("disc-identities")).unwrap().count(), 1);
    app.close().unwrap();
}

#[test]
fn disc_image_launches_bios_and_system_menu_selects_prepared_members() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = desktop(&dir.path().join("config"));
    let bios = write(dir.path(), "authored.bin", &crate::launch::no_disc_tests::stand_in());
    crate::bios::set_path(&mut app.config.settings, "mega_cd_usa", bios.to_str());
    let mut image = [0; 2048];
    image[..14].copy_from_slice(b"SEGADISCSYSTEM");
    let first = write(dir.path(), "Set (Disc 1).iso", &image);
    image[14] = 1;
    write(dir.path(), "Set (Disc 2).iso", &image);
    app.open(&first).unwrap();
    assert!(app.dialog.is_none());
    assert!(!game(&mut app).no_disc);
    assert!(game(&mut app).cd.is_some());
    assert_eq!(game(&mut app).core.runtime.status().cd_tray.map(top_runtime::CdTrayStatus::state), Some((false, 2, 0)));
    app.game_command(ShellCommand::CdTray(true)).unwrap();
    wait_for("open tray", || game(&mut app).core.runtime.status().cd_tray.map(top_runtime::CdTrayStatus::state) == Some((true, 2, 0)));
    app.game_command(ShellCommand::CdDisc(1)).unwrap();
    wait_for("select disc", || game(&mut app).core.runtime.status().cd_tray.map(top_runtime::CdTrayStatus::state) == Some((true, 2, 1)));
    app.game_command(ShellCommand::CdTray(false)).unwrap();
    wait_for("close tray", || game(&mut app).core.runtime.status().cd_tray.map(top_runtime::CdTrayStatus::state) == Some((false, 2, 1)));
    let (frame, _) = pass(&mut app, vec![]);
    pass(&mut app, sms_ui_click(&frame.accessibility.unwrap(), "Game"));
    let (frame, _) = pass(&mut app, vec![]);
    // The tray and the discs are in Game → Disc (UX-A2).
    pass(&mut app, sms_ui_click(&frame.accessibility.unwrap(), "Disc"));
    let (frame, _) = pass(&mut app, vec![]);
    for label in ["Open tray", "Close tray", "Set (Disc 1)", "Set (Disc 2) ✓", "No disc"] {
        assert!(frame.accessibility.as_ref().unwrap().nodes.iter().any(|(_, node)| node.label() == Some(label)), "missing {label}");
    }
    app.game_command(ShellCommand::CdTray(true)).unwrap();
    wait_for("reopen tray", || game(&mut app).core.runtime.status().cd_tray.map(top_runtime::CdTrayStatus::state) == Some((true, 2, 1)));
    app.game_command(ShellCommand::CdDisc(2)).unwrap();
    wait_for("remove disc", || game(&mut app).core.runtime.status().cd_tray.map(top_runtime::CdTrayStatus::state) == Some((true, 2, 2)));
    app.game_command(ShellCommand::CdTray(false)).unwrap();
    wait_for("close empty tray", || game(&mut app).core.runtime.status().cd_tray.map(top_runtime::CdTrayStatus::state) == Some((false, 2, 2)));
    pass(&mut app, vec![]);
    assert_eq!(game(&mut app).cd.as_ref().unwrap().reading.tray, Some((false, 2, 2)));
    app.close().unwrap();
}

#[test]
fn mega_cd_disc_is_listed_under_mega_cd_and_starts_from_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let discs = dir.path().join("discs");
    fs::create_dir(&discs).unwrap();
    let mut image = [0; 2048];
    image[..14].copy_from_slice(b"SEGADISCSYSTEM");
    let path = write(&discs, "Synthetic Disc (USA).iso", &image);
    let mut app = desktop(&dir.path().join("config"));
    app.config.settings.content_paths.push(discs);
    app.scan();
    wait_for("Mega CD library scan", || {
        app.poll_choices();
        !app.library.scanning()
    });

    let (id, row) = app
        .library
        .listed()
        .into_iter()
        .find(|(_, row)| row.source.path == path)
        .unwrap();
    assert_eq!(row.disc, Some(crate::library::ListedDisc::MegaCd));
    app.shell.library.view.system = top_ui::game_list::System::MegaCd;
    pass(&mut app, vec![]);
    assert!(app.shell.library.visible_games().contains(&id));

    let bios = write(
        dir.path(),
        "authored.bin",
        &crate::launch::no_disc_tests::stand_in(),
    );
    crate::bios::set_path(&mut app.config.settings, "mega_cd_usa", bios.to_str());
    app.launch(id);
    wait_for("Mega CD library launch", || {
        app.poll_load();
        app.loading.is_none()
    });
    let launched = game(&mut app);
    assert_eq!(launched.locator.file(), Some(&top_content::Source::file(&path)));
    assert!(!launched.no_disc);
    assert!(launched.cd.is_some());
    app.close().unwrap();
}

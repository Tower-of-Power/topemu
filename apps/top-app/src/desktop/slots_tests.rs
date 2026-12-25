// SPDX-License-Identifier: MPL-2.0
/// A slot save the player asked for just before a switch is written
/// to the game it was asked of, even though that game then stops.
#[test]
fn a_slot_save_queued_before_a_switch_is_written() {
    let scratch = Scratch::new("desktop-slot");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let first = write(&scratch.0, "first.bin", &counter(b'A'));
    let second = write(&scratch.0, "second.bin", &counter(b'B'));
    app.open(&first).unwrap();
    let id = game(&mut app).id;
    let slot = SlotNumber::new(1).unwrap();
    let path = game(&mut app).slot_path(slot);
    // A state can be saved once the game has run a field.
    let start = game(&mut app).core.runtime.status().cut;
    wait_for("a field", || {
        game(&mut app).core.runtime.status().cut != start
    });
    let gate = block(&mut app);
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    release_at_hold(&mut app, gate);
    app.open(&second).unwrap();
    assert!(app.after_hold_sent.is_none(), "the switch held the first game");
    assert!(app.dialog.is_none());
    assert_ne!(game(&mut app).id, id, "the second game runs");
    assert!(path.exists(), "slot 1 of the first game was written");
    app.close().unwrap();
}
#[test]
fn jaguar_slot_and_continue_use_the_selected_profile() {
    use std::{num::NonZeroU64, sync::Arc, time::UNIX_EPOCH};

    use top_host_api::{
        AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch,
        RunControl, RunOutcome, StateContext, StateSource, VideoOut,
    };
    use top_runtime::launch::jag::{ExecutionProfile, Firmware, JagOptions};
    use top_session::jag::{EXECUTION_PROFILE_KEY, JagSession};

    struct Discard;
    impl AudioSink for Discard {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }
    impl EffectSink for Discard {
        fn stage(&mut self, _: Effect) {}
    }

    let mut rom = vec![0xff; 0x102];
    rom[..4].copy_from_slice(&0x20_0000_u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0xe0_0100_u32.to_be_bytes());
    rom[0x100..].copy_from_slice(&[0x60, 0xfe]); // BRA.S to itself.
    let firmware = Firmware::synthetic(&rom);
    let boot = |execution| {
        JagSession::boot_with_options(
            firmware.clone(),
            None,
            Arc::from([]),
            0,
            NonZeroU64::MIN,
            ("Jaguar fixture", &Default::default()),
            JagOptions { execution, ..JagOptions::default() },
        )
        .unwrap()
    };
    let save = |profile, label| {
        let mut session = boot(profile);
        let mut out = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Discard,
            effects: &mut Discard,
        };
        assert_eq!(
            session.run_frame(
                RunControl {
                    video: false,
                    audio: false,
                    audio_never_needed: true,
                    phase: ExecutionPhase::Retained,
                },
                &mut out,
            ),
            RunOutcome::FrameDone,
        );
        session.save_named_slot(label).unwrap()
    };
    let root = tempfile::tempdir().unwrap();
    let folders = Folders::legacy(root.path().to_owned());
    let mut config = top_runtime::config::Config::default();
    let key = "a".repeat(64);
    let slot = SlotNumber::new(3).unwrap();
    let later = SlotNumber::new(4).unwrap();
    let files = |config: &top_runtime::config::Config| {
        super::library_details::save_files(
            &folders, config, &key, Some(top_content::Family::Jaguar), false, None,
        ).unwrap()
    };
    let write = |path: &Path, bytes: &[u8], seconds| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(seconds))
            .unwrap();
    };
    let latest = |config: &top_runtime::config::Config| {
        super::recent_saves::latest_save_thumbnails(&[(GameId(7), files(config).slots.to_vec())], 1)
            .pop().unwrap().latest.unwrap().slot
    };

    let exact = files(&config);
    let before = save(ExecutionProfile::Exact, "Exact checkpoint");
    write(&exact.slots[slot.index()], &before, 10);

    config.options.insert(EXECUTION_PROFILE_KEY.into(), "play".into());
    let play = files(&config);
    let play_bytes = save(ExecutionProfile::Play, "Play checkpoint");
    write(&play.slots[slot.index()], &play_bytes, 20);
    write(&play.slots[later.index()], &play_bytes, 30);
    assert_eq!(latest(&config), later);

    config.options.insert(EXECUTION_PROFILE_KEY.into(), "exact".into());
    assert_eq!(latest(&config), slot);
    let loaded = fs::read(&files(&config).slots[slot.index()]).unwrap();
    assert_eq!(loaded, before);
    boot(ExecutionProfile::Exact)
        .load_state(StateContext::File, StateSource::Bytes(&loaded))
        .unwrap();
}

#[test]
fn tdo_thumbnail_and_continue_use_the_selected_profile_and_ignore_the_other() {
    use std::time::{Duration, UNIX_EPOCH};

    let root = tempfile::tempdir().unwrap();
    let folders = Folders::legacy(root.path().to_owned());
    let mut config = top_runtime::config::Config::default();
    let key = top_runtime::content_key::tdo_disc([0x2b; 32]);
    let md_key = "c".repeat(64);
    let slot = SlotNumber::new(2).unwrap();
    let later = SlotNumber::new(5).unwrap();
    let files = |config: &top_runtime::config::Config| {
        crate::launch::tdo::library_save_files_for_tests(&folders, config, &key, [0x11; 32], None)
            .unwrap()
    };
    let write = |path: &Path, bytes: &[u8], seconds| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    };
    let latest = |config: &top_runtime::config::Config| {
        super::recent_saves::latest_save_thumbnails(
            &[(GameId(9), files(config).slots.to_vec())],
            1,
        )
        .pop()
        .unwrap()
        .latest
    };

    // Invalid 3DO keys never resolve through library_details::save_files.
    assert!(
        super::library_details::save_files(
            &folders,
            &config,
            "tdo-disc-../invalid",
            None,
            false,
            None,
        )
        .is_none()
    );
    assert!(
        super::library_details::save_files(
            &folders,
            &config,
            top_runtime::content_key::TDO_EMPTY,
            None,
            false,
            None,
        )
        .is_none()
    );
    // Cartridge systems remain unchanged.
    assert_eq!(
        super::library_details::save_files(
            &folders,
            &config,
            &md_key,
            Some(top_content::Family::MegaDrive),
            false,
            None,
        )
        .unwrap()
        .save,
        folders
            .library_save_files(&config, &md_key)
            .unwrap()
            .save
    );

    let exact_bytes = top_session::wrap_slot(1, [0; 32], "Exact slot", None, b"exact").unwrap();
    let play_bytes = top_session::wrap_slot(2, [0; 32], "Play slot", None, b"play").unwrap();
    let (width, height) = top_session::SlotInfo::THUMBNAIL_SIZE;

    // Default profile is Play: an Exact slot alone shows neither thumbnail nor Continue.
    config
        .options
        .insert(top_session::TDO_EXECUTION_KEY.into(), "exact".into());
    let exact = files(&config);
    write(&exact.slots[slot.index()], &exact_bytes, 10);
    assert_eq!(latest(&config).unwrap().slot, slot);
    assert_eq!(latest(&config).unwrap().thumbnail.size, [width, height]);

    config
        .options
        .insert(top_session::TDO_EXECUTION_KEY.into(), "play".into());
    assert!(latest(&config).is_none());

    // A Play slot appears under Play, while Exact still sees only its own slot.
    let play = files(&config);
    assert_eq!(
        play.slots[later.index()]
            .parent()
            .unwrap()
            .file_name()
            .unwrap(),
        "tdo-play"
    );
    write(&play.slots[later.index()], &play_bytes, 30);
    let play_latest = latest(&config).unwrap();
    assert_eq!(play_latest.slot, later);
    assert_eq!(play_latest.unix_seconds, Some(30));
    assert_eq!(play_latest.thumbnail.size, [width, height]);

    config
        .options
        .insert(top_session::TDO_EXECUTION_KEY.into(), "exact".into());
    assert_eq!(latest(&config).unwrap().slot, slot);
    fs::remove_file(&exact.slots[slot.index()]).unwrap();
    assert!(latest(&config).is_none());
}

#[test]
fn x32cd_desktop_slot_restores_the_selected_disc() {
    let scratch = Scratch::new("x32cd-slot");
    let mut app = desktop(&scratch.0.join("config"));
    crate::disc_target::tests::cue(&scratch.0, "Enhanced", true);
    crate::disc_target::tests::cue(&scratch.0, "Other", false);
    let playlist = write(&scratch.0, "Set.m3u", b"Enhanced.cue\nOther.cue\n");
    crate::launch::no_disc_tests::x32cd_bios(&mut app.config.settings, &scratch.0);
    app.open(&playlist).unwrap();
    assert!(app.dialog.is_none());
    assert!(game(&mut app).cd.as_ref().unwrap().x32cd);
    let slot = SlotNumber::default();
    let path = game(&mut app).slot_path(slot);
    assert!(path.file_name().unwrap().to_str().unwrap().starts_with("32x-cd-"));
    command(&mut game(&mut app).core, Command::Pause);
    app.game_command(ShellCommand::CdTray(true)).unwrap();
    app.game_command(ShellCommand::CdDisc(1)).unwrap();
    app.game_command(ShellCommand::CdTray(false)).unwrap();
    for _ in 0..2 {
        command(&mut game(&mut app).core, Command::RunField);
    }
    let saved = game(&mut app).core.runtime.status();
    assert!(saved.slot_ready);
    assert_eq!(saved.cd_tray.unwrap().state(), (false, 2, 1));
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    wait_for("32X CD slot", || {
        let mut events = Vec::new();
        game(&mut app).core.drain(&mut events);
        for event in events {
            app.event(event);
        }
        game(&mut app).slots[slot.index()].is_some()
    });
    assert!(path.is_file());

    app.close().unwrap();
    app.open(&playlist).unwrap();
    command(&mut game(&mut app).core, Command::Pause);
    assert!(game(&mut app).slots[slot.index()].is_some());
    let before = game(&mut app).core.runtime.status().cd_tray.unwrap().state();
    assert_eq!(before, (false, 2, 0));
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    wait_for("restored 32X CD tray", || {
        game(&mut app).core.runtime.status().cd_tray == saved.cd_tray
    });
    assert_eq!(game(&mut app).core.runtime.status().cut, saved.cut);
    assert!(!game(&mut app).core.runtime.status().slot_ready);
    command(&mut game(&mut app).core, Command::UndoLoad);
    assert_eq!(game(&mut app).core.runtime.status().cd_tray.unwrap().state(), before);
    app.close().unwrap();
}

/// A Channel F slot is written with a picture, listed again after a restart,
/// and loaded. The firmware is a program of this project.
#[test]
fn a_channelf_slot_is_saved_listed_and_loaded() {
    let scratch = Scratch::new("channelf-slot");
    let mut app = desktop(&scratch.0.join("config"));
    let cart = write(&scratch.0, "cart.chf", &[0x2b; 0x800]);
    let open = |app: &mut Desktop| {
        let staged = crate::launch::channelf::tests::stage_authored(
            &app.config.settings,
            &app.folders,
            &cart,
        );
        app.finish_open(staged).unwrap();
        assert!(app.dialog.is_none());
        command(&mut game(app).core, Command::Pause);
    };
    open(&mut app);
    assert_eq!(game(&mut app).family, top_content::Family::Channelf);
    let slot = SlotNumber::default();
    assert!(game(&mut app).slots[slot.index()].is_none());
    let path = game(&mut app).slot_path(slot);
    assert!(path.file_name().unwrap().to_str().unwrap().starts_with("channelf-"));
    for _ in 0..2 {
        command(&mut game(&mut app).core, Command::RunField);
    }
    let saved = game(&mut app).core.runtime.status();
    assert!(saved.slot_ready);
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    wait_for("the Channel F slot", || {
        let mut events = Vec::new();
        game(&mut app).core.drain(&mut events);
        for event in events {
            app.event(event);
        }
        game(&mut app).slots[slot.index()].is_some()
    });
    assert!(path.is_file());

    app.close().unwrap();
    open(&mut app);
    assert!(game(&mut app).slots[slot.index()].is_some(), "listed from its file");
    let listed = super::slots::Slot::read(&path).unwrap().unwrap();
    assert!(listed.latest(slot, None).is_some(), "with a picture");
    for _ in 0..4 {
        command(&mut game(&mut app).core, Command::RunField);
    }
    assert_ne!(game(&mut app).core.runtime.status().cut, saved.cut);
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    wait_for("the restored Channel F", || {
        game(&mut app).core.runtime.status().cut == saved.cut
    });
    app.close().unwrap();
}

#[test]
fn desktop_reopens_migrated_battery_and_slot_after_a_rom_rename() {
    let scratch = Scratch::new("desktop-migrated");
    let legacy = scratch.0.join("old-config");
    let mut old = desktop(&legacy);
    let cart = write(&scratch.0, "Original.md", &counter(b'J'));
    old.open(&cart).unwrap();
    let slot = SlotNumber::new(1).unwrap();
    let old_slot = game(&mut old).slot_path(slot);
    let (snapshot, _) = settle(&mut old);
    fs::write(&old_slot, &snapshot).unwrap();
    let old_save = game(&mut old).files.save.clone();
    old.close().unwrap();
    drop(old);
    let battery = fs::read(&old_save).unwrap();
    let base = scratch.0.join("Documents/Tower of Power");
    let folders = Folders::load(base.clone(), legacy).unwrap();
    let (config, _) = folders.start().unwrap();
    let mut app = Desktop::new(
        config,
        folders,
        SdlBackend::default(),
        Err("no audio in tests".into()),
        SdlInput::default(),
    );
    app.open(&cart).unwrap();
    assert_eq!(game(&mut app).files.save, base.join("Saves/Original.sav"));
    assert!(game(&mut app).slots[0].is_some());
    assert_eq!(fs::read(game(&mut app).slot_path(slot)).unwrap(), snapshot);
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    let later = scratch.0.join("Renamed.md");
    fs::rename(cart, &later).unwrap();
    app.open(&later).unwrap();
    assert_eq!(
        game(&mut app).slot_path(slot),
        base.join("States/Original.slot1.state")
    );
    let custom = scratch.0.join("firmware");
    app.change_location(DataFolder::Bios, Some(custom.clone()));
    assert_eq!(app.bios.page.folder, custom.display().to_string());
    app.change_location(DataFolder::Bios, None);
    assert_eq!(
        app.bios.page.folder,
        base.join("BIOS").display().to_string()
    );
    app.close().unwrap();
    assert_eq!(fs::read(old_save).unwrap(), battery);
    assert_eq!(fs::read(old_slot).unwrap(), snapshot);
}

// SsfWide8 32X SRAM contract, single-source (PicoDrive), emulator-only board.
#[test]
fn desktop_persists_wide_ssf_32x_sram_with_rv_clear() {
    let scratch = Scratch::new("wide-ssf-32x-save");
    let base = scratch.0.join("data");
    let folders = Folders::load(base.clone(), scratch.0.join("legacy")).unwrap();
    let (mut config, _) = folders.start().unwrap();
    let bios = folders.default_bios();
    crate::launch::mars_fixture::install(&bios);
    config.settings.bios.insert(
        "folder".into(),
        toml::Value::String(bios.display().to_string()),
    );
    let mut app = Desktop::new(
        config,
        folders,
        SdlBackend::default(),
        Err("no audio in tests".into()),
        SdlInput::default(),
    );

    let mut cart = with_sram(crate::launch::mars_fixture::cartridge(), b'W');
    cart.truncate(0x200);
    let len = 0x0200_0002_u32;
    cart[0x1a4..0x1a8].copy_from_slice(&(len - 1).to_be_bytes());
    // Install this routine in work RAM so execution survives the ADEN switch.
    let ram_code = [
        0x13fc, 1, 0x00a1, 0x5101, // MOVE.B #1,$A15101 (ADEN=1, SH-2s held in reset)
        0x13fc, 1, 0x00a1, 0x30f1, // MOVE.B #1,$A130F1 (RV stays clear)
        0x5239, 0x0020, 0x0001, // ADDQ.B #1,$200001
        0x5239, 0x0020, 0x3fff, // ADDQ.B #1,$203FFF
        0x13fc, 0x42, 0x0020, 0x0003, // MOVE.B #$42,$200003
        0x1039, 0x0020, 0x0003, // MOVE.B $200003,D0
        0x13c0, 0x0020, 0x0005, // MOVE.B D0,$200005
        0x1039, 0x00a1, 0x5101, // MOVE.B $A15101,D0 (adapter control)
        0x0200, 1, // ANDI.B #1,D0 (keep ADEN)
        0x13c0, 0x0020, 0x0007, // MOVE.B D0,$200007
        0x1039, 0x00a1, 0x5107, // MOVE.B $A15107,D0 (RV bit)
        0x13c0, 0x0020, 0x0009, // MOVE.B D0,$200009
        0x4e72, 0x2700, // STOP #$2700
    ];
    for (i, word) in ram_code.into_iter().enumerate() {
        for op in [0x33fc, word, 0xff, u16::try_from(i * 2).unwrap()] {
            cart.extend(op.to_be_bytes());
        }
    }
    for op in [0x4ef9_u16, 0xff, 0] {
        cart.extend(op.to_be_bytes());
    }
    let path = write(&scratch.0, "Wide SSF.32x", &cart);
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(u64::from(len))
        .unwrap();

    let mut expected = vec![0; 8192];
    expected[1..3].fill(0x42);
    expected[3..5].copy_from_slice(&[1, 0]); // ADEN=1, RV=0.
    for counter in [1, 2] {
        app.open(&path).unwrap();
        let save = game(&mut app).files.save.clone();
        assert_eq!(save.parent().unwrap(), base.join("Saves"));
        assert_eq!(save.extension().unwrap(), "sav");
        settle(&mut app);
        app.close().unwrap();
        expected[0] = counter;
        expected[8191] = counter;
        assert_eq!(fs::read(save).unwrap(), expected);
    }
}

/// A save from before every file had a label and a picture (#4130).
#[test]
fn a_plain_state_is_listed_without_a_picture_and_a_damaged_envelope_is_not() {
    use super::slots::Slot;

    let scratch = Scratch::new("plain-slot");
    let read = |name: &str, bytes: &[u8]| Slot::read(&write(&scratch.0, name, bytes));
    let plain = read("plain.state", b"a session's own file");
    let plain = plain.unwrap().unwrap();
    let view = plain.view();
    assert_eq!((view.label, view.field), ("", 0));
    assert!(view.saved.is_some());
    // The shelf of recent saves shows only what it knows to be a save.
    assert!(plain.latest(SlotNumber::new(1).unwrap(), None).is_none());

    let mut slot = top_session::wrap_slot(7, [0; 32], "Level 2", None, b"file").unwrap();
    let view = read("slot.state", &slot).unwrap().unwrap();
    assert_eq!((view.view().label, view.view().field), ("Level 2", 7));
    *slot.last_mut().unwrap() ^= 1;
    assert!(read("damaged.state", &slot).is_err());

    // A long slot is packed on disk and listed the same.
    let long = vec![0; 2 << 20];
    let long = top_session::wrap_slot(9, [0; 32], "Level 3", None, &long).unwrap();
    let path = scratch.0.join("long.state");
    top_runtime::slot::write(&path, &long).unwrap();
    assert!(fs::metadata(&path).unwrap().len() < 1 << 20);
    let listed = Slot::read(&path).unwrap().unwrap();
    assert_eq!(
        (listed.view().label, listed.view().field),
        ("Level 3", 9)
    );
    assert!(
        listed
            .latest(SlotNumber::new(1).unwrap(), None)
            .is_some()
    );
}

/// The recent-saves query (UX-C0) answers in the order asked, within its
/// bound, with the newest slot that decodes; absent and corrupt slot files
/// never fail the batch.
#[test]
fn recent_save_thumbnails_take_the_newest_readable_slot_in_request_order() {
    use std::time::{Duration, UNIX_EPOCH};
    use top_ui::save_thumbnails::MAX_RECENT_SAVES;

    let scratch = Scratch::new("recent-saves");
    let mut app = desktop(&scratch.0.join("config"));
    let cart = write(&scratch.0, "Recent.md", &counter(b'R'));
    app.open(&cart).unwrap();
    let (snapshot, _) = settle(&mut app);
    app.close().unwrap();
    let states = scratch.0.join("states");
    fs::create_dir_all(&states).unwrap();
    let at = |name: &str, bytes: &[u8], seconds: u64| {
        let path = states.join(name);
        fs::write(&path, bytes).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
        path
    };
    let older = at("a.slot1.state", &snapshot, 100);
    let corrupt = at("a.slot2.state", b"not a state", 300);
    let newer = at("a.slot3.state", &snapshot, 200);
    let absent = states.join("a.slot4.state");
    let only_corrupt = at("c.slot1.state", b"broken", 400);
    let a = (GameId(1), vec![older, corrupt, newer, absent]);
    let b = (GameId(2), vec![states.join("b.slot1.state")]);
    let c = (GameId(3), vec![only_corrupt]);

    let answer = super::recent_saves::latest_save_thumbnails(
        &[c.clone(), a.clone(), b.clone(), a.clone()],
        10,
    );
    let games: Vec<_> = answer.iter().map(|save| save.game).collect();
    assert_eq!(games, [GameId(3), GameId(1), GameId(2)]);
    let [c_save, a_save, b_save] = &answer[..] else {
        panic!("three answers");
    };
    assert!(!c_save.valid());
    assert_eq!(c_save.unreadable, 1);
    assert!(!b_save.valid());
    assert_eq!(b_save.unreadable, 0);
    let latest = a_save.latest.as_ref().expect("slot 3 decodes");
    assert_eq!(latest.slot, SlotNumber::new(3).unwrap());
    assert_eq!(latest.unix_seconds, Some(200));
    assert!(latest.saved.is_some());
    let (width, height) = top_session::SlotInfo::THUMBNAIL_SIZE;
    assert_eq!(latest.thumbnail.size, [width, height]);
    // The newer slot 2 is corrupt and was skipped on the way to slot 3.
    assert_eq!(a_save.unreadable, 1);

    let cut = super::recent_saves::latest_save_thumbnails(&[c.clone(), a.clone(), b], 2);
    assert_eq!(cut.len(), 2);
    assert_eq!(cut[1].game, GameId(1));
    let many: Vec<_> = (0..40).map(|id| (GameId(id), Vec::new())).collect();
    let bounded = super::recent_saves::latest_save_thumbnails(&many, usize::MAX);
    assert_eq!(bounded.len(), MAX_RECENT_SAVES);
    assert!(bounded.iter().all(|save| !save.valid() && save.unreadable == 0));

    // Through the desktop, unknown games answer on the worker without saves.
    let results = app.request_recent_saves(&[GameId(77), GameId(78)], 4).unwrap();
    let answer = results.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(answer.len(), 2);
    assert!(answer.iter().all(|save| !save.valid()));
}

/// Load slot 1 of a paused counter game: the game is then paused with
/// no completed picture, where a state cannot be written yet.
fn paused_without_a_picture(app: &mut Desktop, scratch: &Scratch) -> PathBuf {
    let rom = write(&scratch.0, "game.bin", &counter(b'Q'));
    app.open(&rom).unwrap();
    pump(app);
    let (snapshot, _) = settle(app);
    let first = SlotNumber::new(1).unwrap();
    fs::write(game(app).slot_path(first), &snapshot).unwrap();
    app.game_command(ShellCommand::LoadSlot(first)).unwrap();
    pump(app);
    let status = game(app).core.runtime.status();
    assert!(status.paused, "the load keeps the game paused");
    assert!(!status.slot_ready, "a load leaves no completed picture");
    rom
}

/// UX-A3: a save asked for before the game has a completed picture waits
/// for the next field instead of being refused, and is written once the
/// game resumes.
#[test]
fn a_save_without_a_picture_is_written_after_resume() {
    let scratch = Scratch::new("desktop-queued-save");
    let mut app = desktop(&scratch.0.join("config"));
    paused_without_a_picture(&mut app, &scratch);
    let second = SlotNumber::new(2).unwrap();
    let path = game(&mut app).slot_path(second);
    app.game_command(ShellCommand::SaveSlot(second)).unwrap();
    assert_eq!(game(&mut app).queued_save, Some(second));
    assert_eq!(
        app.notice.as_ref().unwrap().0,
        "Slot 2 is saved when the game resumes."
    );
    assert_ne!(app.notice.as_ref().unwrap().0, top_ui::shell::SAVE_NEEDS_PICTURE);
    // Still paused: nothing is written yet.
    app.refresh_game();
    barrier(&mut app);
    assert!(!path.exists(), "nothing is written while paused");
    assert_eq!(game(&mut app).queued_save, Some(second));

    app.game_command(ShellCommand::Continue).unwrap();
    wait_for("the queued save", || {
        app.refresh_game();
        let mut events = Vec::new();
        game(&mut app).core.drain(&mut events);
        for event in events {
            app.event(event);
        }
        game(&mut app).slots[second.index()].is_some()
    });
    assert!(path.is_file(), "slot 2 was written after the resume");
    assert!(game(&mut app).queued_save.is_none());
    app.close().unwrap();
}

/// UX-A3: a queued save belongs to the session it was asked in. Closing
/// the game drops it, and so does loading another slot first.
#[test]
fn a_queued_save_is_dropped_on_close_and_on_load() {
    let scratch = Scratch::new("desktop-queued-close");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = paused_without_a_picture(&mut app, &scratch);
    let first = SlotNumber::new(1).unwrap();
    let second = SlotNumber::new(2).unwrap();
    let path = game(&mut app).slot_path(second);

    app.game_command(ShellCommand::SaveSlot(second)).unwrap();
    assert_eq!(game(&mut app).queued_save, Some(second));
    app.game_command(ShellCommand::LoadSlot(first)).unwrap();
    assert!(game(&mut app).queued_save.is_none(), "a load drops it");
    pump(&mut app);

    app.game_command(ShellCommand::SaveSlot(second)).unwrap();
    assert_eq!(game(&mut app).queued_save, Some(second));
    app.close().unwrap();
    assert!(app.game.is_none());
    app.open(&rom).unwrap();
    assert!(game(&mut app).queued_save.is_none(), "closing drops it");
    assert!(!path.exists(), "the dropped save was never written");
    app.close().unwrap();
}

/// UX-A3: only the Developer view's stop inside a field refuses a save,
/// with the Advance frame message. The Player view queues it instead.
#[test]
fn a_developer_stop_inside_a_field_still_asks_for_advance_frame() {
    let scratch = Scratch::new("desktop-debug-stop-save");
    let mut app = desktop(&scratch.0.join("config"));
    let mut looping = counter(b'D');
    // Replace `stop #$2700` with `bra.s *; nop` so an instruction step executes immediately.
    looping[0x20e..0x212].copy_from_slice(&[0x60, 0xfe, 0x4e, 0x71]);
    let rom = write(&scratch.0, "game.bin", &looping);
    app.open(&rom).unwrap();
    pump(&mut app);
    app.audience = Audience::Developer;
    settle(&mut app);
    command(
        &mut game(&mut app).core,
        Command::Step(top_host_api::StepUnit::Instruction {
            master: top_session::M68K,
        }),
    );
    wait_for("instruction stop", || {
        game(&mut app).core.runtime.status().paused
    });
    barrier(&mut app);
    let status = game(&mut app).core.runtime.status();
    assert!(status.paused);
    assert!(!status.slot_ready, "an instruction step stops inside a field");
    // `command` drained the runtime's own stop; deliver an equal one.
    app.event(Event::Stopped(top_host_api::StopReason {
        cut: status.cut,
        field_target: status.cut,
        stops: Vec::new(),
        step_pending: false,
        field_finalized: false,
        device_errors: Vec::new(),
    }));
    let slot = SlotNumber::new(1).unwrap();
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    assert_eq!(
        app.notice.as_ref().unwrap().0,
        top_ui::shell::SAVE_NEEDS_PICTURE
    );
    assert!(game(&mut app).queued_save.is_none());

    // The Player view has no debugger stop to explain: the save waits.
    app.audience = Audience::Player;
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    assert_eq!(game(&mut app).queued_save, Some(slot));
    assert_eq!(
        app.notice.as_ref().unwrap().0,
        "Slot 1 is saved when the game resumes."
    );
    app.close().unwrap();
}

/// A console without a rewind history can still save a slot, find it again in a
/// new start and show it among the latest saves.
#[test]
fn a_playstation_slot_is_saved_and_listed() {
    let scratch = Scratch::new("psx-slot");
    let mut app = desktop(&scratch.0.join("config"));
    let staged = crate::launch::psx::tests::synthetic(&app.folders, &app.config.settings);
    app.switch(staged, None, None).unwrap();
    assert!(app.dialog.is_none());
    let running = game(&mut app);
    let kind = running.cd.as_ref().unwrap().reading.kind;
    assert_eq!(kind, top_ui::shell::DiscKind::Psx);
    assert!(!kind.supports_rewind());
    let slot = SlotNumber::new(1).unwrap();
    let path = running.slot_path(slot);
    command(&mut game(&mut app).core, Command::Pause);
    for _ in 0..2 {
        command(&mut game(&mut app).core, Command::RunField);
    }
    let cut = game(&mut app).core.runtime.status().cut;
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    wait_for("PlayStation slot", || {
        let mut events = Vec::new();
        game(&mut app).core.drain(&mut events);
        for event in events {
            app.event(event);
        }
        game(&mut app).slots[slot.index()].is_some()
    });
    let slots = game(&mut app).files.slots.to_vec();
    let listed = super::recent_saves::latest_save_thumbnails(&[(GameId(7), slots)], 1);
    assert_eq!(listed[0].latest.as_ref().unwrap().slot, slot);
    app.close().unwrap();
    assert!(path.is_file());

    let staged = crate::launch::psx::tests::synthetic(&app.folders, &app.config.settings);
    app.switch(staged, None, None).unwrap();
    command(&mut game(&mut app).core, Command::Pause);
    assert!(game(&mut app).slots[slot.index()].is_some());
    assert_ne!(game(&mut app).core.runtime.status().cut, cut);
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    wait_for("the saved moment", || {
        game(&mut app).core.runtime.status().cut == cut
    });
    app.close().unwrap();
}

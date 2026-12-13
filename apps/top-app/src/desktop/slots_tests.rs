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
    let releaser = release_later(gate);
    app.open(&second).unwrap();
    releaser.join().unwrap();
    assert!(app.dialog.is_none());
    assert_ne!(game(&mut app).id, id, "the second game runs");
    assert!(path.exists(), "slot 1 of the first game was written");
    app.close().unwrap();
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

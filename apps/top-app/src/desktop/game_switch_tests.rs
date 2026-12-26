// SPDX-License-Identifier: MPL-2.0
/// Pause the running game at a field boundary, where a state can be
/// saved, and return its state and cut.
fn settle(app: &mut Desktop) -> (Vec<u8>, top_host_api::Time) {
    let core = &mut game(app).core;
    command(core, Command::Pause);
    command(core, Command::RunField);
    (state(core), core.runtime.status().cut)
}

fn assert_kept(app: &mut Desktop, id: GameId, before: &(Vec<u8>, top_host_api::Time)) {
    let core = &mut game(app).core;
    assert_eq!(state(core), before.0, "the running game's state");
    assert_eq!(core.runtime.status().cut, before.1);
    assert_eq!(game(app).id, id, "the same game, not a restart");
}
/// A refusal found as the new file is checked keeps the running game:
/// not stopped first, not restarted.
#[test]
fn a_refused_file_leaves_the_running_game_in_the_player() {
    let scratch = Scratch::new("desktop-refused");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let first = write(&scratch.0, "first.bin", &counter(b'A'));
    let second_rom = counter(b'B');
    let second = write(&scratch.0, "second.bin", &second_rom);
    let second_save = save_of(&root, &second_rom);
    fs::create_dir_all(second_save.parent().unwrap()).unwrap();
    fs::write(&second_save, [0]).unwrap();

    app.open(&first).unwrap();
    let id = game(&mut app).id;
    let before = settle(&mut app);
    app.open(&second).unwrap();
    let dialog = app.dialog.take().expect("the refusal is shown");
    assert_eq!(dialog.title, "“second” did not start");
    assert_eq!(
        dialog.detail.as_deref(),
        Some("MdLoadError::Cartridge(SaveLength)")
    );
    assert_kept(&mut app, id, &before);
    assert!(game(&mut app).core.runtime.status().paused);
    app.close().unwrap();
}

/// A game that fails as its runtime starts, here because its folder
/// cannot be made, leaves the running game running.
#[cfg(unix)]
#[test]
fn a_game_that_cannot_start_leaves_the_running_game_running() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("desktop-spawn");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let first = write(&scratch.0, "first.bin", &counter(b'A'));
    let second = write(&scratch.0, "second.bin", &counter(b'B'));
    app.open(&first).unwrap();
    let id = game(&mut app).id;
    let games = root.join("games");
    fs::set_permissions(&games, fs::Permissions::from_mode(0o555)).unwrap();
    let blocked = fs::create_dir(games.join("probe")).is_err();
    if blocked {
        app.open(&second).unwrap();
    }
    fs::set_permissions(&games, fs::Permissions::from_mode(0o755)).unwrap();
    // A superuser makes folders through the mode bits: nothing to test.
    if blocked {
        let dialog = app.dialog.take().expect("the failed start is shown");
        assert!(dialog.detail.unwrap().contains("ermission denied"));
        assert_eq!(game(&mut app).id, id);
        wait_for("the game to run again", || {
            !game(&mut app).core.runtime.status().paused
        });
    }
    app.close().unwrap();
}

/// Astra's switch case: the running game's save folder is read-only,
/// so its last change is not on disk. Opening another game must keep
/// it, with the change, until the save can be written.
#[cfg(unix)]
#[test]
fn a_save_that_cannot_be_written_keeps_the_game_it_belongs_to() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("desktop-unwritable");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let first_rom = counter(b'A');
    let first = write(&scratch.0, "first.bin", &first_rom);
    let second = write(&scratch.0, "second.bin", &counter(b'B'));
    let save = save_of(&root, &first_rom);
    let folder = save.parent().unwrap().to_owned();
    fs::create_dir_all(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    let writable = |writable: bool| {
        let mode = if writable { 0o755 } else { 0o555 };
        fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    };

    app.open(&first).unwrap();
    let id = game(&mut app).id;
    // The game's own write fails: its change exists only in the game.
    let mut failed = false;
    wait_for("the game's save write", || {
        let mut events = Vec::new();
        game(&mut app).core.drain(&mut events);
        failed |= events.iter().any(|e| matches!(e, Event::SaveFailed(_)));
        failed || save.exists()
    });
    if !failed {
        // A superuser writes through the mode bits: nothing to test.
        writable(true);
        app.close().unwrap();
        return;
    }
    let before = settle(&mut app);
    let key = game(&mut app).key.clone();
    app.edit_profile(top_ui::settings::ExecutionEdit::Choose {
        system: top_ui::game_list::System::MegaDrive,
        game: Some(key.clone()),
        choice: Some(top_host_api::ExecutionProfile::Exact),
        restart: true,
    }).unwrap();
    assert!(app.dialog.take().is_some(), "the failed profile restart is shown");
    assert_kept(&mut app, id, &before);
    assert!(!app.config.settings.has_game_profile(top_ui::game_list::System::MegaDrive, &key));
    app.open(&second).unwrap();
    let dialog = app.dialog.take().expect("the failed save is shown");
    assert!(
        dialog.lines[0].contains("still running"),
        "{:?}",
        dialog.lines
    );
    assert!(dialog.detail.unwrap().contains("ermission denied"));
    assert_kept(&mut app, id, &before);
    assert!(!save.exists());
    // A game that was running is running again.
    command(&mut game(&mut app).core, Command::Resume);
    app.open(&second).unwrap();
    assert!(app.dialog.take().is_some());
    assert_eq!(game(&mut app).id, id);
    wait_for("the game to run again", || {
        !game(&mut app).core.runtime.status().paused
    });

    writable(true);
    app.open(&second).unwrap();
    assert!(app.dialog.is_none());
    assert_ne!(game(&mut app).id, id, "the second game now runs");
    assert_eq!(fs::read(&save).unwrap()[0], 1, "the change was saved");
    app.close().unwrap();
}

/// Astra's reopen case: the save changes between the read that checks
/// the file and the read the new start uses. A named pipe hands out a
/// valid save first and a one-byte save second. The refusal must come
/// while the running game can still run, and it runs on.
#[cfg(target_os = "linux")]
#[test]
fn a_reopen_whose_save_changes_keeps_the_running_game() {
    use std::os::unix::fs::OpenOptionsExt;
    const O_NONBLOCK: i32 = 0o4000;
    const ENXIO: i32 = 6;
    let scratch = Scratch::new("desktop-reopen");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let rom = counter(b'C');
    let path = write(&scratch.0, "game.bin", &rom);
    let save = save_of(&root, &rom);

    app.open(&path).unwrap();
    let id = game(&mut app).id;
    // Its one change is written; it writes nothing more.
    wait_for("the game's first save", || save.exists());
    let valid = fs::read(&save).unwrap();
    assert_eq!(valid.len(), 0x2000);
    fs::remove_file(&save).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(&save)
        .status()
        .unwrap();
    assert!(made.success());
    let pipe = save.clone();
    let writer = thread::spawn(move || {
        for payload in [valid, vec![0]] {
            // Waits for the next reader.
            let mut end = fs::OpenOptions::new().write(true).open(&pipe).unwrap();
            io::Write::write_all(&mut end, &payload).unwrap();
            drop(end);
            // Let that reader see the end of the file before the next
            // payload: no writer may open while it still reads.
            loop {
                match fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(O_NONBLOCK)
                    .open(&pipe)
                {
                    Err(error) if error.raw_os_error() == Some(ENXIO) => break,
                    Err(error) => panic!("{error}"),
                    Ok(_) => thread::sleep(Duration::from_millis(1)),
                }
            }
        }
    });

    app.open(&path).unwrap();
    // Release the writer if a read it waits for never came.
    let _ = fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(&save);
    writer.join().unwrap();
    let dialog = app.dialog.take().expect("the changed save is refused");
    assert_eq!(
        dialog.detail.as_deref(),
        Some("MdLoadError::Cartridge(SaveLength)")
    );
    assert_eq!(game(&mut app).id, id);
    wait_for("the game to run again", || {
        !game(&mut app).core.runtime.status().paused
    });
    fs::remove_file(&save).unwrap();
    app.close().unwrap();
}

/// Astra's board case: an SRAM cartridge that never wrote its save is
/// reopened on a board with no save. There is no file to hand over, so
/// it starts; once the game has written one, the refusal names it and
/// the game keeps running.
#[test]
fn a_new_board_is_checked_against_the_save_on_disk() {
    let scratch = Scratch::new("desktop-board");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let quiet_rom = with_sram(synthetic_cartridge(), b'D');
    let quiet = write(&scratch.0, "quiet.bin", &quiet_rom);
    app.open(&quiet).unwrap();
    let id = game(&mut app).id;
    app.config
        .settings
        .game_boards
        .insert(game_key(&quiet_rom), "rom".into());
    app.open(&quiet).unwrap();
    assert!(
        app.dialog.is_none(),
        "{:?}",
        app.dialog.as_ref().map(|d| &d.lines)
    );
    assert_ne!(game(&mut app).id, id);
    assert_eq!(game(&mut app).board.short, describe_short("rom"));
    assert!(!save_of(&root, &quiet_rom).exists());

    let busy_rom = counter(b'E');
    let busy = write(&scratch.0, "busy.bin", &busy_rom);
    let save = save_of(&root, &busy_rom);
    app.open(&busy).unwrap();
    let id = game(&mut app).id;
    wait_for("the game's first save", || save.exists());
    app.config
        .settings
        .game_boards
        .insert(game_key(&busy_rom), "rom".into());
    app.open(&busy).unwrap();
    let dialog = app.dialog.take().expect("the save does not fit");
    assert!(
        dialog.lines[0].contains(&save.display().to_string()),
        "{:?}",
        dialog.lines
    );
    assert_eq!(game(&mut app).id, id);
    wait_for("the game to run again", || {
        !game(&mut app).core.runtime.status().paused
    });
    app.close().unwrap();
}

/// A cartridge that adds one to the first byte of its save at each start.
fn counting_cartridge(dir: &Path) -> PathBuf {
    let program: [u16; 8] = [
        0xbd60, 0x0600, // MOVHI 0x0600, r0, r11
        0xc0cb, 0x0000, // LD.B 0[r11], r6
        0x44c1, // ADD 1, r6
        0xd0cb, 0x0000, // ST.B r6, 0[r11]
        0x6800, // HALT, which costs a debug build less than a loop
    ];
    let mut rom = vec![0; 0x400];
    for (pair, word) in rom[0x3f0..].as_chunks_mut::<2>().0.iter_mut().zip(program) {
        *pair = word.to_le_bytes();
    }
    write(dir, "count.vb", &rom)
}

/// A session locks a declared save (ADR-0070 O4). The same cartridge again
/// gets the file from the console that ran it, and goes on saving to it.
#[test]
fn a_restart_takes_over_a_locked_save() {
    let scratch = Scratch::new("desktop-locked-save");
    let mut app = desktop(&scratch.0.join("config"));
    let cartridge = counting_cartridge(&scratch.0);
    for starts in 1..=3 {
        wait_for("the start", || {
            app.open(&cartridge).unwrap();
            // A busy computer can answer too late: the game then runs on, and
            // the player tries again. A save that stays locked leaves no game.
            let refused = app.dialog.take().is_some();
            assert!(app.game.is_some());
            !refused
        });
        let save = game(&mut app).files.save.clone();
        wait_for("the save of this start", || {
            fs::read(&save).is_ok_and(|bytes| bytes[0] == starts)
        });
    }
    // How soon the last console ends is not under test.
    let _ = app.close();
}

/// A state with other saves leaves the file alone until the player keeps them
/// (ADR-0070 T4, T5).
#[test]
fn keep_these_saves_writes_the_saves_of_a_loaded_state() {
    let scratch = Scratch::new("desktop-keep-saves");
    let mut app = desktop(&scratch.0.join("config"));
    let cartridge = counting_cartridge(&scratch.0);
    let slot = SlotNumber::new(1).unwrap();
    let pump = |app: &mut Desktop| {
        let mut events = Vec::new();
        game(app).core.drain(&mut events);
        for event in events {
            app.event(event);
        }
    };
    // What the menu item follows.
    let apart = |app: &Desktop| !app.active_kept_apart().1.is_empty();
    // The last start finds the notice of the one before, which is not its own.
    for starts in 1..=3 {
        wait_for("the start", || {
            app.open(&cartridge).unwrap();
            app.dialog.take().is_none()
        });
        let save = game(&mut app).files.save.clone();
        wait_for("the save of this start", || {
            pump(&mut app);
            fs::read(&save).is_ok_and(|bytes| bytes[0] == starts)
        });
        assert!(!apart(&app));
        if starts == 1 {
            app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
            wait_for("the state", || {
                pump(&mut app);
                game(&mut app).slots[slot.index()].is_some()
            });
            continue;
        }
        app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
        wait_for("the notice", || {
            pump(&mut app);
            apart(&app)
        });
        let kept = fs::read(&save).unwrap()[0];
        assert_eq!(kept, starts, "the file keeps its saves");
    }
    let save = game(&mut app).files.save.clone();

    app.keep_saves().unwrap();
    wait_for("the kept save", || {
        pump(&mut app);
        fs::read(&save).is_ok_and(|bytes| bytes[0] == 1)
    });
    wait_for("the answer", || {
        pump(&mut app);
        !apart(&app)
    });
    let _ = app.close();
}

/// ADR-0070 B4: a save file of a wrong size is named, and the running game goes
/// on. The player can start without it, and it stays until they keep the new
/// saves.
#[test]
fn a_game_starts_without_a_save_that_does_not_fit() {
    let scratch = Scratch::new("desktop-unfit-save");
    let mut app = desktop(&scratch.0.join("config"));
    let before = write(&scratch.0, "before.vb", &[0; 0x400]);
    app.open(&before).unwrap();
    let running = game(&mut app).id;
    let cartridge = counting_cartridge(&scratch.0);
    let source = top_content::Source::file(&cartridge);
    let save = app.stage(source).unwrap().files.save.clone();
    fs::create_dir_all(save.parent().unwrap()).unwrap();
    fs::write(&save, [7; 12]).unwrap();

    app.open(&cartridge).unwrap();
    let dialog = app.dialog.take().expect("the refusal");
    assert!(dialog.lines.concat().contains(save.to_str().unwrap()));
    assert_eq!(game(&mut app).id, running, "the running game goes on");

    app.start_without_save(dialog.without_save.expect("the offer"));
    assert!(app.dialog.is_none());
    let pump = |app: &mut Desktop| {
        let mut events = Vec::new();
        game(app).core.drain(&mut events);
        for event in events {
            app.event(event);
        }
    };
    wait_for("the notice", || {
        pump(&mut app);
        !app.active_kept_apart().1.is_empty()
    });
    assert_eq!(game(&mut app).files.save, save);
    assert_eq!(fs::read(&save).unwrap(), [7; 12]);

    app.keep_saves().unwrap();
    wait_for("the kept save", || {
        pump(&mut app);
        fs::read(&save).is_ok_and(|bytes| bytes.len() == 0x2000)
    });
    let backups = fs::read_dir(save.with_file_name("backups")).unwrap();
    let copies: Vec<_> = backups
        .map(|entry| fs::read(entry.unwrap().path()).unwrap())
        .collect();
    assert_eq!(copies, [[7; 12]]);
    let _ = app.close();
}

/// Hold the running game's core at a command boundary until the
/// returned sender is dropped or sent to, as a busy core would be. The
/// core gives up after a while, so a switch that never lets it go fails
/// its test instead of hanging it.
fn block(app: &mut Desktop) -> mpsc::Sender<()> {
    let (gate, wait) = mpsc::channel::<()>();
    let (entered, held) = mpsc::channel::<()>();
    let _ = game(app).core.runtime.inspect(move |_, _| {
        let _ = entered.send(());
        let _ = wait.recv();
    });
    held.recv()
        .expect("core thread closed before reaching the inspection");
    gate
}

/// Let the core go once the next switch has queued its hold behind what
/// the core has still to do, and let the core answer all of it before the
/// switch looks. The switch then finds the hold's reply at once, with the
/// earlier replies still in the event queue.
fn release_at_hold(app: &mut Desktop, gate: mpsc::Sender<()>) {
    app.after_hold_sent = Some(Box::new(move |runtime| {
        gate.send(()).expect("the core is still held");
        runtime
            .inspect(|_, _| ())
            .unwrap()
            .recv()
            .expect("core thread closed before answering the hold");
    }));
}
/// Astra's case (reference 341): the player's Pause, Resume or frame step is
/// still queued when a switch starts, and the new game cannot start.
/// The running game is left as the player last asked, not as the
/// status showed it before that command reached the core.
#[cfg(unix)]
#[test]
fn a_failed_switch_keeps_the_players_last_command() {
    use std::os::unix::fs::PermissionsExt;
    for (asked, paused_first) in [
        (ShellCommand::TogglePause, false),
        (ShellCommand::TogglePause, true),
        (ShellCommand::AdvanceFrame, true),
    ] {
        let scratch = Scratch::new("desktop-queued");
        let root = scratch.0.join("config");
        let mut app = desktop(&root);
        let first = write(&scratch.0, "first.bin", &counter(b'A'));
        let second = write(&scratch.0, "second.bin", &counter(b'B'));
        app.open(&first).unwrap();
        // Take the launch Resume's reply before `command` drains it unseen.
        pump(&mut app);
        let id = game(&mut app).id;
        if paused_first {
            command(&mut game(&mut app).core, Command::Pause);
        } else {
            wait_for("the game to run", || {
                !game(&mut app).core.runtime.status().paused
            });
        }
        let cut = game(&mut app).core.runtime.status().cut;
        let gate = block(&mut app);
        app.game_command(asked).unwrap();
        let games = root.join("games");
        fs::set_permissions(&games, fs::Permissions::from_mode(0o555)).unwrap();
        let blocked = fs::create_dir(games.join("probe")).is_err();
        release_at_hold(&mut app, gate);
        app.open(&second).unwrap();
        assert!(app.after_hold_sent.is_none(), "{asked:?}: the hold");
        fs::set_permissions(&games, fs::Permissions::from_mode(0o755)).unwrap();
        if !blocked {
            // A superuser makes folders through the mode bits.
            app.close().unwrap();
            return;
        }
        assert!(app.dialog.take().is_some(), "{asked:?}: the failed start");
        assert_eq!(game(&mut app).id, id);
        barrier(&mut app);
        let status = game(&mut app).core.runtime.status();
        match (asked, paused_first) {
            (ShellCommand::TogglePause, false) => {
                assert!(status.paused, "the player's Pause holds");
            }
            (ShellCommand::TogglePause, true) => {
                assert!(!status.paused, "the player's Resume holds");
            }
            _ => wait_for("the frame step to finish", || {
                let status = game(&mut app).core.runtime.status();
                status.paused && status.cut != cut
            }),
        }
        app.close().unwrap();
    }
}
/// Issue 208: two Pause/Resume presses that reach a held core before
/// either is taken restore the starting state. The second press must not
/// read the status the first one has not changed yet.
#[test]
fn two_quick_pause_presses_restore_the_starting_state() {
    for paused_first in [false, true] {
        let scratch = Scratch::new("desktop-double-toggle");
        let mut app = desktop(&scratch.0.join("config"));
        let rom = write(&scratch.0, "game.bin", &counter(b'T'));
        app.open(&rom).unwrap();
        // Take the launch Resume's reply before `command` drains it unseen.
        pump(&mut app);
        if paused_first {
            command(&mut game(&mut app).core, Command::Pause);
        } else {
            wait_for("the game to run", || {
                !game(&mut app).core.runtime.status().paused
            });
        }
        let gate = block(&mut app);
        app.game_command(ShellCommand::TogglePause).unwrap();
        assert_eq!(game(&mut app).paused(), !paused_first, "the first press");
        app.game_command(ShellCommand::TogglePause).unwrap();
        assert_eq!(game(&mut app).paused(), paused_first, "the second press");
        gate.send(()).unwrap();
        pump(&mut app);
        let status = game(&mut app).core.runtime.status();
        assert_eq!(status.paused, paused_first, "paused first: {paused_first}");
        assert_eq!(game(&mut app).pause_intent, None, "both replies taken");
        assert_eq!(game(&mut app).paused(), paused_first);
        app.close().unwrap();
    }
}
/// The new core stays paused until the application thread has installed its
/// game: the session log, opened as part of that, sees the launch Resume.
#[test]
fn the_launch_resume_waits_until_the_game_is_installed() {
    let scratch = Scratch::new("desktop-resume-order");
    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.save_diagnostic_logs = true;
    let rom = write(&scratch.0, "game.bin", &counter(b'R'));
    app.open(&rom).unwrap();
    assert!(!game(&mut app).paused(), "the launch asked it to run");
    let (_, log) = game(&mut app).report_log().expect("a session log");
    let log = fs::read_to_string(log).unwrap();
    assert!(log.contains("Command 1: Resume"), "{log}");
    // The log's header asks the core for its settings: a core that has not
    // been resumed yet answers too.
    assert!(log.contains("  Enabled hacks: "), "{log}");
    assert!(!log.contains("Runtime settings unavailable"), "{log}");
    wait_for("the game to run", || {
        !game(&mut app).core.runtime.status().paused
    });
    app.close().unwrap();
}
/// Screen 2 follows the same order: while the application thread is still
/// reading its slots, the game must not run. The cartridge writes its save as
/// soon as it runs, and slot 1 is a named pipe that keeps the read waiting.
#[cfg(target_os = "linux")]
#[test]
fn a_slow_slot_read_on_screen_two_does_not_see_a_running_core() {
    use std::os::unix::fs::OpenOptionsExt;
    const O_NONBLOCK: i32 = 0o4000;
    let scratch = Scratch::new("desktop-slow-slot-two");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let first = write(&scratch.0, "first.bin", &counter(b'A'));
    let second_rom = counter(b'B');
    let second = top_content::Source::file(write(&scratch.0, "second.bin", &second_rom));
    app.open(&first).unwrap();

    let slot = app.stage(&second).ok().unwrap().files.slots[0].clone();
    fs::create_dir_all(slot.parent().unwrap()).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(&slot)
        .status()
        .unwrap();
    assert!(made.success());
    let save = save_of(&root, &second_rom);
    let (pipe, written) = (slot.clone(), save.clone());
    let slow_read = thread::spawn(move || {
        // Opens once the application thread is in the read of slot 1.
        let end = fs::OpenOptions::new().write(true).open(&pipe).unwrap();
        // Nobody else may wait on this pipe.
        fs::remove_file(&pipe).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !written.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        drop(end);
        written.exists()
    });
    app.open_compare(&second);
    // Release the writer if the read it waits for never came.
    let _ = fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK)
        .open(&slot);
    assert!(!slow_read.join().unwrap(), "the game ran during the slot read");
    assert!(app.compare.is_some(), "screen 2 started");
    wait_for("the game on screen 2 to run", || save.exists());
    app.leave_compare().unwrap();
    app.close().unwrap();
}
/// A core that goes away before it can be resumed is a failed launch, with
/// its dialog, not a game that never moves.
#[test]
fn a_core_that_cannot_be_resumed_is_a_failed_launch() {
    let scratch = Scratch::new("desktop-resume-failed");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "game.bin", &counter(b'F'));
    app.open(&rom).unwrap();
    let _ = game(&mut app)
        .core
        .runtime
        .inspect(|_, _| panic!("synthetic core fault"));
    wait_for("the core thread to stop", || {
        game(&mut app).core.runtime.inspect(|_, _| ()).is_err()
    });
    assert!(!app.start_installed());
    assert!(app.game.is_none());
    let dialog = app.dialog.take().expect("the failed launch is shown");
    assert_eq!(dialog.title, "“game” did not start");
}
/// Two games: the first plays, the session of the second is being built.
fn starting_second(scratch: &Scratch) -> (Desktop, GameId) {
    let mut app = desktop(&scratch.0.join("config"));
    let first = write(&scratch.0, "first.bin", &counter(b'A'));
    let second = write(&scratch.0, "second.bin", &counter(b'B'));
    app.open(&first).unwrap();
    let id = game(&mut app).id;
    app.start_in_place = false;
    app.open(&second).unwrap();
    assert!(app.starting.is_some(), "the launch waits for the session");
    (app, id)
}

/// Replace the session being built by one the test controls.
fn no_answer(app: &mut Desktop) -> mpsc::Sender<starting::Built> {
    let (answer, built) = mpsc::channel();
    app.starting.as_mut().unwrap().built = built;
    answer
}

/// A session that is never built neither blocks the window nor holds up
/// closing.
#[test]
fn a_start_without_an_answer_can_be_polled_and_closed() {
    let scratch = Scratch::new("desktop-start-hangs");
    let (mut app, id) = starting_second(&scratch);
    let _answer = no_answer(&mut app);
    assert!(!app.poll_start());
    assert_eq!(app.launch_pending().unwrap().title, "second");
    assert_eq!(game(&mut app).id, id, "the first game is still installed");
    app.close().unwrap();
    assert!(app.starting.is_none());
    assert!(app.launch_pending().is_none());
    assert!(app.game.is_none());
}

/// A setting that preparation read changes: the prepared game is stale.
#[test]
fn a_start_is_refused_when_its_settings_changed() {
    let scratch = Scratch::new("desktop-start-settings");
    let (mut app, id) = starting_second(&scratch);
    app.config
        .settings
        .options
        .insert("some_option".into(), "other".into());
    wait_for("the session", || app.poll_start());
    assert!(app.starting.is_none());
    assert!(app.dialog.is_some());
    assert_eq!(game(&mut app).id, id);
    assert!(!game(&mut app).paused());
    app.close().unwrap();
}

#[test]
fn an_answered_start_replaces_the_held_game() {
    let scratch = Scratch::new("desktop-start-answers");
    let (mut app, id) = starting_second(&scratch);
    wait_for("the session's answer", || app.poll_start());
    assert!(app.starting.is_none());
    assert_ne!(game(&mut app).id, id);
    assert!(app.dialog.is_none());
    app.close().unwrap();
}

/// The helper stops without a session: a failed launch, and the held game goes
/// on.
#[test]
fn a_start_whose_core_stops_is_refused_and_the_held_game_goes_on() {
    let scratch = Scratch::new("desktop-start-stops");
    let (mut app, id) = starting_second(&scratch);
    drop(no_answer(&mut app));
    assert!(app.poll_start());
    assert!(app.starting.is_none());
    assert!(app.dialog.is_some());
    assert_eq!(game(&mut app).id, id);
    assert!(!game(&mut app).paused());
    app.close().unwrap();
}

/// Another launch replaces a start. If it is refused, the held game goes on.
#[test]
fn a_new_launch_abandons_a_start() {
    let scratch = Scratch::new("desktop-start-replaced");
    let (mut app, id) = starting_second(&scratch);
    let _answer = no_answer(&mut app);
    app.open(&scratch.0.join("missing.bin")).unwrap();
    assert!(app.starting.is_none());
    assert_eq!(game(&mut app).id, id);
    assert!(!game(&mut app).paused());
    app.close().unwrap();
}

/// The player resumes the held game meanwhile. Its save may have changed, so
/// the new session is built again.
#[test]
fn a_start_is_rebuilt_when_the_held_game_ran_on() {
    let scratch = Scratch::new("desktop-start-stale");
    let (mut app, id) = starting_second(&scratch);
    game(&mut app).send_pause(Command::Resume, false).unwrap();
    let launched = app.launch_id;
    wait_for("the first session", || app.poll_start());
    assert!(app.starting.is_some(), "built again");
    assert_eq!(app.launch_id, launched);
    wait_for("the second session", || app.poll_start());
    assert!(app.starting.is_none());
    assert_ne!(game(&mut app).id, id);
    assert_eq!(app.launch_id, launched + 1);
    app.close().unwrap();
}
/// The game for screen 2 is built while screen 1's plays on, and closing
/// screen 1's game gives it up.
#[test]
fn a_start_on_screen_two_leaves_screen_one_playing() {
    let scratch = Scratch::new("desktop-start-two");
    let mut app = desktop(&scratch.0.join("config"));
    let first = write(&scratch.0, "first.bin", &counter(b'A'));
    let second = top_content::Source::file(write(&scratch.0, "second.bin", &counter(b'B')));
    app.open(&first).unwrap();
    app.start_in_place = false;
    app.open_compare(&second);
    assert!(app.compare.is_none());
    assert_eq!(app.launch_pending().unwrap().title, "second");
    assert!(!game(&mut app).paused());
    wait_for("screen 2's session", || app.poll_screen_two());
    assert!(app.compare.is_some());
    app.leave_compare().unwrap();

    app.open_compare(&second);
    let (_answer, built) = mpsc::channel();
    app.starting_two.as_mut().unwrap().built = built;
    assert!(!app.poll_screen_two());
    app.close().unwrap();
    assert!(app.starting_two.is_none());
    assert!(app.game.is_none());
}
/// Closing a game whose core hangs gives the window back. The core may still
/// write its save, so the same game does not start again until it has ended.
#[test]
fn a_hung_game_can_be_closed_and_keeps_its_save_to_itself() {
    let scratch = Scratch::new("desktop-close-hangs");
    let mut app = desktop(&scratch.0.join("config"));
    app.patience = Some(super::leaving::PATIENCE);
    let first = write(&scratch.0, "first.bin", &counter(b'A'));
    let second = write(&scratch.0, "second.bin", &counter(b'B'));
    app.open(&first).unwrap();
    let (release, blocked) = mpsc::channel::<()>();
    let (entered, hung) = mpsc::channel();
    let _ = game(&mut app).core.runtime.inspect(move |_, _| {
        entered.send(()).unwrap();
        blocked.recv().is_ok()
    });
    hung.recv().expect("core thread closed before blocking");

    assert_eq!(app.close().unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert!(app.game.is_none());
    app.open(&first).unwrap();
    assert!(app.game.is_none(), "its save is not free");
    assert!(app.dialog.take().is_some());
    app.open(&second).unwrap();
    assert!(app.game.is_some(), "another game starts");

    release.send(()).expect("closing did not wait for the core");
    wait_for("the core to end", || app.left.iter().all(super::leaving::Left::finished));
    app.open(&first).unwrap();
    assert!(app.dialog.is_none());
    assert!(app.game.is_some());
    app.close().unwrap();
}
fn describe_short(key: &str) -> String {
    let settings = {
        let mut settings = top_session::MdSettings::default();
        assert!(settings.set_cartridge_board(key));
        settings
    };
    let rom = synthetic_cartridge();
    top_session::short_board(&settings.board_in_use(&rom, Format::Auto).unwrap())
}

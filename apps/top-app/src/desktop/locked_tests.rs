/// Pump both screens as the event loop does.
fn pump_compare(app: &mut Desktop) {
    app.refresh_game();
    app.refresh_compare();
}

/// Two different games, one on each screen, that have both run a field.
fn compared(scratch: &Scratch) -> Desktop {
    let mut app = desktop(&scratch.0.join("config"));
    let first = write(&scratch.0, "first.bin", &counter(b'A'));
    let second = write(&scratch.0, "second.bin", &counter(b'B'));
    app.open(&first).unwrap();
    app.open_compare(&top_content::Source::file(&second));
    assert!(app.dialog.is_none());
    wait_for("a picture on both screens", || {
        pump_compare(&mut app);
        game(&mut app).core.runtime.status().slot_ready
            && app.compare.as_ref().unwrap().running().core.runtime.status().slot_ready
    });
    app
}

/// One field of an NTSC Mega Drive, in thirds of its master clock.
const FIELD_TICKS: u64 = 3 * 3420 * 262;

fn locked_command(app: &mut Desktop, command: top_ui::shell::CompareCommand) {
    app.bench_command(command, SlotNumber::default()).unwrap();
}

/// Locking and unlocking restarts both games where they were. The counter
/// cartridge adds one to its save at each power-on, so a game that began again
/// from its save alone would show a second count.
#[test]
fn locked_time_keeps_both_games_where_they_were() {
    use top_ui::shell::CompareCommand as C;
    let scratch = Scratch::new("locked-time");
    let mut app = compared(&scratch);
    let id = game(&mut app).id;
    let before = game(&mut app).core.runtime.status().cut;

    locked_command(&mut app, C::LockTime(true));
    assert!(app.dialog.is_none());
    let model = app.compare_model().unwrap();
    assert!(model.locked.is_some());
    assert_ne!(game(&mut app).id, id, "the game runs on another thread");
    wait_for("both games to go on", || {
        pump_compare(&mut app);
        let model = app.compare_model().unwrap();
        model.sides.iter().all(|side| side.clock.unwrap() > Duration::from_millis(100))
    });
    assert!(game(&mut app).core.runtime.status().cut.edge > before.edge);

    locked_command(&mut app, C::LockTime(false));
    assert!(app.dialog.is_none());
    assert!(app.compare_model().unwrap().locked.is_none());
    app.leave_compare().unwrap();
    app.close().unwrap();
    for title in *b"AB" {
        let save = save_of(&scratch.0.join("config"), &counter(title));
        assert_eq!(fs::read(save).unwrap()[0], 1, "one power-on by its own count");
    }
}

/// Holding, advancing, pausing and the slots act on the shared timeline, and
/// leaving gives screen 1 back alone.
#[test]
fn locked_time_controls_reach_both_games() {
    use top_ui::shell::CompareCommand as C;
    use top_ui::shell::Screen;
    let scratch = Scratch::new("locked-controls");
    let mut app = compared(&scratch);
    locked_command(&mut app, C::LockTime(true));
    let locked = |app: &Desktop| app.compare_model().unwrap().locked.unwrap();
    // The bench starts paused, with both games at their power-on.
    wait_for("both games to go on", || {
        pump_compare(&mut app);
        let model = app.compare_model().unwrap();
        !model.locked.unwrap().paused
            && model.sides.iter().all(|side| side.clock.unwrap() > Duration::from_millis(100))
    });

    locked_command(&mut app, C::TogglePauseBoth);
    wait_for("the pause", || {
        pump_compare(&mut app);
        locked(&app).paused
    });
    locked_command(&mut app, C::Wait(Screen::Two, true));
    wait_for("screen 2 to wait", || {
        pump_compare(&mut app);
        app.compare_model().unwrap().sides[1].waiting
    });
    let cuts = |app: &mut Desktop| {
        let one = game(app).core.runtime.status().cut;
        (one, app.compare.as_ref().unwrap().running().core.runtime.status().cut)
    };
    let (one, two) = cuts(&mut app);
    locked_command(&mut app, C::AdvanceOnly(Screen::One));
    wait_for("one field of screen 1", || {
        pump_compare(&mut app);
        cuts(&mut app).0 != one
    });
    let ran = |cut: top_host_api::Time, from: top_host_api::Time| cut.edge - from.edge;
    assert_eq!(ran(cuts(&mut app).0, one), FIELD_TICKS, "exactly one field");
    assert_eq!(cuts(&mut app).1, two, "screen 2 stood still");
    // Advance frame goes on with whoever does not wait.
    let (one, two) = cuts(&mut app);
    locked_command(&mut app, C::Wait(Screen::One, true));
    wait_for("the screens to change places", || {
        pump_compare(&mut app);
        let sides = app.compare_model().unwrap().sides;
        sides[0].waiting && !sides[1].waiting
    });
    app.bench_shell_command(ShellCommand::AdvanceFrame).unwrap();
    wait_for("one field of screen 2", || {
        pump_compare(&mut app);
        cuts(&mut app).1 != two
    });
    assert_eq!(ran(cuts(&mut app).1, two), FIELD_TICKS, "exactly one field");
    assert_eq!(cuts(&mut app).0, one, "screen 1 stood still");
    locked_command(&mut app, C::SaveBoth);
    wait_for("the slot of both games", || {
        pump_compare(&mut app);
        locked(&app).slot_saved
    });
    locked_command(&mut app, C::Balance(-100));
    wait_for("the slider", || {
        pump_compare(&mut app);
        locked(&app).balance == -100
    });

    app.close_screen_two().unwrap();
    assert!(app.compare.is_none());
    assert!(app.dialog.is_none());
    assert!(app.game.is_some());
    app.close().unwrap();
}

/// What the player asks as soon as time is locked reaches the games where they
/// were, or nothing. It never reaches them as they were powered on.
#[test]
fn the_first_commands_after_the_lock_do_not_reach_the_power_on() {
    use top_ui::shell::CompareCommand as C;
    use top_ui::shell::Screen;
    let scratch = Scratch::new("locked-first-commands");
    let mut app = compared(&scratch);
    let cuts = |app: &mut Desktop| {
        let one = game(app).core.runtime.status().cut;
        (one, app.compare.as_ref().unwrap().running().core.runtime.status().cut)
    };
    let pause = top_runtime::Command::UserPause;
    game(&mut app).send_pause(pause, true).unwrap();
    let pause = top_runtime::Command::UserPause;
    app.compare.as_mut().unwrap().running_mut().send_pause(pause, true).unwrap();
    wait_for("both games to pause", || {
        pump_compare(&mut app);
        app.compare_model().unwrap().sides.iter().all(|side| side.paused)
    });
    let kept = cuts(&mut app);
    let (first, later) = (SlotNumber::new(2).unwrap(), SlotNumber::new(3).unwrap());

    // Keep the bench busy with screen 2, so that neither load is answered.
    let (go, stay) = std::sync::mpsc::channel::<()>();
    app.before_rejoin_loads = Some(Box::new(move |runtime| {
        let (stopped, busy) = std::sync::mpsc::channel();
        drop(runtime.inspect(move |_, _| {
            stopped.send(()).unwrap();
            let _ = stay.recv();
        }));
        busy.recv().unwrap();
    }));
    locked_command(&mut app, C::LockTime(true));
    wait_for("the bench", || {
        pump_compare(&mut app);
        app.bench().is_some()
    });
    let held = super::playback::Holds {
        rewind: true,
        fast_forward: false,
    };
    app.bench_command(C::SaveBoth, first).unwrap();
    app.compare_holds(held, None).unwrap();
    app.compare.as_mut().unwrap().active = Screen::Two;
    app.apply_compare_focus();
    pump_compare(&mut app);
    let bench = app.bench().unwrap();
    assert!(bench.state().rejoining && bench.route_waits);
    assert!(!bench.playback.shell.rewind);
    go.send(()).unwrap();
    wait_for("the loads", || {
        pump_compare(&mut app);
        !app.compare_model().unwrap().locked.unwrap().rejoining && cuts(&mut app) == kept
    });
    pump_compare(&mut app);
    assert!(!app.bench().unwrap().route_waits);
    // The key is still down.
    app.compare_holds(held, None).unwrap();
    wait_for("the held Rewind", || {
        pump_compare(&mut app);
        app.bench().unwrap().state().rewinding
    });
    app.compare_holds(super::playback::Holds::default(), None).unwrap();
    wait_for("the end of Rewind", || {
        pump_compare(&mut app);
        !app.bench().unwrap().state().rewinding
    });
    assert_eq!(cuts(&mut app), kept);
    app.bench_command(C::SaveBoth, later).unwrap();
    wait_for("the later save", || {
        pump_compare(&mut app);
        app.bench().unwrap().slots()[later.index()].is_some()
    });
    let field = |app: &mut Desktop| {
        let (one, two) = cuts(app);
        locked_command(app, C::AdvanceOnly(Screen::One));
        wait_for("a field of screen 1", || {
            pump_compare(app);
            cuts(app).0 != one
        });
        assert_eq!(cuts(app).1, two);
        assert_eq!(cuts(app).0.edge - one.edge, FIELD_TICKS);
    };
    // The bench answers in order, so the first save would be there by now.
    assert!(app.bench().unwrap().slots()[first.index()].is_none());
    field(&mut app);
    let moved = cuts(&mut app);
    app.bench_command(C::LoadBoth, later).unwrap();
    wait_for("the slot", || {
        pump_compare(&mut app);
        cuts(&mut app) != moved
    });
    assert_eq!(cuts(&mut app), kept);
    app.leave_compare().unwrap();
    app.close().unwrap();
}

/// Another game for screen 1 waits until the bench has ended, and screen 2
/// plays on beside it.
#[test]
fn a_launch_while_locked_waits_for_both_games_to_go_on() {
    use top_ui::shell::CompareCommand as C;
    let scratch = Scratch::new("locked-launch-waits");
    let mut app = compared(&scratch);
    locked_command(&mut app, C::LockTime(true));
    assert!(app.bench().is_some());
    let third = write(&scratch.0, "third.bin", &counter(b'C'));
    app.start_in_place = false;
    app.open(&third).unwrap();
    assert!(app.queued.is_some());
    assert_eq!(app.launch_pending().unwrap().title, "third");
    wait_for("the third game", || {
        app.poll_start();
        app.poll_screen_two();
        app.poll_queued();
        app.queued.is_none() && app.starting.is_none() && app.starting_two.is_none()
    });
    assert_eq!(game(&mut app).title, "third");
    assert_eq!(app.compare.as_ref().unwrap().running().title, "second");
    assert!(app.bench().is_none());
    app.leave_compare().unwrap();
    app.close().unwrap();
}

/// What the status bar of each screen says, in one pass of the window.
fn status_bars(app: &mut Desktop) -> [Vec<String>; 2] {
    use top_ui::accesskit::Role;
    const WIDTH: u32 = 1800;
    let input = top_ui::UiInput {
        time: app.clock.now().as_secs_f64(),
        size: [WIDTH, 800],
        scale: 1.,
        focused: true,
    };
    let (mut frame, _, _) = app.layout(input, false, Vec::new());
    frame.textures.clear();
    let tree = frame.accessibility.expect("a tree");
    let mut bars = [Vec::new(), Vec::new()];
    for (_, node) in &tree.nodes {
        let (Some(bounds), Some(text)) = (node.bounds(), node.value().or(node.label())) else {
            continue;
        };
        if node.role() == Role::Label && bounds.y0 > 700. {
            bars[usize::from(bounds.x0 > f64::from(WIDTH / 2))].push(text.to_owned());
        }
    }
    bars
}

/// Each machine answers for its own bar, on its own and on a shared timeline.
#[test]
fn the_status_bar_of_each_screen_reads_its_own_game() {
    use top_ui::shell::CompareCommand as C;
    use top_ui::shell::Screen;
    let scratch = Scratch::new("status-bars");
    let mut app = compared(&scratch);
    app.audience = top_ui::shell::Audience::Developer;
    let says = |bar: &[String], text: &str| bar.iter().any(|chip| chip.starts_with(text));

    let pause = top_runtime::Command::UserPause;
    app.compare.as_mut().unwrap().running_mut().send_pause(pause, true).unwrap();
    wait_for("screen 2 to pause", || {
        pump_compare(&mut app);
        app.compare_model().unwrap().sides[1].paused
    });
    status_bars(&mut app);
    let [one, two] = status_bars(&mut app);
    assert!(!says(&one, "Paused") && says(&one, "Speed"), "{one:?}");
    assert!(says(&two, "Paused") && !says(&two, "Speed"), "{two:?}");
    for bar in [&one, &two] {
        for chip in ["Video", "Audio", "Slot 1", "Board"] {
            assert!(says(bar, chip), "{chip}: {bar:?}");
        }
    }

    locked_command(&mut app, C::LockTime(true));
    locked_command(&mut app, C::Wait(Screen::Two, true));
    wait_for("screen 2 to wait and screen 1 to run", || {
        pump_compare(&mut app);
        let model = app.compare_model().unwrap();
        let locked = model.locked.unwrap();
        if !locked.rejoining && !model.sides[1].waiting {
            locked_command(&mut app, C::Wait(Screen::Two, true));
        }
        if !locked.rejoining && locked.paused {
            locked_command(&mut app, C::TogglePauseBoth);
        }
        model.sides[1].waiting && !locked.paused && locked.can_rewind
    });
    status_bars(&mut app);
    let [one, two] = status_bars(&mut app);
    assert!(!says(&one, "Waiting"), "{one:?}");
    assert!(says(&two, "Waiting") && !says(&two, "Speed"), "{two:?}");
    // The history of a shared timeline is one: both can go back as far.
    assert!(says(&one, "Rewind ") && says(&two, "Rewind "), "{one:?} {two:?}");

    let held = super::playback::Holds {
        rewind: true,
        fast_forward: false,
    };
    app.compare_holds(held, None).unwrap();
    wait_for("both screens to rewind", || {
        pump_compare(&mut app);
        app.compare_model().unwrap().sides.iter().all(|side| side.rewinding)
    });
    let [one, two] = status_bars(&mut app);
    assert!(says(&one, "Rewinding ") && says(&two, "Rewinding "), "{one:?} {two:?}");
    app.compare_holds(super::playback::Holds::default(), None).unwrap();

    app.close_screen_two().unwrap();
    app.close().unwrap();
}

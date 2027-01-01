// SPDX-License-Identifier: MPL-2.0
//! Exercise declared choices and inject additional profiles for host-only tests.
use super::*;
use top_host_api::{
    ExecutionProfile::{Exact, Fast, Play},
    ExecutionReport,
};
use top_ui::{
    game_list::System::{MegaDrive, S32x},
    settings::{ExecutionEdit, ProfileAction},
};

fn eligible(app: &Desktop) -> bool {
    app.watch_with_choices(true, true, &[Exact, Play, Fast])
        .is_some()
}

#[test]
fn heavy_systems_offer_accurate_and_fastest_in_both_settings_scopes() {
    use top_ui::game_list::System::{Jaguar, JaguarCd, Tdo, X32Cd};

    let scratch = Scratch::new("execution-settings");
    let mut app = desktop(&scratch.0.join("config"));
    for (system, note) in [
        (S32x, "execution-fast-note-s32x"),
        (X32Cd, "execution-fast-note-x32cd"),
        (Tdo, "execution-fast-note-tdo"),
        (Jaguar, "execution-fast-note-jag"),
        (JaguarCd, "execution-fast-note-jag"),
    ] {
        for game in [None, Some("g")] {
            let page = app.profile_page(system, game).unwrap();
            assert_eq!(page.choices, [Exact, Fast]);
            assert_eq!(page.fast_note, Some(app.bridge.locale().t(note)));
            assert_eq!(page.selected, Exact);
            assert_eq!(page.inherited, game.is_some());
        }
        let edit = |game: Option<&str>, choice| ExecutionEdit::Choose {
            system,
            game: game.map(str::to_owned),
            choice: Some(choice),
            restart: false,
        };
        assert!(app.edit_profile(edit(None, Play)).is_err());
        app.edit_profile(edit(None, Fast)).unwrap();
        let inherited = app.profile_page(system, Some("g")).unwrap();
        assert!(inherited.inherited);
        assert_eq!(inherited.selected, Fast);
        app.edit_profile(edit(Some("g"), Exact)).unwrap();
        let page = app.profile_page(system, Some("g")).unwrap();
        assert!(!page.inherited);
        assert_eq!(page.selected, Exact);
        assert_eq!(app.profile_page(system, None).unwrap().selected, Fast);
    }
}

#[test]
fn only_arcade_boards_with_proved_paths_show_a_choice() {
    use top_ui::game_list::System::Arcade;

    let scratch = Scratch::new("execution-arcade");
    let mut app = desktop(&scratch.0.join("config"));
    let key = top_runtime::content_key::image(b"sfiii3n");
    let other = top_runtime::content_key::image(b"frogger");
    assert!(app.profile_page(Arcade, None).is_none());
    assert!(app.profile_page(Arcade, Some(&other)).is_none());
    let page = app.profile_page(Arcade, Some(&key)).unwrap();
    assert_eq!(page.choices, [Exact, Play]);
    assert_eq!(page.selected, Exact);
    assert_eq!(page.fast_note, None);
    // Arcade sets have no achievements, so the preference claims nothing.
    app.config.settings.retroachievements.enabled = true;
    app.config.settings.retroachievements.hardcore = true;
    let edit = |game: &str| ExecutionEdit::Choose {
        system: Arcade,
        game: Some(game.to_owned()),
        choice: Some(Play),
        restart: false,
    };
    app.edit_profile(edit(&key)).unwrap();
    assert!(app.edit_profile(edit(&other)).is_err());
    let settings = &app.config.settings;
    assert_eq!(settings.launch_profile(Arcade, &key), Play);
    assert_eq!(settings.launch_profile(Arcade, &other), Exact);
}

#[test]
fn strict_video_keeps_a_conflicting_preference_visible_until_repaired() {
    use top_ui::game_list::System::X32Cd;

    let scratch = Scratch::new("execution-strict-recovery");
    let mut app = desktop(&scratch.0.join("config"));
    for system in [S32x, X32Cd] {
        for game in [None, Some("g")] {
            let edit = |choice| ExecutionEdit::Choose {
                system,
                game: game.map(str::to_owned),
                choice: Some(choice),
                restart: false,
            };
            app.config.settings.options.remove("md_strict_video");
            app.edit_profile(edit(Fast)).unwrap();
            app.config
                .settings
                .options
                .insert("md_strict_video".into(), "on".into());
            let page = app.profile_page(system, game).unwrap();
            assert_eq!(page.selected, Fast);
            assert!(page.choices.contains(&Exact));
            assert!(app.edit_profile(edit(Fast)).is_err());
            app.edit_profile(edit(Exact)).unwrap();
            assert!(app.profile_page(system, game).is_none());
            assert_eq!(app.config.settings.launch_profile(system, "g"), Exact);
        }
    }
}

#[test]
fn hardcore_preference_only_locks_boards_with_achievements() {
    use top_ui::game_list::System::{Jaguar, JaguarCd, Tdo, X32Cd};

    let scratch = Scratch::new("execution-ra");
    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.retroachievements.enabled = true;
    app.config.settings.retroachievements.hardcore = true;
    assert!(!app.profile_locked());
    for system in [S32x, X32Cd, Tdo, Jaguar, JaguarCd] {
        let edit = ExecutionEdit::Choose {
            system,
            game: None,
            choice: Some(Fast),
            restart: false,
        };
        let result = app.edit_profile(edit);
        let blocked = matches!(system, S32x | X32Cd);
        assert_eq!(result.is_err(), blocked, "{system:?}: {result:?}");
        assert_eq!(
            app.config.settings.launch_profile(system, "g"),
            if blocked { Exact } else { Fast }
        );
    }
}

#[test]
fn incoming_launch_checks_do_not_inherit_the_outgoing_games_locks() {
    let scratch = Scratch::new("execution-incoming");
    crate::launch::mars_fixture::install(&scratch.0);
    let rom = scratch.0.join("fixture.32x");
    fs::rename(scratch.0.join("fixture.md"), &rom).unwrap();
    let mut app = desktop(&scratch.0);
    let first = write(&scratch.0, "first.bin", &counter(b'A'));
    app.open(&first).unwrap();
    barrier(&mut app);
    assert!(
        app.config
            .settings
            .set_launch_profile(S32x, None, Fast, Some(Fast))
    );
    let source = top_content::Source::file(&rom);
    let staged = app.stage(&source).unwrap();
    assert_eq!(staged.staged_profile(), Some(Fast));
    app.show_debugger = true;
    assert!(app.profile_locked());
    assert!(app.profile_conflict(&staged).is_none());
    app.show_debugger = false;
    app.config.settings.retroachievements.enabled = true;
    app.config.settings.retroachievements.hardcore = true;
    let refusal = app.profile_conflict(&staged).unwrap();
    let locale = top_i18n::LocaleSnapshot::for_tag("es");
    assert_eq!(
        refusal.problem.message_in(&locale),
        locale.t("execution-claim-requires-exact")
    );
    app.config.settings.retroachievements.enabled = false;
    for _ in 0..2 {
        app.open_compare(&source);
        assert!(app.dialog.is_none());
        assert!(app.compare.as_ref().unwrap().running().lighter_execution());
    }
    app.close().unwrap();
}

#[test]
fn cartridge_switch_uses_a_cold_boot_and_deferral_leaves_the_running_slots_alone() {
    use top_ui::game_list::SidebarData;

    let scratch = Scratch::new("execution-32x-restart");
    crate::launch::mars_fixture::install(&scratch.0);
    let rom = scratch.0.join("fixture.32x");
    fs::rename(scratch.0.join("fixture.md"), &rom).unwrap();
    let mut app = desktop(&scratch.0);
    app.open(&rom).unwrap();
    barrier(&mut app);
    let key = game(&mut app).key.clone();
    let serial = game(&mut app).files.clone();
    let initial = app.launch_id;
    let watch = app.profile_watch(true, true).unwrap();
    assert_eq!(watch.current, ExecutionReport::EXACT);
    assert_eq!(watch.next, Fast);
    let edit = |choice, restart| ExecutionEdit::Choose {
        system: S32x,
        game: Some(key.clone()),
        choice: Some(choice),
        restart,
    };
    app.start_in_place = false;
    app.edit_profile(edit(Fast, true)).unwrap();
    app.wait_for_start();
    assert!(app.dialog.is_none());
    assert_ne!(app.launch_id, initial);
    let fast = game(&mut app).files.clone();
    assert_eq!(fast.save, serial.save);
    assert_ne!(fast.slots, serial.slots);
    let report = game(&mut app).core.execution.clone().unwrap();
    assert_eq!(report.selected, Fast);
    assert_eq!(report.identity.tag(), "32x-play");
    assert!(app.profile_watch(true, true).is_none());
    assert_eq!(app.config.settings.launch_profile(S32x, &key), Fast);
    let launched = app.launch_id;
    app.edit_profile(edit(Exact, false)).unwrap();
    assert_eq!(app.launch_id, launched);
    assert_eq!(game(&mut app).files.slots, fast.slots);
    let library_id = top_ui::game_list::GameId(1);
    assert_ne!(game(&mut app).id, library_id);
    let shown = app.running_save_files(SidebarData::Saves, &key).unwrap();
    assert_eq!(shown.slots, fast.slots);
    assert!(
        app.running_save_files(SidebarData::Saves, "other")
            .is_none()
    );
    assert_eq!(app.config.settings.launch_profile(S32x, &key), Exact);
    app.edit_profile(edit(Exact, true)).unwrap();
    app.wait_for_start();
    assert_ne!(app.launch_id, launched);
    assert_eq!(game(&mut app).files.slots, serial.slots);
    assert_eq!(game(&mut app).core.execution, Some(ExecutionReport::EXACT));
    app.close().unwrap();
}

#[test]
fn an_exact_32x_plays_its_movie_whatever_the_player_uses_now_and_fast_has_none() {
    use top_runtime::movie::{MovieCommand, MovieEvent, Outcome};

    let scratch = Scratch::new("execution-32x-movie");
    crate::launch::mars_fixture::install(&scratch.0);
    let rom = scratch.0.join("fixture.32x");
    fs::rename(scratch.0.join("fixture.md"), &rom).unwrap();
    let mut app = desktop(&scratch.0);
    app.open(&rom).unwrap();
    barrier(&mut app);
    assert!(movies::can_record(game(&mut app)));
    let core = &mut game(&mut app).core;
    // Ends on a whole field, where a recording can start.
    command(core, Command::UserPause);
    let system = "test".into();
    let record = MovieCommand::RecordFromHere { system };
    command(core, Command::Movie(record));
    for _ in 0..2 {
        command(core, Command::RunField);
    }
    let stop = Command::Movie(MovieCommand::Stop);
    let top_runtime::Reply::Movie(movie) = command(core, stop) else {
        panic!("no movie");
    };

    let options = &mut app.config.settings.options;
    options.insert(top_session::MD_REGION_KEY.into(), "europe".into());
    let mut staged = app.restage(app.game.as_ref().unwrap()).unwrap();
    staged
        .set_movie((*movie).clone(), &app.config.settings, &app.folders)
        .unwrap();
    assert!(staged.movie().is_some());
    let options = top_runtime::RuntimeOptions::default();
    let mut replay = staged
        .spawn_with_media(app.clock.clone(), options, None)
        .unwrap();
    let play = MovieCommand::Play {
        movie: movie.clone(),
        unchecked: false,
    };
    command(&mut replay, Command::Movie(play));
    replay.send(Command::Resume).unwrap();
    let ended = loop {
        if let Event::Movie(event) = replay.runtime.events().recv().unwrap() {
            break event;
        }
    };
    assert_eq!(ended, MovieEvent::Ended(Outcome::Reproduced));

    // The Fast board is for local play only.
    let settings = &mut app.config.settings;
    assert!(settings.set_launch_profile(S32x, None, Fast, Some(Fast)));
    let mut staged = app.stage(top_content::Source::file(&rom)).unwrap();
    let refused = staged.set_movie(*movie, &app.config.settings, &app.folders);
    assert!(refused.is_err());
    app.open(&rom).unwrap();
    assert!(game(&mut app).lighter_execution());
    assert!(!movies::can_record(game(&mut app)));
    app.close().unwrap();
}

#[test]
fn stale_profile_edits_cannot_restart_or_defer_under_a_debugger_movie_or_link() {
    let scratch = Scratch::new("execution-locked");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "title.bin", &counter(b'Q'));
    app.open(&rom).unwrap();
    barrier(&mut app);
    let key = game(&mut app).key.clone();
    let id = game(&mut app).id;
    let refused = |app: &mut Desktop| {
        for restart in [false, true] {
            let edit = ExecutionEdit::Choose {
                system: MegaDrive,
                game: Some(key.clone()),
                choice: Some(Exact),
                restart,
            };
            assert!(app.edit_profile(edit).is_err());
            assert_eq!(game(app).id, id);
            assert!(!app.config.settings.has_game_profile(MegaDrive, &key));
        }
    };
    app.show_debugger = true;
    refused(&mut app);
    app.show_debugger = false;
    game(&mut app).linked = true;
    refused(&mut app);
    game(&mut app).linked = false;
    for pending in [
        Pending::Debug(debugger::Command::Pause),
        Pending::EnableIntegrity,
        Pending::Movie,
        Pending::MovieAtClose,
    ] {
        game(&mut app).pending.insert(u64::MAX, pending);
        refused(&mut app);
        game(&mut app).pending.remove(&u64::MAX);
    }
    assert!(!app.profile_locked());
    app.close().unwrap();
}

#[test]
fn interactive_watch_excludes_missing_choices_focus_visibility_debugger_locks_and_holds() {
    let scratch = Scratch::new("execution-watch");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "title.bin", &counter(b'Q'));
    assert!(!eligible(&app));
    app.open(&rom).unwrap();
    barrier(&mut app);
    assert!(eligible(&app));
    assert!(app.watch_with_choices(true, true, &[Exact]).is_none());
    assert_eq!(
        app.watch_with_choices(true, true, &[Exact, Fast])
            .unwrap()
            .next,
        Fast
    );
    assert!(
        app.watch_with_choices(false, true, &[Exact, Play])
            .is_none()
    );
    assert!(
        app.watch_with_choices(true, false, &[Exact, Play])
            .is_none()
    );
    app.show_debugger = true;
    assert!(!eligible(&app));
    app.show_debugger = false;
    app.config.settings.retroachievements.enabled = true;
    assert!(!eligible(&app));
    app.config.settings.retroachievements.hardcore = false;
    assert!(eligible(&app));
    app.config.settings.retroachievements.enabled = false;
    app.config.settings.retroachievements.hardcore = true;
    game(&mut app).linked = true;
    assert!(!eligible(&app));
    game(&mut app).linked = false;
    for pending in [
        Pending::EnableIntegrity,
        Pending::Movie,
        Pending::MovieAtClose,
        Pending::Debug(debugger::Command::Pause),
    ] {
        game(&mut app).pending.insert(u64::MAX, pending);
        assert!(!eligible(&app));
        game(&mut app).pending.remove(&u64::MAX);
    }
    game(&mut app).playback.shell.fast_forward = true;
    assert!(!eligible(&app));
    game(&mut app).playback.shell.fast_forward = false;
    game(&mut app).playback.pad_rewind = true;
    assert!(!eligible(&app));
    game(&mut app).playback.pad_rewind = false;
    assert!(eligible(&app));
    let before = settle(&mut app);
    assert!(!eligible(&app));
    let id = game(&mut app).id;
    assert_kept(&mut app, id, &before);
    app.close().unwrap();
}

#[test]
fn lighter_session_refuses_debugger_and_movie_commands_without_mutating_the_game() {
    let scratch = Scratch::new("execution-live-guards");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "title.bin", &counter(b'Q'));
    app.open(&rom).unwrap();
    let before = settle(&mut app);
    let id = game(&mut app).id;
    assert!(movies::can_record(game(&mut app)));
    // Admission follows the selected profile, even for an Exact identity.
    game(&mut app).core.execution = Some(ExecutionReport {
        selected: Play,
        ..ExecutionReport::EXACT
    });
    app.toggle_debugger().unwrap();
    assert!(!app.show_debugger);
    let error = app.debug(debugger::Command::Pause).unwrap_err();
    assert_eq!(
        error.to_string(),
        app.bridge.locale().t("execution-debugger-requires-exact")
    );
    assert!(!movies::can_record(game(&mut app)));
    assert!(app.open_input_roll().is_err());
    assert_kept(&mut app, id, &before);
    app.game_command(ShellCommand::Continue).unwrap();
    barrier(&mut app);
    assert!(!game(&mut app).core.runtime.status().paused);
    app.close().unwrap();
}

#[test]
fn not_now_expires_on_boot_and_do_not_ask_spans_games_until_settings_clears_it() {
    let scratch = Scratch::new("execution-mutes");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let first = write(&scratch.0, "one.bin", &counter(b'Q'));
    let second = write(&scratch.0, "two.bin", &counter(b'R'));
    app.open(&first).unwrap();
    barrier(&mut app);
    assert!(eligible(&app));
    app.apply_suggestion(ProfileAction::NotNow, ExecutionReport::EXACT)
        .unwrap();
    assert!(!eligible(&app));
    assert!(!app.config.settings.profile_muted(MegaDrive));
    app.open(&second).unwrap();
    barrier(&mut app);
    assert!(eligible(&app));
    app.apply_suggestion(ProfileAction::Mute, ExecutionReport::EXACT)
        .unwrap();
    let file = ConfigFile::open(root.join("config.toml")).unwrap();
    assert!(file.settings.profile_muted(MegaDrive));
    assert!(!file.settings.profile_muted(S32x));
    app.open(&first).unwrap();
    barrier(&mut app);
    assert!(!eligible(&app));
    app.edit_profile(ExecutionEdit::Mute(MegaDrive, false))
        .unwrap();
    assert!(eligible(&app));
    app.close().unwrap();
}

#[test]
fn deferred_suggestion_saves_only_the_game_preference_and_silences_this_run() {
    let scratch = Scratch::new("execution-defer");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let rom = write(&scratch.0, "title.bin", &counter(b'Q'));
    app.open(&rom).unwrap();
    barrier(&mut app);
    let id = game(&mut app).id;
    let key = game(&mut app).key.clone();
    assert!(eligible(&app));
    app.apply_suggestion(ProfileAction::NextLaunch, ExecutionReport::EXACT)
        .unwrap();
    assert!(!eligible(&app));
    assert_eq!(game(&mut app).id, id);
    let file = ConfigFile::open(root.join("config.toml")).unwrap();
    assert!(file.settings.has_game_profile(MegaDrive, &key));
    assert!(!file.settings.has_game_profile(MegaDrive, "other"));
    assert!(!file.settings.profile_muted(MegaDrive));
    app.close().unwrap();
}

// SPDX-License-Identifier: MPL-2.0
//! Inject choices in the host only. No shipping family gains a profile.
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

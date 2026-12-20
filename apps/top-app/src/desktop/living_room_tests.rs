// SPDX-License-Identifier: MPL-2.0
// UX-D5 (#1054, ADR-0024 §10): entering and leaving the living room.

/// Entering remembers the window's fullscreen state and goes fullscreen;
/// Switch to desktop restores what entering remembered.
#[test]
fn living_room_window_is_remembered_on_entry_and_restored_on_exit() {
    use super::living_room::TvWindow;
    // A windowed desktop goes fullscreen, then comes back windowed.
    let mut window = TvWindow::default();
    window.seen(false);
    window.enter();
    assert!(window.take_toggle(false), "entering goes fullscreen");
    assert!(!window.take_toggle(true), "a request applies once");
    window.seen(true);
    window.leave();
    assert!(window.take_toggle(true), "leaving restores the window");
    // A fullscreen desktop stays fullscreen both ways.
    let mut window = TvWindow::default();
    window.seen(true);
    window.enter();
    assert!(!window.take_toggle(true));
    window.leave();
    assert!(!window.take_toggle(true));
    // A second entry keeps the state of the first; leaving twice asks
    // for nothing the second time.
    let mut window = TvWindow::default();
    window.seen(false);
    window.enter();
    window.seen(true);
    window.enter();
    window.leave();
    assert!(window.take_toggle(true));
    window.leave();
    assert!(!window.take_toggle(false));
}

/// The flag or the setting starts the desktop in the living room.
#[test]
fn living_room_start_follows_the_flag_or_the_setting() {
    let mut config = top_runtime::config::Config::default();
    assert!(!super::living_room::starts_in_living_room(false, &config));
    assert!(super::living_room::starts_in_living_room(true, &config));
    config.start_in_living_room = true;
    assert!(super::living_room::starts_in_living_room(false, &config));
}

/// Switching keeps the game the living room was on and never starts or
/// stops a session; a second entry changes nothing.
#[test]
fn living_room_entry_and_exit_keep_the_selection_and_the_session() {
    use top_ui::living_room::Presentation;
    let scratch = Scratch::new("living-room-switch");
    let mut app = desktop(&scratch.0.join("config"));
    assert_eq!(app.presentation, Presentation::Desktop);
    app.tv_window.seen(false);
    app.enter_living_room();
    assert_eq!(app.presentation, Presentation::LivingRoom);
    // No library folder yet: the first-run screens come first.
    assert!(app.shell.living_room.recovery().is_some());
    app.enter_living_room();
    assert!(app.shell.living_room.recovery().is_some());
    app.shell.living_room.focus_game(GameId(7));
    app.leave_living_room();
    assert_eq!(app.presentation, Presentation::Desktop);
    assert!(
        app.tv_window.take_toggle(true),
        "leaving restores the windowed desktop"
    );
    assert_eq!(app.shell.living_room.selected_game(), Some(GameId(7)));
    assert!(app.game.is_none());
    // Leaving again does nothing.
    app.leave_living_room();
    assert!(!app.tv_window.take_toggle(false));
}

/// The Library page's two living-room toggles are stored at once.
#[test]
fn living_room_settings_edits_are_saved() {
    let scratch = Scratch::new("living-room-settings");
    let mut app = desktop(&scratch.0.join("config"));
    assert!(!app.config.settings.start_in_living_room);
    assert!(!app.config.settings.living_room_sounds);
    assert!(!app.settings_edits(vec![
        SettingsEdit::StartInLivingRoom(true),
        SettingsEdit::LivingRoomSounds(true),
    ]));
    assert!(app.config.settings.start_in_living_room);
    assert!(app.config.settings.living_room_sounds);
    assert!(!app.settings_edits(vec![
        SettingsEdit::StartInLivingRoom(false),
        SettingsEdit::LivingRoomSounds(false),
    ]));
    assert!(!app.config.settings.start_in_living_room);
    assert!(!app.config.settings.living_room_sounds);
}

// SPDX-License-Identifier: MPL-2.0
// The session flow (UX-A4, #1035): the quick menu's pause ownership, the
// background session behind the library, and the Escape and Guide order.
// Each test drives the real layout pass and the real runtime: one pass
// asks, the flow answers, and the next pass shows the result.

/// One UI pass, windowed or fullscreen, with the shell's whole output.
fn flow_pass(
    app: &mut Desktop,
    fullscreen: bool,
    events: Vec<top_ui::UiEvent>,
) -> (UiFrame, top_ui::shell::ShellOutput) {
    let time = app.clock.now().as_secs_f64();
    let input = top_ui::UiInput {
        size: [1152, 720],
        scale: 1.,
        time,
        focused: true,
    };
    let (mut frame, output, _) = app.layout(input, fullscreen, events);
    frame.textures.clear();
    (frame, output)
}

/// A key pressed and released with no modifier.
fn flow_key(key: top_ui::Key) -> Vec<top_ui::UiEvent> {
    [true, false]
        .map(|pressed| top_ui::UiEvent::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: top_ui::Modifiers::NONE,
        })
        .into()
}

/// The controller's Guide button, as the pad router sends it.
fn flow_guide() -> Vec<top_ui::UiEvent> {
    vec![top_ui::UiEvent::PadAction(top_ui::PadActionEvent {
        device: top_ui::PadDeviceId(0),
        glyphs: top_ui::PadGlyphSet::Generic,
        action: top_ui::PadAction::QuickMenu,
        repeat: false,
        pressed: true,
    })]
}

/// The accessibility node with this role and name, if the pass drew one.
fn flow_node(
    frame: &UiFrame,
    role: top_ui::accesskit::Role,
    name: &str,
) -> Option<top_ui::accesskit::NodeId> {
    let tree = frame.accessibility.as_ref().expect("an accessibility tree");
    tree.nodes
        .iter()
        .find(|(_, node)| node.role() == role && node.label() == Some(name))
        .map(|(id, _)| *id)
}

/// A screen reader's click on the named node.
fn flow_click(frame: &UiFrame, role: top_ui::accesskit::Role, name: &str) -> top_ui::UiEvent {
    use top_ui::accesskit::{Action, ActionRequest, TreeId};
    let target_node =
        flow_node(frame, role, name).unwrap_or_else(|| panic!("no {role:?} {name:?}"));
    top_ui::UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_node,
        target_tree: TreeId::ROOT,
        data: None,
    })
}

/// A game that has taken its launch Resume and runs.
fn flow_running(scratch: &Scratch, title: u8) -> Desktop {
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "game.bin", &counter(title));
    app.open(&rom).unwrap();
    // Take the launch Resume's reply before the flow reads the intent.
    pump(&mut app);
    wait_for("the game to run", || !paused(&mut app));
    app
}

/// The quick menu pauses a running game, draws once the pause is
/// acknowledged, and Resume (here Escape) lets it run again.
#[test]
fn the_quick_menu_pauses_a_running_game_and_resume_unpauses_it() {
    use top_ui::accesskit::Role;
    let scratch = Scratch::new("flow-quick-menu");
    let mut app = flow_running(&scratch, b'Q');
    let (_, output) = flow_pass(&mut app, false, flow_key(top_ui::Key::Escape));
    assert_eq!(output.commands, [ShellCommand::OpenQuickMenu]);
    assert!(app.session_command(ShellCommand::OpenQuickMenu).unwrap());
    assert!(app.session.quick_menu_open());
    assert_eq!(app.session.hold(), Some(false), "the player had not paused");
    assert!(game(&mut app).paused(), "the menu's pause is on its way");
    pump(&mut app);
    assert!(paused(&mut app), "the core took the pause");
    let menu = app.quick_menu_model().expect("the menu is open");
    assert!(menu.ready, "acknowledged by the session's paused state");

    flow_pass(&mut app, false, Vec::new());
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    for item in top_ui::shell::QuickMenuItem::ALL {
        // Listed only for a machine that has it.
        if item.optional() {
            continue;
        }
        assert!(
            flow_node(&frame, Role::MenuItem, &item.label()).is_some(),
            "{item:?}"
        );
    }
    let (_, output) = flow_pass(&mut app, false, flow_key(top_ui::Key::Escape));
    assert_eq!(output.commands, [ShellCommand::CloseQuickMenu]);
    app.session_command(ShellCommand::CloseQuickMenu).unwrap();
    assert!(!app.session.quick_menu_open());
    assert_eq!(app.session.hold(), None);
    pump(&mut app);
    assert!(!paused(&mut app), "Resume lets the game run");
    app.close().unwrap();
}

/// A game the player had paused stays paused when the menu closes, and
/// the menu sends no pause of its own.
#[test]
fn the_quick_menu_keeps_a_pause_the_player_made() {
    let scratch = Scratch::new("flow-user-pause");
    let mut app = flow_running(&scratch, b'U');
    app.game_command(ShellCommand::TogglePause).unwrap();
    pump(&mut app);
    assert!(paused(&mut app));
    app.session_command(ShellCommand::OpenQuickMenu).unwrap();
    assert_eq!(app.session.hold(), Some(true), "the player's own pause");
    assert_eq!(game(&mut app).pause_intent, None, "nothing was sent");
    assert!(app.quick_menu_model().is_some_and(|menu| menu.ready));
    flow_pass(&mut app, false, Vec::new());
    let (_, output) = flow_pass(
        &mut app,
        false,
        vec![top_ui::UiEvent::PadAction(top_ui::PadActionEvent {
            device: top_ui::PadDeviceId(0),
            glyphs: top_ui::PadGlyphSet::Xbox,
            action: top_ui::PadAction::Back,
            repeat: false,
            pressed: true,
        })],
    );
    assert_eq!(
        output.commands,
        [ShellCommand::CloseQuickMenu],
        "East resumes"
    );
    app.session_command(ShellCommand::CloseQuickMenu).unwrap();
    pump(&mut app);
    assert!(paused(&mut app), "the player's pause is restored");
    assert_eq!(app.session.hold(), None);
    app.close().unwrap();
}

/// Back to library keeps the session alive and in the shell model while
/// its picture is hidden; the "Now playing" strip's Resume brings it back,
/// and Stop ends it.
#[test]
fn back_to_library_keeps_the_session_and_the_strip_resumes_or_stops_it() {
    use top_ui::accesskit::Role;
    let scratch = Scratch::new("flow-background");
    let mut app = flow_running(&scratch, b'B');
    let id = game(&mut app).id;
    app.session_command(ShellCommand::OpenQuickMenu).unwrap();
    pump(&mut app);
    flow_pass(&mut app, false, Vec::new());
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    let (_, output) = flow_pass(
        &mut app,
        false,
        vec![flow_click(&frame, Role::MenuItem, "Back to library")],
    );
    assert_eq!(output.commands, [ShellCommand::BackToLibrary]);
    app.session_command(ShellCommand::BackToLibrary).unwrap();
    assert!(app.session.in_library());
    assert_eq!(
        app.session.hold(),
        Some(false),
        "one hold, from before the menu"
    );
    assert!(
        app.ui_owns_input(),
        "the library has the keyboard and the pads"
    );

    flow_pass(&mut app, false, Vec::new());
    let (frame, output) = flow_pass(&mut app, false, Vec::new());
    assert_eq!(output.game_rect, None, "the picture is not laid out");
    assert_eq!(output.video_rect, None, "nor drawn");
    assert!(
        flow_node(&frame, Role::Group, "Now playing: game").is_some(),
        "the strip names the game"
    );
    assert_eq!(game(&mut app).id, id, "the same session, alive");
    assert!(!game(&mut app).core.runtime.events().disconnected());
    assert!(paused(&mut app), "it waits paused");

    let (_, output) = flow_pass(
        &mut app,
        false,
        vec![flow_click(&frame, Role::Button, "Resume")],
    );
    assert_eq!(output.commands, [ShellCommand::ReturnToGame]);
    app.session_command(ShellCommand::ReturnToGame).unwrap();
    assert_eq!(app.session.front(), session_flow::Front::Game);
    pump(&mut app);
    assert!(!paused(&mut app), "the game plays on");
    let (_, output) = flow_pass(&mut app, false, Vec::new());
    assert!(output.game_rect.is_some(), "its picture is back in front");

    app.session_command(ShellCommand::BackToLibrary).unwrap();
    pump(&mut app);
    flow_pass(&mut app, false, Vec::new());
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    let (_, output) = flow_pass(
        &mut app,
        false,
        vec![flow_click(&frame, Role::Button, "Stop")],
    );
    assert_eq!(output.commands, [ShellCommand::CloseGame]);
    app.close().unwrap();
    assert!(app.game.is_none());
    assert_eq!(app.session.front(), session_flow::Front::Game);
    assert_eq!(app.session.hold(), None);
}

/// Escape and Guide: an open menu takes them first, then capture mode is
/// left, then the quick menu opens. Fullscreen stays on Escape and leaves
/// on F11; a host dialog keeps Escape for itself.
#[test]
fn escape_and_guide_close_popups_then_capture_then_open_the_quick_menu() {
    use top_ui::accesskit::Role;
    let scratch = Scratch::new("flow-escape");
    let mut app = flow_running(&scratch, b'E');
    // Paused, the Player view shows every bar.
    app.game_command(ShellCommand::TogglePause).unwrap();
    pump(&mut app);

    // 1. A menu that is open takes Escape, and Guide closes it.
    for close in [flow_key(top_ui::Key::Escape), flow_guide()] {
        flow_pass(&mut app, false, Vec::new());
        let (frame, _) = flow_pass(&mut app, false, Vec::new());
        flow_pass(
            &mut app,
            false,
            vec![flow_click(&frame, Role::Button, "Game")],
        );
        let (open, _) = flow_pass(&mut app, false, Vec::new());
        assert!(flow_node(&open, Role::MenuItem, "Back to library").is_some());
        let (_, output) = flow_pass(&mut app, false, close);
        assert!(output.commands.is_empty(), "{:?}", output.commands);
        flow_pass(&mut app, false, Vec::new());
    }

    // 2. Capture mode is left before the quick menu opens.
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    flow_pass(
        &mut app,
        false,
        vec![flow_click(&frame, Role::Button, "View")],
    );
    let (view, _) = flow_pass(&mut app, false, Vec::new());
    let (_, output) = flow_pass(
        &mut app,
        false,
        vec![flow_click(
            &view,
            Role::MenuItem,
            "Hide interface (for capture)",
        )],
    );
    assert!(!output.game_only);
    let (_, output) = flow_pass(&mut app, false, Vec::new());
    assert!(output.game_only, "capture mode");
    let (_, output) = flow_pass(&mut app, false, flow_key(top_ui::Key::Escape));
    assert!(output.commands.is_empty(), "{:?}", output.commands);
    let (_, output) = flow_pass(&mut app, false, Vec::new());
    assert!(!output.game_only, "Escape left capture mode");

    // 3. Then Escape, or Guide, opens the quick menu.
    for open in [flow_key(top_ui::Key::Escape), flow_guide()] {
        let (_, output) = flow_pass(&mut app, false, open);
        assert_eq!(output.commands, [ShellCommand::OpenQuickMenu]);
    }

    // Fullscreen: Escape opens the menu and F11 leaves.
    flow_pass(&mut app, true, Vec::new());
    let (_, output) = flow_pass(&mut app, true, flow_key(top_ui::Key::Escape));
    assert_eq!(output.commands, [ShellCommand::OpenQuickMenu]);
    let (_, output) = flow_pass(&mut app, true, flow_key(top_ui::Key::F11));
    assert_eq!(output.commands, [ShellCommand::ToggleFullscreen]);

    // A host dialog keeps Escape and Guide.
    app.dialog = Some(Dialog::plain("Game data", vec!["A note.".into()]));
    for keys in [flow_guide(), flow_key(top_ui::Key::Escape)] {
        let (_, output) = flow_pass(&mut app, false, keys);
        assert!(
            !output.commands.contains(&ShellCommand::OpenQuickMenu),
            "{:?}",
            output.commands
        );
    }
    app.dialog = None;
    app.close().unwrap();
}

/// Opening another game, or closing this one, ends the quick menu, the
/// background session and the pause they held.
#[test]
fn switching_or_closing_games_clears_the_session_flow() {
    let scratch = Scratch::new("flow-switch");
    let mut app = flow_running(&scratch, b'S');
    app.session_command(ShellCommand::OpenQuickMenu).unwrap();
    pump(&mut app);
    assert!(app.session.quick_menu_open());
    let second = write(&scratch.0, "second.bin", &counter(b'T'));
    app.open(&second).unwrap();
    assert_eq!(game(&mut app).title, "second");
    assert_eq!(app.session.front(), session_flow::Front::Game);
    assert_eq!(app.session.hold(), None);
    assert!(app.quick_menu_model().is_none());
    assert!(!app.ui_owns_input(), "the new game has the controls");

    app.session_command(ShellCommand::BackToLibrary).unwrap();
    assert!(app.session.in_library());
    app.close().unwrap();
    assert_eq!(app.session.front(), session_flow::Front::Game);
    assert_eq!(app.session.hold(), None);
    // With no game the flow ignores its commands.
    app.session_command(ShellCommand::OpenQuickMenu).unwrap();
    app.session_command(ShellCommand::BackToLibrary).unwrap();
    assert_eq!(app.session.front(), session_flow::Front::Game);
}

/// One press of a controller button, as the pad router sends it.
fn flow_pad(action: top_ui::PadAction) -> Vec<top_ui::UiEvent> {
    vec![top_ui::UiEvent::PadAction(top_ui::PadActionEvent {
        device: top_ui::PadDeviceId(0),
        glyphs: top_ui::PadGlyphSet::Xbox,
        action,
        repeat: false,
        pressed: true,
    })]
}

/// UX-D3: a game played in the living room keeps UX-A4's flow, but its
/// quick menu is the living room's. Back home leaves the session paused
/// behind the living room's Home, and Guide there brings it back.
#[test]
fn the_living_room_quick_menu_uses_the_session_flow() {
    use top_ui::{
        accesskit::Role,
        living_room::{ItemKey, Presentation, QuickAction, QuickPanel, Screen, ShelfKey, Target},
    };
    let scratch = Scratch::new("flow-living-room");
    let mut app = flow_running(&scratch, b'L');
    app.presentation = Presentation::LivingRoom;
    let (_, output) = flow_pass(&mut app, false, Vec::new());
    assert!(output.game_rect.is_some(), "the game plays in front");
    assert!(app.living_room_game());

    let (_, output) = flow_pass(&mut app, false, flow_guide());
    assert_eq!(output.commands, [ShellCommand::OpenQuickMenu]);
    app.session_command(ShellCommand::OpenQuickMenu).unwrap();
    assert_eq!(app.session.hold(), Some(false), "the player had not paused");
    pump(&mut app);
    assert!(app.quick_menu_model().is_some_and(|menu| menu.ready));
    flow_pass(&mut app, false, Vec::new());
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    let living_room = &app.shell.living_room;
    assert_eq!(living_room.quick_panel(), Some(QuickPanel::Root));
    let at = |action| {
        Some(Target {
            shelf: ShelfKey::Menu,
            item: ItemKey::Quick(action),
        })
    };
    assert_eq!(living_room.focus().target(), at(QuickAction::Resume));
    assert!(
        flow_node(&frame, Role::Button, &QuickAction::Resume.label()).is_some(),
        "the living room draws the menu"
    );
    assert!(
        flow_node(&frame, Role::MenuItem, "Back to library").is_none(),
        "and the desktop's does not"
    );

    for _ in 0..QuickAction::ALL.len() {
        if app.shell.living_room.focus().target() == at(QuickAction::BackHome) {
            break;
        }
        flow_pass(&mut app, false, flow_pad(top_ui::PadAction::Down));
    }
    assert_eq!(
        app.shell.living_room.focus().target(),
        at(QuickAction::BackHome)
    );
    let (_, output) = flow_pass(&mut app, false, flow_pad(top_ui::PadAction::Confirm));
    assert_eq!(output.commands, [ShellCommand::BackToLibrary]);
    app.session_command(ShellCommand::BackToLibrary).unwrap();
    assert!(app.session.in_library());
    assert_eq!(
        app.session.hold(),
        Some(false),
        "one hold, from before the menu"
    );
    assert!(!app.living_room_game());

    flow_pass(&mut app, false, Vec::new());
    assert_eq!(app.shell.living_room.focus().screen(), Screen::Home);
    assert_eq!(app.shell.living_room.quick_panel(), None);
    assert!(paused(&mut app), "the game waits paused");
    let (_, output) = flow_pass(&mut app, false, flow_guide());
    assert_eq!(output.commands, [ShellCommand::ReturnToGame]);
    app.session_command(ShellCommand::ReturnToGame).unwrap();
    assert_eq!(app.session.front(), session_flow::Front::Game);
    pump(&mut app);
    assert!(!paused(&mut app), "the game plays on");
    let (_, output) = flow_pass(&mut app, false, Vec::new());
    assert!(output.game_rect.is_some(), "its picture is back in front");
    app.close().unwrap();
}

#[test]
fn living_room_quick_menu_steps_the_effective_hdr_mode_in_its_own_layer() {
    use top_gfx::hdr::AutoHdrMode;
    use top_ui::{
        PadAction,
        living_room::{ItemKey, Presentation, QuickAction, QuickPanel},
        settings::HdrEdit,
    };
    let scratch = Scratch::new("flow-living-room-hdr");
    let mut app = flow_running(&scratch, b'H');
    let key = game(&mut app).key.clone();
    app.presentation = Presentation::LivingRoom;
    let edit = |edit, inherit| SettingsEdit::GameHdr {
        game: key.clone(),
        edit,
        inherit,
    };
    app.settings_edits(vec![
        edit(HdrEdit::Mode(AutoHdrMode::Balanced), false),
        edit(HdrEdit::Peak(Some(100)), false),
    ]);
    flow_pass(&mut app, false, vec![]);
    app.session_command(ShellCommand::OpenQuickMenu).unwrap();
    pump(&mut app);
    flow_pass(&mut app, false, vec![]);
    for _ in 0..QuickAction::ALL.len() {
        let target = app.shell.living_room.focus().target();
        if target.is_some_and(|at| at.item == ItemKey::Quick(QuickAction::Display)) {
            break;
        }
        flow_pass(&mut app, false, flow_pad(PadAction::Down));
    }
    for action in [PadAction::Confirm, PadAction::Down, PadAction::Down] {
        flow_pass(&mut app, false, flow_pad(action));
    }
    assert_eq!(app.shell.living_room.quick_panel(), Some(QuickPanel::Display));
    let description = |app: &mut Desktop| {
        let (frame, _) = flow_pass(app, false, vec![]);
        let tree = frame.accessibility.unwrap();
        tree.nodes
            .iter()
            .find(|(_, node)| node.label() == Some("Auto HDR"))
            .and_then(|(_, node)| node.description())
            .unwrap()
            .to_owned()
    };
    let shown = description(&mut app);
    assert!(
        shown.contains("Balanced") && shown.contains("higher than paper white"),
        "{shown}"
    );
    let (frame, _) = flow_pass(&mut app, false, flow_pad(PadAction::Right));
    assert!(frame.repaint_after.is_zero());
    assert_eq!(app.display_hdr().mode, AutoHdrMode::Vivid);
    assert_eq!(app.config.settings.auto_hdr, AutoHdrMode::Off);
    assert!(description(&mut app).contains("Vivid"));
    flow_pass(&mut app, false, flow_pad(PadAction::Confirm));
    assert_eq!(description(&mut app), "Off");
    assert!(app.hdr_output_note().is_none());

    // A brightness override alone does not own the mode.
    app.settings_edits(vec![edit(HdrEdit::Mode(AutoHdrMode::Off), true)]);
    flow_pass(&mut app, false, flow_pad(PadAction::Right));
    assert_eq!(app.config.settings.auto_hdr, AutoHdrMode::Subtle);
    assert_eq!(app.display_hdr().peak_nits, Some(100));
    assert!(description(&mut app).contains("Subtle"));
    // Keep an unrecognized mode intact while stepping the inherited value.
    app.config
        .settings
        .game_options
        .get_mut(&key)
        .unwrap()
        .insert(top_runtime::config::AUTO_HDR.into(), "future".into());
    flow_pass(&mut app, false, flow_pad(PadAction::Left));
    assert_eq!(app.config.settings.auto_hdr, AutoHdrMode::Off);
    app.close().unwrap();
    let saved = ConfigFile::open(scratch.0.join("config/config.toml")).unwrap();
    assert_eq!(saved.settings.auto_hdr, AutoHdrMode::Off);
    assert_eq!(
        saved.settings.game_options[&key][top_runtime::config::AUTO_HDR],
        "future"
    );
    assert_eq!(
        saved.settings.hdr_settings_for(Some(&key)).peak_nits,
        Some(100)
    );
}

/// UX-D3: the living room's Display panel steps the running game's shader
/// preset in its system's entry and shows it at once; its Controllers panel
/// lists the running game's players.
#[test]
fn the_living_room_changes_the_shader_and_lists_players_live() {
    use top_ui::living_room::LivingRoomHook;
    let scratch = Scratch::new("flow-living-room-display");
    let mut app = flow_running(&scratch, b'D');
    let system = super::settings_ui::running_system(game(&mut app));
    let key = crate::shading::shader_key(system);
    assert_eq!(app.living_room_display(), (false, "Off".to_owned()));

    assert_eq!(
        app.living_room_hook(LivingRoomHook::CycleShader { forward: true }),
        None
    );
    assert_eq!(
        app.config.settings.options.get(key).map(String::as_str),
        Some("scanlines")
    );
    assert_eq!(app.shader, Some("scanlines"), "drawn at once");
    assert_eq!(app.living_room_display(), (false, "Scanlines".to_owned()));

    app.living_room_hook(LivingRoomHook::CycleShader { forward: true });
    assert_eq!(
        app.config.settings.options.get(key).map(String::as_str),
        Some("crt-beam")
    );
    assert_eq!(app.shader, Some("crt-beam"));
    assert_eq!(app.living_room_display(), (false, "CRT Beam".to_owned()));
    app.living_room_hook(LivingRoomHook::CycleShader { forward: false });
    assert_eq!(app.shader, Some("scanlines"));
    app.living_room_hook(LivingRoomHook::CycleShader { forward: false });
    assert_eq!(
        app.config.settings.options.get(key).map(String::as_str),
        Some("off")
    );
    assert_eq!(app.shader, None);

    let players = app.living_room_players();
    assert_eq!(
        players.first().map(|card| card.port),
        Some(0),
        "{players:?}"
    );
    app.close().unwrap();
}

/// One fullscreen UI pass at an explicit clock reading.
fn fullscreen_pass(
    app: &mut Desktop,
    time: f64,
    events: Vec<top_ui::UiEvent>,
) -> (UiFrame, top_ui::shell::ShellOutput) {
    let input = top_ui::UiInput {
        size: [1152, 720],
        scale: 1.,
        time,
        focused: true,
    };
    let (mut frame, output, _) = app.layout(input, true, events);
    frame.textures.clear();
    (frame, output)
}

/// A pad button translated through `pad_navigation` (East becomes Escape).
fn flow_pad_key(key: top_ui::Key) -> Vec<top_ui::UiEvent> {
    [true, false]
        .map(|pressed| top_ui::UiEvent::PadKey {
            key,
            pressed,
            modifiers: top_ui::Modifiers::NONE,
        })
        .into()
}

/// Issue 235: in fullscreen the pointer hides after 2 s idle, stays visible
/// while a menu or host dialog is open, and Escape closes a menu or stays
/// in fullscreen over a host dialog before leaving fullscreen when clear.
#[test]
fn fullscreen_cursor_and_escape_respect_open_menus_and_host_dialogs() {
    use top_ui::accesskit::Role;
    let scratch = Scratch::new("flow-fullscreen-cursor");
    let mut app = desktop(&scratch.0.join("config"));

    let (frame, _) = fullscreen_pass(&mut app, 0.0, Vec::new());
    assert_ne!(frame.cursor_icon, top_ui::CursorIcon::None);
    let (idle, _) = fullscreen_pass(&mut app, 3.0, Vec::new());
    assert_eq!(idle.cursor_icon, top_ui::CursorIcon::None);

    // Open the Game menu: the pointer stays visible past 2 s, and Escape
    // closes the menu without leaving fullscreen.
    fullscreen_pass(&mut app, 3.1, vec![flow_click(&idle, Role::Button, "Game")]);
    let (open, _) = fullscreen_pass(&mut app, 3.2, Vec::new());
    assert!(flow_node(&open, Role::MenuItem, "Open game…").is_some());
    let (still_open, _) = fullscreen_pass(&mut app, 6.0, Vec::new());
    assert_ne!(still_open.cursor_icon, top_ui::CursorIcon::None);

    let (_, output) = fullscreen_pass(&mut app, 6.1, flow_key(top_ui::Key::Escape));
    assert!(output.commands.is_empty(), "{:?}", output.commands);
    let (closed, _) = fullscreen_pass(&mut app, 6.2, Vec::new());
    assert!(flow_node(&closed, Role::MenuItem, "Open game…").is_none());
    assert_ne!(closed.cursor_icon, top_ui::CursorIcon::None);
    let (hidden, _) = fullscreen_pass(&mut app, 9.0, Vec::new());
    assert_eq!(hidden.cursor_icon, top_ui::CursorIcon::None);

    // Host dialogs keep the pointer visible past 2 s and hold Escape.
    app.open_jag_saves();
    assert!(app.host_overlay_open() && app.ui_owns_input());
    fullscreen_pass(&mut app, 9.1, Vec::new());
    let (frame, _) = fullscreen_pass(&mut app, 12.0, Vec::new());
    assert_ne!(frame.cursor_icon, top_ui::CursorIcon::None);
    let (_, output) = fullscreen_pass(&mut app, 12.1, flow_key(top_ui::Key::Escape));
    assert!(output.commands.is_empty(), "{:?}", output.commands);
    app.jag_saves = jag_saves::Manager::default();

    app.memory_cards.window.set_open(true);
    assert!(app.host_overlay_open());
    fullscreen_pass(&mut app, 12.2, Vec::new());
    let (frame, _) = fullscreen_pass(&mut app, 15.0, Vec::new());
    assert_ne!(frame.cursor_icon, top_ui::CursorIcon::None);
    let (_, output) = fullscreen_pass(&mut app, 15.1, flow_key(top_ui::Key::Escape));
    assert!(output.commands.is_empty(), "{:?}", output.commands);
    app.memory_cards.window.set_open(false);

    app.dialog = Some(Dialog::plain("Note", vec!["Detail.".into()]));
    assert!(app.host_overlay_open() && app.ui_owns_input());
    fullscreen_pass(&mut app, 15.2, Vec::new());
    let (frame, _) = fullscreen_pass(&mut app, 18.0, Vec::new());
    assert_ne!(frame.cursor_icon, top_ui::CursorIcon::None);
    app.dialog = None;

    // With nothing open, Escape leaves fullscreen.
    assert!(!app.host_overlay_open());
    fullscreen_pass(&mut app, 18.1, Vec::new());
    let (_, output) = fullscreen_pass(&mut app, 18.2, flow_key(top_ui::Key::Escape));
    assert_eq!(output.commands, [ShellCommand::ToggleFullscreen]);
}

/// Issue 235: without the interface already owning input, a pad reaches the
/// fullscreen overlay with no game (and East acts as Escape) and opens the
/// quick menu with Guide over a running game (where East resumes).
#[test]
fn fullscreen_pad_reaches_overlay_and_east_acts_as_escape_without_ui_owning_input() {
    use top_ui::accesskit::Role;
    let scratch_idle = Scratch::new("flow-fullscreen-pad-idle");
    let mut app = desktop(&scratch_idle.0.join("config"));
    assert!(!app.ui_owns_input());
    assert!(app.pad_drives_ui());
    fullscreen_pass(&mut app, 0.0, Vec::new());
    let (frame, _) = fullscreen_pass(&mut app, 0.1, Vec::new());
    assert!(flow_node(&frame, Role::Button, "Game").is_some());

    fullscreen_pass(
        &mut app,
        0.2,
        vec![flow_click(&frame, Role::Button, "Game")],
    );
    let (open, _) = fullscreen_pass(&mut app, 0.3, Vec::new());
    assert!(flow_node(&open, Role::MenuItem, "Open game…").is_some());
    let (_, output) = fullscreen_pass(&mut app, 0.4, flow_pad_key(top_ui::Key::Escape));
    assert!(output.commands.is_empty(), "{:?}", output.commands);
    let (closed, _) = fullscreen_pass(&mut app, 0.5, Vec::new());
    assert!(flow_node(&closed, Role::MenuItem, "Open game…").is_none());
    let (_, output) = fullscreen_pass(&mut app, 0.6, flow_pad_key(top_ui::Key::Escape));
    assert_eq!(output.commands, [ShellCommand::ToggleFullscreen]);
    drop(app);

    let scratch_game = Scratch::new("flow-fullscreen-pad-game");
    let mut app = flow_running(&scratch_game, b'F');
    fullscreen_pass(&mut app, 1.0, Vec::new());
    let (frame, _) = fullscreen_pass(&mut app, 1.1, Vec::new());
    assert!(!app.ui_owns_input());
    assert!(!app.pad_drives_ui());
    assert!(flow_node(&frame, Role::Button, "Game").is_none());

    let (_, output) = fullscreen_pass(&mut app, 1.2, flow_guide());
    assert_eq!(output.commands, [ShellCommand::OpenQuickMenu]);
    app.session_command(ShellCommand::OpenQuickMenu).unwrap();
    pump(&mut app);
    assert!(app.ui_owns_input());
    assert!(app.pad_drives_ui());
    fullscreen_pass(&mut app, 1.3, Vec::new());
    let (_, output) = fullscreen_pass(&mut app, 1.4, flow_pad(top_ui::PadAction::Back));
    assert_eq!(output.commands, [ShellCommand::CloseQuickMenu]);
    app.close().unwrap();
}

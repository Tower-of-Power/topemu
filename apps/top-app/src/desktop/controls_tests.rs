// SPDX-License-Identifier: MPL-2.0
/// Select TH low and continuously copy port 1's data register to work RAM.
fn pad_reader(title: u8) -> Vec<u8> {
    let mut rom = with_sram(synthetic_cartridge(), title);
    let program = [
        0x13, 0xfc, 0x00, 0x40, 0x00, 0xa1, 0x00, 0x09, // move.b #$40,$a10009
        0x13, 0xfc, 0x00, 0x00, 0x00, 0xa1, 0x00, 0x03, // move.b #0,$a10003
        0x13, 0xf9, 0x00, 0xa1, 0x00, 0x03, 0x00, 0xff, 0x00, 0x00, // move.b $a10003,$ff0000
        0x60, 0xf4, // bra.s to the port read
    ];
    rom[0x200..0x200 + program.len()].copy_from_slice(&program);
    rom
}

/// The bits the emulated 68000 read for the active-low Start and A lines.
fn start_and_a(core: &mut crate::GameRuntime) -> u8 {
    command(core, Command::Pause);
    command(core, Command::RunField);
    core.runtime
        .inspect(|probe, _| {
            let mut byte = [0];
            probe
                .unwrap()
                .peek(top_session::M68K_SPACE, 0x00ff_0000, &mut byte)
                .unwrap();
            byte[0] & 0x30
        })
        .unwrap()
        .recv()
        .expect("core thread closed before returning port 1 state")
}

/// A game's binding layer follows the game through the open flow
/// (reference 342 on reference 341): a game opens with its overrides, a refused switch
/// keeps them, and a switch hands the next game its own layer. A
/// later edit for the running game reaches its runtime.
#[test]
fn a_games_bindings_follow_it_through_open_and_switch() {
    use top_runtime::input::{Button, Port, RowOverride};
    let scratch = Scratch::new("desktop-bindings");
    let root = scratch.0.join("config");
    let space = Control::Key(0x2c);
    let mut keys = input::ScriptedInput::default();
    keys.push(
        0,
        input::ControlChange {
            control: space,
            pressed: true,
        },
    );
    let mut app = desktop_with_input(&root, keys);
    let first_rom = pad_reader(b'A');
    let first = write(&scratch.0, "first.bin", &first_rom);
    let refused_rom = counter(b'B');
    let refused = write(&scratch.0, "refused.bin", &refused_rom);
    let refused_save = save_of(&root, &refused_rom);
    fs::create_dir_all(refused_save.parent().unwrap()).unwrap();
    fs::write(&refused_save, [0]).unwrap();
    let second_rom = pad_reader(b'C');
    let second = write(&scratch.0, "second.bin", &second_rom);

    let first_key = game_key(&first_rom);
    app.config.settings.game_bindings.insert(
        first_key.clone(),
        vec![RowOverride::new(Port::One, Button::Start, vec![space])],
    );
    let global = app.config.settings.bindings.clone();
    let first_layer = app.game_bindings(&first_key);
    assert_ne!(first_layer, global);
    assert!(first_layer.contains(&input::Binding::new(space, Port::One, Button::Start)));

    app.open(&first).unwrap();
    assert_eq!(game(&mut app).key, first_key);
    assert_eq!(app.live_bindings(), first_layer);
    assert_eq!(start_and_a(&mut game(&mut app).core), 0x10, "Start held");

    app.open(&refused).unwrap();
    assert!(app.dialog.take().is_some(), "the refusal is shown");
    assert_eq!(game(&mut app).key, first_key);
    assert_eq!(app.live_bindings(), first_layer);
    assert_eq!(start_and_a(&mut game(&mut app).core), 0x10, "Start held");

    app.open(&second).unwrap();
    assert!(
        app.dialog.is_none(),
        "{:?}",
        app.dialog.as_ref().map(|d| &d.lines)
    );
    let second_key = game_key(&second_rom);
    assert_eq!(game(&mut app).key, second_key);
    assert_eq!(app.live_bindings(), global);
    assert_eq!(start_and_a(&mut game(&mut app).core), 0x30, "both released");

    // An edit in the running game's settings becomes its override and
    // goes to its runtime, not to the game it replaced.
    let mut edited = app.game_bindings(&second_key);
    input::assign(&mut edited, space, Port::One, Button::Y); // Mega Drive A
    app.notice = None; // the tests' missing audio device
    app.store_bindings(Some(&second_key), edited.clone());
    assert!(app.notice.is_none(), "{:?}", app.notice);
    let live = app.live_bindings();
    assert_eq!(live.len(), edited.len());
    assert!(edited.iter().all(|binding| live.contains(binding)));
    assert_eq!(start_and_a(&mut game(&mut app).core), 0x20, "A held");
    assert!(app.config.settings.game_bindings.contains_key(&second_key));
    assert_eq!(app.game_bindings(&first_key), first_layer);
    app.close().unwrap();
}
/// The reference 342 review's case, through the Controls page's store: a game's
/// overrides are stored Up before Start, under a comment. Rebinding
/// Start to the key it already has writes nothing. A real rebind
/// rewrites that row only, and the comments and the Up row stay.
#[cfg(unix)]
#[test]
fn a_rebind_that_changes_nothing_leaves_the_config_alone() {
    use std::os::unix::fs::MetadataExt;
    use top_runtime::input::{Button, Port};
    let scratch = Scratch::new("desktop-config");
    let root = scratch.0.join("config");
    fs::create_dir_all(&root).unwrap();
    let path = root.join("config.toml");
    let source = "# Keep Space on Start for this one.\n\
        version = 1\n\
        \n\
        [[game_bindings.synthetic-game]]\n\
        port = \"One\"\n\
        button = \"Up\"\n\
        controls = [{ Key = 26 }]\n\
        \n\
        # Space starts it.\n\
        [[game_bindings.synthetic-game]]\n\
        port = \"One\"\n\
        button = \"Start\"\n\
        controls = [{ Key = 44 }]\n";
    fs::write(&path, source).unwrap();
    let inode = fs::metadata(&path).unwrap().ino();
    let mut app = desktop(&root);
    let game = "synthetic-game";
    let rebind = |app: &mut Desktop, key| {
        let mut layer = app.game_bindings(game);
        input::assign(&mut layer, Control::Key(key), Port::One, Button::Start);
        app.store_bindings(Some(game), layer);
    };

    rebind(&mut app, 44);
    assert!(app.notice.is_none(), "{:?}", app.notice);
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    assert_eq!(fs::metadata(&path).unwrap().ino(), inode, "not rewritten");

    rebind(&mut app, 0x11);
    assert!(app.notice.is_none(), "{:?}", app.notice);
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.starts_with("# Keep Space on Start for this one.\n"));
    let up = written.find("controls = [{ Key = 26 }]").expect(&written);
    let comment = written.find("# Space starts it.").expect(&written);
    let start = written.find("controls = [{ Key = 17 }]").expect(&written);
    assert!(up < comment && comment < start, "{written}");
}

/// Open the global settings, whose Controls tab edits the layout the
/// desktop last showed (Mega Drive by default).
fn open_global_controls(app: &mut Desktop) {
    let mut opener_bridge = top_ui::UiBridge::default();
    let mut frame = opener_bridge.run(
        top_ui::UiInput {
            size: [400, 300],
            scale: 1.,
            time: 0.,
            focused: true,
        },
        [],
        &mut |ui: &mut top_ui::Ui| {
            let response = ui.button("Settings");
            app.settings_window.open_global(&response);
        },
    );
    frame.textures.clear();
}

/// The Mega Drive page's row for `button`.
fn md_row(button: top_runtime::input::Button) -> usize {
    crate::library::ROWS
        .iter()
        .position(|(candidate, _)| *candidate == button)
        .unwrap()
}

fn stick() -> top_ui::settings::AssignedPad {
    top_ui::settings::AssignedPad {
        id: top_ui::PadDeviceId(41),
        slot: 0,
        name: "Arcade Stick".into(),
        connected: true,
        glyphs: top_ui::PadGlyphSet::PlayStation,
    }
}

fn second_pad() -> top_ui::settings::AssignedPad {
    top_ui::settings::AssignedPad {
        id: top_ui::PadDeviceId(42),
        slot: 1,
        name: String::new(),
        connected: true,
        glyphs: top_ui::PadGlyphSet::Xbox,
    }
}

/// Each player card names the controller its pad rows use, wears that
/// pad's badges, and follows hot-plug: unplugged, it stays on the card as
/// disconnected; plugged back into the same slot, it is connected again.
/// Nothing restarts and no binding changes.
#[test]
fn player_cards_follow_hot_plug_without_touching_bindings() {
    use top_runtime::input::Button;
    let scratch = Scratch::new("controls-hot-plug");
    let mut app = desktop(&scratch.0.join("config"));
    open_global_controls(&mut app);
    let before = app.config.settings.bindings.clone();
    assert!(app.set_connected_pads(vec![stick(), second_pad()]));
    assert!(
        !app.set_connected_pads(vec![stick(), second_pad()]),
        "no change"
    );
    let page = app.controls_page();
    assert_eq!(page.players.len(), 2);
    assert_eq!(page.players[0].slot, Some(0));
    assert_eq!(page.players[0].pad, Some(stick()));
    assert_eq!(page.players[1].pad, Some(second_pad()));
    // South on a shape-labelled pad is the cross; the text stays positional.
    let south = &page.ports[0].rows[md_row(Button::B)];
    assert_eq!(south.badge.as_deref(), Some("×"));
    assert!(south.controller.as_deref().unwrap().contains("South"));

    assert!(app.set_connected_pads(vec![stick()]));
    let page = app.controls_page();
    let unplugged = page.players[1].pad.as_ref().unwrap();
    assert!(!unplugged.connected);
    assert_eq!(page.players[1].slot, Some(1));
    assert!(app.set_connected_pads(vec![stick(), second_pad()]));
    assert!(
        app.controls_page().players[1]
            .pad
            .as_ref()
            .unwrap()
            .connected
    );
    assert_eq!(app.config.settings.bindings, before);
}

/// "Assign by press" from synthetic pad presses: a key is ignored, the
/// first controller button gives that controller to the waiting player,
/// and the player who had it takes the other one. Keys stay put.
#[test]
fn assign_by_press_moves_the_player_to_the_pressed_controller() {
    use top_runtime::input::{Binding, Button, Port};
    let scratch = Scratch::new("controls-assign");
    let mut app = desktop(&scratch.0.join("config"));
    open_global_controls(&mut app);
    app.set_connected_pads(vec![stick(), second_pad()]);
    app.settings_window.listen_for_pad(1);
    assert!(
        !app.take_capture(&[Control::Key(0x04)]),
        "keys do not assign"
    );
    assert_eq!(app.settings_window.assigning_pad(), Some(1));
    assert!(app.take_capture(&[Control::Gamepad(0, Button::B)]));
    assert_eq!(app.settings_window.assigning_pad(), None);
    let bindings = &app.config.settings.bindings;
    let has = |control, port, button| bindings.contains(&Binding::new(control, port, button));
    assert!(has(Control::Gamepad(0, Button::B), Port::Two, Button::B));
    assert!(has(Control::Gamepad(1, Button::B), Port::One, Button::B));
    assert!(
        has(Control::Key(0x28), Port::One, Button::Start),
        "keys stay"
    );
    let page = app.controls_page();
    assert_eq!(page.players[0].slot, Some(1));
    assert_eq!(page.players[1].slot, Some(0));
    assert_eq!(page.players[1].pad, Some(stick()));

    // Escape while listening changes nothing.
    let after = app.config.settings.bindings.clone();
    app.settings_window.listen_for_pad(0);
    assert!(app.take_capture(&[Control::Key(0x29)]));
    assert_eq!(app.settings_window.assigning_pad(), None);
    assert_eq!(app.config.settings.bindings, after);
}

/// Swap players exchanges the two ports' controllers, keys untouched.
#[test]
fn swap_players_exchanges_controllers() {
    use top_runtime::input::{Binding, Button, Port};
    let scratch = Scratch::new("controls-swap");
    let mut app = desktop(&scratch.0.join("config"));
    open_global_controls(&mut app);
    app.binding_edit(BindingEdit::SwapPlayers(0, 1));
    let bindings = &app.config.settings.bindings;
    let has = |control, port, button| bindings.contains(&Binding::new(control, port, button));
    assert!(has(
        Control::Gamepad(1, Button::Start),
        Port::One,
        Button::Start
    ));
    assert!(has(
        Control::Gamepad(0, Button::Start),
        Port::Two,
        Button::Start
    ));
    assert!(!has(
        Control::Gamepad(0, Button::Start),
        Port::One,
        Button::Start
    ));
    assert!(has(Control::Key(0x28), Port::One, Button::Start));
    app.binding_edit(BindingEdit::SwapPlayers(1, 0));
    assert!(app.config.settings.bindings.contains(&Binding::new(
        Control::Gamepad(0, Button::Start),
        Port::One,
        Button::Start
    )));
}

/// "Set up all buttons" through the shell's capture path: each answer
/// binds the waiting row and the next row waits; Escape ends the setup and
/// keeps what was set.
#[test]
fn guided_setup_captures_in_turn_and_escape_cancels() {
    use top_runtime::input::{Binding, Port};
    let scratch = Scratch::new("controls-guided");
    let mut app = desktop(&scratch.0.join("config"));
    open_global_controls(&mut app);
    let rows = app.controls_page().ports[0].rows.clone();
    app.settings_window.start_guided_setup(0, &rows);
    let first = app.settings_window.capturing().expect("first row waits");
    assert!(!rows[first.row].inactive);
    let z = Control::Key(0x1d);
    assert!(app.take_capture(&[z]));
    let second = app.settings_window.capturing().expect("next row waits");
    assert!(second.row > first.row);
    assert!(app.settings_window.guided_setup().is_some());
    assert!(app.take_capture(&[Control::Key(0x29)]));
    assert!(app.settings_window.guided_setup().is_none());
    assert_eq!(app.settings_window.capturing(), None);
    let button = crate::library::ROWS[first.row].0;
    assert!(
        app.config
            .settings
            .bindings
            .contains(&Binding::new(z, Port::One, button))
    );
}

/// A capture that takes a key from another row leaves a conflict: Swap
/// gives that row the captured row's old key; Keep both puts the key on
/// both rows.
#[test]
fn conflicts_resolve_by_swap_or_keep_both() {
    use top_runtime::input::{Binding, Button, Port};
    let scratch = Scratch::new("controls-conflict");
    let mut app = desktop(&scratch.0.join("config"));
    open_global_controls(&mut app);
    let owner = |app: &Desktop, control: Control| {
        app.config
            .settings
            .bindings
            .iter()
            .find(|binding| binding.control == control)
            .map(|binding| (binding.port, binding.button))
            .unwrap()
    };
    let up = BindingTarget {
        port: 0,
        row: md_row(Button::Up),
    };
    let s_key = Control::Key(0x16);
    let up_key = Control::Key(0x52);
    let (port, button) = owner(&app, s_key);
    assert_ne!(button, Button::Up);
    app.capture(up, s_key);
    let conflict = app.controls_page().conflict.expect("S left its row");
    assert!(conflict.can_swap, "Up had the Up arrow to give");
    app.binding_edit(BindingEdit::ResolveConflict(
        top_ui::settings::ConflictChoice::Swap,
    ));
    assert!(app.controls_page().conflict.is_none());
    let bindings = &app.config.settings.bindings;
    assert!(bindings.contains(&Binding::new(s_key, Port::One, Button::Up)));
    assert!(bindings.contains(&Binding::new(up_key, port, button)));

    let d_key = Control::Key(0x07);
    let (port, button) = owner(&app, d_key);
    app.capture(up, d_key);
    assert!(app.controls_page().conflict.is_some());
    app.binding_edit(BindingEdit::ResolveConflict(
        top_ui::settings::ConflictChoice::KeepBoth,
    ));
    let bindings = &app.config.settings.bindings;
    assert!(bindings.contains(&Binding::new(d_key, Port::One, Button::Up)));
    assert!(bindings.contains(&Binding::new(d_key, port, button)));
    assert!(app.controls_page().conflict.is_none());
}

/// Test mode: the last press lights the rows it presses and its player's
/// card; Escape ends test mode and the light.
#[test]
fn test_mode_lights_the_rows_of_the_last_press() {
    use top_runtime::input::Button;
    let scratch = Scratch::new("controls-test-mode");
    let mut app = desktop(&scratch.0.join("config"));
    open_global_controls(&mut app);
    app.settings_window.start_test_mode();
    assert!(app.take_capture(&[Control::Gamepad(0, Button::Start)]));
    let page = app.controls_page();
    assert!(page.ports[0].rows[md_row(Button::Start)].pressed);
    assert!(!page.ports[0].rows[md_row(Button::Up)].pressed);
    assert!(page.players[0].active);
    assert!(!page.players[1].active);
    assert!(app.take_capture(&[Control::Key(0x29)]));
    assert!(!app.settings_window.testing_controls());
    assert!(!app.controls_page().ports[0].rows[md_row(Button::Start)].pressed);
}

/// Swap after Keep both loses nothing: a key kept on two rows and then
/// captured for a third leaves both; Swap gives the first its old row's
/// key beside what it has, and the second gets the captured key back.
#[test]
fn swap_after_keep_both_is_lossless() {
    use top_runtime::input::{Binding, Button, Port};
    let scratch = Scratch::new("controls-conflict-keep-swap");
    let mut app = desktop(&scratch.0.join("config"));
    open_global_controls(&mut app);
    let target = |button| BindingTarget {
        port: 0,
        row: md_row(button),
    };
    let s_key = Control::Key(0x16);
    let down_key = Control::Key(0x51);
    let has = |app: &Desktop, control, button| {
        app.config
            .settings
            .bindings
            .contains(&Binding::new(control, Port::One, button))
    };
    assert!(has(&app, s_key, Button::B));
    app.capture(target(Button::Up), s_key);
    app.binding_edit(BindingEdit::ResolveConflict(
        top_ui::settings::ConflictChoice::KeepBoth,
    ));
    assert!(has(&app, s_key, Button::Up) && has(&app, s_key, Button::B));

    // S now leaves both Up and B for Down, whose old key was the Down arrow.
    app.capture(target(Button::Down), s_key);
    let conflict = app.controls_page().conflict.expect("S left two rows");
    assert!(conflict.can_swap);
    app.binding_edit(BindingEdit::ResolveConflict(
        top_ui::settings::ConflictChoice::Swap,
    ));
    assert!(has(&app, s_key, Button::Down));
    assert!(
        has(&app, down_key, Button::Up),
        "the first row takes Down's key"
    );
    assert!(has(&app, s_key, Button::B), "the kept row gets S back");
    assert!(!has(&app, s_key, Button::Up));
}

/// Every way to edit the bindings of the running game or of the settings
/// page in front.
fn edit_every_binding(app: &mut Desktop) {
    app.living_room_assign(1, stick().id);
    app.living_room_swap(0, 1);
    app.assign_pad(0, second_pad().slot);
    app.binding_edit(BindingEdit::SwapPlayers(0, 1));
    let target = BindingTarget { port: 0, row: 0 };
    app.capture(target, Control::Key(0x04));
    app.binding_edit(BindingEdit::UseGlobal(target));
    app.binding_edit(BindingEdit::ResetGame);
    app.binding_edit(BindingEdit::Reset(1));
}

/// The `ColecoVision` declares its ports and uses `Layout::Declared` (ADR-0064
/// step 5). Its page and its edits write `input.` keys and touch no older
/// binding table.
#[test]
fn a_console_never_touches_the_bindings_of_its_stand_in_layout() {
    use top_ui::game_list::System;
    let scratch = Scratch::new("controls-no-input");
    let mut app = flow_running(&scratch, b'N');
    app.set_connected_pads(vec![stick(), second_pad()]);
    let mut opener = top_ui::UiBridge::default();
    let mut open = |app: &mut Desktop, system| {
        let mut frame = opener.run(
            top_ui::UiInput {
                size: [400, 300],
                scale: 1.,
                time: 0.,
                focused: true,
            },
            [],
            &mut |ui: &mut top_ui::Ui| {
                let response = ui.button("Settings");
                app.settings_window.open_controls_for(&response, system);
            },
        );
        frame.textures.clear();
    };
    let rows = |app: &Desktop| {
        let settings = &app.config.settings;
        Layout::ALL
            .iter()
            .copied()
            .map(|layout| {
                (
                    settings.bindings(layout).to_vec(),
                    settings.game_bindings(layout).clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let declared = |app: &Desktop| {
        let settings = &app.config.settings;
        let own = settings.game_options.values().flatten();
        settings
            .options
            .iter()
            .chain(own)
            .filter(|(key, _)| key.starts_with("input.coleco-hand."))
            .count()
    };
    let before = rows(&app);
    assert_eq!(declared(&app), 0);

    let game = app.game.as_mut().unwrap();
    game.family = top_content::Family::Coleco;
    game.hardware_family = game.family;
    open(&mut app, System::Coleco);
    assert_eq!(app.selected_settings_system(), Some(System::Coleco));
    assert_eq!(app.selected_layout(), Layout::Declared);
    assert_eq!(app.live_layout(), Layout::Declared);
    let page = app.controls_page();
    assert_eq!(page.ports.len(), 2);
    assert!(page.ports.iter().all(|port| port.rows.len() == 6));
    assert!(app.live_bindings().is_empty());
    app.assign_pad(0, second_pad().slot);
    app.capture(BindingTarget { port: 0, row: 0 }, Control::Key(0x04));
    assert!(declared(&app) > 0);
    edit_every_binding(&mut app);
    assert_eq!(rows(&app), before);

    // The same edits do write for a console that has an older layout.
    let game = app.game.as_mut().unwrap();
    game.family = top_content::Family::MegaDrive;
    game.hardware_family = game.family;
    open(&mut app, System::MegaDrive);
    assert_eq!(app.living_room_players().len(), 2);
    edit_every_binding(&mut app);
    assert_ne!(rows(&app), before);
    app.close().unwrap();
}

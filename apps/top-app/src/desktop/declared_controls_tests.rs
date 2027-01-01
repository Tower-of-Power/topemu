// SPDX-License-Identifier: MPL-2.0
/// A family with two ports and a knob on the console, which no session here
/// has: the page opens without one.
mod declared_double {
    use top_host_api::{
        DeviceControls, DevicePath,
        controls::{Axis, ControlKind, ControlSpec, Hint, Rest, Side},
    };
    use top_runtime::family::{DeviceDecl, FamilyRuntime, PortDecl};

    const fn control(
        key: &'static str,
        label: &'static str,
        kind: ControlKind,
        hint: Hint,
    ) -> ControlSpec {
        ControlSpec {
            key,
            label,
            kind,
            hint,
        }
    }

    const fn axis(slot: u8, rest: Rest) -> ControlKind {
        ControlKind::Absolute {
            slot,
            low: 0,
            high: 255,
            rest,
            travel: None,
        }
    }

    const HAND: DeviceControls = DeviceControls {
        key: "double-hand",
        controls: &[
            control(
                "fire",
                "Fire",
                ControlKind::Action {
                    bit: 0,
                    latching: false,
                },
                Hint::Pad(0),
            ),
            control(
                "tilt",
                "Tilt",
                axis(0, Rest::Springs(128)),
                Hint::Stick {
                    index: 0,
                    axis: Axis::X,
                },
            ),
            control(
                "gas",
                "Gas",
                axis(1, Rest::Springs(0)),
                Hint::Trigger(Side::Right),
            ),
        ],
        motors: &[],
    };

    const WHEEL: DeviceControls = DeviceControls {
        key: "double-wheel",
        controls: &[control(
            "turn",
            "Wheel",
            ControlKind::Relative {
                slot: 0,
                per_turn: 60,
            },
            Hint::Spin,
        )],
        motors: &[],
    };

    const CASE: DeviceControls = DeviceControls {
        key: "double-case",
        controls: &[control("speed", "Speed", axis(0, Rest::Stays), Hint::Knob)],
        motors: &[],
    };

    const fn device(
        id: u32,
        label: &'static str,
        controls: Option<&'static DeviceControls>,
    ) -> DeviceDecl {
        DeviceDecl {
            id,
            label,
            controls,
            keys: None,
        }
    }

    const DEVICES: &[DeviceDecl] = &[
        device(1, "Hand controller", Some(&HAND)),
        DeviceDecl {
            id: 2,
            label: "Steering wheel",
            controls: Some(&WHEEL),
            keys: Some(&top_session::A5200_KEYPAD),
        },
        device(0, "Nothing", None),
    ];

    pub const PORTS: &[PortDecl] = &[
        PortDecl {
            path: DevicePath::CONSOLE,
            label: "Console",
            devices: &[DeviceDecl {
                id: 0,
                label: "Console",
                controls: Some(&CASE),
                keys: None,
            }],
        },
        PortDecl {
            path: DevicePath::port(1),
            label: "Port 2",
            devices: DEVICES,
        },
        PortDecl {
            path: DevicePath::port(0),
            label: "Port 1",
            devices: DEVICES,
        },
        PortDecl {
            path: DevicePath::port(2),
            label: "Card slot",
            devices: &[DeviceDecl {
                id: 3,
                label: "Card",
                controls: None,
                keys: None,
            }],
        },
    ];

    struct Double;

    impl FamilyRuntime for Double {
        fn ports(&self) -> &'static [PortDecl] {
            PORTS
        }
    }

    /// The double in the place of a family that has a page of its own.
    pub static FAMILIES: &[(top_content::Family, &dyn FamilyRuntime)] =
        &[(top_content::Family::Odyssey2, &Double)];

    const MIXED_PORTS: &[PortDecl] = &[
        PortDecl {
            path: DevicePath::port(0),
            label: "First port",
            devices: &[
                device(1, "Joystick", None),
                device(2, "Hand controller", Some(&HAND)),
            ],
        },
        PortDecl {
            path: DevicePath::port(1),
            label: "Second port",
            devices: &[
                device(2, "Hand controller", Some(&HAND)),
                device(1, "Joystick", None),
            ],
        },
    ];

    /// A family where the device in the first port keeps its older controls.
    struct Mixed;

    impl FamilyRuntime for Mixed {
        fn ports(&self) -> &'static [PortDecl] {
            MIXED_PORTS
        }

        fn keeps_older_controls(&self) -> bool {
            true
        }
    }

    pub static MIXED: &[(top_content::Family, &dyn FamilyRuntime)] =
        &[(top_content::Family::Atari2600, &Mixed)];
}

/// Open the global Controls page of a system.
fn open_system_controls<I: input::InputProvider + Clone + 'static>(
    app: &mut Desktop<I>,
    system: top_ui::game_list::System,
) {
    let input = top_ui::UiInput {
        size: [400, 300],
        scale: 1.,
        time: 0.,
        focused: true,
    };
    let mut frame = UiBridge::default().run(input, [], |ui| {
        let opener = ui.button("Settings");
        app.settings_window.open_controls_for(&opener, system);
    });
    frame.textures.clear();
}

/// A desktop whose Controls page edits the double, for every game.
fn declared_desktop(root: &std::path::Path) -> Desktop {
    use top_ui::game_list::System;
    let mut app = desktop(root);
    open_system_controls(&mut app, System::Odyssey2);
    assert_eq!(app.selected_settings_system(), Some(System::Odyssey2));
    app.families = declared_double::FAMILIES;
    app
}

fn declared_row(app: &Desktop, port: usize, row: usize) -> top_ui::settings::BindingRow {
    app.controls_page().ports[port].rows[row].clone()
}

#[test]
fn odyssey_controls_show_two_players_and_a_localized_accessory_jack() {
    use top_session::odyssey::{CONSOLE_CONTROLS, PLAYER_CONTROLS, RIFLE_CONTROLS};
    use top_ui::game_list::System;

    let scratch = Scratch::new("odyssey-port-labels");
    let mut app = desktop(&scratch.0.join("config"));
    open_system_controls(&mut app, System::Odyssey);
    for language in top_i18n::installed() {
        let locale = top_i18n::LocaleSnapshot::for_tag(language.tag);
        app.bridge.set_locale(locale.clone());
        let page = app.controls_page();
        let players: Vec<_> = page
            .players
            .iter()
            .map(|card| (card.port, card.slot))
            .collect();
        assert_eq!(players, [(0, Some(0)), (1, Some(1))]);
        assert_eq!(page.ports.len(), 4);
        for number in [1_usize, 2] {
            let title = top_i18n::t!(locale => "controls-player-title", number = number);
            assert_eq!(page.ports[number - 1].title, title);
        }
        assert_eq!(page.ports[2].title, locale.t("settings-odyssey-accessory"));
        assert_eq!(page.ports[3].title, locale.t("settings-console-heading"));
        let devices = [
            PLAYER_CONTROLS,
            PLAYER_CONTROLS,
            RIFLE_CONTROLS,
            CONSOLE_CONTROLS,
        ];
        for (port, device) in page.ports.iter().zip(devices) {
            for control in device.controls {
                let id = format!("control-{}-{}", device.key, control.key);
                assert!(locale.has_message(&id), "{id}");
                let label = locale.t(&id);
                assert!(port.rows.iter().any(|row| row.action.contains(&label)), "{id}");
            }
        }
    }

    // The rifle's pump has a pad binding of its own. It stays put even
    // when the two players exchange their controllers.
    let pump = declared_row(&app, 2, 1).controller;
    assert!(pump.is_some());
    app.binding_edit(BindingEdit::SwapPlayers(0, 1));
    let page = app.controls_page();
    assert_eq!(page.players[0].slot, Some(1));
    assert_eq!(page.players[1].slot, Some(0));
    assert_eq!(page.ports[2].rows[1].controller, pump);
    app.assign_pad(0, 0);
    let page = app.controls_page();
    assert_eq!(page.players[0].slot, Some(0));
    assert_eq!(page.players[1].slot, Some(1));
    assert_eq!(page.ports[2].rows[1].controller, pump);
}

#[test]
fn a_declared_page_opens_without_a_game_and_other_pages_stay() {
    use top_ui::game_list::System;
    let scratch = Scratch::new("declared-page");
    let mut app = declared_desktop(&scratch.0.join("config"));
    assert!(app.game.is_none());
    let page = app.controls_page();
    let titles: Vec<_> = page.ports.iter().map(|port| port.title.as_str()).collect();
    assert_eq!(titles, ["Port 1", "Port 2", "Console"]);
    let actions = |port: usize| -> Vec<_> {
        page.ports[port]
            .rows
            .iter()
            .map(|row| row.action.as_str())
            .collect()
    };
    assert_eq!(actions(0), ["Fire", "Tilt: left", "Tilt: right", "Gas"]);
    assert_eq!(actions(2), ["Speed: counterclockwise", "Speed: clockwise"]);
    // The defaults of the runtime, each with the player of its port.
    let left = &page.ports[0].rows[1];
    let controller = left.controller.as_deref().unwrap();
    assert!(
        controller.contains("Controller 1 left stick: left"),
        "{controller}"
    );
    assert!(controller.contains("D-pad left"), "{controller}");
    assert!(left.keyboard.is_some() && left.analog);
    let second = page.ports[1].rows[1].controller.as_deref().unwrap();
    assert!(second.contains("Controller 2 left stick: left"), "{second}");
    // The console's knob starts without a source.
    assert_eq!(page.ports[2].rows[0].controller, None);
    let slots: Vec<_> = page
        .players
        .iter()
        .map(|card| (card.port, card.slot))
        .collect();
    assert_eq!(slots, [(0, Some(0)), (1, Some(1))]);

    open_system_controls(&mut app, System::MegaDrive);
    let page = app.controls_page();
    assert_eq!(page.ports[0].rows.len(), crate::library::ROWS.len());
    assert!(
        page.ports
            .iter()
            .all(|port| port.rows.iter().all(|row| !row.analog))
    );
}

/// A port whose device has declared controls takes its rows from them, and the
/// one beside it stays as it was. An edit reaches the rows of its own port.
#[test]
fn a_mixed_page_edits_the_rows_of_each_port() {
    use top_host_api::controls::{Axis, Side};
    use top_runtime::input::edit::HostMove;
    use top_ui::game_list::System;
    let scratch = Scratch::new("mixed-page");
    let mut app = desktop(&scratch.0.join("config"));
    app.config
        .settings
        .options
        .insert("a2600_port_2".into(), "paddles".into());
    app.families = &[];
    open_system_controls(&mut app, System::Atari2600);
    let before = app.controls_page();
    app.families = declared_double::MIXED;
    let page = app.controls_page();
    assert_eq!(page.ports.len(), before.ports.len());
    for (port, (now, old)) in page.ports.iter().zip(&before.ports).enumerate() {
        assert_eq!(now.device, old.device);
        if port != 1 {
            assert_eq!(format!("{now:?}"), format!("{old:?}"));
        }
    }
    assert_eq!(page.ports[1].title, "Second port");
    let actions: Vec<_> = page.ports[1].rows.iter().map(|row| &row.action).collect();
    assert_eq!(actions, ["Fire", "Tilt: left", "Tilt: right", "Gas"]);
    assert_eq!(page.options.len(), before.options.len());
    let slots = |app: &Desktop| -> Vec<_> {
        let players = app.controls_page().players;
        players.iter().map(|card| (card.port, card.slot)).collect()
    };
    assert_eq!(slots(&app), [(0, Some(0)), (1, Some(1))]);

    let first = app.config.settings.options.clone();
    let stored = |app: &Desktop| -> Vec<String> {
        let keys = app.config.settings.options.keys();
        keys.filter(|key| !first.contains_key(*key))
            .cloned()
            .collect()
    };

    // A stick moves a declared row, and no older one.
    let at = |port, row| BindingTarget { port, row };
    let push = HostMove::Stick {
        slot: 1,
        stick: Side::Right,
        axis: Axis::X,
        positive: true,
    };
    assert!(!app.capture_declared(at(0, 0), push));
    assert!(app.capture_declared(at(1, 2), push));
    let tilt = "input.double-hand.1.tilt";
    assert_eq!(stored(&app), [tilt]);

    // A button on an older row stays in the older table.
    let older = |app: &Desktop| -> Vec<String> {
        let rows = app.config.settings.bindings(Layout::Atari2600);
        let mut rows: Vec<_> = rows.iter().map(|row| format!("{row:?}")).collect();
        rows.sort(); // A reset puts its rows at the end.
        rows
    };
    let untouched = older(&app);
    app.capture(at(0, 0), Control::Gamepad(0, input::Button::X));
    let changed = older(&app);
    assert_ne!(changed, untouched);
    assert_eq!(stored(&app), [tilt]);

    // Each reset reaches one of the two.
    app.binding_edit(BindingEdit::Reset(1));
    assert_eq!(stored(&app), Vec::<String>::new());
    assert_eq!(older(&app), changed);
    app.binding_edit(BindingEdit::Reset(0));
    assert_eq!(older(&app), untouched);

    // The players exchange controllers, each in the rows of its own port.
    app.binding_edit(BindingEdit::SwapPlayers(0, 1));
    assert_eq!(slots(&app), [(0, Some(1)), (1, Some(0))]);
    assert!(
        app.config
            .settings
            .options
            .contains_key("input.double-hand.1.fire")
    );
    app.assign_pad(1, 1);
    assert_eq!(slots(&app), [(0, Some(0)), (1, Some(1))]);
}

#[test]
fn the_intellivision_page_shows_both_hand_controllers() {
    use top_ui::game_list::System;
    let scratch = Scratch::new("declared-intv");
    let mut app = desktop(&scratch.0.join("config"));
    open_system_controls(&mut app, System::Intellivision);
    let page = app.controls_page();
    let titles: Vec<_> = page.ports.iter().map(|port| port.title.as_str()).collect();
    assert_eq!(titles, ["Left controller", "Right controller"]);
    for port in &page.ports {
        // Two ways for each axis of the disc, and three buttons.
        assert_eq!(port.rows.len(), 7);
        assert!(port.rows.iter().all(|row| row.controller.is_some()));
    }
    let up = &page.ports[0].rows[2];
    assert_eq!(up.action, "Disc up and down: up");
    assert!(up.controller.as_deref().unwrap().contains("D-pad up"));
}

#[test]
fn the_atari_5200_page_shows_the_unit_of_each_port_and_its_start_key() {
    use crate::launch::a5200::{MODEL_KEY, PORT_KEYS};
    use top_host_api::controls::{Axis, Side};
    use top_runtime::input::edit::HostMove;
    use top_ui::game_list::System;
    let scratch = Scratch::new("declared-a5200");
    let mut app = desktop(&scratch.0.join("config"));
    let options = &mut app.config.settings.options;
    options.insert(PORT_KEYS[1].into(), "trakball".into());
    options.insert(PORT_KEYS[2].into(), "none".into());
    open_system_controls(&mut app, System::Atari5200);
    let page = app.controls_page();
    let actions = |port: usize| -> Vec<_> {
        page.ports[port]
            .rows
            .iter()
            .map(|row| row.action.as_str())
            .collect()
    };
    assert_eq!(page.ports.len(), 4);
    // Two ways for each axis of the stick, two buttons, Start and Pause.
    assert_eq!(actions(0).len(), 8);
    assert_eq!(actions(0)[6..], ["Start", "Pause"]);
    assert_eq!(actions(1).len(), 8);
    assert!(actions(1)[0].starts_with("Ball"), "{:?}", actions(1));
    assert!(actions(2).is_empty());
    let devices: Vec<_> = page
        .ports
        .iter()
        .filter_map(|port| port.device.as_deref())
        .collect();
    assert_eq!(devices, PORT_KEYS);
    assert_eq!(page.options.len(), 4);

    // Start takes another button, and no stick.
    let start = BindingTarget { port: 0, row: 6 };
    let pad = Control::Gamepad(0, input::Button::X);
    assert!(app.capture_declared(start, HostMove::Control(pad)));
    let push = HostMove::Stick {
        slot: 0,
        stick: Side::Left,
        axis: Axis::X,
        positive: true,
    };
    let stored = app.config.settings.options["input.a5200-keypad.0.start"].clone();
    assert!(stored.contains(r#"{"Gamepad":[0,"X"]}"#), "{stored}");
    assert!(app.capture_declared(start, push));
    assert_eq!(
        app.config.settings.options["input.a5200-keypad.0.start"],
        stored
    );

    let options = &mut app.config.settings.options;
    options.insert(MODEL_KEY.into(), "two".into());
    assert_eq!(app.controls_page().ports.len(), 2);
}

/// The paddles of a jack have their own rows, which follow the player's older
/// rows and are written only when the player changes one of them.
#[test]
fn the_atari_2600_page_shows_the_paddles_of_a_jack() {
    use top_ui::game_list::System;
    let scratch = Scratch::new("declared-a2600");
    let mut app = desktop(&scratch.0.join("config"));
    open_system_controls(&mut app, System::Atari2600);
    let sticks = app.controls_page();
    let options = &mut app.config.settings.options;
    options.insert("a2600_port_1".into(), "paddles".into());
    let page = app.controls_page();
    let actions: Vec<_> = page.ports[0].rows.iter().map(|row| &row.action).collect();
    assert_eq!(actions.len(), 6, "{actions:?}");
    assert!(actions[0].starts_with("First paddle"), "{actions:?}");
    assert_eq!(
        format!("{:?}", page.ports[1]),
        format!("{:?}", sticks.ports[1])
    );
    let paddle_rows = |app: &Desktop| -> Vec<String> {
        let options = app.config.settings.options.keys();
        let ours = options.filter(|key| key.starts_with("input.a2600-paddles."));
        ours.cloned().collect()
    };
    let keyboard = |app: &Desktop, row| declared_row(app, 0, row).keyboard;

    // An older row reaches the paddle, and the exchange of controllers writes
    // the older rows only.
    let before = keyboard(&app, 1);
    let moved = Control::Key(0x1d);
    let rows = app.config.settings.bindings_mut(Layout::Atari2600).unwrap();
    input::assign(rows, moved, input::Port::One, input::Button::Right);
    let followed = keyboard(&app, 1);
    assert_ne!(followed, before);
    app.binding_edit(BindingEdit::SwapPlayers(0, 1));
    let slots: Vec<_> = app
        .controls_page()
        .players
        .iter()
        .map(|card| (card.port, card.slot))
        .collect();
    assert_eq!(slots, [(0, Some(1)), (1, Some(0))]);
    assert_eq!(paddle_rows(&app), Vec::<String>::new());

    // A row of its own wins, and the other rows still follow.
    app.capture(BindingTarget { port: 0, row: 1 }, Control::Key(0x1b));
    assert_eq!(paddle_rows(&app), ["input.a2600-paddles.0.first-knob"]);
    let own = keyboard(&app, 1);
    let down = keyboard(&app, 3);
    let rows = app.config.settings.bindings_mut(Layout::Atari2600).unwrap();
    for (key, button) in [(0x05, input::Button::Right), (0x06, input::Button::Down)] {
        input::assign(rows, Control::Key(key), input::Port::One, button);
    }
    assert_eq!(keyboard(&app, 1), own);
    assert_ne!(keyboard(&app, 3), down);
    app.binding_edit(BindingEdit::Reset(0));
    assert_eq!(paddle_rows(&app), Vec::<String>::new());
}

#[test]
fn the_channel_f_page_shows_both_controllers_and_the_panel() {
    use top_ui::game_list::System;
    let scratch = Scratch::new("declared-channelf");
    let mut app = desktop(&scratch.0.join("config"));
    open_system_controls(&mut app, System::Channelf);
    let page = app.controls_page();
    let ports: Vec<_> = page
        .ports
        .iter()
        .map(|port| (port.title.as_str(), port.rows.len()))
        .collect();
    let expected = [
        ("Right controller", 8),
        ("Left controller", 8),
        ("Console", 5),
    ];
    assert_eq!(ports, expected);
    // Every switch of a controller has a button; only reset has none.
    for port in &page.ports[..2] {
        assert!(port.rows.iter().all(|row| row.controller.is_some()));
    }
}

#[test]
fn the_nintendo_64_page_shows_four_controllers_and_the_console() {
    use top_ui::game_list::System;
    let scratch = Scratch::new("declared-n64");
    let mut app = desktop(&scratch.0.join("config"));
    open_system_controls(&mut app, System::N64);
    let page = app.controls_page();
    let titles: Vec<_> = page.ports.iter().map(|port| port.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Controller port 1",
            "Controller port 2",
            "Controller port 3",
            "Controller port 4",
            "Console"
        ]
    );
    for port in &page.ports[..4] {
        assert!(port.rows.iter().all(|row| row.controller.is_some()));
    }
}

#[test]
fn a_declared_row_takes_a_stick_a_key_and_a_stick_button() {
    use top_host_api::controls::{Axis, Side};
    use top_runtime::input::{Button, edit::HostMove};
    let scratch = Scratch::new("declared-capture");
    let mut app = declared_desktop(&scratch.0.join("config"));
    let push = |positive| HostMove::Stick {
        slot: 0,
        stick: Side::Right,
        axis: Axis::Y,
        positive,
    };
    let at = |port, row| BindingTarget { port, row };
    // Tilt left, by the right stick pushed down: the axis is inverted.
    assert!(app.capture_declared(at(0, 1), push(true)));
    let shown = |app: &Desktop, row| declared_row(app, 0, row).controller.unwrap();
    assert!(shown(&app, 1).contains("right stick: down"));
    assert!(shown(&app, 2).contains("right stick: up"));
    assert!(!shown(&app, 1).contains("left stick"));
    assert!(shown(&app, 1).contains("D-pad left"), "the buttons stay");

    let stored = &app.config.settings.options["input.double-hand.0.tilt"];
    assert!(
        stored.contains("Stick") && stored.contains(r#""invert":true"#),
        "{stored}"
    );
    let runtime = crate::desktop::input_profiles::bindings(&app.config.settings, "any");
    assert!(
        runtime
            .declared
            .row(top_host_api::DevicePath::port(0), "double-hand", "tilt")
            .is_some_and(|row| !row.is_empty()),
        "the running game reads the same row"
    );

    app.capture(at(0, 0), Control::Gamepad(0, Button::R3));
    assert_eq!(shown(&app, 0), "Controller 1 Right stick");
    app.capture(at(0, 0), Control::Key(0x04));
    app.capture(at(0, 1), Control::Key(0x04));
    let fire = declared_row(&app, 0, 0);
    assert!(fire.warning.unwrap().contains("Tilt: left"));
    // Escape and Tab change nothing; Delete clears.
    let before = app.config.settings.options.clone();
    app.capture(at(0, 0), Control::Key(0x29));
    app.capture(at(0, 0), Control::Key(0x2b));
    assert_eq!(app.config.settings.options, before);
    app.capture(at(0, 0), Control::Key(0x4c));
    let fire = declared_row(&app, 0, 0);
    assert_eq!((fire.keyboard, fire.controller), (None, None));
    assert_eq!(
        app.config.settings.options["input.double-hand.0.fire"],
        "null"
    );

    app.binding_edit(BindingEdit::Reset(0));
    assert!(
        app.config
            .settings
            .options
            .keys()
            .all(|key| !key.starts_with("input.double-hand"))
    );
    assert!(shown(&app, 1).contains("left stick: left"));
}

#[test]
fn a_game_keeps_its_own_declared_rows() {
    use top_ui::game_list::System;
    let scratch = Scratch::new("declared-game");
    let mut app = desktop(&scratch.0.join("config"));
    let id = app.library.insert(listed_row(System::Odyssey2).unwrap());
    let key = "0".repeat(64);
    open_listed_settings(&mut app, id, &key);
    app.families = declared_double::FAMILIES;
    assert_eq!(app.controls_page().ports.len(), 3);
    assert!(declared_row(&app, 0, 0).overrides.is_none());

    let target = BindingTarget { port: 0, row: 0 };
    app.capture(target, Control::Key(0x05));
    assert!(declared_row(&app, 0, 0).overrides.is_some());
    let own = |app: &Desktop| app.config.settings.game_options.contains_key(&key);
    assert!(own(&app));
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.double-hand.0.fire")
    );
    app.binding_edit(BindingEdit::UseGlobal(target));
    assert!(declared_row(&app, 0, 0).overrides.is_none() && !own(&app));

    app.capture(target, Control::Key(0x05));
    app.binding_edit(BindingEdit::ResetGame);
    assert!(!own(&app));
}

#[test]
fn a_declared_port_shows_another_device_and_another_controller() {
    let scratch = Scratch::new("declared-devices");
    let mut app = declared_desktop(&scratch.0.join("config"));
    let catalog = app.controls_page().catalog;
    let choices: Vec<_> = catalog
        .choices
        .iter()
        .map(|choice| (choice.name, choice.ports))
        .collect();
    assert_eq!(
        choices,
        [("Steering wheel", &[0][..]), ("Steering wheel", &[1][..])]
    );
    app.binding_edit(BindingEdit::SelectPeripheral {
        port: 1,
        choice: Some(1),
    });
    let page = app.controls_page();
    assert_eq!(page.catalog.port, 1);
    let wheel = page.catalog.selected.unwrap();
    // Two ways to turn, and Start and Pause of its keypad.
    assert_eq!(wheel.rows.len(), 4);
    assert_eq!(wheel.rows[1].action, "Wheel: clockwise");
    let target = BindingTarget {
        port: top_ui::settings::PROFILE_BINDINGS,
        row: 0,
    };
    app.capture(target, Control::Key(0x06));
    assert!(
        app.config
            .settings
            .options
            .contains_key("input.double-wheel.1.turn")
    );

    app.binding_edit(BindingEdit::SwapPlayers(0, 1));
    let page = app.controls_page();
    let slots: Vec<_> = page.players.iter().map(|card| card.slot).collect();
    assert_eq!(slots, [Some(1), Some(0)]);
    let fire = page.ports[0].rows[0].controller.as_deref().unwrap();
    assert!(fire.contains("Controller 2"), "{fire}");
    // The other device of the port goes to the same controller.
    let wheel = page.catalog.selected.unwrap();
    let turn = wheel.rows[0].controller.as_deref().unwrap();
    assert!(turn.contains("Controller 1"), "{turn}");
}

/// The whole path of a stick: it moves while a row waits, the row takes it,
/// and the next row waits for a move of its own.
#[test]
fn a_guided_setup_takes_sticks_triggers_and_stick_buttons() {
    use std::sync::{Arc, Mutex};
    use top_runtime::input::{Button, Sticks, Triggers};
    use top_ui::game_list::System;
    #[derive(Clone, Default)]
    struct Pads(Arc<Mutex<(Sticks, Triggers)>>);
    impl input::InputProvider for Pads {
        fn poll(&mut self, _: u64, _: &mut dyn FnMut(input::ControlChange)) {}
        fn raw_sticks(&mut self) -> Sticks {
            self.0.lock().unwrap().0
        }
        fn raw_triggers(&mut self) -> Triggers {
            self.0.lock().unwrap().1
        }
    }
    let scratch = Scratch::new("declared-guided");
    let pads = Pads::default();
    let mut app = desktop_with_input(&scratch.0.join("config"), pads.clone());
    open_system_controls(&mut app, System::Odyssey2);
    app.families = declared_double::FAMILIES;
    let rows = app.controls_page().ports[0].rows.clone();
    app.settings_window.start_guided_setup(0, &rows);
    let waiting = |app: &Desktop<Pads>| app.settings_window.capturing().map(|target| target.row);

    assert!(!app.take_capture(&[]));
    assert!(app.take_capture(&[Control::Gamepad(0, Button::L3)]));
    assert_eq!(waiting(&app), Some(1));
    pads.0.lock().unwrap().0[0][2] = i16::MIN;
    assert!(app.take_capture(&[]));
    assert_eq!(waiting(&app), Some(2));
    // It is still held: that is no answer to the next row.
    assert!(!app.take_capture(&[]));
    pads.0.lock().unwrap().0[0][2] = 0;
    assert!(!app.take_capture(&[]));
    pads.0.lock().unwrap().0[0][2] = i16::MAX;
    assert!(app.take_capture(&[]));
    pads.0.lock().unwrap().1[0][1] = i16::MAX;
    assert!(app.take_capture(&[]));
    assert_eq!(waiting(&app), None);

    let rows = app.controls_page().ports[0].rows.clone();
    let shown: Vec<_> = rows
        .iter()
        .map(|row| row.controller.as_deref().unwrap())
        .collect();
    assert_eq!(shown[0], "Controller 1 Left stick");
    assert!(shown[1].contains("right stick: left"), "{shown:?}");
    assert!(shown[2].contains("right stick: right"), "{shown:?}");
    assert!(shown[3].contains("right trigger"), "{shown:?}");

    // Test mode lights what is held, and leaves the last one lit.
    let lit = |app: &Desktop<Pads>| -> Vec<usize> {
        let rows = app.controls_page().ports[0].rows.clone();
        (0..rows.len()).filter(|&row| rows[row].pressed).collect()
    };
    app.settings_window.start_test_mode();
    assert!(app.take_capture(&[]));
    assert_eq!(lit(&app), [2, 3]);
    assert!(!app.take_capture(&[]), "nothing new");
    *pads.0.lock().unwrap() = (Sticks::default(), Triggers::default());
    assert!(!app.take_capture(&[]));
    assert_eq!(lit(&app), [2, 3]);
    assert!(app.take_capture(&[Control::Gamepad(0, Button::L3)]));
    assert_eq!(lit(&app), [0]);
    assert!(app.take_capture(&[Control::Key(0x29)]));
    assert!(lit(&app).is_empty());

    // An older page does not take the new buttons.
    open_system_controls(&mut app, System::MegaDrive);
    let rows = app.controls_page().ports[0].rows.clone();
    app.settings_window.start_guided_setup(0, &rows);
    let first = waiting(&app);
    assert!(!app.take_capture(&[Control::Gamepad(0, Button::L3)]));
    assert_eq!(waiting(&app), first);
}

#[test]
fn the_panel_has_the_keys_of_the_devices_plugged_in() {
    use top_host_api::DevicePath;
    let paths = |devices| -> Vec<_> {
        let mut status = top_runtime::PortStatus::default();
        for (port, device) in status.devices.iter_mut().zip::<[Option<u32>; 2]>(devices) {
            *port = device;
        }
        declared_controls::plugged_keys(declared_double::PORTS, &status)
            .into_iter()
            .map(|(path, _)| path)
            .collect()
    };
    let (one, two) = (DevicePath::port(0), DevicePath::port(1));
    assert_eq!(paths([Some(2), Some(2)]), [one, two]);
    assert_eq!(paths([Some(1), Some(2)]), [two]);
    assert_eq!(paths([Some(0), None]), []);
}

#[test]
fn the_keys_of_a_second_pad_are_no_default_shortcut() {
    use top_ui::{Modifiers, shell::KeyboardShortcut};
    let shortcuts = top_ui::shell::Hotkeys::default();
    for usage in input::SECOND_PAD_KEYS {
        let key = top_platform_sdl::ui_key_for_usage(usage).unwrap();
        for modifiers in [Modifiers::NONE, Modifiers::SHIFT] {
            assert_eq!(
                shortcuts.action(KeyboardShortcut::new(modifiers, key)),
                None
            );
        }
    }
}

#[test]
fn the_adjustments_of_a_declared_control_are_stored() {
    use top_ui::{adjust::AdjustAction, calibration::Travel};
    let scratch = Scratch::new("declared-adjust");
    let mut app = declared_desktop(&scratch.0.join("config"));
    let rows = app.controls_page().ports[0].rows.clone();
    let offered: Vec<_> = rows.iter().map(|row| row.adjust).collect();
    assert_eq!(offered, [false, true, false, true], "once for a control");
    assert!(app.adjust_pass().is_none());
    app.binding_edit(BindingEdit::Adjust(BindingTarget { port: 0, row: 1 }));
    assert!(app.adjust_pass().is_some());

    let act = |app: &mut Desktop, action| {
        app.handle_adjust(declared_controls::AdjustActions {
            adjust: vec![action],
            calibration: None,
        });
    };
    act(&mut app, AdjustAction::Sensitivity(60));
    act(&mut app, AdjustAction::DeadZone(25));
    let stored = app.config.settings.options["input.double-hand.0.tilt"].clone();
    assert!(
        stored.contains(r#""sensitivity":60"#) && stored.contains(r#""dead_zone":25"#),
        "{stored}"
    );
    act(&mut app, AdjustAction::Reverse);
    let left = declared_row(&app, 0, 1).controller.unwrap();
    assert!(left.contains("left stick: right"), "{left}");
    // No game runs: there is nothing to put in the middle.
    act(&mut app, AdjustAction::Center);

    act(&mut app, AdjustAction::Calibrate);
    app.handle_adjust(declared_controls::AdjustActions {
        adjust: Vec::new(),
        calibration: Some((
            (0, top_host_api::controls::Side::Left),
            top_ui::calibration::CalibrationAction::Save(Travel {
                centre: [0, 0],
                min: [-20_000, -20_000],
                max: [20_000, 20_000],
            }),
        )),
    });
    assert_eq!(
        app.config.settings.options["stick.0.left.calibration"],
        "0,0,-20000,-20000,20000,20000"
    );
    act(&mut app, AdjustAction::Done);
    assert!(app.adjust_pass().is_none());
}

/// An older settings file can hold a stick's travel for one game.
#[test]
fn a_calibration_replaces_the_one_of_the_running_game() {
    use top_host_api::controls::Side;
    use top_ui::calibration::{CalibrationAction, Travel};
    const KEY: &str = "stick.0.left.calibration";
    let scratch = Scratch::new("declared-travel");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = counter(b'T');
    app.open(&write(&scratch.0, "game.bin", &rom)).unwrap();
    let running = game(&mut app).key.clone();
    let games = &mut app.config.settings.game_options;
    for (game, more) in [(running.as_str(), "other"), ("another", "more")] {
        let own = games.entry(game.to_owned()).or_default();
        own.insert(KEY.into(), "1,1,-9000,-9000,9000,9000".into());
        own.insert(more.into(), "kept".into());
    }
    let left = (0, Side::Left);
    app.store_stick(left, CalibrationAction::Cancel);
    assert!(app.config.settings.game_options[&running].contains_key(KEY));
    let travel = Travel {
        centre: [0, 0],
        min: [-20_000, -20_000],
        max: [20_000, 20_000],
    };
    app.store_stick(left, CalibrationAction::Save(travel));
    let settings = &app.config.settings;
    assert_eq!(settings.options[KEY], "0,0,-20000,-20000,20000,20000");
    assert!(!settings.game_options[&running].contains_key(KEY));
    assert_eq!(settings.game_options[&running]["other"], "kept");
    assert!(settings.game_options["another"].contains_key(KEY));
    app.close().unwrap();
}

#[test]
fn the_console_panel_has_what_stays() {
    use top_host_api::{DevicePath, controls::DeviceInput};
    use top_ui::console_panel::ConsoleLevel;
    let mut status = top_runtime::PortStatus::default();
    let rows = |status: &top_runtime::PortStatus| {
        declared_controls::console_rows(declared_double::PORTS, status, &[])
    };
    assert_eq!(rows(&status), [], "the machine reports no levels");
    let mut levels = DeviceInput::default();
    levels.axes[0] = 40;
    status.console = Some(levels);
    status.levels[0] = Some(DeviceInput::default());
    let shown = rows(&status);
    assert_eq!(shown.len(), 1, "a hand controller has nothing that stays");
    assert_eq!(
        (shown[0].path, shown[0].control, shown[0].value),
        (DevicePath::CONSOLE, "speed", 40)
    );
    assert_eq!(shown[0].level, ConsoleLevel::Knob { low: 0, high: 255 });
}

#[test]
fn only_a_plugged_light_probe_takes_the_pointer() {
    use top_host_api::{
        DevicePath,
        controls::{ControlKind, ControlSpec, DeviceControls, Hint, Rest},
    };
    use top_runtime::{
        PortStatus,
        family::{DeviceDecl, PortDecl},
    };
    const PROBE: DeviceControls = DeviceControls {
        key: "probe",
        controls: &[ControlSpec {
            key: "light",
            label: "Light",
            kind: ControlKind::Absolute {
                slot: 0,
                low: 0,
                high: 65_535,
                rest: Rest::Springs(0),
                travel: None,
            },
            hint: Hint::Light,
        }],
        motors: &[],
    };
    const PORTS: &[PortDecl] = &[PortDecl {
        path: DevicePath::port(2),
        label: "Port 3",
        devices: &[
            DeviceDecl {
                id: 0,
                label: "Nothing",
                controls: None,
                keys: None,
            },
            DeviceDecl {
                id: 7,
                label: "Probe",
                controls: Some(&PROBE),
                keys: None,
            },
        ],
    }];
    for (plugged, takes) in [(None, false), (Some(0), false), (Some(7), true)] {
        let mut status = PortStatus::default();
        status.devices[2] = plugged;
        assert_eq!(
            super::declared_controls::measures_light(PORTS, &status),
            takes
        );
    }
}

#[test]
fn a_pak_with_a_motor_has_its_strength_on_the_page_of_its_controller() {
    use top_ui::{
        game_list::System,
        settings::{Vibration, VibrationEdit},
    };
    let scratch = Scratch::new("declared-vibration");
    let mut app = desktop(&scratch.0.join("config"));
    let id = app.library.insert(listed_row(System::N64).unwrap());
    let game = "0".repeat(64);
    let rows = |app: &Desktop| app.controls_page().vibration;
    let row = |port, strength, overrides| Vibration {
        port,
        unit: Some("Rumble Pak".into()),
        strength,
        overrides,
        testable: true,
    };
    open_system_controls(&mut app, System::N64);
    let every: Vec<_> = (0..4).map(|port| row(port, 100, None)).collect();
    assert_eq!(rows(&app), every);

    let key = "input.n64-rumble-pak.1-1.vibration";
    let set = |strength| BindingEdit::Vibration(1, VibrationEdit::Strength(strength));
    app.binding_edit(set(40));
    assert_eq!(app.config.settings.options[key], "40");
    assert_eq!(rows(&app)[1], row(1, 40, None));
    app.binding_edit(BindingEdit::Vibration(1, VibrationEdit::Test));
    assert_eq!(app.motors.testing(), Some((1, [26_214, 0])));

    // A game has its own strength until it follows the global one again.
    open_listed_settings(&mut app, id, &game);
    app.binding_edit(set(70));
    assert_eq!(app.config.settings.game_options[&game][key], "70");
    assert_eq!(rows(&app)[1], row(1, 70, Some(40)));
    app.binding_edit(BindingEdit::Vibration(1, VibrationEdit::UseGlobal));
    assert_eq!(rows(&app)[1], row(1, 40, None));
    assert!(!app.config.settings.game_options.contains_key(&game));

    // The defaults of a port have the strength too.
    open_system_controls(&mut app, System::N64);
    app.binding_edit(BindingEdit::Reset(1));
    assert_eq!(rows(&app), every);
    assert!(!app.config.settings.options.contains_key(key));
}

#[test]
fn coleco_roller_shows_both_axes_before_launch_and_enables_mouse_when_plugged() {
    use std::num::NonZeroU64;
    use top_core::coleco::{Cartridge, Config as ConsoleConfig, ControllerBay, Roller};
    use top_runtime::{MonotonicClock, Runtime, launch::coleco::CONTROLLERS_KEY};
    use top_session::{ColecoSession, coleco::ColecoBoot};
    use top_ui::game_list::System;

    let scratch = Scratch::new("coleco-roller");
    let mut app = flow_running(&scratch, b'R');
    app.config
        .settings
        .options
        .insert(CONTROLLERS_KEY.into(), "roller".into());
    open_system_controls(&mut app, System::Coleco);
    let page = app.controls_page();
    assert_eq!(page.ports[0].rows.len(), 10);
    assert!(
        page.ports[0].rows[6..]
            .iter()
            .all(|row| row.analog && row.keyboard.is_some())
    );
    assert_eq!(page.ports[1].rows.len(), 6);
    assert_eq!(page.keys.len(), 2);

    // Capture follows the live ports even if the next launch uses a different device.
    for (controllers, captures) in [
        (ControllerBay::default(), false),
        (ControllerBay::Roller(Roller::RELEASED), true),
    ] {
        let runtime = Runtime::spawn(MonotonicClock::default(), None, move |_| {
            let boot = ColecoBoot {
                config: ConsoleConfig {
                    controllers,
                    ..ConsoleConfig::default()
                },
                firmware: Some(vec![0; 8192].into()),
                cartridge: Cartridge::Empty,
            };
            Ok(ColecoSession::boot(boot, NonZeroU64::MIN).unwrap())
        })
        .unwrap();
        let running = game(&mut app);
        running.family = top_content::Family::Coleco;
        running.hardware_family = running.family;
        running.core = crate::GameRuntime::new(runtime);
        assert_eq!(app.relative_mouse(), captures);
    }
}

#[test]
fn declared_keys_appear_on_the_page_without_a_session() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("declared-keys-page");
    let mut app = desktop(&scratch.0.join("config"));
    assert!(app.game.is_none());

    // Intellivision opens without a session and offers both 12-key pads.
    open_system_controls(&mut app, System::Intellivision);
    let page = app.controls_page();
    assert_eq!(page.keys.len(), 2);
    assert_eq!(page.keys[0].port, 0);
    assert_eq!(page.keys[0].rows.len(), 12);
    assert_eq!(page.keys[0].row_offset, page.ports[0].rows.len());
    assert_eq!(page.keys[1].port, 1);
    assert_eq!(page.keys[1].rows.len(), 12);
    assert!(page.keys[0].rows[0].keyboard.is_some());
    assert!(page.keys[1].rows[0].keyboard.is_some());
    assert_ne!(page.keys[0].rows[0].keyboard, page.keys[1].rows[0].keyboard);
    assert!(!page.keys[0].rows[0].analog);

    // ColecoVision opens without a session and offers both 12-key pads.
    open_system_controls(&mut app, System::Coleco);
    let page = app.controls_page();
    assert_eq!(page.keys.len(), 2);
    assert_eq!(page.keys[0].rows.len(), 12);
    assert_eq!(page.keys[1].rows.len(), 12);

    // Atari 5200 skips Disconnected jacks and exposes 15 keys for plugged jacks.
    app.config
        .settings
        .options
        .insert(crate::launch::a5200::PORT_KEYS[2].into(), "none".into());
    open_system_controls(&mut app, System::Atari5200);
    let page = app.controls_page();
    let keyed_ports: Vec<_> = page.keys.iter().map(|section| section.port).collect();
    assert_eq!(keyed_ports, [0, 1, 3]);
    assert!(page.keys.iter().all(|section| section.rows.len() == 15));
}

#[test]
fn declared_key_bindings_and_key_settings_round_trip_to_disk() {
    use top_host_api::DevicePath;
    use top_runtime::config::ConfigFile;
    use top_runtime::input::{Button, KeyLayout, TypingStart, layout_key, picker_key, typing_key};
    use top_ui::game_list::System;

    let scratch = Scratch::new("declared-keys-disk");
    let config_path = scratch.0.join("config");
    let mut app = desktop(&config_path);
    open_system_controls(&mut app, System::Intellivision);
    let row_offset = app.controls_page().keys[1].row_offset;
    let target = BindingTarget {
        port: 1,
        row: row_offset,
    };
    let legacy_key = "input.jag-keypad.0.16".to_owned();
    let md_before = app.config.settings.bindings(Layout::MegaDrive).to_vec();
    app.config
        .settings
        .options
        .insert(legacy_key.clone(), r#"{"Key":30}"#.into());
    app.config
        .settings
        .options
        .insert("input.future-pad.9.unknown-key".into(), "nonsense".into());
    app.config.settings.options.insert(
        layout_key(DevicePath::port(1), "intv-hand"),
        "character".into(),
    );
    app.config
        .settings
        .options
        .insert(typing_key(DevicePath::port(1), "intv-hand"), "start".into());
    app.config.settings.options.insert(
        picker_key(DevicePath::port(1), "intv-hand"),
        r#"{"Gamepad":[1,"R3"]}"#.into(),
    );
    app.capture(target, Control::Key(0x04));
    assert!(
        app.config
            .settings
            .options
            .contains_key("input.intv-hand.1.digit-1")
    );
    app.config.save().unwrap();

    let reloaded = ConfigFile::open(config_path.join("config.toml")).unwrap();
    assert_eq!(reloaded.settings.bindings(Layout::MegaDrive), md_before);
    assert_eq!(
        reloaded
            .settings
            .options
            .get(&legacy_key)
            .map(String::as_str),
        Some(r#"{"Key":30}"#)
    );
    let runtime = crate::desktop::input_profiles::bindings(&reloaded.settings, "any");
    assert_eq!(
        runtime
            .declared
            .row(DevicePath::port(1), "intv-hand", "digit-1"),
        Some(&[top_runtime::input::HostSource::Control(Control::Key(0x04))][..])
    );
    assert_eq!(
        runtime
            .declared
            .key_layout(DevicePath::port(1), "intv-hand"),
        KeyLayout::Character
    );
    assert_eq!(
        runtime
            .declared
            .typing_start(DevicePath::port(1), "intv-hand"),
        TypingStart::Start
    );
    assert_eq!(
        runtime.declared.picker(DevicePath::port(1), "intv-hand"),
        Some(Some(Control::Gamepad(1, Button::R3)))
    );

    // Reset clears both the rebound key and the layout/typing/picker metadata.
    app.binding_edit(BindingEdit::Reset(1));
    for key in [
        "input.intv-hand.1.digit-1",
        "input.intv-hand.1.layout",
        "input.intv-hand.1.typing",
        "input.intv-hand.1.picker",
    ] {
        assert!(
            !app.config.settings.options.contains_key(key),
            "Reset should clear {key}"
        );
    }

    // Per-game override and UseGlobal work on declared key rows.
    let id = app
        .library
        .insert(listed_row(System::Intellivision).unwrap());
    let game_key = "1".repeat(64);
    open_listed_settings(&mut app, id, &game_key);
    app.capture(target, Control::Key(0x05));
    assert!(app.controls_page().keys[1].rows[0].overrides.is_some());
    app.binding_edit(BindingEdit::UseGlobal(target));
    assert!(app.controls_page().keys[1].rows[0].overrides.is_none());
    assert!(!app.config.settings.game_options.contains_key(&game_key));
}

mod keys_only_double {
    use top_host_api::{
        DeviceKeys, DevicePath,
        controls::Hint,
        keys::{Cap, KeySize, KeySpec},
    };
    use top_runtime::family::{DeviceDecl, FamilyRuntime, PortDecl};

    const TEST_KBD: DeviceKeys = DeviceKeys {
        key: "test-kbd",
        size: KeySize::Wide,
        rows: &[&[
            Cap::Key {
                mark: "1",
                code: 0,
                width: 4,
            },
            Cap::Key {
                mark: "A",
                code: 1,
                width: 4,
            },
        ]],
        keys: &[
            KeySpec {
                code: 0,
                key: "digit-1",
                label: "1",
                usage: [0x1e, 0],
                hint: Hint::None,
                quick: true,
                modifier: false,
            },
            KeySpec {
                code: 1,
                key: "a",
                label: "A",
                usage: [0x04, 0],
                hint: Hint::None,
                quick: false,
                modifier: false,
            },
        ],
        characters: &[top_host_api::keys::Stroke {
            character: 'a',
            code: 1,
            with: None,
        }],
        serial: false,
        tap: 1,
    };

    const PORTS: &[PortDecl] = &[
        PortDecl {
            path: DevicePath::CONSOLE,
            label: "Console",
            devices: &[DeviceDecl {
                id: 0,
                label: "Console keyboard",
                controls: None,
                keys: Some(&TEST_KBD),
            }],
        },
        PortDecl {
            path: DevicePath::port(0),
            label: "Port 1",
            devices: &[
                DeviceDecl {
                    id: 0,
                    label: "Disconnected",
                    controls: None,
                    keys: None,
                },
                DeviceDecl {
                    id: 1,
                    label: "External keyboard",
                    controls: None,
                    keys: Some(&TEST_KBD),
                },
            ],
        },
    ];

    struct KeysOnly;
    impl FamilyRuntime for KeysOnly {
        fn ports(&self) -> &'static [PortDecl] {
            PORTS
        }
    }

    pub static FAMILIES: &[(top_content::Family, &dyn FamilyRuntime)] =
        &[(top_content::Family::Odyssey2, &KeysOnly)];
}

#[test]
fn a_keys_only_console_device_gets_a_section_without_a_session() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("keys-only-page");
    let mut app = desktop(&scratch.0.join("config"));
    open_system_controls(&mut app, System::Odyssey2);
    app.families = keys_only_double::FAMILIES;

    let page = app.controls_page();
    let titles: Vec<_> = page.ports.iter().map(|port| port.title.as_str()).collect();
    assert_eq!(titles, ["Port 1", "Console"]);
    assert!(page.ports[1].rows.is_empty());
    // Console gets its own KeySection with both quick and non-quick default keys,
    // plus typing-start (H11) and keyboard-layout (H12–H13) controls.
    let console = page.keys.iter().find(|section| section.port == 1).unwrap();
    assert_eq!(console.rows.len(), 2);
    assert!(console.rows[0].keyboard.is_some());
    assert!(console.rows[1].keyboard.is_some());
    assert_eq!(console.typing_start, Some(false));
    assert_eq!(
        console.layout,
        Some(top_ui::settings::KeyLayoutChoice::Position)
    );

    // Switching keyboard layout persists `input.test-kbd.console.layout` and
    // updates the page immediately (H16).
    app.binding_edit(BindingEdit::SetKeyLayout {
        port: 1,
        layout: top_ui::settings::KeyLayoutChoice::Character,
    });
    assert_eq!(
        app.config.settings.options["input.test-kbd.console.layout"],
        "character"
    );
    let page = app.controls_page();
    let console = page.keys.iter().find(|section| section.port == 1).unwrap();
    assert_eq!(
        console.layout,
        Some(top_ui::settings::KeyLayoutChoice::Character)
    );
    app.binding_edit(BindingEdit::SetKeyLayout {
        port: 1,
        layout: top_ui::settings::KeyLayoutChoice::Position,
    });
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.test-kbd.console.layout")
    );

    // Capturing the non-quick key on Console stores `input.test-kbd.console.a`.
    app.capture(BindingTarget { port: 1, row: 1 }, Control::Key(0x05));
    assert!(
        app.config
            .settings
            .options
            .contains_key("input.test-kbd.console.a")
    );
    app.capture(BindingTarget { port: 1, row: 1 }, Control::Key(0x4c));
    assert_eq!(
        app.config.settings.options["input.test-kbd.console.a"],
        "null"
    );
    app.binding_edit(BindingEdit::Reset(1));
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.test-kbd.console.a")
    );

    // Keys-only peripheral on Port 1 appears in the peripheral picker.
    assert_eq!(page.catalog.choices.len(), 1);
    assert_eq!(page.catalog.choices[0].name, "External keyboard");
    app.binding_edit(BindingEdit::SelectPeripheral {
        port: 0,
        choice: Some(0),
    });
    let page = app.controls_page();
    let picked = page
        .keys
        .iter()
        .find(|section| section.port == top_ui::settings::PROFILE_BINDINGS)
        .unwrap();
    assert_eq!(picked.rows.len(), 2);
}

#[test]
fn non_declared_and_keyless_systems_have_no_key_sections() {
    use top_ui::game_list::System;
    let scratch = Scratch::new("keyless-pages");
    let mut app = desktop(&scratch.0.join("config"));
    for system in [System::MegaDrive, System::N64, System::Channelf] {
        open_system_controls(&mut app, system);
        assert!(
            app.controls_page().keys.is_empty(),
            "{system:?} should have no declared key sections"
        );
    }
}

/// Every declared `DeviceKeys` satisfies K7 and K8 (ADR-0067 §1): valid table,
/// no quick key collides with a default shortcut or with a default control key
/// of the same system.
#[test]
fn every_declared_device_keys_passes_k7_and_k8() {
    use std::collections::BTreeSet;
    use top_runtime::family::FAMILIES;
    use top_ui::{Modifiers, shell::KeyboardShortcut};

    let shortcuts = top_ui::shell::Hotkeys::default();

    for &(family, runtime) in FAMILIES {
        let ports = runtime.ports();
        let default_plugged: Vec<_> = ports
            .iter()
            .filter_map(|port| Some((port.path, port.devices.first()?)))
            .collect();
        let mut system_control_keys = BTreeSet::new();
        // Mixed families keep their pad defaults in the legacy layout table,
        // so include those host keys in the K8 quick-key collision check too.
        if runtime.keeps_older_controls() {
            let layout = super::controls::input_layout_or_default(Some(family));
            for binding in layout.defaults() {
                if let Control::Key(usage) = binding.control {
                    system_control_keys.insert(usage);
                }
            }
        }
        for &(path, _) in &default_plugged {
            for sources in top_runtime::input::edit::default_sources(&default_plugged, path, &[]) {
                for by in
                    top_runtime::input::edit::moves(&sources, top_runtime::input::edit::Way::High)
                        .into_iter()
                        .chain(top_runtime::input::edit::moves(
                            &sources,
                            top_runtime::input::edit::Way::Low,
                        ))
                {
                    if let top_runtime::input::edit::HostMove::Control(Control::Key(usage)) = by {
                        system_control_keys.insert(usage);
                    }
                }
            }
        }
        for port in ports {
            for device in port.devices {
                let Some(keys) = device.keys else {
                    continue;
                };
                assert_eq!(keys.validate(), Ok(()), "{family:?} {} failed K7", keys.key);
                for key in keys.keys.iter().filter(|key| key.quick) {
                    for usage in key.usage.into_iter().filter(|&usage| usage != 0) {
                        assert!(
                            !system_control_keys.contains(&usage),
                            "K8: {family:?} {}.{} quick default {usage:#04x} collides with a control key",
                            keys.key,
                            key.key
                        );
                        if let Some(ui_key) = top_platform_sdl::ui_key_for_usage(usage) {
                            assert_eq!(
                                shortcuts.action(KeyboardShortcut::new(Modifiers::NONE, ui_key)),
                                None,
                                "K8: {family:?} {}.{} quick default {usage:#04x} collides with a hotkey",
                                keys.key,
                                key.key
                            );
                        }
                    }
                }
            }
        }
    }
    // Standalone key tables not yet wired through `FamilyRuntime::ports`.
    for keys in [&top_session::jag::KEYPAD] {
        assert_eq!(keys.validate(), Ok(()), "{} failed K7", keys.key);
        for key in keys.keys.iter().filter(|key| key.quick) {
            for usage in key.usage.into_iter().filter(|&usage| usage != 0) {
                if let Some(ui_key) = top_platform_sdl::ui_key_for_usage(usage) {
                    assert_eq!(
                        shortcuts.action(KeyboardShortcut::new(Modifiers::NONE, ui_key)),
                        None,
                        "K8: {}.{} quick default {usage:#04x} collides with a hotkey",
                        keys.key,
                        key.key
                    );
                }
            }
        }
    }
}

mod card_double {
    use top_content::{ContentId, Family};
    use top_host_api::{
        DeviceKeys, DevicePath,
        controls::Hint,
        keys::{Cap, KeySize, KeySpec},
    };
    use top_runtime::family::{DeviceDecl, FamilyRuntime, KeyNames, PortDecl};

    const KEYS: DeviceKeys = DeviceKeys {
        key: "card-pad",
        size: KeySize::Pad,
        rows: &[&[
            Cap::Key {
                mark: "1",
                code: 1,
                width: 4,
            },
            Cap::Key {
                mark: "2",
                code: 2,
                width: 4,
            },
        ]],
        keys: &[
            KeySpec {
                code: 1,
                key: "digit-1",
                label: "1",
                usage: [0x1e, 0x59],
                hint: Hint::None,
                quick: true,
                modifier: false,
            },
            KeySpec {
                code: 2,
                key: "digit-2",
                label: "2",
                usage: [0x1f, 0x5a],
                hint: Hint::None,
                quick: true,
                modifier: false,
            },
        ],
        characters: &[],
        serial: false,
        tap: 1,
    };
    const PORTS: &[PortDecl] = &[
        PortDecl {
            path: DevicePath::port(0),
            label: "Port 1",
            devices: &[DeviceDecl {
                id: 0,
                label: "Card pad",
                controls: None,
                keys: Some(&KEYS),
            }],
        },
        PortDecl {
            path: DevicePath::port(1),
            label: "Port 2",
            devices: &[DeviceDecl {
                id: 0,
                label: "Card pad",
                controls: None,
                keys: Some(&KEYS),
            }],
        },
    ];
    struct CardFamily;
    impl FamilyRuntime for CardFamily {
        fn ports(&self) -> &'static [PortDecl] {
            PORTS
        }
        fn key_names(&self, content: &ContentId) -> Vec<KeyNames> {
            let Some(medium) = content.media.first() else {
                return Vec::new();
            };
            if medium.size == 4 {
                vec![
                    KeyNames {
                        device: "card-pad",
                        port: None,
                        names: &[("digit-1", "Fire"), ("digit-2", "Shield")],
                    },
                    KeyNames {
                        device: "card-pad",
                        port: Some(1),
                        names: &[("digit-1", "Pass")],
                    },
                ]
            } else {
                Vec::new()
            }
        }
    }
    static CARD_FAMILY: CardFamily = CardFamily;
    pub(super) static FAMILIES: &[(Family, &dyn FamilyRuntime)] = &[(Family::Coleco, &CARD_FAMILY)];
}

/// Step 8 (ADR-0067 C1, C2, §5.3, §7): printed-card key names from
/// `FamilyRuntime::key_names` appear beside keys on that game's Controls page
/// (and not on the global page), and the key picker row defaults to R3 unless
/// used, captures as `Option<Control>` JSON, clears to `null`, and resets.
#[test]
fn key_picker_row_and_game_key_names_on_controls_page() {
    use top_content::Source;
    use top_ui::game_list::System;

    let scratch = Scratch::new("key-picker-and-names");
    let rom_path = scratch.0.join("card.col");
    std::fs::write(&rom_path, b"TEST").unwrap();
    let game_key = crate::game_key(b"TEST");

    let mut app = desktop(&scratch.0.join("config"));
    app.families = card_double::FAMILIES;

    // Global Controls page: no game card names, and both ports default their
    // picker button to R3 on their controller.
    open_system_controls(&mut app, System::Coleco);
    let global = app.controls_page();
    assert_eq!(global.keys.len(), 2);
    assert_eq!(global.keys[0].rows[0].action, "1");
    assert_eq!(global.keys[0].rows[1].action, "2");
    let p0_picker = global.keys[0].picker.as_ref().expect("port 1 picker row");
    assert_eq!(p0_picker.action, "Key picker");
    assert!(p0_picker.controller.is_some());
    let p1_picker = global.keys[1].picker.as_ref().expect("port 2 picker row");
    assert!(p1_picker.controller.is_some());
    assert_ne!(p0_picker.controller, p1_picker.controller);

    // Binding a key on port 1 to R3 drops port 1's default R3 picker to None.
    let key0_row = global.keys[0].row_offset;
    app.capture(
        BindingTarget {
            port: 0,
            row: key0_row,
        },
        Control::Gamepad(0, Button::R3),
    );
    let after_r3 = app.controls_page();
    assert!(
        after_r3.keys[0]
            .picker
            .as_ref()
            .unwrap()
            .controller
            .is_none()
    );
    app.binding_edit(BindingEdit::Reset(0));

    // Capturing the picker row stores `Option<Control>` JSON, Delete stores `null`,
    // and Reset drops the stored option.
    let picker_row = global.keys[0].row_offset + global.keys[0].rows.len();
    app.capture(
        BindingTarget {
            port: 0,
            row: picker_row,
        },
        Control::Gamepad(0, Button::L3),
    );
    assert_eq!(
        app.config.settings.options["input.card-pad.0.picker"],
        r#"{"Gamepad":[0,"L3"]}"#
    );
    app.capture(
        BindingTarget {
            port: 0,
            row: picker_row,
        },
        Control::Key(0x4c),
    );
    assert_eq!(
        app.config.settings.options["input.card-pad.0.picker"],
        "null"
    );
    app.binding_edit(BindingEdit::Reset(0));
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.card-pad.0.picker")
    );

    // Game's Controls page: C2 card names appear beside keys, with port 2
    // overriding `digit-1` ("Pass") and falling back to shared `digit-2` ("Shield").
    let mut row = listed_row(System::Coleco).unwrap();
    row.source = Source::file(&rom_path);
    let id = app.library.insert(row);
    open_listed_settings(&mut app, id, &game_key);
    let game_page = app.controls_page();
    assert_eq!(game_page.keys[0].rows[0].action, "1 · Fire");
    assert_eq!(game_page.keys[0].rows[1].action, "2 · Shield");
    assert_eq!(game_page.keys[1].rows[0].action, "1 · Pass");
    assert_eq!(game_page.keys[1].rows[1].action, "2 · Shield");

    // Per-game override and UseGlobal on the picker row itself.
    let picker_target = BindingTarget {
        port: 0,
        row: game_page.keys[0].row_offset + game_page.keys[0].rows.len(),
    };
    app.capture(picker_target, Control::Gamepad(0, Button::L3));
    assert!(
        app.controls_page().keys[0]
            .picker
            .as_ref()
            .unwrap()
            .overrides
            .is_some()
    );
    app.binding_edit(BindingEdit::UseGlobal(picker_target));
    assert!(
        app.controls_page().keys[0]
            .picker
            .as_ref()
            .unwrap()
            .overrides
            .is_none()
    );
    assert!(!app.config.settings.game_options.contains_key(&game_key));
}

/// N1 & N2 proof: a device without quick keys shows no picker row, and swapping
/// players carries custom picker bindings across controller slots.
#[test]
fn picker_row_absent_without_quick_keys_and_follows_player_swap() {
    use top_content::Family;
    use top_host_api::{
        DeviceKeys, DevicePath,
        controls::Hint,
        keys::{Cap, KeySize, KeySpec},
    };
    use top_runtime::family::{DeviceDecl, FamilyRuntime, PortDecl};
    use top_ui::game_list::System;

    const NO_QUICK: DeviceKeys = DeviceKeys {
        key: "no-quick-kbd",
        size: KeySize::Wide,
        rows: &[&[Cap::Key {
            mark: "A",
            code: 1,
            width: 4,
        }]],
        keys: &[KeySpec {
            code: 1,
            key: "a",
            label: "A",
            usage: [0x04, 0],
            hint: Hint::None,
            quick: false,
            modifier: false,
        }],
        characters: &[],
        serial: false,
        tap: 1,
    };
    const NO_QUICK_PORTS: &[PortDecl] = &[PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        devices: &[DeviceDecl {
            id: 0,
            label: "Keyboard",
            controls: None,
            keys: Some(&NO_QUICK),
        }],
    }];
    struct NoQuickFamily;
    impl FamilyRuntime for NoQuickFamily {
        fn ports(&self) -> &'static [PortDecl] {
            NO_QUICK_PORTS
        }
    }
    static NO_QUICK_FAMILY: NoQuickFamily = NoQuickFamily;
    static NO_QUICK_FAMILIES: &[(Family, &dyn FamilyRuntime)] =
        &[(Family::Coleco, &NO_QUICK_FAMILY)];

    let scratch = Scratch::new("picker-no-quick-and-swap");
    let mut app = desktop(&scratch.0.join("config"));
    app.families = NO_QUICK_FAMILIES;
    open_system_controls(&mut app, System::Coleco);
    let page = app.controls_page();
    assert_eq!(page.keys.len(), 1);
    assert!(page.keys[0].picker.is_none());

    // On a two-port keypad system, swapping Port 1 and Port 2 moves a custom
    // picker binding to the new controller slot.
    let mut swap_app = desktop(&scratch.0.join("swap-config"));
    open_system_controls(&mut swap_app, System::Coleco);
    let initial = swap_app.controls_page();
    let picker_row = initial.keys[0].row_offset + initial.keys[0].rows.len();
    swap_app.capture(
        BindingTarget {
            port: 0,
            row: picker_row,
        },
        Control::Gamepad(0, Button::L3),
    );
    assert_eq!(
        swap_app.config.settings.options["input.coleco-hand.0.picker"],
        r#"{"Gamepad":[0,"L3"]}"#
    );
    swap_app.binding_edit(BindingEdit::SwapPlayers(0, 1));
    assert_eq!(
        swap_app.config.settings.options["input.coleco-hand.0.picker"],
        r#"{"Gamepad":[1,"L3"]}"#
    );
}

#[test]
fn xegs_keyboard_and_saved_controls_share_the_page_without_a_session() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("xegs-keys");
    let mut app = desktop(&scratch.0.join("config"));
    let options = &mut app.config.settings.options;
    options.insert("input.a8-joystick.0.trigger".into(), r#"{"Key":20}"#.into());
    options.insert("input.a8-console.console.start".into(), r#"{"Key":26}"#.into());
    open_system_controls(&mut app, System::Atari8Bit);
    let page = app.controls_page();
    assert_eq!(page.ports[0].rows[4].keyboard.as_deref(), Some("Q"));
    assert_eq!(page.ports[2].rows[0].keyboard.as_deref(), Some("W"));
    let keyboard = &page.keys[0];
    assert_eq!(keyboard.port, 2);
    assert_eq!(keyboard.row_offset, 4);
    assert_eq!(keyboard.typing_start, Some(false));
    assert_eq!(keyboard.device, &top_session::a8::KEYBOARD);
    let a = keyboard
        .device
        .keys
        .iter()
        .position(|key| key.key == "a")
        .unwrap();
    assert_eq!(keyboard.rows[a].keyboard.as_deref(), Some("A"));
    app.capture(
        BindingTarget {
            port: 2,
            row: keyboard.row_offset + a,
        },
        Control::Key(0x64),
    );
    let options = &app.config.settings.options;
    assert!(options.contains_key("input.a8-keyboard.console.a"));
    assert_eq!(options["input.a8-joystick.0.trigger"], r#"{"Key":20}"#);
    assert_eq!(options["input.a8-console.console.start"], r#"{"Key":26}"#);
}

#[test]
fn odyssey2_mixed_controls_page_shows_joysticks_and_declared_keyboard_with_legacy_bindings() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("odyssey2-mixed-page");
    let mut app = desktop(&scratch.0.join("config"));
    // Legacy saved binding (`input.odyssey2-keyboard.0.32` = Key::A -> Q = 0x14).
    app.config.settings.options.insert(
        "input.odyssey2-keyboard.0.32".into(),
        r#"{"Key":20}"#.into(),
    );
    open_system_controls(&mut app, System::Odyssey2);

    let page = app.controls_page();
    assert_eq!(page.ports.len(), 3);
    assert_eq!(page.ports[2].title, "Keyboard");
    assert!(page.ports[2].rows.is_empty());
    assert_eq!(page.keys.len(), 1);
    let kbd = &page.keys[0];
    assert_eq!(kbd.port, 2);
    assert_eq!(kbd.rows.len(), 47);
    assert_eq!(kbd.typing_start, Some(false));
    assert!(kbd.picker.is_some());

    // Key::A is at index 30 in `KEYBOARD.keys` and shows the legacy binding (Q).
    let a_idx = top_session::odyssey2::KEYBOARD
        .keys
        .iter()
        .position(|k| k.key == "a")
        .unwrap();
    assert_eq!(kbd.rows[a_idx].keyboard.as_deref(), Some("Q"));

    // Capturing writes the new declared key name and overrides the legacy row.
    let target = BindingTarget {
        port: 2,
        row: kbd.row_offset + a_idx,
    };
    app.capture(target, Control::Key(0x1a));
    assert!(
        app.config
            .settings
            .options
            .contains_key("input.odyssey2-keyboard.console.a")
    );
    let page = app.controls_page();
    assert_eq!(page.keys[0].rows[a_idx].keyboard.as_deref(), Some("W"));

    // Resetting the keyboard section clears both new and legacy bindings.
    app.binding_edit(BindingEdit::Reset(2));
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.odyssey2-keyboard.console.a")
    );
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.odyssey2-keyboard.0.32")
    );
    let page = app.controls_page();
    assert_eq!(page.keys[0].rows[a_idx].keyboard.as_deref(), Some("A"));
}

#[test]
fn sc3000_mixed_controls_page_shows_pads_keyboard_character_layout_and_legacy_bindings() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("sc3000-mixed-page");
    let mut app = desktop(&scratch.0.join("config"));
    // Legacy saved binding (`input.sc-keyboard.0.18` = S -> Keypad 0 = 0x62 = 98).
    app.config
        .settings
        .options
        .insert("input.sc-keyboard.0.18".into(), r#"{"Key":98}"#.into());
    open_system_controls(&mut app, System::Sc3000);

    let page = app.controls_page();
    assert_eq!(page.ports.len(), 4);
    assert_eq!(page.ports[2].title, "Console");
    assert_eq!(page.ports[3].title, "Keyboard");
    assert!(page.ports[3].rows.is_empty());
    assert_eq!(page.keys.len(), 1);
    let kbd = &page.keys[0];
    assert_eq!(kbd.port, 3);
    assert_eq!(kbd.rows.len(), 63);
    assert_eq!(kbd.typing_start, Some(false));
    assert_eq!(
        kbd.layout,
        Some(top_ui::settings::KeyLayoutChoice::Position)
    );
    // SC-3000 has no quick keys, so no key picker row is offered.
    assert!(kbd.picker.is_none());

    let s_idx = top_session::SC_KEYBOARD
        .keys
        .iter()
        .position(|k| k.key == "s")
        .unwrap();
    assert_eq!(
        kbd.rows[s_idx].keyboard.as_deref(),
        Some(top_platform_sdl::key_label(0x62).as_str())
    );

    // Switching to Character layout persists `input.sc-keyboard.console.layout`.
    app.binding_edit(BindingEdit::SetKeyLayout {
        port: 3,
        layout: top_ui::settings::KeyLayoutChoice::Character,
    });
    assert_eq!(
        app.config.settings.options["input.sc-keyboard.console.layout"],
        "character"
    );

    // Capturing writes `input.sc-keyboard.console.s`; Reset clears both new and legacy keys.
    let target = BindingTarget {
        port: 3,
        row: kbd.row_offset + s_idx,
    };
    app.capture(target, Control::Key(0x1a));
    assert!(
        app.config
            .settings
            .options
            .contains_key("input.sc-keyboard.console.s")
    );
    app.binding_edit(BindingEdit::Reset(3));
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.sc-keyboard.console.s")
    );
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.sc-keyboard.0.18")
    );
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.sc-keyboard.console.layout")
    );
    let page = app.controls_page();
    assert_eq!(page.keys[0].rows[s_idx].keyboard.as_deref(), Some("S"));
}

#[test]
fn jaguar_mixed_controls_page_shows_pads_keypads_team_tap_and_legacy_bindings() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("jaguar-mixed-page");
    let mut app = desktop(&scratch.0.join("config"));
    // Legacy saved binding (`input.jag-keypad.0.16` = 1 -> key 0x15 / R).
    app.config
        .settings
        .options
        .insert("input.jag-keypad.0.16".into(), r#"{"Key":21}"#.into());
    for system in [System::Jaguar, System::JaguarCd] {
        open_system_controls(&mut app, system);
        let page = app.controls_page();
        assert_eq!(page.ports.len(), 2);
        assert_eq!(page.ports[0].rows.len(), 9);
        assert_eq!(page.ports[1].rows.len(), 9);
        assert_eq!(page.keys.len(), 2);
        assert_eq!(page.keys[0].port, 0);
        assert_eq!(page.keys[0].row_offset, 9);
        assert_eq!(page.keys[0].rows.len(), 12);
        assert!(page.keys[0].picker.is_some());
        assert_eq!(
            page.keys[0].rows[0].keyboard.as_deref(),
            Some(top_platform_sdl::key_label(0x15).as_str())
        );
    }

    // System key (Left GUI, 0xe3) is refused on declared key rows.
    let k1 = BindingTarget { port: 0, row: 9 };
    app.capture(k1, Control::Key(0xe3));
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.jag-keypad.0.digit-1")
    );

    // Row 0 edits the older Jaguar pad without touching declared keypad options;
    // row 9 writes `input.jag-keypad.0.digit-1`; Reset(0) restores the older pad
    // default and clears both new and legacy keypad keys.
    let default_pad_key = app.controls_page().ports[0].rows[0].keyboard.clone();
    app.capture(BindingTarget { port: 0, row: 0 }, Control::Key(0x17));
    assert_eq!(
        app.controls_page().ports[0].rows[0].keyboard.as_deref(),
        Some(top_platform_sdl::key_label(0x17).as_str())
    );
    assert_ne!(
        app.controls_page().ports[0].rows[0].keyboard,
        default_pad_key
    );
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.jag-keypad.0.digit-1")
    );
    app.capture(k1, Control::Key(0x16));
    assert!(
        app.config
            .settings
            .options
            .contains_key("input.jag-keypad.0.digit-1")
    );
    app.binding_edit(BindingEdit::Reset(0));
    assert_eq!(
        app.controls_page().ports[0].rows[0].keyboard,
        default_pad_key
    );
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.jag-keypad.0.digit-1")
    );
    assert!(
        !app.config
            .settings
            .options
            .contains_key("input.jag-keypad.0.16")
    );
}

#[test]
fn jaguar_mixed_controls_page_swaps_pads_and_shows_team_tap_sockets() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("jaguar-mixed-tap-swap");
    let mut app = desktop(&scratch.0.join("config"));
    open_system_controls(&mut app, System::Jaguar);

    // Customizing all keypad gamepad rows on port 0 to keyboard-only must not
    // break controller reassignment for the older Jaguar pads.
    for key in ["digit-4", "digit-6", "digit-9"] {
        app.config
            .settings
            .options
            .insert(format!("input.jag-keypad.0.{key}"), "null".into());
    }
    app.binding_edit(BindingEdit::SwapPlayers(0, 1));
    let p1_slot = app
        .binding_layer(top_runtime::input::Layout::Jaguar, None)
        .into_iter()
        .find_map(|binding| match binding.control {
            Control::Gamepad(slot, _) if binding.port == top_runtime::input::Port::One => {
                Some(slot)
            }
            _ => None,
        });
    assert_eq!(p1_slot, Some(1));

    // Team Tap on port 1 exposes 4 socket keypads; ST Mouse on port 2 has no keypad.
    app.config
        .settings
        .options
        .insert("jag_port_1".into(), "tap".into());
    app.config
        .settings
        .options
        .insert("jag_port_2".into(), "mouse_st".into());
    let page = app.controls_page();
    assert_eq!(page.ports.len(), 6);
    assert_eq!(page.keys.len(), 4);
    assert_eq!(
        page.keys.iter().map(|k| k.port).collect::<Vec<_>>(),
        [2, 3, 4, 5]
    );
}

#[test]
fn saturn_has_two_digital_pads_and_a_console_reset_switch_before_launch() {
    use top_session::saturn::{CONSOLE_CONTROLS, PAD_CONTROLS};
    use top_ui::game_list::System;

    let scratch = Scratch::new("saturn-controls");
    let mut app = desktop(&scratch.0.join("config"));
    open_system_controls(&mut app, System::Saturn);
    for language in top_i18n::installed() {
        let locale = top_i18n::LocaleSnapshot::for_tag(language.tag);
        app.bridge.set_locale(locale.clone());
        let page = app.controls_page();
        let players: Vec<_> = page
            .players
            .iter()
            .map(|card| (card.port, card.slot))
            .collect();
        assert_eq!(players, [(0, Some(0)), (1, Some(1))]);
        assert_eq!(page.ports.len(), 3);
        for (port, device) in page
            .ports
            .iter()
            .zip([PAD_CONTROLS, PAD_CONTROLS, CONSOLE_CONTROLS])
        {
            for control in device.controls {
                let id = format!("control-{}-{}", device.key, control.key);
                let label = locale.t(&id);
                assert!(
                    locale.has_message(&id)
                        && port.rows.iter().any(|row| row.action.contains(&label)),
                    "{id}"
                );
            }
        }
    }
}

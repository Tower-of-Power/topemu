// SPDX-License-Identifier: MPL-2.0
use top_content::Family;
use top_runtime::input::{Button, Layout, Port};
use top_ui::settings::{BindingEdit, BindingTarget};

fn eight_bit_cart(region: u8, program: &[u8]) -> Vec<u8> {
    let mut cart = vec![0; 0x10000];
    cart[..program.len()].copy_from_slice(program);
    cart[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
    cart[0x7fff] = region << 4;
    cart
}

#[test]
fn sms_anaglyph_screenshot_saves_the_composed_picture() {
    let scratch = Scratch::new("sms-anaglyph-screenshot");
    let mut app = desktop(&scratch.0.join("config"));
    app.config
        .settings
        .options
        .insert(top_session::SMS_GLASSES_KEY.into(), "on".into());
    let mut program = vec![0xf3]; // Disable interrupts while polling the VDP.
    for (eye, colour) in [(1, 0x39), (0, 0x16)] {
        // At VBlank select the next eye and its backdrop colour.
        program.extend([
            0xdb, 0x7e, 0xfe, 0xe0, 0x20, 0xfa, 0x3e, eye, 0x32, 0xf8, 0xff, 0x3e, 0x10, 0xd3,
            0xbf, 0x3e, 0xc0, 0xd3, 0xbf, 0x3e, colour, 0xd3, 0xbe,
            0xdb, 0x7e, 0xfe, 0x60, 0x20, 0xfa,
        ]);
    }
    program.extend([0xc3, 1, 0]); // Alternate indefinitely.
    let path = write(&scratch.0, "anaglyph.sms", &eight_bit_cart(4, &program));
    app.open(&path).unwrap();
    command(&mut game(&mut app).core, Command::Pause);
    for _ in 0..3 {
        command(&mut game(&mut app).core, Command::RunField);
        assert!(app.refresh_game().0);
    }

    app.game_command(ShellCommand::Screenshot).unwrap();
    let file = fs::File::open(app.screenshot_file.as_ref().unwrap()).unwrap();
    let mut png = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .unwrap();
    let mut rgb = vec![0; png.output_buffer_size().unwrap()];
    let info = png.next_frame(&mut rgb).unwrap();
    assert_eq!([info.width, info.height], [256, 192]);
    let center = (info.width * (info.height / 2) + info.width / 2) as usize * 3;
    assert_eq!(rgb[center..center + 3], [0x55, 0, 0x55]);
    app.close().unwrap();
}

#[test]
fn opening_an_archive_of_several_games_names_the_one_that_started() {
    let scratch = Scratch::new("archive-first-game");
    let mut app = desktop(&scratch.0.join("config"));
    let first = eight_bit_cart(4, &[0xf3, 0x18, 0xfe]);
    let second = eight_bit_cart(4, &[0xf3, 0, 0x18, 0xfe]);
    let pack = scratch.0.join("pack.zip");
    sms_zip(&pack, &[("first.sms", &first), ("second.sms", &second)]);
    let single = scratch.0.join("single.zip");
    sms_zip(&single, &[("only.sms", &first)]);

    app.open(&pack).unwrap();
    let source = game(&mut app).locator.file().unwrap().clone();
    let notice = top_i18n::t!("shell-notice-archive-first", title = source.title());
    let shown = app.notice.take().map(|(text, _)| text);
    assert_eq!(shown.as_ref(), Some(&notice));

    // The library names the game, and one game needs no choice.
    app.open_source(&source).unwrap();
    assert_ne!(app.notice.take().map(|(text, _)| text), Some(notice));
    app.open(&single).unwrap();
    let title = game(&mut app).locator.file().unwrap().title();
    let notice = top_i18n::t!("shell-notice-archive-first", title = title);
    assert_ne!(app.notice.take().map(|(text, _)| text), Some(notice));
    app.close().unwrap();
}

#[test]
fn an_archive_start_on_carried_firmware_shows_both_notices() {
    let scratch = Scratch::new("archive-carried-firmware");
    let mut app = desktop(&scratch.0.join("config"));
    let first = vec![0; 4096];
    let mut second = first.clone();
    second[0] = 1;
    let pack = scratch.0.join("pack.zip");
    sms_zip(&pack, &[("first.a52", &first), ("second.a52", &second)]);

    app.open(&pack).unwrap();
    let source = game(&mut app).locator.file().unwrap().clone();
    let archive = top_i18n::t!("shell-notice-archive-first", title = source.title());
    let firmware = top_i18n::t!("shell-notice-a5200-open-bios");
    let shown = app.notice.take().map(|(text, _)| text);
    assert_eq!(shown, Some(format!("{archive}\n{firmware}")));

    // From the library, only the firmware needs a word.
    app.open_source(&source).unwrap();
    assert_eq!(app.notice.take().map(|(text, _)| text), Some(firmware));
    app.close().unwrap();
}

fn sms_zip(path: &Path, entries: &[(&str, &[u8])]) {
    use std::io::Write as _;
    let mut archive = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, data) in entries {
        archive
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(data).unwrap();
    }
    archive.finish().unwrap();
}

#[test]
fn eight_bit_archive_scan_and_open_keep_the_member_and_system() {
    let scratch = Scratch::new("eight-bit-archive");
    let sms = eight_bit_cart(4, &[0x76]);
    let gg = eight_bit_cart(6, &[0x76]);
    let sc = vec![0; 0x8000];
    let media = scratch.0.join("media");
    fs::create_dir(&media).unwrap();
    let pack = media.join("Sega.zip");
    sms_zip(
        &pack,
        &[
            ("first.sms", &sms),
            ("folder/second.gg", &gg),
            ("folder/keyboard.sc", &sc),
            ("wrong.sg", &sms),
        ],
    );
    write(&media, "loose.sms", &sms);
    write(&media, "loose.gg", &gg);
    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.content_paths.push(media);
    app.scan();
    wait_for("the library scan", || app.library.poll());
    app.publish_library();
    let listed: Vec<_> = app
        .library
        .listed()
        .into_iter()
        .map(|(_, game)| (game.source.clone(), game.family))
        .collect();
    assert_eq!(listed.len(), 6);
    for (source, family) in &listed {
        assert_eq!(
            *family,
            match source.game_path().extension().unwrap().to_str().unwrap() {
                "sms" => Some(Family::MasterSystem),
                "gg" => Some(Family::GameGear),
                "sc" => Some(Family::Sc3000),
                "sg" => None,
                _ => panic!("unexpected library row"),
            }
        );
    }
    let source = listed
        .iter()
        .find(|(source, _)| {
            source
                .member
                .as_ref()
                .is_some_and(|id| id.name() == "folder/second.gg")
        })
        .unwrap()
        .0
        .clone();
    app.open_source(&source).unwrap();
    assert_eq!(game(&mut app).locator.file(), Some(&source));
    assert_eq!(game(&mut app).key, game_key(&gg));
    assert_eq!(game(&mut app).family, Family::GameGear);
    app.open(&pack).unwrap();
    assert_eq!(
        game(&mut app)
            .locator
            .file()
            .unwrap()
            .member
            .as_ref()
            .unwrap()
            .name(),
        "first.sms"
    );
    assert_eq!(game(&mut app).key, game_key(&sms));
    assert_eq!(game(&mut app).family, Family::MasterSystem);
    let source = &listed.iter().find(|(_, family)| *family == Some(Family::Sc3000)).unwrap().0;
    app.open_source(source).unwrap();
    assert_eq!(game(&mut app).locator.file(), Some(source));
    assert_eq!(game(&mut app).key, game_key(&sc));
    assert_eq!(game(&mut app).family, Family::Sc3000);
    app.close().unwrap();
}

/// Drive the desktop's actual accessibility tree in the reference painter,
/// with an optional image for the owner's copy and layout review.
fn sms_ui<I: input::InputProvider + Clone + 'static>(
    app: &mut Desktop<I>,
    time: &mut f64,
    events: Vec<top_ui::UiEvent>,
    picture: Option<&str>,
) -> top_ui::accesskit::TreeUpdate {
    let size = [1152, 720];
    let (mut frame, _, _) = app.layout(
        top_ui::UiInput {
            time: *time,
            size,
            scale: 1.,
            focused: true,
        },
        false,
        events,
    );
    *time += 0.1;
    let tree = frame.accessibility.take().unwrap();
    frame.textures.clear();
    if let Some((name, dir)) = picture.zip(std::env::var_os("TOP_UI_DUMP")) {
        // A fresh painter needs the entire atlas, including already-used glyphs.
        let mut reference = Presenter::new(top_gfx::reference::Reference::default());
        app.bridge.reset_device(&mut reference.painter);
        app.vdp_viewers.reset_device();
        let (frame, _, _) = app.layout(
            top_ui::UiInput {
                time: *time,
                size,
                scale: 1.,
                focused: true,
            },
            false,
            Vec::new(),
        );
        reference
            .draw(size, None, frame, Vsync::Off, None, None)
            .unwrap();
        fs::write(
            PathBuf::from(dir).join(name),
            reference.screenshot().unwrap(),
        )
        .unwrap();
    }
    let edits = app.settings_window.take_edits();
    app.settings_edits(edits);
    tree
}

fn sms_ui_click(tree: &top_ui::accesskit::TreeUpdate, name: &str) -> Vec<top_ui::UiEvent> {
    use top_ui::accesskit::{Action, ActionRequest, TreeId};
    let (node, _) = tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.supports_action(Action::Click)
                && (node.label() == Some(name)
                    || tree.nodes.iter().any(|(id, label)| {
                        node.labelled_by().contains(id)
                            && label.value().or(label.label()) == Some(name)
                    }))
        })
        .unwrap_or_else(|| {
            panic!(
                "No control named {name:?}. Found {:?}",
                tree.nodes
                    .iter()
                    .filter_map(|(_, node)| node.label())
                    .collect::<Vec<_>>(),
            )
        });
    vec![top_ui::UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: *node,
        data: None,
    })]
}

#[test]
fn sms_gg_ambiguous_choice_survives_restart_and_reports_conflict() {
    let scratch = Scratch::new("eight-bit-override");
    let media = scratch.0.join("media");
    fs::create_dir(&media).unwrap();
    let bytes = eight_bit_cart(6, &[0x76]);
    let archive = media.join("ambiguous.zip");
    let mut sibling = bytes.clone();
    *sibling.last_mut().unwrap() = 0xff;
    sms_zip(
        &archive,
        &[("wrong.sms", &bytes), ("same-prefix.sms", &sibling)],
    );
    let root = scratch.0.join("config");
    let key = game_key(&bytes);
    let open = || {
        let folders = Folders::load(root.clone(), scratch.0.join("legacy")).unwrap();
        let (config, _) = folders.start().unwrap();
        Desktop::new(
            config,
            folders,
            SdlBackend::default(),
            Err("no audio in tests".into()),
            SdlInput::default(),
        )
    };
    let mut app = open();
    app.open(&archive).unwrap();
    assert!(app.game.is_none());
    let dialog = app.dialog.as_ref().unwrap();
    assert_eq!(dialog.cartridge_action.as_ref().unwrap().0, key);
    assert!(dialog.lines[0].contains("Master System or Game Gear"));

    let mut time = 0.;
    sms_ui(&mut app, &mut time, vec![], None);
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    sms_ui(
        &mut app,
        &mut time,
        sms_ui_click(&tree, "Choose a cartridge system…"),
        None,
    );
    sms_ui(&mut app, &mut time, vec![], None);
    let tree = sms_ui(
        &mut app,
        &mut time,
        vec![],
        Some("sms-cartridge-system.ppm"),
    );
    assert!(!tree.nodes.iter().any(|(_, node)| {
        matches!(node.label().or(node.value()), Some("Input" | "Video"))
    }));
    sms_ui(
        &mut app,
        &mut time,
        sms_ui_click(&tree, "Cartridge system"),
        None,
    );
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    sms_ui(
        &mut app,
        &mut time,
        sms_ui_click(&tree, "Master System"),
        None,
    );
    assert_eq!(
        launch::system_choice(&app.config.settings, &key),
        Some("sms")
    );
    assert!(
        root.join("Config/Games")
            .join(format!("{key}.toml"))
            .exists()
    );
    drop(app);

    let mut app = open();
    app.config.settings.content_paths.push(media);
    app.scan();
    wait_for("the archive to scan", || app.library.poll());
    let listed = app.library.listed();
    assert_eq!(listed[0].1.family, Some(Family::MasterSystem));
    assert_eq!(
        listed[1].1.family, None,
        "override matches the complete payload"
    );
    app.open(&archive).unwrap();
    assert_eq!(game(&mut app).key, key);
    assert_eq!(game(&mut app).family, Family::MasterSystem);
    assert!(
        game(&mut app)
            .board
            .full
            .contains("Choose Auto if it does not start.")
    );
    app.close().unwrap();
}

fn open_sms_game_settings<I: input::InputProvider + Clone + 'static>(
    app: &mut Desktop<I>,
    key: &str,
) {
    let mut opener_bridge = UiBridge::default();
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
            app.settings_window
                .open_game(&response, key.to_owned(), "Input".into());
        },
    );
    frame.textures.clear();
}

#[test]
fn sms_reset_binding_is_available_without_a_running_game() {
    let scratch = Scratch::new("sms-reset-settings");
    let mut app = desktop(&scratch.0.join("config"));
    let cart = eight_bit_cart(4, &[0x76]);
    let path = write(&scratch.0, "test.sms", &cart);
    let key = crate::game_key(&cart);
    app.controls_layout = Layout::MasterSystem;
    let target = BindingTarget { port: 2, row: 1 };
    let global = Control::Key(0x1d);
    let local = Control::Key(0x18);
    assert_eq!(app.controls_page().ports[2].rows[1].action, "Reset");
    app.capture(target, global);

    app.known.insert(key.clone(), top_content::Source::file(&path));
    open_sms_game_settings(&mut app, &key);
    app.refresh_cartridge_page();
    assert_eq!(app.controls_page().ports[2].rows[1].action, "Reset");
    app.capture(target, local);
    assert!(app.game.is_none());
    assert!(app.config.settings.bindings(Layout::MasterSystem).contains(
        &input::Binding::new(global, Port::One, Button::Select)
    ));
    assert!(app.game_bindings(&key).contains(
        &input::Binding::new(local, Port::One, Button::Select)
    ));
}

#[test]
fn converter_desktop_controls_and_debug_tools_follow_the_converter_session() {
    let scratch = Scratch::new("converter-controls");
    let mut app = desktop(&scratch.0.join("config"));
    let cart = eight_bit_cart(4, &[0x76]);
    let path = write(&scratch.0, "test.sms", &cart);
    let key = crate::game_key(&cart);
    app.config.settings.game_options.entry(key.clone()).or_default().insert(
        top_runtime::content::CARTRIDGE_SYSTEM.into(), top_content::PBC_KEY.into()
    );
    app.open(&path).unwrap();
    barrier(&mut app);
    app.events.open = true;
    app.vdp_viewers.open(top_ui::vdp::Viewer::Palette);
    app.refresh_game();
    let running = app.game.as_ref().unwrap();
    assert!(running.is_pbc());
    assert!(running.event_feed.is_none());
    assert!(!running.palette_capture);
    assert!(app.notice.as_ref().is_none_or(|(notice, _)| !notice.contains("different controller")));

    open_sms_game_settings(&mut app, &key);
    let page = app.controls_page();
    let labels: Vec<_> = page.ports[0].rows.iter().map(|row| row.action.as_str()).collect();
    assert_eq!(labels, ["Up", "Down", "Left", "Right", "Button 1", "Button 2", "Converter Pause"]);
    let pause = Control::Key(0x1d);
    app.capture(BindingTarget { port: 0, row: 6 }, pause);
    assert!(app.game_bindings(&key).contains(&input::Binding::new(pause, Port::One, Button::Select)));
    app.close().unwrap();
}

fn sms_input_reader(region: u8) -> Vec<u8> {
    let mut cart = eight_bit_cart(
        region,
        &[
            0x3e, 8, 0x32, 0xfc, 0xff, // Select SRAM.
            0xdb, 0xdc, 0x32, 0, 0x80, // Read pad lines into SRAM.
            0xdb, 0x00, 0x32, 1, 0x80, // Read GG Start into SRAM.
            0xc3, 5, 0,
        ],
    );
    cart[0x66..0x6d].copy_from_slice(&[0x3e, 0x77, 0x32, 2, 0x80, 0xed, 0x45]);
    cart
}

fn console_binding_target(page: &top_ui::settings::ControlsPage, sms: bool) -> BindingTarget {
    if sms {
        assert_eq!(page.ports.len(), 3);
        assert_eq!(page.ports[2].title, "Console");
        assert_eq!(page.ports[2].rows[0].action, "Pause");
        BindingTarget { port: 2, row: 0 }
    } else {
        assert_eq!(page.ports.len(), 1);
        assert_eq!(page.ports[0].rows[6].action, "Start");
        BindingTarget { port: 0, row: 6 }
    }
}

#[test]
fn sms_gg_desktop_bindings_deliver_pad_pause_and_held_start() {
    use std::sync::{Arc, Mutex};
    #[derive(Clone, Default)]
    struct Inputs(Arc<Mutex<Vec<input::ControlChange>>>);
    impl input::InputProvider for Inputs {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(input::ControlChange)) {
            std::mem::take(&mut *self.0.lock().unwrap())
                .into_iter()
                .for_each(change);
        }
    }

    let scratch = Scratch::new("eight-bit-controls");
    let root = scratch.0.join("config");
    let inputs = Inputs::default();
    let mut app = desktop_with_input(&root, inputs.clone());
    let md = app.config.settings.bindings.clone();
    let mut time = 0.;
    for (family, layout, extension, region, device) in [
        (Family::MasterSystem, Layout::MasterSystem, "sms", 4, "pad"),
        (Family::MasterSystem, Layout::MasterSystem, "sms", 4, "phaser"),
        (Family::MasterSystem, Layout::MasterSystem, "sms", 4, "paddle"),
        (Family::MasterSystem, Layout::MasterSystem, "sms", 4, "sports-pad"),
        (Family::GameGear, Layout::GameGear, "gg", 6, "pad"),
    ] {
        app.config.settings.options.insert(top_session::SMS_PORT_KEYS[0].into(), device.into());
        app.controls_layout = layout;
        let console = layout == Layout::MasterSystem;
        let is_pause_or_start = console_binding_target(&app.controls_page(), console);
        let face = BindingTarget { port: 0, row: 4 };
        let pad1 = Control::Key(0x1d);
        let pad2 = Control::Key(0x18);
        let start = Control::Key(0x19);
        app.capture(face, pad1);
        if console {
            app.capture(BindingTarget { port: 1, row: 0 }, pad2);
        }
        let mut cart = sms_input_reader(region);
        cart[0x100..0x100 + device.len()].copy_from_slice(device.as_bytes());
        let path = write(&scratch.0, &format!("{device}.{extension}"), &cart);
        app.open(&path).unwrap();
        let running = app.game.as_mut().unwrap();
        let key = running.key.clone();
        let save = running.files.save.clone();
        command(&mut running.core, Command::Pause);
        command(&mut running.core, Command::RunField);

        // Open the same per-game Controls page reached by the shell.
        open_sms_game_settings(&mut app, &key);
        if matches!(device, "phaser" | "paddle" | "sports-pad") {
            sms_ui(&mut app, &mut time, vec![], None);
            let settings = sms_ui(&mut app, &mut time, vec![], None);
            let controls = settings_sidebar::open_category(&settings, "Controls");
            sms_ui(&mut app, &mut time, controls, None);
            let page = sms_ui(&mut app, &mut time, vec![], None);
            let pause = sms_ui_click(&page, "Pause on console");
            sms_ui(&mut app, &mut time, pause, None);
            assert_eq!(app.settings_window.capturing(), Some(is_pause_or_start));
        }
        app.capture(is_pause_or_start, start);
        assert!(app.config.settings.game_bindings(layout).contains_key(&key));
        let global = app.config.settings.bindings(layout);
        assert!(!global.contains(&input::Binding::new(start, Port::One, Button::Start)));
        assert_eq!(app.game.as_ref().unwrap().family, family);
        inputs.0.lock().unwrap().extend([
            input::ControlChange {
                control: pad1,
                pressed: true,
            },
            input::ControlChange {
                control: pad2,
                pressed: true,
            },
            input::ControlChange {
                control: start,
                pressed: true,
            },
        ]);
        if console {
            inputs.0.lock().unwrap().push(input::ControlChange {
                control: start,
                pressed: false,
            });
        }
        let running = app.game.as_mut().unwrap();
        command(&mut running.core, Command::RunField);
        app.close().unwrap();
        let saved = fs::read(save).unwrap();
        let mask = if device == "pad" { 0x50 } else { 0x40 };
        assert_eq!(saved[0] & mask, if console { 0 } else { 0x40 }, "pad lines");
        if console {
            assert_eq!(
                saved[2], 0x77,
                "Pause press/release in one field raised NMI"
            );
        } else {
            assert_eq!(saved[1] & 0x80, 0, "GG Start remains held");
        }
        app.settings_window = SettingsWindow::default();
    }
    let reopened = ConfigFile::open(root.join("config.toml")).unwrap();
    assert_eq!(reopened.settings.bindings, md);
    assert_eq!(reopened.settings.game_sms_bindings.len(), 4);
    assert_eq!(reopened.settings.game_gg_bindings.len(), 1);
}

#[test]
fn sms_gg_software_pictures_scale_and_crop_in_the_desktop() {
    let scratch = Scratch::new("eight-bit-geometry");
    let mut app = desktop(&scratch.0.join("config"));
    let sms = eight_bit_cart(4, &[0x76]);
    let gg = eight_bit_cart(6, &[0x76]);
    let sms_path = write(&scratch.0, "picture.sms", &sms);
    let gg_path = write(&scratch.0, "picture.gg", &gg);
    app.integer_scaling = true;
    for (path, width, height, numerator, denominator) in [
        (&sms_path, 256, 192, 4, 3),
        (&gg_path, 160, 144, 10, 9),
        (&sms_path, 256, 243, 4, 3),
    ] {
        if height == 243 {
            app.config
                .settings
                .game_options
                .entry(game_key(&sms))
                .or_default()
                .insert(top_session::SMS_APERTURE_KEY.into(), "overscan".into());
        }
        app.open(path).unwrap();
        let core = &mut game(&mut app).core;
        command(core, Command::Pause);
        command(core, Command::RunField);
        app.refresh_game();
        let picture = app.presenter.picture.as_ref().unwrap().as_frame();
        assert_eq!((picture.width, picture.height), (width, height));
        assert_eq!(
            (picture.aspect.numerator, picture.aspect.denominator.get()),
            (numerator, denominator)
        );
        let (mut frame, output, _) = app.layout(
            top_ui::UiInput {
                size: [1152, 720],
                scale: 1.,
                time: 0.,
                focused: true,
            },
            true,
            vec![],
        );
        frame.textures.clear();
        let rect = output.video_rect.unwrap();
        assert_eq!(rect.height % height, 0);
        assert!(
            u64::from(rect.width).abs_diff(u64::from(rect.height) * numerator / denominator) <= 1
        );
    }
    app.close().unwrap();
}

fn sms_drain(app: &mut Desktop<impl input::InputProvider + Clone + 'static>) {
    barrier(app);
    let mut events = Vec::new();
    game(app).core.drain(&mut events);
    for event in events {
        app.event(event);
    }
}

#[test]
fn sms_gg_battery_reopens_after_rename_and_keeps_systems_isolated() {
    let scratch = Scratch::new("eight-bit-battery");
    let mut app = desktop(&scratch.0.join("config"));
    let mut cart = eight_bit_cart(
        4,
        &[
            0x3e, 8, 0x32, 0xfc, 0xff, // Select SRAM.
            0x21, 0, 0x80, 0x34, 0x76, // Increment first battery byte and halt.
        ],
    );
    // Headerless image so the same bytes can be opened as either system.
    cart[0x7ff0..].fill(0);
    let path = write(&scratch.0, "counter.sms", &cart);
    let other = write(&scratch.0, "counter.gg", &cart);
    app.open(&path).unwrap();
    let (_, saved_cut) = settle(&mut app);
    let sms_save = game(&mut app).files.save.clone();
    let slot = SlotNumber::new(1).unwrap();
    let sms_slot = game(&mut app).slot_path(slot);
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    sms_drain(&mut app);
    assert!(game(&mut app).slots[0].is_some());
    app.close().unwrap();
    let original = fs::read(&sms_save).unwrap()[0];
    assert!(sms_save.ends_with(format!("sms-{}-sega-32k.srm", game_key(&cart))));

    app.config
        .settings
        .game_options
        .entry(game_key(&cart))
        .or_default()
        .insert(top_session::SMS_APERTURE_KEY.into(), "overscan".into());
    let later = scratch.0.join("renamed.sms");
    fs::rename(&path, &later).unwrap();
    app.open(&later).unwrap();
    assert_eq!(game(&mut app).files.save, sms_save);
    assert_eq!(game(&mut app).slot_path(slot), sms_slot);
    assert!(game(&mut app).slots[0].is_some());
    command(&mut game(&mut app).core, Command::Pause);
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    sms_drain(&mut app);
    assert_eq!(app.notice.as_ref().unwrap().0, "Loaded slot 1");
    assert_eq!(game(&mut app).core.runtime.status().cut, saved_cut);
    app.close().unwrap();

    app.open(&later).unwrap();
    settle(&mut app);
    app.open(&other).unwrap(); // Switching flushes the increment it just ran.
    settle(&mut app);
    let gg_save = game(&mut app).files.save.clone();
    assert_ne!(game(&mut app).slot_path(slot), sms_slot);
    assert!(game(&mut app).slots[0].is_none());
    app.close().unwrap();
    assert!(gg_save.ends_with(format!("gg-{}-sega-32k.srm", game_key(&cart))));
    assert_eq!(
        fs::read(gg_save).unwrap()[0],
        original,
        "GG has its own save"
    );
    assert_eq!(fs::read(sms_save).unwrap()[0], original.wrapping_add(1));
}

#[test]
fn sg_sc_ambiguity_and_bad_battery_keep_the_running_game() {
    let scratch = Scratch::new("eight-bit-refusal");
    let mut app = desktop(&scratch.0.join("config"));
    let bytes = eight_bit_cart(4, &[0x76]);
    let sms = write(&scratch.0, "running.sms", &bytes);
    app.open(&sms).unwrap();
    let id = game(&mut app).id;
    let before = settle(&mut app);

    for (name, label) in [("bad.sg", "SG-1000"), ("bad.sc", "SC-3000")] {
        let path = write(&scratch.0, name, &bytes);
        app.open(&path).unwrap();
        let dialog = app.dialog.take().unwrap();
        assert!(dialog.lines[0].contains(label));
        assert!(dialog.cartridge_action.is_some());
        assert_kept(&mut app, id, &before);
    }

    let gg = write(&scratch.0, "bad-save.gg", &eight_bit_cart(6, &[0x76]));
    let staged = launch::stage_game(
        &app.config.settings,
        &app.folders,
        &top_content::Source::file(&gg),
        None,
    )
    .unwrap();
    fs::create_dir_all(staged.files.save.parent().unwrap()).unwrap();
    fs::write(&staged.files.save, [0]).unwrap(); // Failed after preflight, during spawn.
    app.switch(staged, None, None).unwrap();
    assert!(
        app.dialog
            .take()
            .unwrap()
            .detail
            .unwrap()
            .contains("The battery save does not fit this cartridge.")
    );
    assert_kept(&mut app, id, &before);
    app.close().unwrap();
}

#[test]
fn sms_bad_battery_does_not_reserve_preferences_during_preflight() {
    let scratch = Scratch::new("eight-bit-failed-preflight");
    let root = scratch.0.join("config");
    let folders = Folders::load(root.clone(), scratch.0.join("legacy")).unwrap();
    let (config, _) = folders.start().unwrap();
    let rom = eight_bit_cart(6, &[0x76]);
    let key = game_key(&rom);
    let path = write(&scratch.0, "bad-save.gg", &rom);
    let save = folders
        .path(top_ui::settings::DataFolder::Saves, &config.settings)
        .join(format!("gg-{key}-sega-32k.srm"));
    fs::write(&save, [0]).unwrap();
    let index = root.join("Config/game-names.toml");
    let before = fs::read(&index).ok();

    let Err(refusal) = launch::stage_game(
        &config.settings, &folders, &top_content::Source::file(&path), None,
    ) else {
        panic!("the one-byte battery save must be refused");
    };
    assert!(refusal.problem.summary.contains("The battery save does not fit"));
    assert_eq!(fs::read(&index).ok(), before);
    assert_eq!(fs::read_dir(root.join("Config/Games")).unwrap().count(), 0);
}

#[test]
fn native_debugger_and_vdp_panes_refresh_without_touching_the_machine() {
    use top_ui::vdp::Viewer;

    for (region, extension, gg) in [(4, "sms", false), (6, "gg", true)] {
        let scratch = Scratch::new("eight-bit-debugger");
        let mut app = desktop(&scratch.0.join("config"));
        let mut program = Vec::new();
        let mut out = |port, value| program.extend([0x3e, value, 0xd3, port]);
        for (reg, value) in [(0, 0x04), (1, 0x60), (2, 0x0e), (5, 0x7e), (6, 0)] {
            out(0xbf, value);
            out(0xbf, 0x80 | reg);
        }
        // A visible row of nine overlapping sprites exercises overflow
        // inside both apertures. Pattern 0 has colour 1 at its left edge.
        out(0xbf, 0);
        out(0xbf, 0x40);
        out(0xbe, 0x80);
        out(0xbf, 0);
        out(0xbf, 0x7f);
        for _ in 0..9 {
            out(0xbe, 40);
        }
        out(0xbe, 0xd0);
        out(0xbf, 0x80);
        out(0xbf, 0x7f);
        for _ in 0..9 {
            out(0xbe, 64);
            out(0xbe, 0);
        }
        for index in [1, 17] {
            out(0xbf, if gg { index * 2 } else { index });
            out(0xbf, 0xc0);
            out(0xbe, 0x39);
            if gg {
                out(0xbe, 0x0a);
            }
        }
        out(0xbf, 0x55); // Keep the command phase pending while halted.
        program.push(0x76);
        let path = write(&scratch.0, &format!("tools.{extension}"), &eight_bit_cart(region, &program));
        app.open(&path).unwrap();
        let before = settle(&mut app);
        let snapshot = |app: &mut Desktop| {
            game(app).core.runtime.inspect(|probe, _| {
                let v = probe.unwrap().sms_vdp().unwrap();
                (v.status, v.address, v.read_buffer, v.second_command_byte, v.h_latch, v.colour_latch)
            })
            .unwrap()
            .recv()
            .expect("core thread closed before returning SMS VDP snapshot")
        };
        let regs = snapshot(&mut app);
        assert!(regs.0 & 0x60 != 0, "sprite status was set");
        assert!(regs.3, "command phase was pending");
        let mut time = 0.;
        app.audience = Audience::Developer;
        app.show_debugger = true;
        app.debugger.set_running(false);
        game(&mut app).refresh = true;
        app.refresh_game();
        barrier(&mut app);
        app.refresh_game();
        let tree = sms_ui(&mut app, &mut time, Vec::new(), Some(&format!("{extension}-debugger.ppm")));
        assert!(tree.nodes.iter().any(|(_, node)| node.label() == Some("Add watchpoint")));
        app.show_debugger = false;
        for (viewer, pane) in Viewer::ALL.into_iter().zip(["palette", "patterns", "name-table", "sprites", "registers"]) {
            app.vdp_viewers.close_all();
            app.vdp_viewers.open(viewer);
            for _ in 0..3 {
                game(&mut app).refresh = true;
                app.refresh_game();
                barrier(&mut app);
                app.refresh_game();
                sms_ui(&mut app, &mut time, Vec::new(), None);
            }
            sms_ui(&mut app, &mut time, Vec::new(), Some(&format!("{extension}-{pane}.ppm")));
            assert_eq!(snapshot(&mut app), regs);
        }
        assert_eq!(game(&mut app).core.runtime.status().cut, before.1);
        assert_eq!(state(&mut game(&mut app).core), before.0);
        app.close().unwrap();
    }
}

#[test]
fn handheld_link_actions_are_inside_the_game_menu() {
    let scratch = Scratch::new("handheld-link-menu");
    let mut app = desktop(&scratch.0);
    let mut time = app.clock.now().as_secs_f64();
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    assert!(!tree.nodes.iter().any(|(_, node)| {
        [node.label(), node.value()]
            .into_iter()
            .flatten()
            .any(|text| {
                matches!(
                    text,
                    "Link Game Boys…" | "Link Atari Lynxes…" | "Link Game Boy Advances…"
                )
            })
    }));
    sms_ui(&mut app, &mut time, sms_ui_click(&tree, "Game"), None);
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    sms_ui(
        &mut app,
        &mut time,
        sms_ui_click(&tree, "Link consoles"),
        None,
    );
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    for console in ["Game Boy", "Atari Lynx", "Game Boy Advance"] {
        sms_ui_click(&tree, console);
    }
}

#[test]
fn gg_link_picker_cancels_and_refuses_without_replacing_the_running_game() {
    let scratch = Scratch::new("gg-link-picker");
    let mut app = desktop(&scratch.0.join("config"));
    let cart = eight_bit_cart(6, &[0x76]);
    let a = write(&scratch.0, "A.gg", &cart);
    let sms = write(&scratch.0, "wrong.sms", &eight_bit_cart(4, &[0x76]));
    app.open(&a).unwrap();
    let id = game(&mut app).id;
    let before = settle(&mut app);

    let mut time = app.clock.now().as_secs_f64();
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    sms_ui(&mut app, &mut time, sms_ui_click(&tree, "Game"), None);
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    sms_ui(
        &mut app,
        &mut time,
        sms_ui_click(&tree, "Link consoles"),
        None,
    );
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    let (_, output, _) = app.layout(
        top_ui::UiInput {
            time,
            size: [1152, 720],
            scale: 1.,
            focused: true,
        },
        false,
        sms_ui_click(&tree, "Link two Game Gears"),
    );
    time += 0.1;
    assert!(output.commands.contains(&ShellCommand::LinkGameGears(None)));
    app.offer_link(None);

    sms_ui(&mut app, &mut time, vec![], None);
    let tree = sms_ui(&mut app, &mut time, vec![], Some("gg-link-choose-b.ppm"));
    let (_, output, _) = app.layout(
        top_ui::UiInput {
            time,
            size: [1152, 720],
            scale: 1.,
            focused: true,
        },
        false,
        sms_ui_click(&tree, "Cancel"),
    );
    time += 0.1;
    assert!(output.commands.contains(&ShellCommand::GgCancelLink));
    app.link_prompt = None;
    assert_kept(&mut app, id, &before);

    for choice in [None, Some(sms), Some(scratch.0.join("missing.gg"))] {
        let has_choice = choice.is_some();
        let (send, receive) = mpsc::channel();
        app.offer_link(None);
        app.link_picker = Some((app.link_prompt.take().unwrap(), receive));
        send.send(Ok(choice)).unwrap();
        assert!(app.poll_choices());
        if has_choice {
            let dialog = app.dialog.take().unwrap();
            assert!(
                dialog.lines[0].starts_with("Game Gear B"),
                "{:?}",
                dialog.lines
            );
        } else {
            assert!(app.dialog.is_none());
        }
        assert_kept(&mut app, id, &before);
    }

    app.offer_link(None);
    sms_ui(&mut app, &mut time, vec![], None);
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    let (_, output, _) = app.layout(
        top_ui::UiInput {
            time,
            size: [1152, 720],
            scale: 1.,
            focused: true,
        },
        false,
        sms_ui_click(&tree, "Use same cartridge"),
    );
    assert!(output.commands.contains(&ShellCommand::GgSameCartridge));
    app.link_same_cartridge().unwrap();
    assert_ne!(game(&mut app).id, id);
    assert!(game(&mut app).linked);
    let core = &mut game(&mut app).core;
    command(core, Command::Pause);
    command(core, Command::RunField);
    app.refresh_game();
    let picture = app.presenter.picture.as_ref().unwrap().as_frame();
    assert_eq!([picture.width, picture.height], [320, 144]);
    assert!(
        picture
            .pixels
            .as_chunks::<1280>()
            .0
            .iter()
            .all(|row| row[..640] == row[640..])
    );
    app.close().unwrap();
}

#[test]
fn gg_link_reports_picker_and_battery_failures() {
    let scratch = Scratch::new("gg-link-errors");
    let mut app = desktop(&scratch.0.join("config"));
    let a = write(&scratch.0, "A.gg", &eight_bit_cart(6, &[0x76]));
    app.open(&a).unwrap();
    let id = game(&mut app).id;
    let before = settle(&mut app);

    app.offer_link(Some(top_ui::game_list::GameId(0)));
    assert!(app.link_prompt.is_none());
    assert_eq!(
        app.notice.take().unwrap().0,
        "Could not find that game in the library."
    );

    let (send, receive) = mpsc::channel();
    app.offer_link(None);
    app.link_picker = Some((app.link_prompt.take().unwrap(), receive));
    drop(send);
    assert!(app.poll_choices());
    assert!(app.link_picker.is_none());
    assert_eq!(
        app.notice.take().unwrap().0,
        "The cartridge picker for Game Gear B closed unexpectedly."
    );
    assert_kept(&mut app, id, &before);

    let b_cart = link_cart([0, 0]);
    let b = write(&scratch.0, "bad-save.gg", &b_cart);
    let save_name = format!("gg-{}-sega-32k-link-b.srm", game_key(&b_cart));
    let save = game(&mut app).files.save.with_file_name(&save_name);
    fs::write(&save, [0]).unwrap();
    app.offer_link(None);
    let insert = app.link_prompt.take().unwrap();
    app.finish_link_picker(&insert, Ok(Some(b))).unwrap();
    let dialog = app.dialog.take().unwrap();
    assert_eq!(
        dialog.lines,
        ["The battery save for Game Gear B does not fit the cartridge."]
    );
    assert!(dialog.detail.unwrap().contains(&save_name));
    assert_kept(&mut app, id, &before);

    app.close().unwrap();
}

#[test]
fn gg_link_key_conflicts_name_seat_b() {
    assert_eq!(
        crate::library::row_name(Layout::GameGear, Port::Two, Button::Start),
        "Start on Game Gear B"
    );
}

fn link_cart(rgb: [u8; 2]) -> Vec<u8> {
    let mut program = Vec::new();
    let mut out = |port, value| program.extend([0x3e, value, 0xd3, port]);
    for value in [0x04, 0x80, 0x00, 0x81, 0x20, 0xc0] {
        out(0xbf, value);
    }
    out(0xbe, rgb[0]);
    out(0xbe, rgb[1]);
    let reader = u8::try_from(program.len()).unwrap();
    program.extend([
        0x3e,
        8,
        0x32,
        0xfc,
        0xff, // Map SRAM.
        0x3a,
        2,
        0x80,
        0x3c,
        0x32,
        2,
        0x80, // Count boots in byte 2.
        0xdb,
        0x00,
        0x32,
        1,
        0x80, // Read Start into byte 1.
        0xc3,
        reader + 12,
        0,
    ]);
    eight_bit_cart(6, &program)
}

#[test]
fn gg_link_desktop_runs_both_pads_crops_focus_reset_and_resume() {
    use std::sync::{Arc, Mutex};
    use top_ui::shell::GgView;

    #[derive(Clone, Default)]
    struct Inputs(Arc<Mutex<Vec<input::ControlChange>>>);
    impl input::InputProvider for Inputs {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(input::ControlChange)) {
            std::mem::take(&mut *self.0.lock().unwrap())
                .into_iter()
                .for_each(change);
        }
    }

    let scratch = Scratch::new("gg-link-desktop");
    let keys = Inputs::default();
    let mut app = desktop_with_input(&scratch.0.join("config"), keys.clone());
    let cart_a = link_cart([0x0f, 0x00]);
    let cart_b = link_cart([0x00, 0x0f]);
    let a = write(&scratch.0, "base.gg", &link_cart([0xf0, 0x00]));
    let b = write(&scratch.0, "blue.gg", &cart_b);
    let mut patched = crate::launch::stage_bytes(
        &app.config.settings,
        &app.folders,
        top_content::Source::file(&a),
        cart_a.clone(),
        None,
    )
    .unwrap();
    patched.patch_title = Some("Red patch".into());
    app.switch(patched, None, None).unwrap();
    let save_a = game(&mut app).files.save.clone();
    app.offer_link(None);
    let (send, receive) = mpsc::channel();
    app.link_picker = Some((app.link_prompt.take().unwrap(), receive));
    send.send(Ok(Some(b))).unwrap();
    app.poll_choices();
    let save_b = save_a.with_file_name(format!("gg-{}-sega-32k-link-b.srm", game_key(&cart_b)));
    // Take the launch Resume's reply before `command` drains it unseen.
    sms_drain(&mut app);
    let running = game(&mut app);
    assert!(running.linked);
    assert_eq!(running.title, "Red patch");
    assert_eq!(running.key, game_key(&cart_a));
    assert_eq!(running.patched.as_deref(), Some(&cart_a));
    assert_ne!(running.files.slots[0], save_a);
    assert!(
        running.files.slots[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("gg-link-")
    );
    command(&mut running.core, Command::Pause);
    let status = running.core.runtime.status();
    assert_eq!(
        [status.port_one_device, status.port_two_device],
        [Some(1); 2]
    );
    assert_eq!(status.gg_audio_focus, Some(top_session::GgSeat::A));

    for (control, expected) in [
        (Control::Key(0x28), [0, 0x80]), // Enter for A.
        (Control::Gamepad(1, Button::Start), [0x80, 0]),
        (Control::Key(0x18), [0x80, 0]), // U for B.
        (Control::Gamepad(0, Button::Start), [0, 0x80]),
    ] {
        for (pressed, expected) in [(true, expected), (false, [0x80; 2])] {
            keys.0.lock().unwrap().push(input::ControlChange {
                control,
                pressed,
            });
            let core = &mut game(&mut app).core;
            command(core, Command::RunField);
            core.runtime.commit_save().unwrap().recv().unwrap().unwrap();
            let actual = [&save_a, &save_b].map(|path| fs::read(path).unwrap()[1] & 0x80);
            assert_eq!(actual, expected, "{control:?}, pressed={pressed}");
        }
    }
    app.refresh_game();

    assert_link_crops(&mut app);

    app.game_command(ShellCommand::GgAudioFocus { seat_b: true })
        .unwrap();
    let core = &mut game(&mut app).core;
    assert!(matches!(
        command(core, Command::RunField),
        top_runtime::Reply::Done
    ));
    assert_eq!(
        core.runtime.status().gg_audio_focus,
        Some(top_session::GgSeat::B)
    );
    assert_link_reset_and_resume(&mut app, [&save_a, &save_b]);

    app.open(&a).unwrap();
    assert!(!game(&mut app).linked);
    let core = &mut game(&mut app).core;
    command(core, Command::Pause);
    command(core, Command::RunField);
    assert_eq!(core.runtime.status().port_two_device, None);
    app.refresh_game();
    let frame = app.presenter.picture.as_ref().unwrap().as_frame();
    assert_eq!([frame.width, frame.height], [160, 144]);
    assert_eq!(app.presenter.gg_view, GgView::SideBySide);
    app.close().unwrap();
}

fn assert_link_reset_and_resume(
    app: &mut Desktop<impl input::InputProvider + Clone + 'static>,
    saves: [&Path; 2],
) {
    let slot = SlotNumber::new(1).unwrap();
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    sms_drain(app);
    assert!(game(app).slots[slot.index()].is_some());
    let saved_cut = game(app).core.runtime.status().cut;

    let boot_counts = saves.map(|path| fs::read(path).unwrap()[2]);
    app.game_command(ShellCommand::Reset).unwrap();
    command(&mut game(app).core, Command::RunField);
    game(app)
        .core
        .runtime
        .commit_save()
        .unwrap()
        .recv()
        .unwrap()
        .unwrap();
    assert_eq!(
        saves.map(|path| fs::read(path).unwrap()[2]),
        boot_counts.map(|count| count.wrapping_add(1))
    );
    assert_eq!(
        game(app).core.runtime.status().gg_audio_focus,
        Some(top_session::GgSeat::B)
    );

    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    sms_drain(app);
    let cut = game(app).core.runtime.status().cut;
    assert_eq!(cut, saved_cut);
    app.game_command(ShellCommand::TogglePause).unwrap();
    wait_for("the linked pair to resume", || {
        let status = game(app).core.runtime.status();
        !status.paused && status.cut.edge > cut.edge
    });
}

fn assert_link_crops(app: &mut Desktop<impl input::InputProvider + Clone + 'static>) {
    use top_ui::shell::GgView;
    for (view, width, left, right) in [
        (GgView::SideBySide, 320, [255, 0, 0], [0, 0, 255]),
        (GgView::AOnly, 160, [255, 0, 0], [255, 0, 0]),
        (GgView::BOnly, 160, [0, 0, 255], [0, 0, 255]),
    ] {
        app.game_command(ShellCommand::GgView(view)).unwrap();
        let rendered = app.presenter.capture_png().unwrap();
        let mut decoder = png::Decoder::new(std::io::Cursor::new(rendered))
            .read_info()
            .unwrap();
        let mut rgb = vec![0; decoder.output_buffer_size().unwrap()];
        let frame = decoder.next_frame(&mut rgb).unwrap();
        assert_eq!([frame.width, frame.height], [width, 144]);
        assert_eq!(rgb[..3], left);
        let right_at = (width as usize - 1) * 3;
        assert_eq!(rgb[right_at..right_at + 3], right);
        let video = app.presenter.game_video().unwrap();
        assert_eq!(video.aspect.numerator, if width == 320 { 20 } else { 10 });
        assert_eq!(video.aspect.denominator.get(), 9);
        assert_eq!(video.native_height, 144);
    }
}

#[test]
fn a_movie_plays_on_the_console_that_recorded_it_whatever_the_player_uses_now() {
    use top_runtime::movie::{MovieCommand, MovieEvent, Outcome};

    let scratch = Scratch::new("sms-movie");
    let mut app = desktop(&scratch.0.join("config"));
    // Counts in work RAM: inc a; ld ($c000),a; jr to the start.
    let cart = |region| eight_bit_cart(region, &[0x3c, 0x32, 0x00, 0xc0, 0x18, 0xfa]);
    let titles = [("movie.sms", cart(4)), ("movie.gg", cart(7))];
    for (name, cart) in titles {
        app.config.settings.options.remove(top_host_api::ENHANCED_PSG_KEY);
        let path = write(&scratch.0, name, &cart);
        app.open(&path).unwrap();
        barrier(&mut app);
        assert!(movies::can_record(game(&mut app)), "{name}");
        let core = &mut game(&mut app).core;
        // Ends on a whole field, where a recording can start.
        command(core, Command::UserPause);
        let system = "test".into();
        command(core, Command::Movie(MovieCommand::RecordFromHere { system }));
        for _ in 0..3 {
            command(core, Command::RunField);
        }
        let stop = Command::Movie(MovieCommand::Stop);
        let top_runtime::Reply::Movie(movie) = command(core, stop) else {
            panic!("no movie of {name}");
        };

        let options = &mut app.config.settings.options;
        options.insert(top_host_api::ENHANCED_PSG_KEY.into(), "on".into());
        let mut staged = app.restage(app.game.as_ref().unwrap()).unwrap();
        assert_eq!(staged.enhanced_psg(), Some(true));
        staged
            .set_movie((*movie).clone(), &app.config.settings, &app.folders)
            .unwrap();
        assert!(staged.movie().is_some());
        let mut replay = staged
            .spawn_with_media(app.clock.clone(), top_runtime::RuntimeOptions::default(), None)
            .unwrap();
        let unchecked = false;
        command(&mut replay, Command::Movie(MovieCommand::Play { movie, unchecked }));
        replay.send(Command::Resume).unwrap();
        let ended = loop {
            if let Event::Movie(event) = replay.runtime.events().recv().unwrap() {
                break event;
            }
        };
        assert_eq!(ended, MovieEvent::Ended(Outcome::Reproduced), "{name}");
    }
    app.close().unwrap();
}

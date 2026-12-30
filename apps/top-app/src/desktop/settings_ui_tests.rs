// SPDX-License-Identifier: MPL-2.0
#[test]
fn profile_refusals_use_the_interface_language_for_claims_and_debugger_rules() {
    use top_host_api::{DebugError, Rule, RuleSelector};
    use top_runtime::CommandError;

    let scratch = Scratch::new("execution-profile-refusals");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "title.bin", &counter(b'Q'));
    app.open(&rom).unwrap();
    settle(&mut app);
    app.events.open = true;
    for tag in ["en-US", "de", "es", "ja", "pt-BR"] {
        let locale = top_i18n::LocaleSnapshot::for_tag(tag);
        app.bridge.set_locale(locale.clone());
        let accurate = locale.t("execution-exact");
        for (reason, id) in [
            (
                top_session::TDO_PLAY_PROFILE_CLAIM_REFUSAL,
                "tdo-claim-requires-exact",
            ),
            (
                top_session::execution::EXACT_REQUIRED,
                "execution-claim-requires-exact",
            ),
        ] {
            game(&mut app).pending.insert(10001, Pending::EnableIntegrity);
            app.event(Event::Command {
                tag: 10001,
                result: Err(CommandError::Debug(DebugError::IntegrityOption(reason))),
            });
            let message = app.notice.take().unwrap().0;
            assert_eq!(message, locale.t(id));
            assert!(message.contains(&accurate));
        }
        for (reason, id) in [
            (
                top_session::TDO_PLAY_PROFILE_DEBUG_REFUSAL,
                "tdo-debugger-requires-exact",
            ),
            (
                top_session::jag::TIMING_DEBUGGER_REQUIRES_EXACT,
                "jaguar-debugger-requires-exact",
            ),
        ] {
            let command = debugger::Command::SetRule(Rule {
                source: top_session::M68K,
                selector: RuleSelector::Instruction { pc: 0 },
            });
            game(&mut app).pending.insert(10002, Pending::Debug(command));
            app.event(Event::Command {
                tag: 10002,
                result: Err(CommandError::Debug(DebugError::RefusedBecause(reason))),
            });
            let message = app.events.rule_result.take().unwrap();
            assert_eq!(message, locale.t(id));
            assert!(message.contains(&accurate));
        }
    }
    app.close().unwrap();
}

#[test]
fn profile_deferral_changes_only_the_next_launch_and_a_failed_restart_keeps_the_game() {
    use top_host_api::ExecutionProfile::{Exact, Fast, Play};
    use top_ui::{game_list::System::MegaDrive, settings::ExecutionEdit};

    let scratch = Scratch::new("execution-profile-launch");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let rom = write(&scratch.0, "title.bin", &counter(b'Q'));
    app.open(&rom).unwrap();
    let key = game(&mut app).key.clone();
    let id = game(&mut app).id;
    let before = settle(&mut app);
    let edit = |choice, restart| ExecutionEdit::Choose {
        system: MegaDrive,
        game: Some(key.clone()),
        choice,
        restart,
    };
    assert!(app.profile_page(MegaDrive, Some(&key)).is_none());
    app.bridge.set_locale(top_i18n::LocaleSnapshot::source());
    let error = app.edit_profile(edit(Some(Play), true)).unwrap_err();
    assert!(error.to_string().contains("Balanced"));
    assert!(error.to_string().contains("Accurate"));
    app.bridge.set_locale(top_i18n::LocaleSnapshot::for_tag("pt-BR"));
    let error = app.edit_profile(edit(Some(Play), true)).unwrap_err();
    assert!(error.to_string().contains("Equilibrado"));
    assert!(error.to_string().contains("Preciso"));
    assert!(!app.config.settings.has_game_profile(MegaDrive, &key));
    app.edit_profile(edit(Some(Exact), false)).unwrap();
    assert_kept(&mut app, id, &before);
    let file = ConfigFile::open(root.join("config.toml")).unwrap();
    assert!(file.settings.has_game_profile(MegaDrive, &key));
    assert_eq!(file.settings.execution_profile(MegaDrive, Some(&key), Fast), Exact);
    assert!(!file.settings.has_game_profile(MegaDrive, "other"));
    app.edit_profile(edit(None, false)).unwrap();
    assert!(!app.config.settings.has_game_profile(MegaDrive, &key));
    fs::remove_file(rom).unwrap();
    assert!(app.edit_profile(edit(Some(Exact), true)).is_err());
    assert_kept(&mut app, id, &before);
    assert!(!app.config.settings.has_game_profile(MegaDrive, &key));
    app.close().unwrap();
}

#[test]
fn fast_cartridge_rom_checkbox_persists_only_for_the_selected_32x_game() {
    use top_host_api::OptionSet;
    use top_session::X32_FAST_CARTRIDGE_ROM_KEY as KEY;
    use top_ui::accesskit::{Role, Toggled, TreeUpdate};

    const LABEL: &str = "Fast cartridge ROM access (homebrew)";
    let scratch = Scratch::new("fast-cart-rom");
    let dir = scratch.0.join("Config");
    fs::create_dir(&dir).unwrap();
    let config_path = dir.join("config.toml");
    let open = || {
        let mut config = ConfigFile::open_desktop(config_path.clone()).unwrap();
        config
            .settings
            .library_view
            .insert("online_database".into(), false.into());
        Desktop::new(
            config,
            Folders::legacy(dir.clone()),
            SdlBackend::default(),
            Err("no audio in tests".into()),
            SdlInput::default(),
        )
    };
    let make_game = |name, marker| {
        let mut cart = synthetic_cartridge();
        cart[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
        cart[0x120] = marker;
        (game_key(&cart), write(&scratch.0, name, &cart))
    };
    let (first, first_path) = make_game("first.32x", b'A');
    let (second, second_path) = make_game("second.32x", b'B');
    let add_games = |app: &mut Desktop| {
        app.known.insert(first.clone(), top_content::Source::file(&first_path));
        app.known.insert(second.clone(), top_content::Source::file(&second_path));
    };
    let checked = |tree: &TreeUpdate| {
        tree.nodes.iter().find(|(_, node)| node.role() == Role::CheckBox && node.label() == Some(LABEL))
            .and_then(|(_, node)| node.toggled())
    };
    let game_page = |app: &mut Desktop, key: &str, time: &mut f64| {
        open_sms_game_settings(app, key);
        app.refresh_cartridge_page();
        sms_ui(app, time, vec![], None);
        // Game settings opens on the system's General category. The page
        // list also has an emulator-wide General page.
        sms_ui(app, time, vec![], None)
    };
    let mut time = 0.;
    let mut app = open();
    add_games(&mut app);
    let page = game_page(&mut app, &first, &mut time);
    assert_eq!(checked(&page), Some(Toggled::False));
    let (_, _, mut changes) = app.layout(
        top_ui::UiInput {
            time,
            size: [1152, 720],
            scale: 1.,
            focused: true,
        },
        false,
        sms_ui_click(&page, LABEL),
    );
    time += 0.1;
    assert_eq!(changes.len(), 1);
    let change = changes.pop().unwrap();
    assert_eq!(change.apply, ApplySetting::NextStart);
    app.apply(change).unwrap();
    app.config.save().unwrap();
    assert!(fs::read_to_string(dir.join("Games").join(format!("{first}.toml"))).unwrap().contains(KEY));
    assert!(!fs::read_to_string(&config_path).unwrap_or_default().contains(KEY));
    drop(app);

    let mut app = open();
    add_games(&mut app);
    assert_eq!(checked(&game_page(&mut app, &first, &mut time)), Some(Toggled::True));
    assert_eq!(checked(&game_page(&mut app, &second, &mut time)), Some(Toggled::False));
    assert!(
        !app.options
            .for_system(top_ui::game_list::System::MegaDrive)
            .schema()
            .iter()
            .any(|def| def.key == KEY)
    );
    assert!(
        !app.options
            .for_system(top_ui::game_list::System::X32Cd)
            .schema()
            .iter()
            .any(|def| def.key == KEY)
    );
    // A manually added global value cannot turn the option on for another game.
    app.config.settings.options.insert(KEY.into(), "on".into());
    assert_eq!(
        crate::family_settings(&app.config.settings, &second, Family::S32x).value(KEY),
        Some("off")
    );
}

#[test]
fn bios_page_opens_from_settings_and_labels_each_picker() {
    use top_ui::accesskit::{Action, ActionRequest, TreeId};

    let scratch = Scratch::new("bios-page");
    let mut app = desktop(&scratch.0.join("config"));
    let input = top_ui::UiInput {
        time: 0.,
        size: [1152, 720],
        scale: 1.,
        focused: true,
    };
    let mut dump = std::env::var_os("TOP_UI_DUMP").map(|dir| {
        (
            PathBuf::from(dir),
            Presenter::new(top_gfx::reference::Reference::default()),
        )
    });
    let mut time = 0.;
    let mut frame = |app: &mut Desktop, events| {
        let (mut frame, _, _) = app.layout(top_ui::UiInput { time, ..input }, false, events);
        time += 0.1;
        let tree = frame.accessibility.take().unwrap();
        if let Some((_, reference)) = &mut dump {
            reference
                .draw(input.size, None, frame, Vsync::Off, None, None)
                .unwrap();
        } else {
            frame.textures.clear();
        }
        tree
    };
    let click = |tree: &top_ui::accesskit::TreeUpdate, name: &str| {
        let node = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(name))
            .unwrap_or_else(|| {
                panic!(
                    "no accessible control named {name}; labels: {:?}",
                    tree.nodes
                        .iter()
                        .filter_map(|(_, node)| node.label())
                        .collect::<Vec<_>>()
                )
            })
            .0;
        vec![top_ui::UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: node,
            data: None,
        })]
    };
    let tree = frame(&mut app, Vec::new());
    frame(&mut app, click(&tree, "Settings"));
    let tree = frame(&mut app, Vec::new());
    frame(&mut app, click(&tree, "BIOS…"));
    // Allow the BIOS shortcut to focus the first file row.
    frame(&mut app, Vec::new());
    let tree = frame(&mut app, Vec::new());
    assert!(app.settings_window.is_open());
    for label in [
        "Choose file for Mega Drive TMSS boot ROM",
        "Choose file for SVP internal ROM",
    ] {
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some(label)),
            "{label}"
        );
    }
    assert!(
        tree.nodes
            .iter()
            .any(|(_, node)| node.value() == Some("Missing · Virtua Racing can run without it."))
    );

    // BIOS folder controls now live on Folders; Rewind lives on Hotkeys.
    frame(&mut app, click(&tree, "Folders"));
    let tree = frame(&mut app, Vec::new());
    assert!(
        tree.nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Choose BIOS folder"))
    );
    frame(&mut app, click(&tree, "Hotkeys"));
    let tree = frame(&mut app, Vec::new());
    assert!(
        tree.nodes
            .iter()
            .any(|(_, node)| node.value() == Some("Rewind and fast-forward"))
    );

    if let Some((dir, mut reference)) = dump {
        fs::write(dir.join("bios-page.ppm"), reference.screenshot().unwrap()).unwrap();
    }
}

#[test]
fn settings_swap_and_reset_to_global_keep_the_running_game_and_cut() {
    use top_host_api::{HostEvent, HostEventKind};
    use top_ui::settings::{BindingEdit, SettingsChange};
    let scratch = Scratch::new("live-port-settings");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "test.md", &counter(b'P'));
    app.open(&rom).unwrap();
    let (_, cut) = settle(&mut app);
    let id = game(&mut app).id;
    let key = game(&mut app).key.clone();
    open_sms_game_settings(&mut app, &key);
    app.apply(SettingsChange {
        game: Some(key),
        key: "md_pad_2".into(),
        value: Some("mega-mouse".into()),
        apply: ApplySetting::Live(HostEvent { at: None, kind: HostEventKind::Option {
            key: "md_pad_2".into(), value: "mega-mouse".into()
        }}),
    }).unwrap();
    barrier(&mut app);
    assert_eq!(game(&mut app).core.runtime.status().port_two_device, Some(top_session::MD_MEGA_MOUSE));
    app.binding_edit(BindingEdit::ResetGame);
    barrier(&mut app);
    let running = game(&mut app);
    assert_eq!(running.id, id);
    let status = running.core.runtime.status();
    assert_eq!(status.port_two_device, Some(257));
    assert_eq!(status.cut, cut);
    app.close().unwrap();
}

#[test]
fn a_disc_that_starts_takes_the_options_set_before_it_could() {
    let row = |pairs: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> {
        pairs
            .iter()
            .map(|&(key, value)| (key.into(), value.into()))
            .collect()
    };
    let mut options = std::collections::BTreeMap::new();
    options.insert(
        "disc".into(),
        row(&[("md_region", "japan"), ("md_aperture", "aperture")]),
    );
    options.insert("game".into(), row(&[("md_dac", "kept")]));
    super::settings_ui::adopt_disc_options(&mut options, "disc", "game");
    assert_eq!(options["disc"], row(&[("md_region", "japan")]));
    assert_eq!(
        options["game"],
        row(&[("md_aperture", "aperture"), ("md_dac", "kept")])
    );
    let settled = options.clone();
    super::settings_ui::adopt_disc_options(&mut options, "disc", "game");
    assert_eq!(options, settled);
}

#[test]
fn a_disc_shows_the_region_it_chose_and_keeps_its_own_choice() {
    use top_ui::accesskit::{Role, TreeUpdate};

    let scratch = Scratch::new("disc-region");
    let mut app = desktop(&scratch.0.join("config"));
    let bios = write(&scratch.0, "bios", &crate::launch::no_disc_tests::stand_in());
    for slot in ["mega_cd_europe", "mega_cd_japan"] {
        crate::bios::set_path(&mut app.config.settings, slot, bios.to_str());
    }
    let (cue, bin) = crate::disc_target::tests::cue(&scratch.0, "Europe", false);
    let mut sector = fs::read(&bin).unwrap();
    sector[0x10 + 0x1f0] = b'E';
    fs::write(bin, sector).unwrap();
    app.open(&cue).unwrap();
    assert!(game(&mut app).board.full.contains("Europe"));
    let key = game(&mut app).key.clone();

    let region = |tree: &TreeUpdate| {
        tree.nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::ComboBox)
            .find(|(_, node)| {
                node.label() == Some("Region")
                    || tree.nodes.iter().any(|(id, label)| {
                        node.labelled_by().contains(id)
                            && label.value().or(label.label()) == Some("Region")
                    })
            })
            .and_then(|(_, node)| node.value().map(str::to_owned))
    };
    let mut time = 0.;
    open_sms_game_settings(&mut app, &key);
    sms_ui(&mut app, &mut time, vec![], None);
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    assert_eq!(region(&tree).as_deref(), Some("Automatic (Europe)"));

    let choose = |app: &mut Desktop, value: Option<&str>| {
        app.apply(SettingsChange {
            game: Some(key.clone()),
            key: "md_region".into(),
            value: value.map(str::to_owned),
            apply: ApplySetting::NextStart,
        })
        .unwrap();
    };
    choose(&mut app, Some("japan"));
    let tree = sms_ui(&mut app, &mut time, vec![], None);
    assert_eq!(region(&tree).as_deref(), Some("Japan"));
    app.open(&cue).unwrap();
    assert!(game(&mut app).board.full.contains("Japan"));
    // Another machine has another key. The choice follows the disc, also
    // when the game no longer runs.
    let japanese = game(&mut app).key.clone();
    assert_ne!(japanese, key);
    app.close().unwrap();
    app.apply(SettingsChange {
        game: Some(japanese),
        key: "md_region".into(),
        value: None,
        apply: ApplySetting::NextStart,
    })
    .unwrap();
    app.open(&cue).unwrap();
    assert_eq!(game(&mut app).key, key);
    app.close().unwrap();

    // A region without a BIOS stops the game, not its settings.
    choose(&mut app, Some("usa"));
    let source = top_content::Source::file(&cue);
    let console =
        crate::launch::sega_disc_console(&app.config.settings, &app.folders, &source).unwrap();
    assert_eq!(console.region, Some(top_session::CdRegion::Europe));
    assert_eq!(console.machine_key, None);
    assert_eq!(
        app.config.settings.game_options[&console.key]["md_region"],
        "usa"
    );
}

/// The settings pages cost a walk over every option schema, so a pass
/// builds them only for a window that is open, and builds them again on each
/// such pass: an edit made while it was closed can never show an old row.
#[test]
fn settings_pages_are_built_only_for_an_open_sidebar() {
    use top_ui::accesskit::{Action, ActionRequest, Role, TreeId};

    let scratch = Scratch::new("settings-pages");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "test.md", &counter(b'P'));
    app.open(&rom).unwrap();
    settle(&mut app);
    for _ in 0..5 {
        pass(&mut app, Vec::new());
    }
    assert_eq!(app.settings_page_builds.get(), 0, "a game plays");
    app.close().unwrap();

    let sidebar = |frame: &UiFrame| {
        let nodes = &frame.accessibility.as_ref().unwrap().nodes;
        nodes.iter().any(|(_, node)| {
            node.role() == Role::Pane && node.label() == Some("Settings")
        })
    };
    let escape = || {
        [true, false]
            .map(|pressed| top_ui::UiEvent::Key {
                key: top_ui::Key::Escape,
                physical_key: Some(top_ui::Key::Escape),
                pressed,
                repeat: false,
                modifiers: top_ui::Modifiers::NONE,
            })
            .to_vec()
    };
    let mut app = desktop(&scratch.0.join("library"));
    pass(&mut app, Vec::new());
    for vsync in [true, false] {
        app.settings_page_builds.set(0);
        let frame = pass(&mut app, Vec::new()).0;
        let opener = library_focus_target(&frame, "Open settings");
        let click = top_ui::UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: opener,
            data: None,
        });
        // The click opens the window inside its pass. The pages follow on
        // the next one, which is asked for at once.
        let frame = pass(&mut app, vec![click]).0;
        assert!(app.settings_window.is_open());
        assert_eq!(app.settings_page_builds.get(), 0);
        assert_eq!(frame.repaint_after, Duration::ZERO);
        app.config.settings.vsync = vsync;
        // Build the sidebar from the current config on the next pass.
        pass(&mut app, Vec::new());
        assert_eq!(app.settings_page_builds.get(), 1);
        assert_eq!(app.settings_pages().video.vsync, vsync);
        app.settings_page_builds.set(0);
        assert!(sidebar(&pass(&mut app, Vec::new()).0));
        assert_eq!(app.settings_page_builds.get(), 1, "rows stay live");

        pass(&mut app, escape());
        assert!(!app.settings_window.is_open());
        app.settings_page_builds.set(0);
        // The first closed pass gives focus back to the opener.
        pass(&mut app, Vec::new());
        let frame = pass(&mut app, Vec::new()).0;
        assert!(!sidebar(&frame));
        assert_eq!(
            frame.accessibility.as_ref().unwrap().focus,
            library_focus_target(&frame, "Open settings")
        );
        assert_eq!(app.settings_page_builds.get(), 0);
    }
}

/// A healthy file of each family, or why none stands here.
fn healthy_cartridge(family: top_content::Family) -> Option<(String, Vec<u8>)> {
    use crate::launch::identity_tests as cart;
    use top_content::Family;

    let (name, bytes) = match family {
        Family::MegaDrive => ("a.md", synthetic_cartridge()),
        Family::S32x => {
            let mut rom = synthetic_cartridge();
            rom[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
            ("a.32x", rom)
        }
        Family::MasterSystem => ("a.sms", cart::sega_8bit(4)),
        Family::GameGear => ("a.gg", cart::sega_8bit(6)),
        Family::Atari7800 => ("a.a78", cart::atari_7800()),
        Family::Lynx => ("a.o", cart::lynx()),
        Family::GameBoy => ("a.gb", cart::game_boy(0)),
        Family::GameBoyColor => ("a.gbc", cart::game_boy(0xc0)),
        Family::Nes => ("a.nes", cart::nes()),
        Family::Snes => ("a.sfc", cart::snes()),
        Family::NeoGeoPocket => ("a.ngp", cart::neo_geo_pocket()),
        Family::NeoGeoPocketColor => {
            let mut rom = cart::neo_geo_pocket();
            rom[0x23] = 0x10;
            ("a.ngc", rom)
        }
        // Sets and discs have pages of their own, an XEGS cartridge is chosen
        // on a page of its own, and the NES tests open a disk's page. An
        // Odyssey card has no file. Marty boots from a disc or floppy.
        Family::NeoGeo
        | Family::NeoGeoCd
        | Family::Pcfx
        | Family::Tdo
        | Family::Psx
        | Family::Dc
        | Family::Saturn
        | Family::Marty
        | Family::Pippin
        | Family::Atari8Bit
        | Family::Fds
        | Family::CpsChanger
        | Family::Odyssey => {
            return None;
        }
        _ => return Some(sample(family)),
    };
    Some((name.to_owned(), bytes))
}

/// The cartridge that the family's snapshot file describes.
fn sample(family: top_content::Family) -> (String, Vec<u8>) {
    let key = family.key();
    let lines = super::family_tables_tests::recorded("sample");
    let line = lines
        .iter()
        .find_map(|line| line.strip_prefix(&format!("sample {key} ")))
        .unwrap_or_else(|| panic!("tests/families/{key}.txt has no `sample` line"));
    let fields: Vec<_> = line.split(' ').collect();
    let (&[name, len, fill], head) = fields.split_first_chunk().expect("name, bytes, fill");
    let hex = |byte: &str| u8::from_str_radix(byte, 16).expect("a hex byte");
    let mut bytes = vec![hex(fill); len.parse().expect("a number of bytes")];
    let head = head.concat();
    for (at, slot) in (0..head.len()).step_by(2).zip(&mut bytes) {
        *slot = hex(&head[at..at + 2]);
    }
    (name.to_owned(), bytes)
}

#[test]
fn arcade_folder_settings_use_the_whole_set() {
    let scratch = Scratch::new("arcade-folder-settings");
    let mut app = desktop(&scratch.0.join("config"));
    let folder = scratch.0.join("test_board");
    fs::create_dir(&folder).unwrap();
    let marker = top_content::arcade::MARKER;
    fs::write(folder.join("board.arc"), marker).unwrap();
    let key = game_key(marker);
    app.known
        .insert(key.clone(), top_content::Source::file(&folder));
    open_sms_game_settings(&mut app, &key);
    app.refresh_cartridge_page();
    let (_, _, page, found) = app.cartridge_page.as_ref().unwrap();
    assert_eq!(*found, Some(top_content::Family::Arcade));
    assert!(!page.problem && !page.in_use.is_empty());
}

#[test]
fn a_healthy_cartridge_of_any_family_shows_no_problem_in_its_settings() {
    let scratch = Scratch::new("healthy-cartridge-pages");
    let mut app = desktop(&scratch.0.join("config"));
    let mut wrong = Vec::new();
    for &family in top_content::Family::ALL {
        let Some((name, bytes)) = healthy_cartridge(family) else {
            continue;
        };
        let key = game_key(&bytes);
        let path = write(&scratch.0, &name, &bytes);
        app.known
            .insert(key.clone(), top_content::Source::file(&path));
        open_sms_game_settings(&mut app, &key);
        app.cartridge_page = None;
        app.refresh_cartridge_page();
        let (_, _, page, found) = app.cartridge_page.as_ref().expect("a page");
        let system = page.system.as_ref().is_some_and(|system| system.problem);
        if page.problem || system || *found != Some(family) {
            wrong.push(format!("{name}: {found:?}: {}", page.in_use));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn running_system_uses_pcfx_and_tdo_family_even_with_a_mounted_disc() {
    use top_content::Family;
    use top_ui::game_list::System;
    let scratch = Scratch::new("running-system-disc-families");
    let path = write(&scratch.0, "game.md", &synthetic_cartridge());
    let mut app = desktop(&scratch.0.join("config"));
    app.open(&path).unwrap();
    let mounted = |kind| super::disc::Mounted {
        reading: top_ui::shell::DiscReading {
            kind,
            video_fault: false,
            tray: None,
            titles: Vec::new(),
            short: String::new(),
            detail: String::new(),
        },
        slot_dir: String::new(),
        warnings: false,
        targets: Vec::new(),
        x32cd: false,
    };
    for (family, kind, expected) in [
        (
            Family::Pcfx,
            top_ui::shell::DiscKind::PcFx { fxbmp: false },
            System::Pcfx,
        ),
        (Family::Tdo, top_ui::shell::DiscKind::Tdo, System::Tdo),
    ] {
        let running = game(&mut app);
        running.family = family;
        running.hardware_family = family;
        running.cd = Some(mounted(kind));
        assert_eq!(super::settings_ui::running_system(running), expected);
    }
    app.close().unwrap();
}

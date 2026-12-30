// SPDX-License-Identifier: MPL-2.0
/// The accessibility node of the game list row titled `title`.
fn row(frame: &UiFrame, title: &str) -> top_ui::accesskit::NodeId {
    let tree = frame.accessibility.as_ref().expect("an accessibility tree");
    tree.nodes
        .iter()
        .find(|(_, node)| {
            node.role() == top_ui::accesskit::Role::Button && node.label() == Some(title)
        })
        .unwrap_or_else(|| panic!("no row {title:?}"))
        .0
}

fn rescan(app: &mut Desktop) {
    app.scan();
    wait_for("the rescan", || {
        app.poll_choices();
        !app.library.scanning()
    });
}

fn write_library_cartridges(roms: &Path) {
    for (file, title, code, maker, region, bytes) in [
        (
            "circuit",
            "Aurora Circuit",
            "AC-001",
            "(C)NIGHT 2024",
            "UE",
            2 << 20,
        ),
        (
            "harbor",
            "Brass Harbor",
            "BH-002",
            "(C)T-781 1996",
            "J",
            3 << 20,
        ),
        (
            "Some Game (Brazil)",
            "OTHER GAME",
            "CR-010",
            "(C)COPPER 2025",
            "JUE",
            4 << 20,
        ),
        (
            "field",
            "Field Notes",
            "FN-003",
            "(C)NORTH 2023",
            "E",
            1 << 20,
        ),
        (
            "meridian",
            "Glass Meridian",
            "GM-012",
            "(C)T-024 1994",
            "U",
            5 << 19,
        ),
        (
            "garden",
            "Moon Garden",
            "MG-101",
            "(C)LUNAR 2026",
            "JU",
            2 << 20,
        ),
        ("night-build", "", "", "", "", 76 << 10),
    ] {
        let mut cart = synthetic_cartridge();
        cart[0x1f0] = 0;
        for (offset, field) in [
            (0x110, maker),
            (0x150, title),
            (0x183, code),
            (0x1f0, region),
        ] {
            cart[offset..offset + field.len()].copy_from_slice(field.as_bytes());
        }
        let path = write(roms, &format!("{file}.md"), &cart);
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(bytes)
            .unwrap();
    }
}
#[test]
fn scanned_headers_and_sparse_homebrew_reach_the_library() {
    use top_ui::accesskit::{Action, ActionRequest, TreeId};

    let scratch = Scratch::new("library-headers");
    let mut app = desktop(&scratch.0.join("config"));
    let roms = scratch.0.join("cartridges");
    fs::create_dir(&roms).unwrap();
    write_library_cartridges(&roms);
    app.config.settings.add_content_path(roms);
    rescan(&mut app);

    let input = top_ui::UiInput {
        time: 0.,
        size: [1152, 720],
        scale: 1.,
        focused: true,
    };
    let (mut first, _, _) = app.layout(input, false, Vec::new());
    let target = row(&first, "Some Game (Brazil)");
    let sparse = row(&first, "night-build");
    let tree = first.accessibility.as_ref().unwrap();
    let description = |id| {
        tree.nodes
            .iter()
            .find(|(key, _)| *key == id)
            .unwrap()
            .1
            .description()
            .unwrap()
    };
    assert!(description(target).contains("Code: CR-010. Publisher: COPPER. Year: 2025."));
    assert!(description(target).contains("Header name: OTHER GAME."));
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("OTHER GAME"))
    );
    assert!(description(sparse).contains("Region: Unknown. Size: 0.07 MiB."));

    if let Some(dir) = std::env::var_os("TOP_UI_DUMP") {
        let mut reference = Presenter::new(top_gfx::reference::Reference::default());
        reference
            .draw(input.size, None, first, Vsync::Off, None, None)
            .unwrap();
        let focus = top_ui::UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: target,
            data: None,
        });
        for (time, events) in [(0.1, vec![focus]), (0.2, Vec::new())] {
            let (frame, _, _) = app.layout(top_ui::UiInput { time, ..input }, false, events);
            reference
                .draw(input.size, None, frame, Vsync::Off, None, None)
                .unwrap();
        }
        fs::write(
            PathBuf::from(dir).join("scanned-library.ppm"),
            reference.screenshot().unwrap(),
        )
        .unwrap();
    } else {
        first.textures.clear();
    }
}

#[test]
fn library_refresh_clears_search_and_filters_only_when_requested() {
    use top_ui::{
        UiEvent,
        accesskit::{Action, ActionRequest, TreeId},
        game_list::{Column, Sort, System, ViewMode},
    };

    let scratch = Scratch::new("library-refresh-filters");
    let roms = scratch.0.join("roms");
    fs::create_dir(&roms).unwrap();
    write_library_cartridges(&roms);
    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.add_content_path(roms);
    app.shell.library.view.system = System::MegaDrive;
    app.shell.library.view.mode = ViewMode::List;
    let sort = Sort {
        column: Column::Region,
        descending: false,
    };
    app.shell.library.view.all_sort = sort;
    rescan(&mut app);

    let click = |frame: &UiFrame, name| sms_ui_click(frame.accessibility.as_ref().unwrap(), name);
    let focus = |id| {
        UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None,
        })
    };
    let (frame, _) = pass(&mut app, Vec::new());
    pass(&mut app, click(&frame, "Filters"));
    let (frame, _) = pass(&mut app, Vec::new());
    pass(&mut app, click(&frame, "Japan"));
    pass(
        &mut app,
        [true, false]
            .map(|pressed| UiEvent::Key {
                key: top_ui::Key::Escape,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: top_ui::Modifiers::NONE,
            })
            .into(),
    );
    let (frame, _) = pass(&mut app, Vec::new());
    pass(
        &mut app,
        vec![focus(library_focus_target(&frame, "Filter"))],
    );
    let (frame, _) = pass(&mut app, vec![UiEvent::Text("harbor".into())]);
    pass(&mut app, vec![focus(row(&frame, "harbor"))]);

    let assert_list = |frame: &UiFrame, search, count, japan| {
        let field = library_focus_target(frame, "Filter");
        let nodes = &frame.accessibility.as_ref().unwrap().nodes;
        let search_node = nodes.iter().find(|(id, _)| *id == field).unwrap();
        assert_eq!(search_node.1.value().unwrap_or_default(), search);
        assert!(
            nodes
                .iter()
                .any(|(_, node)| node.value().or(node.label()) == Some(count))
        );
        assert_eq!(
            nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Remove Japan filter")),
            japan
        );
    };
    // A folder-triggered rescan publishes new rows through the normal scan path.
    rescan(&mut app);
    let (frame, _) = pass(&mut app, Vec::new());
    assert_list(&frame, "harbor", "1 of 7 games", true);
    let selected = app.shell.library.details_request().unwrap().0;

    let (_, commands) = pass(
        &mut app,
        click(&frame, "Refresh library and clear the search"),
    );
    assert_eq!(commands, [ShellCommand::RefreshLibrary]);
    app.refresh_library_from_user();
    assert!(app.library.scanning());
    wait_for("the manual refresh", || {
        app.poll_choices();
        !app.library.scanning()
    });
    let (frame, _) = pass(&mut app, Vec::new());
    assert_list(&frame, "", "7 games", false);
    assert_eq!(app.shell.library.details_request().unwrap().0, selected);
    assert_eq!(app.shell.library.view.system, System::MegaDrive);
    assert_eq!(app.shell.library.view.mode, ViewMode::List);
    assert_eq!(app.shell.library.view.all_sort, sort);
}

/// Astra's case (reference 341): Beta has the keyboard, a rescan lists Alpha
/// ahead of it, and Enter arrives on the pass that shows the new list.
/// Beta starts, because a row's ID names its file. A file the rescan
/// no longer finds starts nothing.
#[test]
fn enter_after_a_rescan_starts_the_focused_file() {
    use top_ui::{
        UiEvent,
        accesskit::{Action, ActionRequest, TreeId},
    };
    let scratch = Scratch::new("desktop-rescan");
    let root = scratch.0.join("config");
    let roms = scratch.0.join("roms");
    fs::create_dir_all(&roms).unwrap();
    let beta = write(&roms, "Beta.bin", &counter(b'B'));
    write(&roms, "Delta.bin", &counter(b'D'));
    let mut app = desktop(&root);
    app.config.settings.add_content_path(roms.clone());
    rescan(&mut app);

    pass(&mut app, Vec::new());
    let (frame, _) = pass(&mut app, Vec::new());
    let focus = UiEvent::Accessibility(ActionRequest {
        action: Action::Focus,
        target_node: row(&frame, "Beta"),
        target_tree: TreeId::ROOT,
        data: None,
    });
    pass(&mut app, vec![focus]);
    let (frame, _) = pass(&mut app, Vec::new());
    let tree = frame.accessibility.as_ref().unwrap();
    assert_eq!(tree.focus, row(&frame, "Beta"), "Beta has the keyboard");

    let second = scratch.0.join("other");
    fs::create_dir(&second).unwrap();
    app.config.settings.add_content_path(second.clone());
    write(&second, "Alpha.bin", &counter(b'A'));
    write(&roms, "Charlie.bin", &counter(b'C'));
    let f5 = [true, false].map(|pressed| UiEvent::Key {
        key: top_ui::Key::F5,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: top_ui::Modifiers::NONE,
    });
    let (_, commands) = pass(&mut app, f5.into());
    assert_eq!(commands, [ShellCommand::RefreshLibrary]);
    app.refresh_library();
    assert!(app.library.scanning());
    app.folder_note = Some("scan already in flight".into());
    app.refresh_library();
    assert_eq!(app.folder_note.as_deref(), Some("scan already in flight"));
    wait_for("the refresh", || {
        app.poll_choices();
        !app.library.scanning()
    });
    let enter = [true, false].map(|pressed| UiEvent::Key {
        key: top_ui::Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: top_ui::Modifiers::NONE,
    });
    let (frame, commands) = pass(&mut app, enter.into());
    row(&frame, "Alpha");
    row(&frame, "Charlie");
    assert_eq!(
        frame.accessibility.as_ref().unwrap().focus,
        row(&frame, "Beta")
    );
    let [ShellCommand::Launch(id)] = commands[..] else {
        panic!("Enter launches one row: {commands:?}");
    };
    app.launch(id);
    wait_for("cartridge load", || {
        app.poll_choices();
        app.loading.is_none()
    });
    assert!(app.dialog.is_none());
    assert_eq!(game(&mut app).title, "Beta");
    let running = game(&mut app).id;

    // Beta leaves the folder: its row's ID now starts nothing.
    fs::remove_file(&beta).unwrap();
    app.refresh_library();
    wait_for("the refresh during play", || {
        app.poll_choices();
        !app.library.scanning()
    });
    app.launch(id);
    wait_for("cartridge load", || {
        app.poll_choices();
        app.loading.is_none()
    });
    assert_eq!(game(&mut app).id, running, "the running game carries on");
    app.close().unwrap();
}

#[test]
fn the_library_launches_the_selected_archive_member() {
    use std::io::Write as _;
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    let scratch = Scratch::new("library-archive");
    let mut app = desktop(&scratch.0.join("config"));
    let roms = scratch.0.join("cartridges");
    fs::create_dir(&roms).unwrap();
    let path = roms.join("Collection.zip");
    let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
    let first = synthetic_cartridge();
    let mut second = first.clone();
    second[0x150] = b'B';
    for (name, bytes) in [("First.md", &first), ("sub/Second.bin", &second)] {
        archive
            .start_file(
                name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
        archive.write_all(bytes).unwrap();
    }
    archive.finish().unwrap();
    app.config.settings.add_content_path(roms);
    rescan(&mut app);

    let (frame, _) = pass(&mut app, Vec::new());
    row(&frame, "Collection — First");
    let selected = row(&frame, "Collection — Second");
    let tree = frame.accessibility.as_ref().unwrap();
    let (_, node) = tree.nodes.iter().find(|(id, _)| *id == selected).unwrap();
    assert!(
        node.description()
            .unwrap()
            .contains("Collection.zip / sub/Second.bin")
    );
    let id = app
        .library
        .listed()
        .into_iter()
        .find(|(_, game)| game.source.game_path() == Path::new("Second.bin"))
        .unwrap()
        .0;
    app.launch(id);
    wait_for("cartridge load", || {
        app.poll_choices();
        app.loading.is_none()
    });
    assert!(app.dialog.is_none());
    assert_eq!(game(&mut app).title, "Collection — Second");
    assert_eq!(game(&mut app).key, crate::game_key(&second));
    app.close().unwrap();
}

#[test]
fn a_single_rom_archive_uses_its_filename_in_the_library_and_during_play() {
    use std::io::Write as _;
    use zip::{ZipWriter, write::SimpleFileOptions};

    let scratch = Scratch::new("library-single-archive");
    let mut app = desktop(&scratch.0.join("config"));
    let roms = scratch.0.join("cartridges");
    fs::create_dir(&roms).unwrap();
    let path = roms.join("My Game.zip");
    let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
    let rom = synthetic_cartridge();
    archive
        .start_file("rom.bin", SimpleFileOptions::default())
        .unwrap();
    archive.write_all(&rom).unwrap();
    archive.finish().unwrap();
    app.config.settings.add_content_path(roms);
    rescan(&mut app);

    let (frame, _) = pass(&mut app, Vec::new());
    row(&frame, "My Game");
    let id = app.library.listed()[0].0;
    app.launch(id);
    wait_for("cartridge load", || {
        app.poll_choices();
        app.loading.is_none()
    });
    assert!(app.dialog.is_none());
    assert_eq!(game(&mut app).title, "My Game");
    assert_eq!(game(&mut app).key, crate::game_key(&rom));
    app.close().unwrap();
}

fn library_tab(app: &mut Desktop, pad: bool, backwards: bool) -> UiFrame {
    use top_platform_sdl::PadButton as Pad;
    use top_ui::{Key, Modifiers, UiEvent};

    let expected = if backwards {
        Modifiers::SHIFT
    } else {
        Modifiers::NONE
    };
    let (key, modifiers) = if pad {
        top_platform_sdl::pad_navigation(if backwards {
            Pad::LeftShoulder
        } else {
            Pad::RightShoulder
        })
        .unwrap()
    } else {
        (Key::Tab, expected)
    };
    let events = [true, false].map(|pressed| {
        if pad {
            UiEvent::PadKey {
                key,
                pressed,
                modifiers,
            }
        } else {
            UiEvent::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            }
        }
    });
    pass(app, events.into());
    pass(app, Vec::new()).0
}

fn assert_library_settings_focus(frame: &UiFrame) {
    let tree = frame.accessibility.as_ref().unwrap();
    let sidebar = tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.role() == top_ui::accesskit::Role::Pane && node.label() == Some("Settings")
        })
        .expect("settings sidebar")
        .0;
    let mut ids = vec![sidebar];
    let mut inside = false;
    while let Some(id) = ids.pop() {
        if id == tree.focus {
            inside = true;
            break;
        }
        if let Some((_, node)) = tree.nodes.iter().find(|(key, _)| *key == id) {
            ids.extend_from_slice(node.children());
        }
    }
    let focused = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .map(|(_, node)| (node.role(), node.label(), node.value()));
    assert!(
        inside,
        "shoulder moved focus outside Settings to {focused:?}"
    );
}

fn library_focus_target(frame: &UiFrame, name: &str) -> top_ui::accesskit::NodeId {
    let nodes = &frame.accessibility.as_ref().unwrap().nodes;
    nodes
        .iter()
        .filter(|(_, node)| {
            if name == "Filter" {
                node.role() == top_ui::accesskit::Role::TextInput
                    && nodes.iter().any(|(id, label)| {
                        node.labelled_by().contains(id)
                            && (label.label() == Some(name) || label.value() == Some(name))
                    })
            } else if name == "Table view" {
                node.role() == top_ui::accesskit::Role::RadioButton && node.label() == Some(name)
            } else {
                node.role() == top_ui::accesskit::Role::Button && node.label() == Some(name)
            }
        })
        // The menu bar also has a System button. The table header is below it.
        .max_by(|(_, a), (_, b)| {
            let top = |node: &top_ui::accesskit::Node| node.bounds().map_or(0., |bounds| bounds.y0);
            top(a).total_cmp(&top(b))
        })
        .unwrap_or_else(|| panic!("no {name}"))
        .0
}

#[test]
fn library_shoulders_follow_physical_tab_through_the_shell() {
    use top_ui::{
        UiEvent,
        accesskit::{Action, ActionRequest, TreeId},
    };

    let scratch = Scratch::new("library-shoulders");
    let roms = scratch.0.join("roms");
    fs::create_dir(&roms).unwrap();
    write(&roms, "Beta.md", &synthetic_cartridge());
    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.add_content_path(roms);
    // The Player view opens on covers (UX-A5); this walk is through the table.
    app.shell.library.view.mode = top_ui::game_list::ViewMode::Table;
    rescan(&mut app);

    let focus_event = |frame: &UiFrame, name, action| {
        UiEvent::Accessibility(ActionRequest {
            action,
            target_node: library_focus_target(frame, name),
            target_tree: TreeId::ROOT,
            data: None,
        })
    };
    let focus_is = |frame: &UiFrame, name| {
        let tree = frame.accessibility.as_ref().unwrap();
        let actual = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .and_then(|(_, n)| n.label());
        assert_eq!(
            tree.focus,
            library_focus_target(frame, name),
            "actual focus: {actual:?}, expected {name}"
        );
    };

    // Recently played sits under All Games in the systems sidebar, and the
    // Player view leaves Size out of the table (UX-A5).
    let stops = [
        "Open settings",
        "All Games, 1 game",
        "Recently played",
        "Filter",
        "Filters",
        "Table view",
        "Refresh library and clear the search",
        "System",
        "Title",
        "Region",
        "Compatibility",
        "Beta",
        "Play",
    ];
    for pad in [false, true] {
        let frame = pass(&mut app, Vec::new()).0;
        pass(&mut app, vec![focus_event(&frame, stops[0], Action::Focus)]);
        let frame = pass(&mut app, Vec::new()).0;
        focus_is(&frame, stops[0]);
        for &name in &stops[1..] {
            focus_is(&library_tab(&mut app, pad, false), name);
        }
        for &name in stops[..stops.len() - 1].iter().rev() {
            focus_is(&library_tab(&mut app, pad, true), name);
        }
    }

    let frame = pass(&mut app, Vec::new()).0;
    pass(
        &mut app,
        vec![focus_event(&frame, "Open settings", Action::Click)],
    );
    pass(&mut app, Vec::new());
    for backwards in [false, true] {
        for _ in 0..12 {
            let frame = library_tab(&mut app, true, backwards);
            assert_library_settings_focus(&frame);
        }
    }
}

#[test]
fn library_system_changes_share_the_config_debounce() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("library-system-debounce");
    let mut app = desktop(&scratch.0);
    let path = scratch.0.join("config.toml");
    app.config.save().unwrap();
    let before = fs::read_to_string(&path).unwrap();

    for system in [System::S32x, System::GameGear, System::MasterSystem] {
        app.shell.library.view.system = system;
        app.save_library_view();
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
    let deadline = app.config_save_after.unwrap();
    app.poll_config_save(deadline);
    wait_for("the debounced library preference", || {
        app.poll_config_save(deadline);
        fs::read_to_string(&path).is_ok_and(|written| written.contains("sega.sms"))
    });
}

#[test]
fn library_game_sidebar_pad_x_folds_and_width_round_trips() {
    use top_platform_sdl::PadButton;
    use top_ui::{Key, Modifiers, UiEvent};

    let scratch = Scratch::new("library-details-preferences");
    let roms = scratch.0.join("roms");
    fs::create_dir(&roms).unwrap();
    write(&roms, "Beta.md", &synthetic_cartridge());
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    app.config.settings.add_content_path(roms);
    rescan(&mut app);
    assert!(app.shell.library.view.details_open);

    let (key, modifiers) = top_platform_sdl::pad_navigation(PadButton::North).unwrap();
    assert_eq!(key, Key::I);
    assert!(modifiers.command && !modifiers.shift);
    pass(
        &mut app,
        [true, false]
            .map(|pressed| UiEvent::PadKey {
                key,
                pressed,
                modifiers,
            })
            .into(),
    );
    assert!(!app.shell.library.view.details_open);

    app.shell.library.view.details_width = 408;
    app.save_library_view();
    app.save_config();
    let mut app = desktop(&root);
    assert_eq!(app.shell.library.view.details_width, 408);
    assert!(!app.shell.library.view.details_open);
    rescan(&mut app);
    pass(
        &mut app,
        [true, false]
            .map(|pressed| UiEvent::Key {
                key: Key::I,
                physical_key: Some(Key::I),
                pressed,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            })
            .into(),
    );
    assert!(desktop(&root).shell.library.view.details_open);
}

#[test]
fn library_game_sidebar_reads_existing_save_ram_and_slots() {
    use top_ui::{
        UiEvent,
        accesskit::{Action, ActionRequest, Role, TreeId},
        game_list::SidebarData,
    };

    let scratch = Scratch::new("library-details-saves");
    let roms = scratch.0.join("roms");
    fs::create_dir(&roms).unwrap();
    let cart = write(&roms, "Beta.md", &counter(b'B'));
    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.add_content_path(roms);
    app.open(&cart).unwrap();
    let slot = SlotNumber::new(1).unwrap();
    let slot_path = game(&mut app).slot_path(slot);
    let save_path = game(&mut app).files.save.clone();
    let (snapshot, _) = settle(&mut app);
    fs::write(&slot_path, &snapshot).unwrap();
    app.close().unwrap();
    assert!(save_path.is_file());

    rescan(&mut app);
    let frame = pass(&mut app, Vec::new()).0;
    let id = app.library.listed()[0].0;
    assert_eq!(
        app.shell.library.details_request(),
        Some((id, SidebarData::Board))
    );
    let saves = frame
        .accessibility
        .unwrap()
        .nodes
        .into_iter()
        .find(|(_, node)| node.role() == Role::Tab && node.label() == Some("Saves"))
        .unwrap()
        .0;
    pass(
        &mut app,
        vec![UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: saves,
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    assert_eq!(
        app.shell.library.details_request(),
        Some((id, SidebarData::Saves))
    );
    wait_for("the sidebar's saved files", || {
        app.poll_choices();
        let frame = pass(&mut app, Vec::new()).0;
        let tree = frame.accessibility.unwrap();
        tree.nodes.iter().any(|(_, node)| {
            node.value()
                .or_else(|| node.label())
                .is_some_and(|text| text.starts_with("Save RAM") && text.contains("bytes"))
        }) && tree
            .nodes
            .iter()
            .any(|(_, node)| node.value().or_else(|| node.label()) == Some("Slot 10"))
    });
    let modified = fs::metadata(&slot_path).unwrap().modified().unwrap();
    let timestamp = super::slots::timestamp(modified);
    assert!(
        pass(&mut app, Vec::new())
            .0
            .accessibility
            .unwrap()
            .nodes
            .iter()
            .any(|(_, node)| node.value().or_else(|| node.label()) == Some(timestamp.as_str()))
    );
    assert_eq!(fs::read(slot_path).unwrap(), snapshot);
}

#[test]
fn library_picture_settings_persist_independently_of_the_database() {
    use top_ui::settings::{FolderEdit, PictureCacheLimit};

    let scratch = Scratch::new("library-picture-settings");
    let mut app = desktop(&scratch.0);
    assert!(super::library_media::download_enabled(&app.config.settings));
    assert_eq!(
        super::library_media::budget(&app.config.settings),
        PictureCacheLimit::MiB512
    );
    app.folder_edit(FolderEdit::OnlineDatabase(false), &[]);
    app.folder_edit(FolderEdit::DownloadPictures(false), &[]);
    app.folder_edit(FolderEdit::PictureCacheLimit(PictureCacheLimit::GiB2), &[]);
    drop(app);
    let app = desktop(&scratch.0);
    assert!(
        !app.database_online
            .load(std::sync::atomic::Ordering::Acquire)
    );
    assert!(!super::library_media::download_enabled(
        &app.config.settings
    ));
    assert_eq!(
        super::library_media::budget(&app.config.settings),
        PictureCacheLimit::GiB2
    );
}

#[test]
fn library_soundtrack_keeps_playing_and_stops_from_the_bar() {
    crate::sdl_tests::on_sdl_thread(|| {
        use top_ui::{
            UiEvent,
            accesskit::{Action, ActionRequest, Role, TreeId},
        };
        let _dummy = top_platform_sdl::init_headless().unwrap();
        let sdl = top_platform_sdl::init().unwrap();
        let scratch = tempfile::tempdir().unwrap();
        let roms = scratch.path().join("roms");
        fs::create_dir(&roms).unwrap();
        write(&roms, "Beta.md", &counter(b'B'));
        write(
            &roms,
            "Beta.cue",
            b"FILE \"track.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
        );
        write(&roms, "track.bin", &vec![7; 2352 * 750]);
        let mut app = desktop(&scratch.path().join("config"));
        app.audio = audio::DesktopAudio::new(Ok(sdl.audio().unwrap()));
        app.config.settings.add_content_path(roms);
        rescan(&mut app);
        let click = |frame: &UiFrame, role, name: &str| {
            let target_node = frame
                .accessibility
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find(|(_, node)| node.role() == role && node.label() == Some(name))
                .unwrap()
                .0;
            UiEvent::Accessibility(ActionRequest {
                action: Action::Click,
                target_node,
                target_tree: TreeId::ROOT,
                data: None,
            })
        };
        let frame = pass(&mut app, vec![]).0;
        pass(&mut app, vec![click(&frame, Role::Tab, "Soundtrack")]);
        wait_for("the soundtrack list", || {
            app.poll_choices();
            pass(&mut app, vec![])
                .0
                .accessibility
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Play track"))
        });
        let frame = pass(&mut app, vec![]).0;
        pass(&mut app, vec![click(&frame, Role::Button, "Play track")]);
        app.poll_choices();
        assert!(app.soundtrack.playing());
        let playing = pass(&mut app, vec![]).0;
        assert!(
            playing
                .accessibility
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Pause track") && n.role() == Role::Button)
        );
        assert!(app.game.is_none());
        // UX-C4: leaving the tab keeps the album playing in the Now playing bar.
        pass(&mut app, vec![click(&playing, Role::Tab, "Details")]);
        app.poll_choices();
        assert!(app.shell.library.soundtrack_request().0.is_none());
        assert!(app.soundtrack.playing());
        assert!(app.shell.library.now_playing().is_some());
        let bar = pass(&mut app, vec![]).0;
        pass(
            &mut app,
            vec![click(&bar, Role::Button, "Stop and close the player")],
        );
        app.poll_choices();
        assert!(!app.soundtrack.playing());
        assert!(app.shell.library.now_playing().is_none());
        assert!(app.game.is_none());
    });
}

/// UX-A1 (#1032): the view is stored with the presentation preferences,
/// Player by default, and leaving Developer closes the developer windows.
#[test]
fn audience_is_stored_with_the_presentation_preferences() {
    let scratch = Scratch::new("desktop-audience");
    let mut app = desktop(&scratch.0.join("config"));
    assert_eq!(app.audience, Audience::Player);
    assert_eq!(
        library_view::audience(&app.config.settings),
        Audience::Player
    );

    app.set_audience(Audience::Developer);
    assert_eq!(app.audience, Audience::Developer);
    assert_eq!(
        app.config
            .settings
            .library_view
            .get("audience")
            .and_then(toml::Value::as_str),
        Some("developer")
    );
    assert_eq!(
        library_view::audience(&app.config.settings),
        Audience::Developer
    );

    app.show_debugger = true;
    app.events.open = true;
    app.set_audience(Audience::Player);
    assert!(!app.show_debugger);
    assert!(!app.events.open);
    assert_eq!(
        library_view::audience(&app.config.settings),
        Audience::Player
    );

    // A value this build does not know reads as Player.
    app.config
        .settings
        .library_view
        .insert("audience".into(), "tester".into());
    assert_eq!(
        library_view::audience(&app.config.settings),
        Audience::Player
    );
}

/// UX-A5: a library file that went missing is a typed problem: the dialog
/// offers Locate file… and Remove from library, and Remove drops its row.
#[test]
fn a_missing_library_file_offers_locate_and_remove() {
    let scratch = Scratch::new("library-missing-file");
    let roms = scratch.0.join("roms");
    fs::create_dir(&roms).unwrap();
    let beta = write(&roms, "Beta.md", &synthetic_cartridge());
    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.add_content_path(roms);
    rescan(&mut app);
    let (id, source) = app
        .library
        .listed()
        .into_iter()
        .map(|(id, game)| (id, game.source.clone()))
        .next()
        .expect("Beta is listed");

    fs::remove_file(&beta).unwrap();
    app.launch(id);
    wait_for("cartridge load", || {
        app.poll_choices();
        app.loading.is_none()
    });
    let dialog = app.dialog.take().expect("a launch-failure dialog");
    let missing = dialog.missing_file.expect("a missing-file recovery");
    assert_eq!(missing.source, source);
    assert!(missing.in_library);

    app.remove_missing_file(&missing.source);
    assert!(app.library.source_of(id).is_none());
    assert!(
        app.library
            .listed()
            .iter()
            .all(|(_, game)| game.source != source)
    );
}

/// A library row as the scan leaves it, for a file that is not there.
fn listed_row(system: top_ui::game_list::System) -> Option<crate::library::Listed> {
    use crate::library::ListedDisc as Disc;
    use top_ui::game_list::System;

    let (family, disc) = match system {
        System::All => return None,
        System::MegaCd => (None, Some(Disc::MegaCd)),
        System::X32Cd => (None, Some(Disc::X32Cd)),
        System::MegaLd => (None, Some(Disc::MegaLd)),
        System::NeoGeoCd => (None, Some(Disc::NeoGeoCd)),
        System::Tdo => (None, Some(Disc::Tdo)),
        System::PcEngineCd => (None, Some(Disc::PceCd)),
        System::PcEngineLd => (None, Some(Disc::PceLd)),
        System::Pcfx => (None, Some(Disc::PcFx)),
        System::Psx => (None, Some(Disc::Psx)),
        System::Dc => (None, Some(Disc::Dc)),
        System::Pippin => (None, Some(Disc::Pippin)),
        System::JaguarCd => (None, Some(Disc::JaguarCd)),
        _ => (Some(system.family().expect("a family")), None),
    };
    Some(crate::library::Listed {
        source: top_content::Source::file(Path::new(&format!("/absent/{}", system.info().key))),
        size: 0,
        family,
        pbc: false,
        disc,
        candidate: None,
        disc_members: Vec::new(),
        xband_compatible: false,
        snes_xband_fingerprint: None,
        snes_xband_incompatible_board: None,
        details: top_ui::game_list::CartridgeDetails::default(),
        region: None,
    })
}

/// Open a listed game's settings from the library, under `key`.
fn open_listed_settings(app: &mut Desktop, id: top_ui::game_list::GameId, key: &str) {
    let input = top_ui::UiInput {
        size: [400, 300],
        scale: 1.,
        time: 0.,
        focused: true,
    };
    let source = app.library.source_of(id).unwrap().clone();
    let mut opener = None;
    let mut frame = UiBridge::default().run(input, [], |ui| {
        opener = Some(ui.button("Game settings"));
    });
    frame.textures.clear();
    app.show_library_settings(&opener.unwrap(), id, key.to_owned(), source);
}

fn shows(frame: &UiFrame, text: &str) -> bool {
    let tree = frame.accessibility.as_ref().expect("an accessibility tree");
    tree.nodes
        .iter()
        .any(|(_, node)| node.label() == Some(text) || node.value() == Some(text))
}

#[test]
fn pippin_disc_key_takes_precedence_over_the_generic_cd_path() {
    let scratch = Scratch::new("pippin-disc-system");
    let mut app = desktop(&scratch.0.join("config"));
    let key = top_runtime::content_key::pippin_disc([17; 32]);
    for file in ["disc.iso", "disc.cue", "disc.chd", "set.m3u"] {
        let source = top_content::Source::file(scratch.0.join(file));
        app.known.insert(key.clone(), source);
        assert_eq!(app.game_system(&key), Some(top_ui::game_list::System::Pippin));
    }
}

/// #2130. A game that never ran has no key prefix or running session to tell
/// its system, and its file may be out of reach.
#[test]
fn game_settings_show_the_system_the_library_lists_a_game_under() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("library-settings-system");
    let mut app = desktop(&scratch.0.join("config"));
    for (index, system) in System::ROWS.iter().copied().enumerate() {
        let Some(row) = listed_row(system) else {
            continue;
        };
        let title = row.title();
        let id = app.library.insert(row);
        let key = format!("{index:064x}");
        open_listed_settings(&mut app, id, &key);
        assert_eq!(app.settings_window.game(), Some(key.as_str()));
        assert_eq!(app.game_system(&key), Some(system), "{}", system.info().key);
        // The Controls page follows the same system.
        assert_eq!(app.selected_settings_system(), Some(system));
        assert_eq!(
            app.selected_layout(),
            app.options.resolve(system).1.layout,
            "{}",
            system.info().key
        );
        assert!(
            !app.controls_page().ports.is_empty(),
            "{}",
            system.info().key
        );
        // The window sizes itself in its first pass.
        pass(&mut app, Vec::new());
        let (frame, _) = pass(&mut app, Vec::new());
        let short = system.info().short;
        assert!(shows(&frame, &format!("{title} · {short}")), "{short}");
        let categories = top_i18n::t!("settings-system-tabs", system = short);
        assert!(shows(&frame, &categories), "{short}");
    }
}

/// A paired cartridge uses 32X CD choices and mute even before first boot.
#[test]
fn paired_32x_cartridge_shows_only_qualified_choices_before_its_first_start() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("library-paired-profile");
    let mut app = desktop(&scratch.0.join("config"));
    let id = app.library.insert(listed_row(System::S32x).unwrap());
    let source = app.library.source_of(id).unwrap().clone();
    let key = "5".repeat(64);
    open_listed_settings(&mut app, id, &key);
    let offered = |app: &mut Desktop| {
        pass(app, Vec::new());
        app.options
            .for_system(System::S32x)
            .schema()
            .iter()
            .any(|row| row.key == top_session::X32CD_PROFILE_KEY)
    };
    assert!(!offered(&mut app));
    let pair = crate::pairing::Mode1::new(&source, Vec::new()).unwrap();
    crate::pairing::Mode1::write(&mut app.config.settings, &key, Some(&pair)).unwrap();
    assert!(!offered(&mut app));
    let choices = [top_host_api::ExecutionProfile::Exact, top_host_api::ExecutionProfile::Fast];
    assert_eq!(app.profile_page(System::S32x, Some(&key)).unwrap().choices, choices);
    app.config.settings.set_profile_muted(System::X32Cd, true);
    let page = app.profile_page(System::S32x, Some(&key)).unwrap();
    assert_eq!(page.system, System::X32Cd);
    assert_eq!(page.fast_note, Some(app.bridge.locale().t("execution-fast-note-x32cd")));
    assert!(page.muted);
    assert_eq!(page.choices, choices);
    crate::pairing::Mode1::write(&mut app.config.settings, &key, None).unwrap();
    let page = app.profile_page(System::S32x, Some(&key)).unwrap();
    assert_eq!(page.system, System::S32x);
    assert_eq!(page.fast_note, Some(app.bridge.locale().t("execution-fast-note-s32x")));
    assert_eq!(page.choices, choices);
    assert!(!page.muted);
    assert!(!offered(&mut app));
}

/// A file no system claims stays out of the library. One that fits two
/// systems is listed, and moves to the system it runs as.
#[test]
fn every_listed_game_has_a_system_and_a_played_one_moves_to_its_own() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("library-ran-as");
    let roms = scratch.0.join("roms");
    fs::create_dir(&roms).unwrap();
    // The name says Master System, the header Game Gear.
    let mut both = vec![0; 0x8000];
    both[0] = 0x76;
    both[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
    both[0x7fff] = 0x6c;
    let path = write(&roms, "Both.sms", &both);
    let mut chip = vec![0xa5; 4096];
    chip[0] = 0x5a;
    write(&roms, "chip.bin", &chip);

    let mut app = desktop(&scratch.0.join("config"));
    app.config.settings.add_content_path(roms);
    rescan(&mut app);
    app.publish_library();
    let shown = |app: &mut Desktop| -> Vec<_> {
        let ids: Vec<_> = app.library.listed().iter().map(|(id, _)| *id).collect();
        ids.into_iter()
            .map(|id| {
                let game = app.shell.library.tv_game(id).expect("published");
                (game.title.clone(), game.catalogue_system)
            })
            .collect()
    };
    assert_eq!(shown(&mut app), [("Both".into(), System::MasterSystem)]);

    app.config
        .settings
        .game_options
        .entry(game_key(&both))
        .or_default()
        .insert(top_runtime::content::CARTRIDGE_SYSTEM.into(), "gg".into());
    app.open(&path).unwrap();
    assert_eq!(game(&mut app).family, Family::GameGear);
    assert_eq!(shown(&mut app), [("Both".into(), System::GameGear)]);
}

/// The start of the family that exists only in these tests. The game is in the
/// build: no file is read, and none is named.
fn start_test_card(
    config: &top_runtime::config::Config,
    folders: &crate::folders::Folders,
    _: &crate::library::built_in::Entry,
) -> Result<crate::launch::Staged, crate::launch::Refusal> {
    let unused = top_content::Source::file("no-such-file.md");
    let cartridge = synthetic_cartridge();
    // The loader replaces this locator with the entry's.
    crate::launch::stage_bytes(config, folders, unused, cartridge, None)
}

fn refuse_test_card(
    _: &top_runtime::config::Config,
    _: &crate::folders::Folders,
    entry: &crate::library::built_in::Entry,
) -> Result<crate::launch::Staged, crate::launch::Refusal> {
    let problem = crate::load_error::Problem::new("The card is missing.", "test");
    Err(crate::launch::Refusal::of(entry.id.into(), None, problem))
}

/// ADR-0066 step 4: a family's title of the build is one row beside the files.
/// It can be marked, and a rescan keeps the row, its id and its marks.
#[test]
fn a_title_of_the_build_is_a_row_that_a_rescan_keeps() {
    use crate::library::built_in::Entry;
    use top_content::{BuiltInId, ContentId, Locator, MediumId, MediumScheme, Profile};
    use top_ui::game_list::System;

    let scratch = Scratch::new("library-built-in");
    let mut app = desktop(&scratch.0.join("config"));
    let roms = scratch.0.join("cartridges");
    fs::create_dir(&roms).unwrap();
    fs::write(roms.join("Loose.md"), synthetic_cartridge()).unwrap();

    let id = BuiltInId::new("test/card-1");
    let entry = Entry {
        id,
        name: "library-first-run-heading",
        names: &[],
        box_contents: None,
        content: ContentId {
            profile: Profile::from_key("atari.2600").unwrap(),
            media: vec![MediumId {
                role: "card".into(),
                scheme: MediumScheme::Fingerprint,
                digest: [7; 32],
                size: 64,
            }],
        },
        key: "test-card-1".into(),
        start: start_test_card,
    };
    app.library.add_built_in(vec![entry.clone()]);
    app.library.add_built_in(vec![entry.clone()]);
    app.publish_library();
    let [(row, _)] = app.library.built_in() else {
        panic!("one row for one title");
    };
    let row = *row;
    assert_eq!(app.library.locator_of(row), Some(Locator::BuiltIn(id)));
    assert!(app.library.source_of(row).is_none());

    app.toggle_favourite(row);
    app.library_meta
        .played(&Locator::BuiltIn(id), 1_734_567_890);
    app.config.settings.add_content_path(roms);
    rescan(&mut app);
    app.publish_library();

    assert_eq!(app.library.listed().len(), 1);
    assert_ne!(app.library.listed()[0].0, row);
    let game = app.shell.library.tv_game(row).expect("still listed");
    assert_eq!(game.title, "Add a folder with your games");
    assert_eq!(game.catalogue_system, System::Atari2600);
    assert!(game.favourite && game.details.built_in);
    assert!(game.last_played.is_some());
    assert_eq!(
        (game.size_bytes, game.sha1, game.details.file.as_deref()),
        (None, None, None)
    );

    // A title added after a file has an id of its own as well.
    let file = app.library.listed()[0].0;
    app.library.add_built_in(vec![Entry {
        id: BuiltInId::new("test/card-2"),
        key: "test-card-2".into(),
        start: refuse_test_card,
        ..entry
    }]);
    let second = app.library.built_in()[1].0;
    assert!(second != row && second != file);
    assert_eq!(app.library.listed()[0].0, file);

    // Step 5: it starts like any other row, under its own name.
    let title = "Add a folder with your games";
    let start = |app: &mut Desktop, id| {
        app.launch(id);
        assert_eq!(app.launch_pending().unwrap().title, title);
        wait_for("the title of the build", || {
            app.poll_load();
            app.loading.is_none()
        });
    };
    start(&mut app, row);
    assert!(app.dialog.is_none());
    let running = app.game.as_ref().expect("the title runs");
    assert_eq!(running.locator, Locator::BuiltIn(id));
    assert_eq!(running.title, title);
    let launched = running.id;
    app.publish_library();
    let game = app.shell.library.tv_game(row).unwrap();
    let played = game.last_played.as_ref().unwrap().unix_seconds;
    assert!(played > 1_734_567_890, "{played}");

    // What stages the running game again needs no file either.
    let again = app.restage(app.game.as_ref().unwrap()).unwrap();
    assert_eq!(again.locator, Locator::BuiltIn(id));
    // A command about a file finds none and does nothing.
    assert!(app.patch_target(None).is_none());
    assert!(app.game.as_ref().unwrap().report_log().is_none());

    // A refusal names the title, keeps the running game and offers no file.
    start(&mut app, second);
    let dialog = app.dialog.take().expect("the refusal is shown");
    assert!(dialog.missing_file.is_none() && dialog.find_disc.is_none());
    assert_eq!(app.game.as_ref().unwrap().id, launched);
    app.close().unwrap();
}

/// The start of the program lists every title of the build, and a scan keeps
/// them beside the files.
#[test]
fn the_titles_of_the_build_are_listed_from_the_start() {
    let scratch = Scratch::new("library-as-started");
    let mut app = desktop_as_started(&scratch.0.join("config"), SdlInput::default());
    let declared: Vec<_> = crate::library::built_in::entries()
        .iter()
        .map(|entry| entry.id)
        .collect();
    let listed = |app: &Desktop| {
        app.library
            .built_in()
            .iter()
            .map(|(row, entry)| {
                assert!(app.shell.library.tv_game(*row).is_some());
                entry.id
            })
            .collect::<Vec<_>>()
    };
    assert!(!declared.is_empty());
    assert_eq!(listed(&app), declared);

    let roms = scratch.0.join("cartridges");
    fs::create_dir(&roms).unwrap();
    fs::write(roms.join("Loose.md"), synthetic_cartridge()).unwrap();
    app.config.settings.add_content_path(roms);
    rescan(&mut app);
    assert_eq!(listed(&app), declared);
    let [(file, _)] = app.library.listed()[..] else {
        panic!("one file");
    };
    assert!(app.shell.library.tv_game(file).is_some());
}

/// Exercise the real startup catalogue and the system filter, without
/// injecting test entries or adding a folder.
#[test]
fn odyssey_library_lists_and_starts_all_twelve_cards_without_files() {
    use top_content::{Family, Locator};
    use top_runtime::launch::odyssey::{Card, card_key};
    use top_ui::game_list::{System, ViewMode};

    let scratch = Scratch::new("odyssey-card-list");
    let mut app = desktop_as_started(&scratch.0.join("config"), SdlInput::default());
    assert!(app.config.settings.content_paths.is_empty());
    app.shell.library.view.mode = ViewMode::Table;
    app.shell.library.view.system = System::Odyssey;
    pass(&mut app, Vec::new());
    let shown = app.shell.library.visible_games();
    assert!(!shown.is_empty());
    for &id in shown {
        let row = app.shell.library.tv_game(id).unwrap();
        assert_eq!(row.catalogue_system, System::Odyssey);
    }

    let cards: Vec<_> = app
        .library
        .built_in()
        .iter()
        .filter(|(_, entry)| entry.system() == Some(System::Odyssey))
        .cloned()
        .collect();
    assert_eq!(cards.len(), Card::ALL.len());
    for (card, (id, entry)) in Card::ALL.into_iter().zip(cards) {
        let number = card.number();
        assert_eq!(entry.id.as_str(), format!("odyssey/card-{number}"));
        let row = app.shell.library.tv_game(id).unwrap();
        assert!(row.details.built_in && row.details.file.is_none());
        assert!(row.sha1.is_none() && row.size_bytes.is_none());
        assert_eq!(row.catalogue_system, System::Odyssey);
        let title = app.bridge.locale().t(&format!("game-odyssey-card-{number}"));
        let notes = app.bridge.locale().t(&format!("game-odyssey-notes-{number}"));
        assert_eq!(row.title, title);
        assert_eq!(row.details.box_contents.as_deref(), Some(notes.as_str()));
        let locator = app.library.locator_of(id).unwrap();
        assert_eq!(locator, Locator::BuiltIn(entry.id));
        app.open_source(locator).unwrap();
        let running = game(&mut app);
        assert_eq!(running.family, Family::Odyssey);
        assert_eq!(running.title, title);
        assert_eq!(running.key, card_key(card));
        assert!(running.locator.file().is_none());
        command(&mut running.core, Command::Pause);
        command(&mut running.core, Command::RunField);
        let ports = running.core.runtime.status().ports;
        assert_eq!(
            ports.levels(top_host_api::DevicePath::port(2)).is_some(),
            matches!(number, 9 | 10)
        );
        app.close().unwrap();
    }
}

#[test]
fn odyssey_overlay_and_language_changes_leave_the_card_state_alone() {
    use top_runtime::launch::odyssey::{Card, card_key};
    use top_ui::game_list::System;

    let scratch = Scratch::new("odyssey-sheet");
    let mut app = desktop_as_started(&scratch.0.join("config"), SdlInput::default());
    let mut cards = app
        .library
        .built_in()
        .iter()
        .filter(|(_, entry)| entry.system() == Some(System::Odyssey));
    let (first, card) = cards.next().unwrap().clone();
    let second = cards.next().unwrap().1.id;
    app.open_source(card.id).unwrap();
    let before = settle(&mut app);
    let id = game(&mut app).id;
    let file = write_test_sheet(&scratch.0);
    app.choose_overlay(&card.key, 0, &file);
    app.present_screen_overlays();
    assert!(app.presenter.sheets[0].is_some());
    for language in top_i18n::installed() {
        app.set_language(top_i18n::LanguageSetting::from_config(language.tag));
        let locale = app.bridge.locale();
        let title = locale.t(card.name);
        assert_eq!(app.shell.library.tv_game(first).unwrap().title, title);
        let knobs = app.console_rows();
        assert_eq!(knobs[0].name, locale.t("control-odyssey-console-speed"));
        assert_eq!(knobs[1].name, locale.t("control-odyssey-console-center"));
        assert_eq!(game(&mut app).title, title);
        assert_eq!(game(&mut app).key, card_key(Card::Card1));
        assert_kept(&mut app, id, &before);
    }
    app.close().unwrap();
    app.open_source(second).unwrap();
    app.present_screen_overlays();
    assert!(app.presenter.sheets[0].is_none());
    app.close().unwrap();
    app.open_source(card.id).unwrap();
    app.present_screen_overlays();
    assert!(app.presenter.sheets[0].is_some());
    app.close().unwrap();
}

/// ADR-0066 step 5: the cards of the Odyssey start from the library with no
/// folder of games. Each keeps its own states and refuses those of another.
#[test]
fn an_odyssey_card_starts_from_the_library_and_keeps_its_states() {
    use top_content::{Family, Locator};
    use top_ui::game_list::System;

    let scratch = Scratch::new("library-odyssey");
    let mut app = desktop(&scratch.0.join("config"));
    app.library.add_built_in(crate::launch::odyssey::entries());
    app.publish_library();
    let cards: Vec<_> = app.library.built_in().to_vec();
    assert_eq!(cards.len(), 12);
    let start = |app: &mut Desktop, card: usize| {
        app.launch(cards[card].0);
        wait_for("the card", || {
            app.poll_load();
            app.loading.is_none()
        });
        assert!(app.dialog.is_none());
        let running = game(app);
        assert_eq!(running.locator, Locator::BuiltIn(cards[card].1.id));
        assert_eq!(running.family, Family::Odyssey);
        assert_eq!(running.key, cards[card].1.key);
        command(&mut running.core, Command::Pause);
        command(&mut running.core, Command::RunField);
    };
    let slot = SlotNumber::default();

    start(&mut app, 0);
    let row = app.shell.library.tv_game(cards[0].0).unwrap();
    assert_eq!(row.catalogue_system, System::Odyssey);
    assert_eq!(row.title, "Card 01: Table Tennis");
    let contents = row.details.box_contents.as_deref();
    assert_eq!(contents, Some("Table Tennis: nothing else."));
    let first = game(&mut app).slot_path(slot);
    let saved = game(&mut app).core.runtime.status().cut;
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    wait_for("the saved slot of card 1", || {
        pump(&mut app);
        game(&mut app).slots[slot.index()].is_some()
    });
    assert!(first.is_file());
    app.close().unwrap();

    // Another card has slots of its own, and a state of card 1 put there by
    // hand is refused.
    start(&mut app, 1);
    let second = game(&mut app).slot_path(slot);
    assert_ne!(first, second);
    assert!(game(&mut app).slots[slot.index()].is_none());
    app.close().unwrap();
    fs::copy(&first, &second).unwrap();
    start(&mut app, 1);
    let before = settle(&mut app);
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    pump(&mut app);
    assert_eq!(state(&mut game(&mut app).core), before.0);
    app.close().unwrap();

    start(&mut app, 0);
    for _ in 0..2 {
        command(&mut game(&mut app).core, Command::RunField);
    }
    assert_ne!(game(&mut app).core.runtime.status().cut, saved);
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    wait_for("the loaded state of card 1", || {
        game(&mut app).core.runtime.status().cut == saved
    });
    app.close().unwrap();
}

#[test]
fn xegs_entries_follow_the_library_system_filter() {
    use top_content::Locator;
    use top_ui::game_list::{System, ViewMode};

    let scratch = Scratch::new("library-xegs-filter");
    let mut app = desktop_as_started(&scratch.0.join("config"), SdlInput::default());
    let roms = scratch.0.join("cartridges");
    fs::create_dir(&roms).unwrap();
    write(&roms, "Loose.md", &synthetic_cartridge());
    app.config.settings.add_content_path(roms);
    rescan(&mut app);

    app.shell.library.view.mode = ViewMode::Table;
    app.shell.library.view.system = System::Atari8Bit;
    pass(&mut app, Vec::new());
    let mut shown: Vec<_> = app
        .shell
        .library
        .visible_games()
        .iter()
        .filter_map(|&row| {
            let game = app.shell.library.tv_game(row)?;
            assert_eq!(game.catalogue_system, System::Atari8Bit);
            assert!(game.details.built_in && game.details.file.is_none());
            assert!(game.sha1.is_none() && game.size_bytes.is_none());
            match app.library.locator_of(row)? {
                Locator::BuiltIn(id) => Some(id.as_str()),
                Locator::File(_) => None,
            }
        })
        .collect();
    shown.sort_unstable();
    assert_eq!(shown, ["a8/basic", "a8/built-in-game"]);

    app.shell.library.view.system = System::MegaDrive;
    pass(&mut app, Vec::new());
    for &row in app.shell.library.visible_games() {
        assert_ne!(
            app.shell.library.tv_game(row).unwrap().catalogue_system,
            System::Atari8Bit
        );
    }
}

#[test]
fn old_xegs_play_records_open_their_built_in_rows() {
    use crate::launch::a8::{BASIC_ID, BUILT_IN_GAME_ID};
    use top_content::Locator;
    use top_ui::game_list::System;

    let scratch = Scratch::new("library-xegs-migrate");
    let root = scratch.0.join("config");
    fs::create_dir(&root).unwrap();
    let meta = write(
        &root,
        super::library_meta::FILE,
        br#"
[games."Atari XEGS (built-in game)"]
played = 1734567890

[games."Atari XEGS (BASIC)"]
added = 1734560000
played = 1734567891
favourite = true

[builtin."a8/basic"]
added = 1734560001
played = 1734567892
"#,
    );
    let mut app = desktop_as_started(&root, SdlInput::default());
    let cart = write(&scratch.0, "Loose.md", &synthetic_cartridge());
    app.open(&cart).unwrap();
    let running = game(&mut app).id;

    for (id, played, favourite) in [
        (BUILT_IN_GAME_ID, 1_734_567_890, false),
        (BASIC_ID, 1_734_567_892, true),
    ] {
        let (row, entry) = app
            .library
            .built_in()
            .iter()
            .find(|(_, entry)| entry.id == id)
            .unwrap();
        let row = *row;
        let title = app.bridge.locale().t(entry.name);
        let listed = app.shell.library.tv_game(row).unwrap();
        assert_eq!(listed.last_played.as_ref().unwrap().unix_seconds, played);
        assert_eq!(listed.favourite, favourite);
        if favourite {
            assert_eq!(listed.date_added, Some(1_734_560_000));
        }

        app.launch(row);
        assert_eq!(
            app.loading.as_ref().unwrap().locator(),
            &Locator::BuiltIn(id)
        );
        wait_for("the XEGS firmware check", || {
            app.poll_load();
            app.loading.is_none()
        });
        let failure = app.dialog.take().unwrap().failure.unwrap();
        assert_eq!(failure.game.as_deref(), Some(title.as_str()));
        assert_eq!(failure.problem.firmware_system, Some(System::Atari8Bit));
        assert_eq!(game(&mut app).id, running);
    }

    let stored: toml::Value = toml::from_str(&fs::read_to_string(meta).unwrap()).unwrap();
    let games = stored["games"].as_table().unwrap();
    assert!(!games.contains_key("Atari XEGS (built-in game)"));
    assert!(!games.contains_key("Atari XEGS (BASIC)"));
    assert_eq!(
        stored["builtin"]["a8/built-in-game"]["played"].as_integer(),
        Some(1_734_567_890)
    );
    assert_eq!(
        stored["builtin"]["a8/basic"]["favourite"].as_bool(),
        Some(true)
    );
    app.close().unwrap();
}

/// SPEED and CENTER are on screen for every card. The rifle is plugged in for
/// the two cards of its games.
#[test]
fn a_card_starts_with_its_knobs_on_screen_and_its_rifle() {
    use top_host_api::DevicePath;
    use top_ui::console_panel::{ConsoleAction, ConsoleLevel};

    let scratch = Scratch::new("library-odyssey-console");
    let mut app = desktop(&scratch.0.join("config"));
    app.library.add_built_in(crate::launch::odyssey::entries());
    app.publish_library();
    let cards: Vec<_> = app.library.built_in().iter().map(|card| card.0).collect();
    let shown = |app: &Desktop| -> Vec<(&'static str, i32)> {
        let rows = app.console_rows();
        assert!(rows.iter().all(|row| {
            row.path == DevicePath::CONSOLE
                && row.level
                    == ConsoleLevel::Knob {
                        low: 0,
                        high: 65_535,
                    }
        }));
        rows.iter().map(|row| (row.control, row.value)).collect()
    };
    for (card, rifle) in [(0, false), (8, true), (9, true)] {
        app.launch(cards[card]);
        wait_for("the card", || {
            app.poll_load();
            app.loading.is_none()
        });
        assert!(app.dialog.is_none());
        command(&mut game(&mut app).core, Command::Pause);
        command(&mut game(&mut app).core, Command::RunField);
        let ports = game(&mut app).core.runtime.status().ports;
        assert_eq!(ports.levels(DevicePath::port(2)).is_some(), rifle);
        assert_eq!(shown(&app).len(), 2);

        app.handle_console_panel(vec![
            ConsoleAction::Set {
                path: DevicePath::CONSOLE,
                control: "speed",
                value: 60_000,
            },
            ConsoleAction::Set {
                path: DevicePath::CONSOLE,
                control: "center",
                value: 1_234,
            },
        ]);
        command(&mut game(&mut app).core, Command::RunField);
        assert_eq!(shown(&app), [("speed", 60_000), ("center", 1_234)]);
        app.close().unwrap();
    }
}

/// The games in the firmware of the Channel F start from the library with an
/// empty slot. Their states are not those of a cartridge.
#[test]
fn the_channel_f_starts_from_the_library_with_an_empty_slot() {
    use crate::launch::channelf;
    use top_content::{Family, Locator};
    use top_ui::game_list::System;

    let scratch = Scratch::new("library-channelf");
    let mut app = desktop(&scratch.0.join("config"));
    let mut entries = channelf::entries();
    entries[0].start = channelf::tests::start_authored;
    app.library.add_built_in(entries);
    app.publish_library();
    assert_eq!(app.library.built_in().len(), 1);
    let (row, entry) = app.library.built_in()[0].clone();
    let listed = app.shell.library.tv_game(row).unwrap();
    assert_eq!(listed.catalogue_system, System::Channelf);
    assert_eq!(listed.title, app.bridge.locale().t(entry.name));
    let start = |app: &mut Desktop| {
        app.launch(row);
        wait_for("the Channel F", || {
            app.poll_load();
            app.loading.is_none()
        });
        assert!(app.dialog.is_none());
        let running = game(app);
        assert_eq!(running.locator, Locator::BuiltIn(entry.id));
        assert_eq!(running.family, Family::Channelf);
        assert_eq!(running.key, entry.key);
        command(&mut running.core, Command::Pause);
        command(&mut running.core, Command::RunField);
    };
    start(&mut app);
    let slot = SlotNumber::default();
    let path = game(&mut app).slot_path(slot);
    assert_eq!(path.file_name().unwrap(), "channelf-empty.slot1.state");
    let saved = game(&mut app).core.runtime.status().cut;
    app.game_command(ShellCommand::SaveSlot(slot)).unwrap();
    wait_for("the saved slot", || {
        pump(&mut app);
        game(&mut app).slots[slot.index()].is_some()
    });
    app.close().unwrap();
    assert_eq!(app.game_system(&entry.key), Some(System::Channelf));

    // A cartridge has slots of its own and refuses a state of the empty slot.
    let cart = write(&scratch.0, "cart.chf", &[0x2b; 0x800]);
    let staged = channelf::tests::stage_authored(&app.config.settings, &app.folders, &cart);
    app.finish_open(staged).unwrap();
    let other = game(&mut app).slot_path(slot);
    assert_ne!(other, path);
    fs::copy(&path, &other).unwrap();
    let before = settle(&mut app);
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    pump(&mut app);
    assert_eq!(state(&mut game(&mut app).core), before.0);
    app.close().unwrap();

    start(&mut app);
    for _ in 0..2 {
        command(&mut game(&mut app).core, Command::RunField);
    }
    assert_ne!(game(&mut app).core.runtime.status().cut, saved);
    app.game_command(ShellCommand::LoadSlot(slot)).unwrap();
    wait_for("the loaded state", || {
        game(&mut app).core.runtime.status().cut == saved
    });
    app.close().unwrap();
}

/// The Channel F waits for a button of its case. The window presses them, and
/// the status bar names them until the player has started a game.
#[test]
fn the_channel_f_names_and_presses_the_buttons_of_its_case() {
    use crate::launch::channelf;
    use top_host_api::DevicePath;
    use top_runtime::input::Button;
    use top_ui::console_panel::{ConsoleAction, ConsoleLevel};

    let scratch = Scratch::new("console-buttons-channelf");
    let mut app = desktop(&scratch.0.join("config"));
    let mut entries = channelf::entries();
    entries[0].start = channelf::tests::start_authored;
    app.library.add_built_in(entries);
    app.publish_library();
    let (row, _) = app.library.built_in()[0].clone();
    app.launch(row);
    wait_for("the Channel F", || {
        app.poll_load();
        app.loading.is_none()
    });
    command(&mut game(&mut app).core, Command::Pause);
    let step = |app: &mut Desktop| {
        command(&mut game(app).core, Command::RunField);
    };
    step(&mut app);

    let rows = app.console_rows();
    let controls: Vec<_> = rows.iter().map(|row| row.control).collect();
    assert_eq!(controls, ["time", "mode", "hold", "start", "reset"]);
    assert!(rows.iter().all(|row| {
        row.level == ConsoleLevel::Button && row.path == DevicePath::CONSOLE && row.value == 0
    }));
    let pad = crate::library::pad_label(0, Button::Start);
    assert!(rows[3].sources.contains(&pad), "{}", rows[3].sources);
    assert_eq!(rows[4].sources, "", "reset has no default");

    // The controls on the case, each with its key.
    let named = app.start_buttons().unwrap();
    let key = top_platform_sdl::key_label(0x1a);
    assert!(named.starts_with("Time (1): "), "{named}");
    assert!(named.contains(&format!("Mode (2): {key}")), "{named}");
    assert!(!named.contains("Reset"), "{named}");

    // A click is down for a few fields and comes back by itself.
    app.handle_console_panel(vec![ConsoleAction::Set {
        path: DevicePath::CONSOLE,
        control: "time",
        value: 1,
    }]);
    let mut down = 0;
    for _ in 0..8 {
        step(&mut app);
        down += app.console_rows()[0].value;
        assert!(app.start_buttons().is_some(), "it asks for several buttons");
    }
    assert_eq!(down, 4);

    app.close().unwrap();
}

/// A card has no file to read, so its settings open before it ever ran.
#[test]
fn the_settings_of_a_card_open_from_the_library() {
    use top_ui::game_list::System;

    let scratch = Scratch::new("library-odyssey-settings");
    let mut app = desktop(&scratch.0.join("config"));
    app.library.add_built_in(crate::launch::odyssey::entries());
    let (id, card) = app.library.built_in()[2].clone();
    let input = top_ui::UiInput {
        size: [400, 300],
        scale: 1.,
        time: 0.,
        focused: true,
    };
    let mut opener = None;
    let mut frame = UiBridge::default().run(input, [], |ui| {
        opener = Some(ui.button("Game settings"));
    });
    frame.textures.clear();
    app.open_library_settings(id, &opener.unwrap());

    let key = card.key;
    assert_eq!(app.settings_window.game(), Some(key.as_str()));
    assert_eq!(app.game_system(&key), Some(System::Odyssey));
    assert_eq!(app.selected_settings_system(), Some(System::Odyssey));
    let page = app.controls_page();
    let ports: Vec<_> = page.ports.iter().map(|port| port.title.as_str()).collect();
    assert_eq!(ports, ["Player 1", "Player 2", "Accessory jack", "Console"]);
    pass(&mut app, Vec::new());
    let (frame, _) = pass(&mut app, Vec::new());
    let title = app.bridge.locale().t(card.name);
    assert!(shows(&frame, &format!("{title} · Odyssey")));
    app.set_language(top_i18n::LanguageSetting::from_config("de"));
    let (frame, _) = pass(&mut app, Vec::new());
    let translated = app.bridge.locale().t(card.name);
    assert_eq!(app.settings_window.game(), Some(key.as_str()));
    assert!(shows(&frame, &format!("{translated} · Odyssey")));

    // A global page suspends edits to the card but retains its title.
    let library = app.bridge.locale().t("settings-page-library");
    let role = top_ui::accesskit::Role::DisclosureTriangle;
    let page = flow_click(&frame, role, &library);
    pass(&mut app, vec![page]);
    assert_eq!(app.settings_window.game(), None);
    assert_eq!(app.settings_window.target(), Some(key.as_str()));
    app.set_language(top_i18n::LanguageSetting::from_config("es"));
    let (frame, _) = pass(&mut app, Vec::new());
    let page = flow_click(&frame, role, "Odyssey");
    pass(&mut app, vec![page]);
    let (frame, _) = pass(&mut app, Vec::new());
    let translated = app.bridge.locale().t(card.name);
    assert_eq!(app.settings_window.game(), Some(key.as_str()));
    assert!(shows(&frame, &format!("{translated} · Odyssey")));
}

/// ADR-0066 step 11: one dump with three names shows the one of the console it
/// is set to, and its key stays.
#[test]
fn a_dump_shows_the_name_of_the_region_of_its_console() {
    use top_runtime::family::odyssey2::ODYSSEY2_MODEL_KEY;
    use top_ui::{
        game_list::{DatabaseGame, NameRegion, RegionName},
        settings::{ApplySetting, FolderEdit, SettingsChange},
    };

    let scratch = Scratch::new("library-names-by-region");
    let root = scratch.0.join("config");
    let roms = scratch.0.join("cartridges");
    fs::create_dir(&roms).unwrap();
    let dump = vec![0; 2048];
    write(&roms, "my-file.o2", &dump);
    let mut app = desktop(&root);
    app.config.settings.add_content_path(roms);
    rescan(&mut app);
    let id = app.library.listed()[0].0;
    wait_for("the hash", || {
        app.poll_library_data();
        app.library_data.local(id).is_some()
    });
    let local = app.library_data.local(id).unwrap();
    assert_eq!(*local.save_key, *crate::game_key(&dump));
    let name = |region, name: &str| RegionName {
        region,
        name: name.into(),
    };
    let record = DatabaseGame {
        names: vec![
            name(NameRegion::Usa, "Name One"),
            name(NameRegion::Europe, "Name Two"),
            name(NameRegion::Brazil, "Nome Três"),
        ],
        ..DatabaseGame::default()
    };
    let records = [(local.hashes.sha1, record)].into();
    app.shell.library.set_database_system("odyssey2", records);

    let title = |app: &mut Desktop| {
        drop(pass(app, Vec::new()));
        app.shell.library.tv_game(id).unwrap().title.clone()
    };
    assert_eq!(title(&mut app), "Name One");
    let set = |app: &mut Desktop, game: Option<&str>, value: &str| {
        app.apply(SettingsChange {
            game: game.map(str::to_owned),
            key: ODYSSEY2_MODEL_KEY.into(),
            value: Some(value.into()),
            apply: ApplySetting::Stored,
        })
        .unwrap();
    };
    // France has no name here, so the next region of the C52 gives it.
    for (model, shown) in [
        ("g7000", "Name Two"),
        ("brazil", "Nome Três"),
        ("c52", "Name Two"),
    ] {
        set(&mut app, None, model);
        assert_eq!(title(&mut app), shown, "{model}");
    }
    // The console of the game itself comes before the one for every game.
    set(&mut app, Some(&local.save_key), "brazil");
    assert_eq!(title(&mut app), "Nome Três");

    app.folder_edit(FolderEdit::DatabaseNames(false), &[]);
    assert_eq!(title(&mut app), "my-file");
    assert!(app.library_folders_page().own_titles);
    drop(app);
    let app = desktop(&root);
    assert!(app.library_folders_page().own_titles);
}

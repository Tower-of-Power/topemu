// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_ui::{accesskit::Role, game_list::System};

/// Open one of the console's categories. A click on the open one would
/// fold it. A category can have the same label as a global page.
pub(super) fn open_category(
    tree: &top_ui::accesskit::TreeUpdate,
    name: &str,
) -> Vec<top_ui::UiEvent> {
    let (id, header) = header(tree, name, true);
    if header.is_expanded() == Some(true) {
        return Vec::new();
    }
    vec![click_node(id)]
}

fn click_page(frame: &UiFrame, name: &str) -> top_ui::UiEvent {
    click_node(header(frame.accessibility.as_ref().unwrap(), name, false).0)
}

fn click_node(target_node: top_ui::accesskit::NodeId) -> top_ui::UiEvent {
    use top_ui::accesskit::{Action, ActionRequest, TreeId};
    top_ui::UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node,
        data: None,
    })
}

fn header<'a>(
    tree: &'a top_ui::accesskit::TreeUpdate,
    name: &str,
    category: bool,
) -> (top_ui::accesskit::NodeId, &'a top_ui::accesskit::Node) {
    let pages = page_list(tree);
    tree.nodes
        .iter()
        .find(|(id, node)| {
            node.role() == Role::DisclosureTriangle
                && node.label() == Some(name)
                && pages.children().contains(id) != category
        })
        .map(|(id, node)| (*id, node))
        .unwrap()
}

fn page_list(tree: &top_ui::accesskit::TreeUpdate) -> &top_ui::accesskit::Node {
    &tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == Role::Group && node.label() == Some("Settings"))
        .expect("settings pages")
        .1
}

/// The page headers in reading order, including offscreen systems, and
/// whether each is open.
fn sidebar_pages(frame: &UiFrame) -> Vec<(&str, bool)> {
    let tree = frame.accessibility.as_ref().unwrap();
    page_list(tree)
        .children()
        .iter()
        .filter_map(|child| tree.nodes.iter().find(|(id, _)| id == child))
        // The open page's content sits between the headers.
        .filter(|(_, node)| node.role() == Role::DisclosureTriangle)
        .map(|(_, header)| (header.label().unwrap(), header.is_expanded().unwrap()))
        .collect()
}

#[test]
fn settings_sidebar_library_lists_global_pages_then_every_system() {
    let scratch = Scratch::new("sidebar-library");
    let mut app = desktop(&scratch.0);
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    let open = flow_click(&frame, Role::Button, "Open settings");
    flow_pass(&mut app, false, vec![open]);
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    assert!(flow_node(&frame, Role::Pane, "Settings").is_some());
    assert!(flow_node(&frame, Role::Dialog, "Settings").is_none());
    let pages = sidebar_pages(&frame);
    let (general, systems) = pages.split_at(pages.len() - System::CATALOG.len());
    assert_eq!(general.first(), Some(&("Library", true)));
    for label in [
        "General",
        "Folders",
        "Hotkeys",
        "Audio",
        "Video",
        "RetroAchievements",
        "Libretro cores",
    ] {
        assert!(general.contains(&(label, false)), "{label} in {general:?}");
    }
    assert!(
        systems.iter().copied().eq(System::CATALOG
            .iter()
            .map(|system| (system.info().short, false)))
    );
    // End moves the focus only. Enter opens the page.
    let name = System::CATALOG.last().unwrap().info().short;
    let (last, _) = flow_pass(&mut app, false, flow_key(top_ui::Key::End));
    assert_eq!(sidebar_pages(&last).last(), Some(&(name, false)));
    assert_eq!(app.settings_window.selected_system(), None);
    flow_pass(&mut app, false, flow_key(top_ui::Key::Enter));
    let (last, _) = flow_pass(&mut app, false, Vec::new());
    assert_eq!(sidebar_pages(&last).last(), Some(&(name, true)));
    assert_eq!(
        app.settings_window.selected_system(),
        System::CATALOG.last().copied()
    );
    let toggle = flow_click(&last, Role::Button, "Open settings");
    flow_pass(&mut app, false, vec![toggle]);
    assert!(!app.settings_window.is_open());
}

#[test]
fn settings_sidebar_docks_beside_live_video_and_applies_audio_immediately() {
    let scratch = Scratch::new("sidebar-live");
    let mut app = flow_running(&scratch, b'S');
    app.audience = Audience::Developer;
    app.shell.library.view.performance = true;
    let id = game(&mut app).id;
    wait_for("the first picture", || {
        app.refresh_game();
        app.presenter.picture.is_some()
    });
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    let open = flow_click(&frame, Role::Button, "Open settings");
    flow_pass(&mut app, false, vec![open]);
    let (frame, output) = flow_pass(&mut app, false, Vec::new());
    let rect = output.game_rect.unwrap();
    let video = output.video_rect.unwrap();
    let done = flow_node(&frame, Role::Button, "Done").unwrap();
    let button = frame
        .accessibility
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(id, _)| *id == done)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    assert!(rect.width > 575 && rect.width < 1152);
    assert!(video.width > 0 && video.x + video.width <= rect.x + rect.width);
    assert!(f64::from(rect.x + rect.width) <= button.x0);
    assert!(!output.commands.contains(&ShellCommand::TogglePause));
    let pages = sidebar_pages(&frame);
    let machine = System::MegaDrive.info().short;
    assert_eq!(pages.last(), Some(&(machine, true)));
    for other in System::CATALOG.iter().filter(|s| **s != System::MegaDrive) {
        assert!(!pages.iter().any(|(label, _)| *label == other.info().short));
    }
    for name in ["Audio", "Video", "Controls"] {
        assert!(pages.contains(&(name, false)));
    }
    let audio = click_page(&frame, "Audio");
    flow_pass(&mut app, false, vec![audio]);
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    let mute = flow_click(&frame, Role::CheckBox, "Mute");
    let (_, output) = flow_pass(&mut app, false, vec![mute]);
    let edits = app.settings_window.take_edits();
    assert_eq!(edits, [SettingsEdit::AudioMuted(true)]);
    app.settings_edits(edits);
    assert!(app.config.settings.master_volume.muted);
    assert_eq!(output.game_rect, Some(rect));
    assert_eq!(output.video_rect, Some(video));
    assert_eq!(game(&mut app).id, id);
    assert!(!paused(&mut app));
    let before = game(&mut app).core.runtime.status().cut;
    wait_for("the game to advance with settings open", || {
        app.refresh_game();
        game(&mut app).core.runtime.status().cut != before
    });
    let (frame, fullscreen) = flow_pass(&mut app, true, Vec::new());
    assert!(sidebar_pages(&frame).contains(&("Audio", true)));
    assert!(fullscreen.video_rect.is_some());
    assert!(fullscreen.game_rect.unwrap().width < 1152);
    let (_, close) = flow_pass(&mut app, true, flow_key(top_ui::Key::Escape));
    assert!(close.commands.is_empty());
    assert!(!app.settings_window.is_open());
    let (_, full) = flow_pass(&mut app, true, Vec::new());
    assert_eq!(full.game_rect.unwrap().width, 1152);
    let (_, restored) = flow_pass(&mut app, false, Vec::new());
    assert!(app.shell.library.view.performance);
    assert!(restored.game_rect.unwrap().width > rect.width);
    assert!(restored.game_rect.unwrap().width < 1152);
    app.close().unwrap();
}

#[test]
fn settings_sidebar_game_overrides_follow_the_paused_machine() {
    let scratch = Scratch::new("sidebar-paused");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "title.sms", &eight_bit_cart(4, &[0x76]));
    app.open(&rom).unwrap();
    settle(&mut app);
    app.refresh_game();
    let key = game(&mut app).key.clone();
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    let open = flow_click(&frame, Role::Button, "Open game settings");
    flow_pass(&mut app, false, vec![open]);
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    let machine = System::MasterSystem.info().short;
    let pages = sidebar_pages(&frame);
    assert_eq!(pages.last(), Some(&(machine, true)));
    assert!(!pages.iter().any(|(label, _)| *label == "Mega Drive"));
    assert_eq!(app.settings_window.game(), Some(key.as_str()));
    let video = click_page(&frame, "Video");
    flow_pass(&mut app, false, vec![video]);
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    assert_eq!(app.settings_window.game(), None);
    assert!(sidebar_pages(&frame).contains(&("Video", true)));
    let back = flow_click(&frame, Role::DisclosureTriangle, machine);
    flow_pass(&mut app, false, vec![back]);
    assert_eq!(app.settings_window.game(), Some(key.as_str()));
    assert!(paused(&mut app));
    app.close().unwrap();
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    assert_eq!(app.settings_window.game(), None);
    assert!(sidebar_pages(&frame).contains(&("Mega Drive", false)));
}

#[test]
fn settings_sidebar_hdr_separates_game_overrides_from_global_video() {
    use top_gfx::hdr::AutoHdrMode;
    use top_ui::settings::HdrEdit;
    let scratch = Scratch::new("sidebar-game-hdr");
    let mut app = flow_running(&scratch, b'V');
    app.shell.library.view.toolbar_in_play = true;
    let key = game(&mut app).key.clone();
    let (frame, _) = flow_pass(&mut app, false, vec![]);
    let open = flow_click(&frame, Role::Button, "Open game settings");
    flow_pass(&mut app, false, vec![open]);
    let (frame, _) = flow_pass(&mut app, false, vec![]);
    let video = open_category(frame.accessibility.as_ref().unwrap(), "Video");
    flow_pass(&mut app, false, video);
    let (frame, _) = flow_pass(&mut app, false, vec![]);
    assert_eq!(app.settings_window.game(), Some(key.as_str()));
    for label in ["Auto HDR", "Paper white", "Peak brightness"] {
        let name = format!("Use global for {label}");
        assert!(flow_node(&frame, Role::CheckBox, &name).is_some(), "{name}");
    }

    // Pin Off, even though it currently equals the global preference.
    let toggle = |app: &mut Desktop, frame: &UiFrame, inherit| {
        let click = flow_click(frame, Role::CheckBox, "Use global for Auto HDR");
        flow_pass(app, false, vec![click]);
        let edits = app.settings_window.take_edits();
        assert_eq!(
            edits,
            [SettingsEdit::GameHdr {
                game: key.clone(),
                edit: HdrEdit::Mode(AutoHdrMode::Off),
                inherit,
            }]
        );
        app.settings_edits(edits);
    };
    toggle(&mut app, &frame, false);
    let page = app.video_page().game_hdr.unwrap();
    assert!(page.mode_overridden);
    assert!(!page.paper_white_overridden && !page.peak_overridden);

    let global = click_page(&frame, "Video");
    flow_pass(&mut app, false, vec![global]);
    let (frame, _) = flow_pass(&mut app, false, vec![]);
    assert!(app.settings_window.game().is_none());
    assert!(flow_node(&frame, Role::CheckBox, "Use global for Auto HDR").is_none());
    let click = sms_ui_click(frame.accessibility.as_ref().unwrap(), "Auto HDR");
    flow_pass(&mut app, false, click);
    let (menu, _) = flow_pass(&mut app, false, vec![]);
    let choice = sms_ui_click(menu.accessibility.as_ref().unwrap(), "Vivid");
    flow_pass(&mut app, false, choice);
    let edits = app.settings_window.take_edits();
    assert_eq!(
        edits,
        [SettingsEdit::Hdr(HdrEdit::Mode(AutoHdrMode::Vivid))]
    );
    app.settings_edits(edits);
    assert_eq!(app.video_page().hdr.mode, AutoHdrMode::Vivid);
    assert_eq!(app.display_hdr().mode, AutoHdrMode::Off);
    assert!(app.video_page().hdr_note.is_none());

    let (frame, _) = flow_pass(&mut app, false, vec![]);
    let back = click_page(&frame, System::MegaDrive.info().short);
    flow_pass(&mut app, false, vec![back]);
    let (frame, _) = flow_pass(&mut app, false, vec![]);
    assert_eq!(
        app.video_page().game_hdr.unwrap().settings.mode,
        AutoHdrMode::Off
    );
    toggle(&mut app, &frame, true);
    let page = app.video_page();
    assert_eq!(page.game_hdr.unwrap().settings, page.hdr);
    assert_eq!(app.display_hdr(), page.hdr);
    assert!(page.hdr_note.unwrap().contains("SDR"));
    app.close().unwrap();
}

#[test]
fn settings_sidebar_releases_only_the_quick_menu_pause() {
    for player_paused in [false, true] {
        let scratch = Scratch::new("sidebar-quick-menu");
        let mut app = flow_running(&scratch, b'Q');
        if player_paused {
            app.game_command(ShellCommand::TogglePause).unwrap();
            pump(&mut app);
        }
        app.session_command(ShellCommand::OpenQuickMenu).unwrap();
        pump(&mut app);
        flow_pass(&mut app, false, Vec::new());
        let (menu, _) = flow_pass(&mut app, false, Vec::new());
        let settings = flow_click(&menu, Role::MenuItem, "Settings");
        let (_, chosen) = flow_pass(&mut app, false, vec![settings]);
        assert_eq!(
            chosen.commands,
            [ShellCommand::CloseQuickMenu, ShellCommand::OpenSettings]
        );
        app.session_command(chosen.commands[0]).unwrap();
        pump(&mut app);
        let (frame, output) = flow_pass(&mut app, false, Vec::new());
        assert_eq!(paused(&mut app), player_paused);
        assert!(output.game_rect.is_some());
        assert!(flow_node(&frame, Role::Pane, "Settings").is_some());
        assert!(flow_node(&frame, Role::MenuItem, "Resume").is_none());
        app.close().unwrap();
    }
}

#[test]
fn settings_sidebar_keeps_keyboard_and_pad_navigation_in_the_dock() {
    let scratch = Scratch::new("sidebar-navigation");
    let mut app = desktop(&scratch.0);
    open_global_controls(&mut app);
    flow_pass(&mut app, false, Vec::new());
    for pad in [false, true] {
        let last = library_tab(&mut app, pad, true);
        assert_library_settings_focus(&last);
        assert_eq!(
            last.accessibility.as_ref().unwrap().focus,
            flow_node(&last, Role::Button, "Done").unwrap()
        );
        let first = library_tab(&mut app, pad, false);
        assert_library_settings_focus(&first);
        assert_eq!(
            first.accessibility.as_ref().unwrap().focus,
            flow_node(&first, Role::DisclosureTriangle, "Library").unwrap()
        );
    }
    let mut search = flow_key(top_ui::Key::F);
    for event in &mut search {
        if let top_ui::UiEvent::Key { modifiers, .. } = event {
            *modifiers = top_ui::Modifiers::COMMAND;
        }
    }
    let (frame, _) = flow_pass(&mut app, false, search);
    assert_library_settings_focus(&frame);
    assert!(frame.text_input.is_none());
}

#[test]
fn settings_sidebar_restores_the_category_after_switching_families() {
    let scratch = Scratch::new("sidebar-system-switch");
    let mut app = desktop(&scratch.0);
    open_global_controls(&mut app);
    let select = |app: &mut Desktop, system: System| {
        let (frame, _) = flow_pass(app, false, vec![]);
        let page = click_page(&frame, system.info().short);
        flow_pass(app, false, vec![page]);
        assert_eq!(app.settings_window.selected_system(), Some(system));
        flow_pass(app, false, vec![]).0
    };
    let md = select(&mut app, System::MegaDrive);
    let audio = open_category(md.accessibility.as_ref().unwrap(), "Audio");
    flow_pass(&mut app, false, audio);
    let tab = top_ui::settings::SettingsTab::Audio;
    assert_eq!(app.settings_window.selected_tab(), tab);
    select(&mut app, System::Channelf);
    select(&mut app, System::MegaDrive);
    assert_eq!(app.settings_window.selected_tab(), tab);
}

#[test]
fn settings_sidebar_preserves_library_targets_and_bios_recovery() {
    let scratch = Scratch::new("sidebar-library-target");
    let mut app = flow_running(&scratch, b'L');
    app.shell.library.view.toolbar_in_play = true;
    app.session_command(ShellCommand::BackToLibrary).unwrap();
    pump(&mut app);
    let id = app
        .library
        .insert(listed_row(System::MasterSystem).unwrap());
    let key = "a".repeat(64);
    open_listed_settings(&mut app, id, &key);
    let (library, _) = flow_pass(&mut app, false, vec![]);
    assert_eq!(app.settings_window.game(), Some(key.as_str()));
    assert_eq!(app.selected_settings_system(), Some(System::MasterSystem));
    assert!(sidebar_pages(&library).contains(&("Game settings", true)));
    assert!(paused(&mut app));
    app.config.settings.auto_hdr = top_gfx::hdr::AutoHdrMode::Balanced;
    assert!(app.hdr_output_note().is_some());
    assert!(app.video_page().hdr_note.is_none());
    app.session_command(ShellCommand::ReturnToGame).unwrap();
    pump(&mut app);
    let opener = flow_pass(&mut app, false, Vec::new()).0;
    let click = flow_click(&opener, Role::Button, "Open settings");
    let (_, output) = flow_pass(&mut app, false, vec![click]);
    app.settings_window
        .open_bios_for(output.settings_opener.as_ref().unwrap(), System::MegaCd);
    let (frame, _) = flow_pass(&mut app, false, vec![]);
    assert_eq!(app.settings_window.selected_system(), Some(System::MegaCd));
    assert!(sidebar_pages(&frame).contains(&("BIOS", true)));
    assert!(!paused(&mut app));
    app.close().unwrap();
}

#[test]
fn settings_sidebar_hands_input_back_to_the_game_and_yields_to_debugger() {
    let scratch = Scratch::new("sidebar-game-input");
    let mut app = flow_running(&scratch, b'I');
    app.audience = Audience::Developer;
    open_global_controls(&mut app);
    flow_pass(&mut app, false, vec![]);
    assert!(app.ui_owns_input());
    for (pos, editing) in [([240., 360.], false), ([825., 225.], true)] {
        let mut events = vec![top_ui::UiEvent::PointerMoved(pos)];
        events.extend([true, false].map(|pressed| top_ui::UiEvent::PointerButton {
            pos,
            button: top_ui::PointerButton::Primary,
            pressed,
            modifiers: top_ui::Modifiers::NONE,
        }));
        flow_pass(&mut app, false, events);
        assert_eq!(app.ui_owns_input(), editing);
        assert!(app.settings_window.is_open());
        assert!(!paused(&mut app));
    }
    app.toggle_debugger().unwrap();
    assert!(app.show_debugger);
    assert!(!app.settings_window.is_open());
    app.close().unwrap();
}

#[test]
fn settings_sidebar_hosted_core_uses_libretro_controls_and_toggles_closed() {
    let scratch = Scratch::new("sidebar-hosted");
    let mut app = flow_running(&scratch, b'H');
    app.shell.library.view.toolbar_in_play = true;
    // The layout only needs the snapshot, never a native plugin.
    let snapshot = top_runtime::libretro::HostedCoreSnapshot {
        info: top_host_api::CoreInfo {
            name: "Test core".into(),
            version: String::new(),
            build_id: String::new(),
            systems: Vec::new(),
            content_types: Vec::new(),
        },
        categories: Vec::new(),
        options: Vec::new(),
        values: std::collections::BTreeMap::new(),
        visibility: std::collections::BTreeMap::new(),
        quirks: top_libretro_host::SerializationQuirks::default(),
        has_disk_control: false,
        disc_labels: Vec::new(),
        rewind_supported: false,
        file_saves_supported: false,
    };
    game(&mut app).hosted = Some(super::super::libretro::HostedCoreState::new(
        "test".into(),
        scratch.0.join("core"),
        "Test".into(),
        false,
        snapshot,
    ));
    open_global_controls(&mut app);
    let (frame, _) = flow_pass(&mut app, false, vec![]);
    let pages = sidebar_pages(&frame);
    assert_eq!(pages.last(), Some(&("Core options", true)));
    assert!(pages.contains(&("Controls", false)));
    assert!(!pages.iter().any(|(label, _)| *label == "Mega Drive"));
    assert!(flow_node(&frame, Role::CheckBox, "Use global for Auto HDR").is_some());
    assert!(
        !frame
            .accessibility
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .any(|(_, node)| {
                node.value().or(node.label()) == Some("No settings on this page.")
            })
    );
    let toggle = flow_click(&frame, Role::Button, "Open settings");
    flow_pass(&mut app, false, vec![toggle]);
    assert!(!app.settings_window.is_open());
    open_system_controls(&mut app, System::MegaDrive);
    let (frame, _) = flow_pass(&mut app, false, vec![]);
    assert!(sidebar_pages(&frame).contains(&("Controls", true)));
    assert_eq!(app.selected_layout(), top_runtime::input::Layout::Libretro);
    game(&mut app).hosted = None;
    app.close().unwrap();
}

#[test]
fn settings_sidebar_leaves_living_room_quick_settings_modal() {
    let scratch = Scratch::new("sidebar-living-room");
    let mut app = flow_running(&scratch, b'T');
    open_global_controls(&mut app);
    app.enter_living_room();
    assert!(!app.settings_window.is_open());
    app.session_command(ShellCommand::OpenQuickMenu).unwrap();
    pump(&mut app);
    open_global_controls(&mut app);
    flow_pass(&mut app, true, vec![]);
    let (frame, output) = flow_pass(&mut app, true, vec![]);
    assert!(flow_node(&frame, Role::Dialog, "Settings").is_some());
    assert!(flow_node(&frame, Role::Pane, "Settings").is_none());
    assert_eq!(output.game_rect.unwrap().width, 1152);
    assert!(paused(&mut app));
    app.close().unwrap();
}

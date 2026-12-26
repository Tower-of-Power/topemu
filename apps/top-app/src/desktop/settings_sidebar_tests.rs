// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_ui::{accesskit::Role, game_list::System};

/// The system's category tabs sit below the emulator-wide pages.
pub(super) fn click_system_tab(
    tree: &top_ui::accesskit::TreeUpdate,
    name: &str,
) -> top_ui::UiEvent {
    click_tab(tree, name, true)
}

fn click_page(frame: &UiFrame, name: &str) -> top_ui::UiEvent {
    click_tab(frame.accessibility.as_ref().unwrap(), name, false)
}

fn click_tab(tree: &top_ui::accesskit::TreeUpdate, name: &str, system: bool) -> top_ui::UiEvent {
    use top_ui::accesskit::{Action, ActionRequest, TreeId};
    let (id, _) = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Tab && node.label() == Some(name))
        .min_by(|(_, a), (_, b)| {
            let order = a.bounds().unwrap().y0.total_cmp(&b.bounds().unwrap().y0);
            if system { order.reverse() } else { order }
        })
        .unwrap();
    top_ui::UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: *id,
        data: None,
    })
}

/// Tab positions come from the rendered strip, including its scrollable end.
fn sidebar_tabs(frame: &UiFrame) -> Vec<(&str, bool)> {
    let mut tabs = frame
        .accessibility
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            if node.role() != Role::Tab {
                return None;
            }
            let rect = node.bounds()?;
            Some((rect.y0, rect.x0, node.label()?, node.is_selected()?))
        })
        .collect::<Vec<_>>();
    tabs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let top = tabs.first().expect("settings tabs").0;
    tabs.into_iter()
        .filter(|(y, ..)| (y - top).abs() < 1.)
        .map(|(_, _, name, selected)| (name, selected))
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
    let tabs = sidebar_tabs(&frame);
    let (general, systems) = tabs.split_at(tabs.len() - System::CATALOG.len());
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
    let (last, _) = flow_pass(&mut app, false, flow_key(top_ui::Key::End));
    assert_eq!(
        sidebar_tabs(&last).last(),
        Some(&(System::CATALOG.last().unwrap().info().short, true))
    );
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
    let tabs = sidebar_tabs(&frame);
    let machine = System::MegaDrive.info().short;
    assert_eq!(tabs.last(), Some(&(machine, true)));
    for other in System::CATALOG.iter().filter(|s| **s != System::MegaDrive) {
        assert!(!tabs.iter().any(|(label, _)| *label == other.info().short));
    }
    for name in ["Audio", "Video", "Controls"] {
        assert!(tabs.contains(&(name, false)));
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
    assert!(sidebar_tabs(&frame).contains(&("Audio", true)));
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
    let tabs = sidebar_tabs(&frame);
    assert_eq!(tabs.last(), Some(&(machine, true)));
    assert!(!tabs.iter().any(|(label, _)| *label == "Mega Drive"));
    assert_eq!(app.settings_window.game(), Some(key.as_str()));
    let video = click_page(&frame, "Video");
    flow_pass(&mut app, false, vec![video]);
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    assert_eq!(app.settings_window.game(), None);
    assert!(sidebar_tabs(&frame).contains(&("Video", true)));
    let back = flow_click(&frame, Role::Tab, machine);
    flow_pass(&mut app, false, vec![back]);
    assert_eq!(app.settings_window.game(), Some(key.as_str()));
    assert!(paused(&mut app));
    app.close().unwrap();
    let (frame, _) = flow_pass(&mut app, false, Vec::new());
    assert_eq!(app.settings_window.game(), None);
    assert!(sidebar_tabs(&frame).contains(&("Mega Drive", false)));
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

// SPDX-License-Identifier: MPL-2.0
//! The `en-XA` pseudo-locale harness (ADR-0023 §9).
//!
//! * Per-surface gates fail when a surface shows text that did not come
//!   from a catalogue. UX-B0 gated the Language picker, Done and the first
//!   run; UX-B2 gates whole surfaces: the library (first run, Table, Grid,
//!   the Systems sidebar with its painted header and pad hints, the game
//!   sidebar's five tabs with Technical open, and the picture viewer), the
//!   Settings window (every global page, the system tabs, Hotkeys,
//!   Controls with a player card, a guided setup and a conflict, and the
//!   footer) and the living room (Home, a game page and the Home menu).
//!   A gate reads every `AccessKit` name, value and description and every
//!   string painted through `i18n::paint_text`, takes out the pseudo-locale
//!   segments (`[…  ~~]`) and the fixture's data (titles, paths, canonical
//!   system names, hardware and key names), and fails on any English word
//!   left. Data inside a pseudo segment's placeable is not checked.
//! * Layout bounds: `en-XA` text is 35% longer than English, about as long
//!   as German. The game sidebar's tab strip at its default 360 pt, the
//!   Settings footer and page list, and the library toolbar in a 900 pt
//!   window keep every control inside its container and apart from the
//!   others. The same bounds run again with the real German catalogue
//!   (UX-B5), which also keeps the living room's Home at 1080p inside its
//!   safe area.
//! * `whole_app_report` never fails: it prints what is still English.
//! * A live switch (`en-US` to `en-XA`) keeps windows open and widget ids
//!   unchanged.
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use egui::{
    Role,
    accesskit::{Action, ActionRequest, Node, NodeId, TreeId, TreeUpdate},
};
use top_host_api::{OptionCategory, OptionDef, OptionSet};
use top_i18n::{LanguageSetting, LocaleId, LocaleSnapshot};
use top_ui::{
    Key, Modifiers, PadAction, PadActionEvent, PadDeviceId, PadGlyphSet, UiBridge, UiEvent,
    UiInput,
    game_list::{
        CartridgeDetails, CartridgeHashes, Compat, Compatibility, DatabaseGame, Game, GameId,
        GameList, GameListCommand, GameMedia, MediaFile, MediaSlot, System, ViewMode,
    },
    i18n::{is_pseudo_text, record_painted},
    living_room::{LivingRoomModel, Screen},
    settings::{
        AchievementsAuthStatus, AchievementsSettingsPage, AssignedPad, AudioOutputPage, BindingRow,
        BiosPage, BiosRow, Conflict, ControlsPage, DataFolder, Folder, HotkeyRow, LibraryFolders,
        MasterVolumePage, PlaybackPage, PlayerCard, PortBindings, SettingsEdit, SettingsModel,
        SettingsTab, SettingsWindow, VideoPage,
    },
    shell::Shell,
    vdp::{Viewer, Viewers},
};

#[derive(Default)]
struct NoOptions;

impl OptionSet for NoOptions {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }
    fn schema(&self) -> &[OptionDef] {
        &[]
    }
    fn value(&self, _key: &str) -> Option<&str> {
        None
    }
}

/// A Settings window with no pages: just the heading, the empty-body note
/// and the footer.
fn model<'a>(
    options: &'a NoOptions,
    global: &'a BTreeMap<String, String>,
    per_game: &'a BTreeMap<String, BTreeMap<String, String>>,
) -> SettingsModel<'a> {
    SettingsModel {
        options,
        running_options: None,
        systems: &[],
        game_system: None,
        video: None,
        audio_output: None,
        guest_diagnostics: None,
        show_enhanced_psg: false,
        shared_console_note: None,
        shared_controls_note: None,
        system_note: None,
        global,
        per_game,
        running_game: None,
        integrity_mode: false,
        folders: None,
        library: None,
        bios: None,
        controls: None,
        hotkeys: None,
        cartridge: None,
        playback: None,
        solar_light: None,
        master_volume: None,
        audio_latency: None,
        save_diagnostic_logs: None,
        console_window: None,
        enhanced_psg_running: None,
        ngcd_card_prep: None,
        achievements: None,
        libretro: None,
        audience: top_ui::shell::Audience::default(),
    }
}

struct Frame {
    tree: TreeUpdate,
    painted: Vec<String>,
}

impl Frame {
    /// The text a node shows: its label, or the label of what labels it.
    fn name(&self, node: &Node) -> Option<String> {
        node.label().map(str::to_owned).or_else(|| {
            self.tree
                .nodes
                .iter()
                .find(|(id, _)| node.labelled_by().contains(id))
                .and_then(|(_, label)| label.label().or(label.value()).map(str::to_owned))
        })
    }

    fn find(&self, role: Role, name: &str) -> Option<(NodeId, &Node)> {
        self.tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == role
                    && (self.name(node).as_deref() == Some(name)
                        || (role == Role::Label && node.value() == Some(name)))
            })
            .map(|(id, node)| (*id, node))
    }

    fn node(&self, role: Role, name: &str) -> (NodeId, &Node) {
        self.find(role, name).unwrap_or_else(|| {
            panic!(
                "missing {role:?} {name:?}: {:?}",
                self.tree
                    .nodes
                    .iter()
                    .map(|(_, n)| (n.role(), self.name(n), n.value()))
                    .collect::<Vec<_>>()
            )
        })
    }

    fn click(&self, role: Role, name: &str) -> UiEvent {
        let (id, node) = self.node(role, name);
        assert!(node.supports_action(Action::Click), "{name}");
        UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }

    /// Clicks the first node called `name` that takes a click.
    fn click_named(&self, name: &str) -> UiEvent {
        let (id, _) = self
            .tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.supports_action(Action::Click) && self.name(node).as_deref() == Some(name)
            })
            .unwrap_or_else(|| panic!("nothing to click called {name:?}"));
        UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: *id,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }

    fn focus(&self, role: Role, name: &str) -> UiEvent {
        let (id, _) = self.node(role, name);
        UiEvent::Accessibility(ActionRequest {
            action: Action::Focus,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }

    /// Every visible string: node names, values and descriptions, and
    /// painted text.
    fn strings(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (_, node) in &self.tree.nodes {
            // The Label has the entire translation. Its TextRun children
            // split the pseudo-locale delimiters at each line wrap.
            if node.role() == Role::TextRun {
                continue;
            }
            out.extend(node.label().map(str::to_owned));
            out.extend(node.value().map(str::to_owned));
            out.extend(node.description().map(str::to_owned));
        }
        out.extend(self.painted.iter().cloned());
        out.retain(|text| text.chars().any(char::is_alphabetic));
        out.sort();
        out.dedup();
        out
    }
}

struct Script {
    bridge: UiBridge,
    tick: u32,
    size: [u32; 2],
}

impl Default for Script {
    fn default() -> Self {
        Self {
            bridge: UiBridge::default(),
            tick: 0,
            size: [900, 600],
        }
    }
}

impl Script {
    /// A script in `en-XA` with a window of `size` points.
    #[allow(dead_code)] // Helper kept for future pseudo-locale scenes.
    fn pseudo(size: [u32; 2]) -> Self {
        Self::in_locale(pseudo(), size)
    }

    /// A script in `locale` with a window of `size` points.
    fn in_locale(locale: LocaleSnapshot, size: [u32; 2]) -> Self {
        let mut script = Self {
            size,
            ..Self::default()
        };
        script.bridge.set_locale(locale);
        script
    }

    fn frame(
        &mut self,
        events: impl IntoIterator<Item = UiEvent>,
        draw: impl FnMut(&mut egui::Ui),
    ) -> Frame {
        self.tick += 1;
        let input = UiInput {
            size: self.size,
            scale: 1.,
            time: f64::from(self.tick) / 60.,
            focused: true,
        };
        let (mut out, painted) = record_painted(|| self.bridge.run(input, events, draw));
        out.textures.clear();
        Frame {
            tree: out.accessibility.expect("AccessKit is on"),
            painted,
        }
    }
}

fn pseudo() -> LocaleSnapshot {
    LocaleSnapshot::for_tag("en-XA")
}

/// German: among the longest real translations (UX-B5).
fn german() -> LocaleSnapshot {
    LocaleSnapshot::for_tag("de")
}

/// Settings window with the footer, opened on the first pass.
struct SettingsSurface {
    window: SettingsWindow,
    opened: bool,
    options: NoOptions,
    global: BTreeMap<String, String>,
    per_game: BTreeMap<String, BTreeMap<String, String>>,
}

impl SettingsSurface {
    fn new() -> Self {
        Self {
            window: SettingsWindow::default(),
            opened: false,
            options: NoOptions,
            global: BTreeMap::new(),
            per_game: BTreeMap::new(),
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        // A symbol, so the test's own opener is not English text.
        let opener = ui.button("⚙");
        if !self.opened {
            self.window.open_global(&opener);
            self.opened = true;
        }
        let _ = self
            .window
            .show(ui, &model(&self.options, &self.global, &self.per_game));
    }
}

#[test]
fn settings_footer_is_translated_in_pseudo_locale() {
    let mut script = Script::default();
    script.bridge.set_locale(pseudo());
    let mut surface = SettingsSurface::new();
    script.frame([], |ui| surface.draw(ui));
    let frame = script.frame([], |ui| surface.draw(ui));
    let xa = pseudo();
    // Gate: the footer's controls come from the catalogue.
    frame.node(Role::Button, &xa.t("settings-done"));
    let (_, picker) = frame.node(Role::ComboBox, &xa.t("settings-language-label"));
    let value = picker.value().expect("the picker shows its choice");
    assert_eq!(value, LocaleId::PSEUDO.info().endonym);
}

#[test]
fn first_run_is_translated_in_pseudo_locale() {
    let mut script = Script::default();
    script.bridge.set_locale(pseudo());
    let mut list = GameList::default();
    script.frame([], |ui| {
        let _ = list.show(ui);
    });
    let frame = script.frame([], |ui| {
        let _ = list.show(ui);
    });
    let xa = pseudo();
    for id in [
        "library-first-run-heading",
        "library-first-run-help",
        "library-collection",
    ] {
        let text = xa.t(id);
        assert!(
            frame.strings().contains(&text),
            "{id} not shown as {text:?}: {:?}",
            frame.strings()
        );
    }
    frame.node(Role::Button, &xa.t("library-first-run-add-folder"));
    let (_, picker) = frame.node(Role::ComboBox, &xa.t("settings-language-label"));
    assert_eq!(picker.value(), Some(LocaleId::PSEUDO.info().endonym));
    assert_translated("library first run", &frame.strings(), &[]);
}

#[test]
fn first_run_picker_reports_the_choice() {
    let mut script = Script::default();
    script.bridge.set_locale(pseudo());
    let mut list = GameList::default();
    let mut commands = Vec::new();
    let mut frame = script.frame([], |ui| commands.extend(list.show(ui)));
    // Open the picker, then choose the source locale explicitly.
    let open = frame.click(Role::ComboBox, &pseudo().t("settings-language-label"));
    script.frame([open], |ui| commands.extend(list.show(ui)));
    frame = script.frame([], |ui| commands.extend(list.show(ui)));
    let english = LocaleId::SOURCE.info().endonym;
    let (id, _) = frame
        .tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(english) && node.supports_action(Action::Click))
        .map_or_else(|| panic!("no {english} choice"), |(id, node)| (*id, node));
    let choose = UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_node: id,
        target_tree: TreeId::ROOT,
        data: None,
    });
    script.frame([choose], |ui| commands.extend(list.show(ui)));
    assert!(
        commands.contains(&GameListCommand::Language(LanguageSetting::Locale(
            LocaleId::SOURCE
        ))),
        "{commands:?}"
    );
}

#[test]
fn live_switch_keeps_windows_open_and_ids_stable() {
    let mut script = Script::default();
    let mut surface = SettingsSurface::new();
    let mut viewers = Viewers::default();
    viewers.open(Viewer::Tiles);
    let mut draw = |ui: &mut egui::Ui| {
        surface.draw(ui);
        viewers.show(ui);
    };
    script.frame([], &mut draw);
    let before = script.frame([], &mut draw);
    let (picker_before, _) = before.node(Role::ComboBox, "Language");
    let (done_before, _) = before.node(Role::Button, "Done");

    // The host switches language between passes, as the desktop does.
    script.bridge.set_locale(pseudo());
    script.frame([], &mut draw);
    let after = script.frame([], &mut draw);
    let xa = pseudo();
    let (picker_after, _) = after.node(Role::ComboBox, &xa.t("settings-language-label"));
    let (done_after, _) = after.node(Role::Button, &xa.t("settings-done"));
    assert_eq!(
        picker_before, picker_after,
        "picker id moved with its label"
    );
    assert_eq!(done_before, done_after);
    assert!(
        surface.window.is_open(),
        "Settings closed on a language switch"
    );
    assert!(
        viewers.any_open(),
        "the VDP viewer closed on a language switch"
    );

    // Back to English: the same ids again.
    script.bridge.set_locale(LocaleSnapshot::source());
    let mut draw = |ui: &mut egui::Ui| {
        surface.draw(ui);
        viewers.show(ui);
    };
    script.frame([], &mut draw);
    let back = script.frame([], &mut draw);
    assert_eq!(back.node(Role::ComboBox, "Language").0, picker_before);
}

#[test]
fn settings_footer_picker_reports_the_choice() {
    let mut script = Script::default();
    script.bridge.set_locale(pseudo());
    let mut surface = SettingsSurface::new();
    script.frame([], |ui| surface.draw(ui));
    let frame = script.frame([], |ui| surface.draw(ui));
    let open = frame.click(Role::ComboBox, &pseudo().t("settings-language-label"));
    script.frame([open], |ui| surface.draw(ui));
    let frame = script.frame([], |ui| surface.draw(ui));
    let english = LocaleId::SOURCE.info().endonym;
    let (id, _) = frame
        .tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(english) && node.supports_action(Action::Click))
        .unwrap_or_else(|| panic!("no {english} choice"));
    let choose = UiEvent::Accessibility(ActionRequest {
        action: Action::Click,
        target_node: *id,
        target_tree: TreeId::ROOT,
        data: None,
    });
    script.frame([choose], |ui| surface.draw(ui));
    assert_eq!(
        surface.window.take_edits(),
        [SettingsEdit::Language(LanguageSetting::Locale(
            LocaleId::SOURCE
        ))]
    );
}

/// Non-failing whole-app report: every visible string of the Settings
/// window and the library that is not pseudo-locale text. UX-B1/B2 turn
/// surfaces of this list into gates as they migrate them.
#[test]
fn whole_app_report() {
    let mut script = Script::default();
    script.bridge.set_locale(pseudo());
    let mut surface = SettingsSurface::new();
    let mut list = GameList::default();
    let mut draw = |ui: &mut egui::Ui| {
        let _ = list.show(ui);
        surface.draw(ui);
    };
    script.frame([], &mut draw);
    let frame = script.frame([], &mut draw);
    let untranslated: Vec<_> = frame
        .strings()
        .into_iter()
        .filter(|text| !is_pseudo_text(text))
        .collect();
    println!(
        "en-XA report: {} untranslated strings\n{}",
        untranslated.len(),
        untranslated.join("\n")
    );
}

// ---------------------------------------------------------------------
// Leak checks and layout bounds.
// ---------------------------------------------------------------------

/// What `text` shows outside its pseudo-locale segments. A segment runs
/// from `[` to its `~]`; segments nest when a translated string is a
/// placeable of another.
fn outside_pseudo(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0_usize;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '[' {
            depth += 1;
        } else if depth > 0 && c == '~' && chars.peek() == Some(&']') {
            chars.next();
            depth -= 1;
            out.push(' ');
        } else if depth == 0 {
            out.push(c);
        }
    }
    out
}

/// Data every surface may show untranslated: canonical system names and
/// makers, language names, the product and service names, hardware
/// names, units, and key and pad button labels (ADR-0023).
fn common_data() -> Vec<String> {
    let mut data: Vec<String> = System::CATALOG
        .iter()
        .flat_map(|system| {
            let info = system.info();
            [info.label, info.short, info.mark, system.maker()]
        })
        .map(str::to_owned)
        .collect();
    data.extend(
        top_i18n::installed()
            .iter()
            .map(|locale| locale.endonym.to_owned()),
    );
    data.extend(
        [
            "Pseudo-English (en-XA)",
            "TopEmu",
            "RetroAchievements",
            "XBAND",
            "BIOS",
            "TMSS",
            "CRC32",
            "SHA-1",
            "KiB",
            "MiB",
            "GiB",
            "dB",
            "ms",
            "LB",
            "RB",
            "LT",
            "RT",
            "ZL",
            "ZR",
            "Ctrl",
            "Shift",
            "Esc",
            "Space",
            "Return",
            "Delete",
        ]
        .map(str::to_owned),
    );
    // The modifiers of a shortcut, from the table `format_shortcut` uses, for
    // every platform. Only as `Option+`, so that an English "Options" is
    // still seen.
    let names = egui::ModifierNames::NAMES;
    data.extend(
        [
            names.alt,
            names.ctrl,
            names.shift,
            names.mac_cmd,
            names.mac_alt,
        ]
        .map(|name| format!("{name}{}", names.concat)),
    );
    data
}

/// The strings of `strings` that still hold an English word once the
/// pseudo segments and `data` are taken out.
fn leaks(strings: &[String], data: &[String]) -> Vec<String> {
    let mut data: Vec<&str> = data
        .iter()
        .map(String::as_str)
        .filter(|item| !item.is_empty())
        .collect();
    // Longest first, so a title goes before a word inside it.
    data.sort_by_key(|item| std::cmp::Reverse(item.len()));
    strings
        .iter()
        .filter(|text| {
            let mut rest = outside_pseudo(text);
            for item in &data {
                rest = rest.replace(*item, " ");
            }
            rest.split(|c: char| !c.is_ascii_alphabetic())
                .any(|word| word.len() >= 2)
        })
        .cloned()
        .collect()
}

/// Gate: no string of a scene is English outside the catalogues.
#[track_caller]
fn assert_translated(scene: &str, strings: &[String], data: &[String]) {
    let mut allowed = common_data();
    allowed.extend_from_slice(data);
    let leaked = leaks(strings, &allowed);
    assert!(
        leaked.is_empty(),
        "{scene}: {} strings did not come from a catalogue:\n{}",
        leaked.len(),
        leaked.join("\n")
    );
}

#[test]
fn leak_check_sees_english_and_skips_pseudo_text_and_data() {
    let xa = pseudo();
    let data = ["Harbor Lights".to_owned()];
    let nested = format!("[{} ~~]", xa.t("settings-done"));
    let shown = [
        xa.t("settings-done"),
        nested,
        "Harbor Lights".to_owned(),
        "2 / 5".to_owned(),
        "A".to_owned(),
    ];
    assert!(
        leaks(&shown, &data).is_empty(),
        "{:?}",
        leaks(&shown, &data)
    );
    let english = ["Done".to_owned(), format!("{} Back", xa.t("settings-done"))];
    assert_eq!(leaks(&english, &data), english);
}

#[test]
fn leak_check_accepts_shortcuts_of_every_platform() {
    let label = pseudo().t("library-view-table");
    let modifiers = Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT;
    let shortcut = egui::KeyboardShortcut::new(modifiers, Key::Num1);
    let shown = [false, true]
        .map(|mac| shortcut.format(&egui::ModifierNames::NAMES, mac))
        .map(|shortcut| format!("{label} ({shortcut})"));
    assert!(shown[0].contains("Ctrl+Alt+Shift+1"), "{shown:?}");
    assert!(shown[1].contains("Shift+Option+Cmd+1"), "{shown:?}");
    let data = common_data();
    assert_eq!(leaks(&shown, &data), Vec::<String>::new());
    let english = ["Options".to_owned(), format!("{label} (Command+1)")];
    assert_eq!(leaks(&english, &data), english);
}

/// A node's bounds in points: the scripts run at scale 1.
#[allow(clippy::cast_possible_truncation)] // Window coordinates fit an f32.
fn bounds(node: &Node) -> egui::Rect {
    let rect = node.bounds().expect("a drawn node has bounds");
    egui::Rect::from_min_max(
        egui::pos2(rect.x0 as f32, rect.y0 as f32),
        egui::pos2(rect.x1 as f32, rect.y1 as f32),
    )
}

fn window(size: [u32; 2]) -> egui::Rect {
    #[allow(clippy::cast_precision_loss)] // Test windows are small.
    let size = egui::vec2(size[0] as f32, size[1] as f32);
    egui::Rect::from_min_size(egui::Pos2::ZERO, size)
}

/// Layout bounds: every control has room, stays inside `within` and
/// keeps clear of the others.
#[track_caller]
fn assert_laid_out(what: &str, items: &[(String, egui::Rect)], within: egui::Rect) {
    assert!(!items.is_empty(), "{what}: nothing to check");
    for (name, rect) in items {
        assert!(
            rect.width() >= 1. && rect.height() >= 1.,
            "{what}: {name} has no room: {rect:?}"
        );
        assert!(
            within.expand(0.5).contains_rect(*rect),
            "{what}: {name} at {rect:?} leaves {within:?}"
        );
    }
    for (index, (name, rect)) in items.iter().enumerate() {
        for (other, other_rect) in &items[index + 1..] {
            assert!(
                !rect.shrink(0.5).intersects(other_rect.shrink(0.5)),
                "{what}: {name} at {rect:?} overlaps {other} at {other_rect:?}"
            );
        }
    }
}

/// The named nodes of `frame`, by role, with their bounds.
fn laid_out(frame: &Frame, nodes: &[(Role, String)]) -> Vec<(String, egui::Rect)> {
    nodes
        .iter()
        .map(|(role, name)| (name.clone(), bounds(frame.node(*role, name).1)))
        .collect()
}

fn key(key: Key) -> Vec<UiEvent> {
    [true, false]
        .map(|pressed| UiEvent::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
        .to_vec()
}

fn pad(actions: &[PadAction]) -> Vec<UiEvent> {
    actions
        .iter()
        .map(|&action| {
            UiEvent::PadAction(PadActionEvent {
                device: PadDeviceId(0),
                glyphs: PadGlyphSet::Xbox,
                action,
                repeat: false,
                pressed: true,
            })
        })
        .collect()
}

// ---------------------------------------------------------------------
// Library.
// ---------------------------------------------------------------------

const HARBOR: &str = "Harbor Lights";
const ORBIT: &str = "Quiet Orbit";
const BUILD: &str = "fec6b40";

/// A Mega Drive game with five pictures and a compatibility record, and a
/// Master System game with nothing more.
fn library() -> GameList {
    let mut list = GameList::default();
    list.set_games([
        Game {
            id: GameId(1),
            title: HARBOR.into(),
            details: CartridgeDetails::default(),
            sha1: Some([7; 20]),
            system: Some("Mega Drive".into()),
            catalogue_system: System::MegaDrive,
            region: None,
            size_bytes: Some(1 << 20),
            date_added: None,
            favourite: false,
            last_played: None,
        },
        Game {
            id: GameId(2),
            title: ORBIT.into(),
            details: CartridgeDetails::default(),
            sha1: None,
            system: Some("Master System".into()),
            catalogue_system: System::MasterSystem,
            region: None,
            size_bytes: Some(1 << 18),
            date_added: None,
            favourite: false,
            last_played: None,
        },
    ]);
    let media = |name: &str| MediaFile {
        url: format!("https://example.invalid/{name}.png"),
        sha256: None,
    };
    let record = DatabaseGame {
        compatibility: Some(Compatibility {
            state: Compat::Playable,
            tested_by: vec!["ai".into()],
            auto_build: Some(BUILD.into()),
            ..Compatibility::default()
        }),
        media: vec![GameMedia {
            front: Some(media("front")),
            back: Some(media("back")),
            title: Some(media("title")),
            screenshots: vec![media("shot-1"), media("shot-2")],
            ..GameMedia::default()
        }],
        ..DatabaseGame::default()
    };
    list.set_database([([7; 20], record)].into());
    // Hashes show Technical's copy button.
    list.set_cartridge_hashes(
        GameId(1),
        CartridgeHashes {
            crc32: 0x1234_5678,
            md5: [1; 16],
            sha1: [7; 20],
        },
        false,
    );
    list
}

fn library_data() -> Vec<String> {
    [HARBOR, ORBIT, BUILD].map(str::to_owned).to_vec()
}

fn picture(slot: MediaSlot) -> egui::ColorImage {
    let size = match slot {
        MediaSlot::Front | MediaSlot::BoxBack => [66, 94],
        MediaSlot::Title | MediaSlot::Screenshot(_) => [160, 112],
    };
    egui::ColorImage::filled(size, egui::Color32::from_rgb(70, 125, 196))
}

struct LibraryScene {
    script: Script,
    list: GameList,
}

impl LibraryScene {
    fn new(size: [u32; 2]) -> Self {
        Self::in_locale(pseudo(), size)
    }

    fn in_locale(locale: LocaleSnapshot, size: [u32; 2]) -> Self {
        Self {
            script: Script::in_locale(locale, size),
            list: library(),
        }
    }

    fn pass(&mut self, events: Vec<UiEvent>) -> Frame {
        let list = &mut self.list;
        self.script.frame(events, |ui| {
            let _ = list.show(ui);
        })
    }

    /// The input pass, then one to read the result.
    fn settle(&mut self, events: Vec<UiEvent>) -> Frame {
        self.pass(events);
        self.pass(Vec::new())
    }

    /// Focuses the Mega Drive game's row.
    fn focus_row(&mut self) -> Frame {
        let focus = self.pass(Vec::new()).focus(Role::Button, HARBOR);
        self.settle(vec![focus])
    }

    /// The game sidebar, entered from the row, with its pictures loaded.
    fn open_details(&mut self) -> Frame {
        self.focus_row();
        self.settle(key(Key::ArrowRight));
        for request in self.list.media_plan().requests.clone() {
            let image = picture(request.key.slot);
            assert!(self.list.receive_picture(request.key, Arc::new(image)));
        }
        for _ in 0..8 {
            self.pass(Vec::new());
        }
        self.pass(Vec::new())
    }
}

#[test]
fn library_table_grid_and_systems_sidebar_are_translated_in_pseudo_locale() {
    let xa = pseudo();
    let mut scene = LibraryScene::new([1440, 800]);
    scene.list.view.mode = ViewMode::Table;
    let table = scene.settle(Vec::new());
    // The Systems sidebar is open at this width: its header is painted.
    let header = xa.t("library-systems");
    assert!(table.painted.contains(&header), "{:?}", table.painted);
    assert_translated("library Table", &table.strings(), &library_data());

    scene.list.view.mode = ViewMode::Grid;
    let grid = scene.settle(Vec::new());
    assert_translated("library Grid", &grid.strings(), &library_data());
}

#[test]
fn library_pad_hints_are_translated_in_pseudo_locale() {
    let xa = pseudo();
    let mut scene = LibraryScene::new([1440, 800]);
    scene.list.view.mode = ViewMode::Table;
    scene.focus_row();
    // A pad press shows the hint bar under the games.
    let games = scene.settle(pad(&[PadAction::Down]));
    assert!(
        games.painted.contains(&xa.t("library-hint-areas")),
        "{:?}",
        games.painted
    );
    assert_translated("library pad hints", &games.strings(), &library_data());
    // Left moves to the Systems sidebar, whose hints differ.
    let systems = scene.settle(
        [true, false]
            .into_iter()
            .map(|pressed| UiEvent::PadKey {
                key: Key::ArrowLeft,
                pressed,
                modifiers: egui::Modifiers::NONE,
            })
            .collect(),
    );
    assert!(
        systems.painted.contains(&xa.t("library-hint-to-games")),
        "{:?}",
        systems.painted
    );
    assert_translated(
        "Systems sidebar pad hints",
        &systems.strings(),
        &library_data(),
    );
}

#[test]
fn game_sidebar_tabs_and_viewer_are_translated_in_pseudo_locale() {
    let xa = pseudo();
    let mut scene = LibraryScene::new([1440, 800]);
    let details = scene.open_details();
    assert_translated("game sidebar Details", &details.strings(), &library_data());

    // Technical: codes, hashes and the board.
    let technical = scene.settle(vec![
        details.click_named(&xa.t("library-details-technical")),
    ]);
    technical.node(Role::Button, &xa.t("library-copy-hashes"));
    assert_translated(
        "game sidebar Technical",
        &technical.strings(),
        &library_data(),
    );

    let tabs = [
        "library-tab-soundtrack",
        "library-tab-saves",
        "library-tab-cheats",
        "library-rom-hacks-title",
        "library-tab-details",
    ];
    let mut frame = technical;
    for id in tabs {
        frame = scene.settle(vec![frame.click(Role::Tab, &xa.t(id))]);
        assert_translated(
            &format!("game sidebar {id}"),
            &frame.strings(),
            &library_data(),
        );
    }

    // The picture viewer.
    let viewer = scene.settle(vec![
        frame.click(Role::Button, &xa.t("library-picture-back")),
    ]);
    viewer.node(Role::Button, &xa.t("library-viewer-close"));
    assert_translated("picture viewer", &viewer.strings(), &library_data());
}

/// German-length labels keep the five tabs inside the game sidebar at its
/// default 360 pt, clear of each other.
#[test]
fn game_sidebar_tab_strip_fits_360_pt_in_pseudo_locale() {
    game_sidebar_tab_strip_fits_360_pt(&pseudo());
}

fn game_sidebar_tab_strip_fits_360_pt(xa: &LocaleSnapshot) {
    let mut scene = LibraryScene::in_locale(xa.clone(), [1440, 800]);
    let details = scene.open_details();
    let tabs: Vec<_> = [
        "library-tab-details",
        "library-tab-soundtrack",
        "library-tab-saves",
        "library-tab-cheats",
        "library-rom-hacks-title",
    ]
    .map(|id| (Role::Tab, xa.t(id)))
    .to_vec();
    let sidebar = egui::Rect::from_min_max(egui::pos2(1440. - 360., 0.), egui::pos2(1440., 800.));
    assert_laid_out("game sidebar tabs", &laid_out(&details, &tabs), sidebar);
}

/// German-length labels keep the toolbar's filter and view controls inside
/// a 900 pt window, clear of each other.
#[test]
fn library_toolbar_fits_a_900_pt_window_in_pseudo_locale() {
    let frame = library_toolbar_fits_a_900_pt_window(&pseudo());
    assert_translated("library at 900 pt", &frame.strings(), &library_data());
}

fn library_toolbar_fits_a_900_pt_window(xa: &LocaleSnapshot) -> Frame {
    let mut scene = LibraryScene::in_locale(xa.clone(), [900, 600]);
    scene.list.view.mode = ViewMode::Table;
    let frame = scene.settle(Vec::new());
    let toolbar = [
        (Role::Label, xa.t("library-filter")),
        (Role::RadioButton, xa.t("library-view-table")),
        (Role::RadioButton, xa.t("library-view-grid")),
        (Role::RadioButton, xa.t("library-view-list")),
        (Role::Button, xa.t("library-filters")),
    ];
    assert_laid_out(
        "library toolbar at 900 pt",
        &laid_out(&frame, &toolbar),
        window([900, 600]),
    );
    frame
}

// ---------------------------------------------------------------------
// Settings.
// ---------------------------------------------------------------------

/// Every global page, a Mega Drive page with BIOS and controls, a player
/// card and a hotkey.
struct SettingsFixture {
    options: NoOptions,
    global: BTreeMap<String, String>,
    per_game: BTreeMap<String, BTreeMap<String, String>>,
    folders: Vec<(DataFolder, PathBuf)>,
    library: LibraryFolders,
    bios: BiosPage,
    controls: ControlsPage,
    hotkeys: Vec<HotkeyRow>,
    video: VideoPage,
    audio: AudioOutputPage,
    achievements: AchievementsSettingsPage,
}

impl SettingsFixture {
    #[allow(clippy::too_many_lines)] // One fixture for every page, in page order.
    fn new() -> Self {
        let row = |action: &str, keyboard: &str, controller: &str| BindingRow {
            action: action.into(),
            keyboard: Some(keyboard.into()),
            controller: Some(controller.into()),
            ..BindingRow::default()
        };
        Self {
            options: NoOptions,
            global: BTreeMap::new(),
            per_game: BTreeMap::new(),
            folders: vec![
                (DataFolder::Root, "/home/player/TopEmu".into()),
                (DataFolder::Saves, "/home/player/TopEmu/Saves".into()),
            ],
            library: LibraryFolders {
                folders: vec![Folder {
                    path: "/home/player/Games".into(),
                    status: "12 games".into(),
                    problem: false,
                }],
                ..LibraryFolders::default()
            },
            bios: BiosPage {
                images: vec![],
                scan: None,
                folder: "/home/player/TopEmu/BIOS".into(),
                folder_overridden: false,
                note: None,
                rows: vec![BiosRow {
                    key: "tmss",
                    label: "Mega Drive TMSS boot ROM",
                    status: "tmss.bin".into(),
                    detail: "tmss.bin".into(),
                    overridden: false,
                    warning: false,
                    alternative_boot: None,
                    candidates: Vec::new(),
                }],
            },
            controls: ControlsPage {
                ports: vec![PortBindings {
                    title: "Port 1".into(),
                    device: Some("md_pad_1".into()),
                    rows: vec![
                        row("Up", "Up", "Controller 1 D-pad up"),
                        row("Start", "Return", "Controller 1 Start"),
                    ],
                }],
                players: vec![PlayerCard {
                    port: 0,
                    slot: Some(0),
                    pad: Some(AssignedPad {
                        id: PadDeviceId(3),
                        slot: 0,
                        name: "Arcade Stick".into(),
                        connected: true,
                        glyphs: PadGlyphSet::Xbox,
                    }),
                    active: false,
                }],
                ..ControlsPage::default()
            },
            hotkeys: vec![
                HotkeyRow {
                    action: "Pause / Resume".into(),
                    key: Some("Space".into()),
                    warning: None,
                },
                HotkeyRow {
                    action: "Fast-forward".into(),
                    key: None,
                    warning: None,
                },
            ],
            video: VideoPage {
                renderer: "SDL (opengl)".into(),
                vsync: true,
                vsync_note: None,
                shader_file: Some(top_ui::settings::ShaderFilePage::default()),
                hdr: top_gfx::hdr::HdrSettings {
                    mode: top_gfx::hdr::AutoHdrMode::Balanced,
                    ..top_gfx::hdr::HdrSettings::default()
                },
                hdr_note: None,
                game_hdr: None,
            },
            audio: AudioOutputPage {
                drivers: vec!["pulseaudio".into()],
                driver: String::new(),
                active_driver: "pulseaudio".into(),
                devices: vec!["Speakers".into(), "Headphones".into()],
                device: String::new(),
                latency_choices: vec![0, 10, 20, 40],
                latency_ms: 0,
                buffer_frames: Some(1024),
            },
            achievements: AchievementsSettingsPage {
                auth_status: AchievementsAuthStatus::SignedIn,
                username: "player7".into(),
                hardcore_score: 120,
                enabled: true,
                ..AchievementsSettingsPage::default()
            },
        }
    }

    /// The fixture's own strings: paths, host messages and names.
    fn data(&self) -> Vec<String> {
        let mut data: Vec<String> = self
            .folders
            .iter()
            .map(|(_, path)| path.display().to_string())
            .collect();
        // egui supplies this splitter label for all resizable panels.
        data.push("Resize panel".into());
        for folder in &self.library.folders {
            data.extend([folder.path.clone(), folder.status.clone()]);
        }
        data.push(self.bios.folder.clone());
        for row in &self.bios.rows {
            data.extend([row.status.clone(), row.detail.clone()]);
        }
        for port in &self.controls.ports {
            data.push(port.title.clone());
            data.extend(port.device.clone());
            for row in &port.rows {
                data.push(row.action.clone());
                data.extend(row.keyboard.clone());
                data.extend(row.controller.clone());
            }
        }
        data.extend(
            self.controls
                .players
                .iter()
                .filter_map(|player| player.pad.as_ref().map(|pad| pad.name.clone())),
        );
        data.extend(
            self.controls
                .conflict
                .iter()
                .map(|conflict| conflict.message.clone()),
        );
        for hotkey in &self.hotkeys {
            data.push(hotkey.action.clone());
            data.extend(hotkey.key.clone());
        }
        data.push(self.video.renderer.clone());
        data.extend(self.audio.drivers.iter().cloned());
        data.extend(self.audio.devices.iter().cloned());
        data.push(self.achievements.username.clone());
        data.push(MASTER_VOLUME.to_owned());
        data
    }

    fn model(&self) -> SettingsModel<'_> {
        SettingsModel {
            options: &self.options,
            running_options: None,
            systems: &[System::MegaDrive],
            game_system: None,
            video: Some(&self.video),
            audio_output: Some(&self.audio),
            guest_diagnostics: None,
            show_enhanced_psg: false,
            shared_console_note: None,
            shared_controls_note: None,
            system_note: None,
            global: &self.global,
            per_game: &self.per_game,
            running_game: None,
            integrity_mode: false,
            folders: Some(self.folders.as_slice()),
            library: Some(&self.library),
            bios: Some(&self.bios),
            controls: Some(&self.controls),
            hotkeys: Some(self.hotkeys.as_slice()),
            cartridge: None,
            playback: Some(PlaybackPage {
                rewind_enabled: true,
                rewind_seconds: 10,
                maximum_seconds: 60,
                rewind_mib: 512,
                memory_choices: &[128, 256, 512, 1024, 2048, 4096],
                rewind_line: top_ui::settings::RewindLine::Full { used_mib: 140 },
                fast_forward_speed: Some(4),
                rewind_controller: None,
            }),
            solar_light: None,
            master_volume: Some(MasterVolumePage {
                percent: 100,
                muted: false,
                readout: MASTER_VOLUME.into(),
            }),
            audio_latency: None,
            save_diagnostic_logs: Some(false),
            console_window: Some(false),
            enhanced_psg_running: None,
            ngcd_card_prep: None,
            achievements: Some(&self.achievements),
            libretro: None,
            audience: top_ui::shell::Audience::Player,
        }
    }
}

/// The master volume readout the host formats.
const MASTER_VOLUME: &str = "100% (0 dB)";

#[derive(Clone, Copy)]
enum Opener {
    Global,
    Controls,
    Bios,
}

struct SettingsScene {
    script: Script,
    window: SettingsWindow,
    opener: Option<Opener>,
}

impl SettingsScene {
    fn new(opener: Opener) -> Self {
        Self::in_locale(pseudo(), opener)
    }

    fn in_locale(locale: LocaleSnapshot, opener: Opener) -> Self {
        Self {
            script: Script::in_locale(locale, [1280, 800]),
            window: SettingsWindow::default(),
            opener: Some(opener),
        }
    }

    fn pass(&mut self, fixture: &SettingsFixture, events: Vec<UiEvent>) -> Frame {
        let model = fixture.model();
        let (window, opener) = (&mut self.window, &mut self.opener);
        self.script.frame(events, |ui| {
            let button = ui.button("⚙");
            match opener.take() {
                Some(Opener::Global) => window.open_global(&button),
                Some(Opener::Controls) => window.open_controls_for(&button, System::MegaDrive),
                Some(Opener::Bios) => window.open_bios_for(&button, System::MegaDrive),
                None => {}
            }
            let _ = window.show(ui, &model);
        })
    }

    fn settle(&mut self, fixture: &SettingsFixture, events: Vec<UiEvent>) -> Frame {
        self.pass(fixture, events);
        self.pass(fixture, Vec::new())
    }
}

/// The global pages, in page-list order.
const GLOBAL_PAGES: [&str; 6] = [
    "settings-page-library",
    "settings-page-folders",
    "settings-page-hotkeys",
    "settings-page-audio",
    "settings-page-video",
    "settings-page-achievements",
];

#[test]
fn settings_pages_and_categories_are_translated_in_pseudo_locale() {
    let xa = pseudo();
    let fixture = SettingsFixture::new();
    let data = fixture.data();
    let mut scene = SettingsScene::new(Opener::Global);
    scene.pass(&fixture, Vec::new());
    let mut frame = scene.settle(&fixture, Vec::new());
    frame.node(Role::Pane, &xa.t("settings-title"));
    for id in GLOBAL_PAGES {
        let label = xa.t(id);
        // The window opens on the first page. A click would fold it.
        if frame.node(Role::DisclosureTriangle, &label).1.is_expanded() != Some(true) {
            let open = frame.click(Role::DisclosureTriangle, &label);
            frame = scene.settle(&fixture, vec![open]);
        }
        frame.node(Role::Region, &label);
        assert_translated(&format!("Settings {id}"), &frame.strings(), &data);
    }
    // The Mega Drive page and its tabs.
    let short = System::MegaDrive.info().short;
    frame = scene.settle(&fixture, vec![frame.click(Role::DisclosureTriangle, short)]);
    for tab in [SettingsTab::General, SettingsTab::Controls] {
        let label = xa.t(&format!("option-category-{}", tab.category()));
        // A console opens on its first category. A click would fold it.
        if frame.node(Role::DisclosureTriangle, &label).1.is_expanded() != Some(true) {
            let open = frame.click(Role::DisclosureTriangle, &label);
            frame = scene.settle(&fixture, vec![open]);
        }
        assert_translated(
            &format!("Settings Mega Drive {}", tab.label()),
            &frame.strings(),
            &data,
        );
    }
}

#[test]
fn settings_controls_bios_guided_setup_and_conflict_are_translated_in_pseudo_locale() {
    let xa = pseudo();
    let mut fixture = SettingsFixture::new();
    let mut scene = SettingsScene::new(Opener::Controls);
    scene.pass(&fixture, Vec::new());
    let controls = scene.settle(&fixture, Vec::new());
    let guided_label = top_i18n::with_locale(&xa, || {
        let player_one = top_i18n::t!("controls-player-title", number = 1);
        top_i18n::t!("controls-guided-start-for", player = player_one.as_str())
    });
    controls.node(Role::Button, &guided_label);
    assert_translated(
        "Settings Controls with a player card",
        &controls.strings(),
        &fixture.data(),
    );

    // A guided setup waits for the first row's control.
    let rows = fixture.controls.ports[0].rows.clone();
    scene.window.start_guided_setup(0, &rows);
    let guided = scene.settle(&fixture, Vec::new());
    guided.node(Role::Button, &xa.t("controls-guided-cancel"));
    assert_translated("Settings guided setup", &guided.strings(), &fixture.data());
    #[allow(
        unused_must_use,
        reason = "closure mutates window state and returns ()"
    )]
    top_i18n::with_locale(&xa, || scene.window.cancel_capture(String::new()));

    // A capture took a control away from another row.
    fixture.controls.conflict = Some(Conflict {
        message: "S now presses Up on port 1. It no longer presses Start on port 1.".into(),
        can_swap: true,
    });
    let conflict = scene.settle(&fixture, Vec::new());
    conflict.node(Role::Button, &xa.t("controls-conflict-keep-both"));
    assert_translated("Settings conflict", &conflict.strings(), &fixture.data());

    let mut scene = SettingsScene::new(Opener::Bios);
    scene.pass(&fixture, Vec::new());
    let bios = scene.settle(&fixture, Vec::new());
    assert_translated("Settings BIOS", &bios.strings(), &fixture.data());
}

/// A short, narrow dock keeps the focused header above the footer, even
/// when long translations wrap and the pages must scroll.
#[test]
fn settings_narrow_dock_keeps_the_focused_header_visible() {
    let fixture = SettingsFixture::new();
    let mut scene = SettingsScene::new(Opener::Global);
    scene.script.size = [512, 640];
    let frame = scene.settle(&fixture, Vec::new());
    let name = System::MegaDrive.info().short;
    let mut area = window(scene.script.size);
    area.min.x = area.width() * 0.45;
    area.max.y = bounds(frame.node(Role::Button, &pseudo().t("settings-done")).1).top();

    // A simultaneous Home must not scroll the clicked last page out of view.
    let mut both = key(Key::Home);
    both.push(frame.click(Role::DisclosureTriangle, name));
    for (events, expanded) in [(key(Key::End), false), (both, true)] {
        scene.pass(&fixture, events);
        // Let the scroll animation finish before measuring the header.
        for _ in 0..30 {
            scene.pass(&fixture, Vec::new());
        }
        let frame = scene.pass(&fixture, Vec::new());
        let (id, header) = frame.node(Role::DisclosureTriangle, name);
        assert_eq!(frame.tree.focus, id);
        assert_eq!(header.is_expanded(), Some(expanded));
        let laid = [(name.to_owned(), bounds(header))];
        assert_laid_out("Focused header in the narrow dock", &laid, area);
    }
}

/// The footer fits beside a game even with expanded translations. The
/// page list scrolls from the first to the last header without clipping it.
#[test]
fn settings_footer_and_page_list_fit_in_pseudo_locale() {
    settings_footer_and_page_list_fit(&pseudo());
}

fn settings_footer_and_page_list_fit(xa: &LocaleSnapshot) {
    let fixture = SettingsFixture::new();
    let mut scene = SettingsScene::in_locale(xa.clone(), Opener::Global);
    scene.pass(&fixture, Vec::new());
    let frame = scene.settle(&fixture, Vec::new());
    let mut dock = window([1280, 800]);
    dock.min.x = dock.max.x - 420.;
    let mut footer = vec![
        (Role::Button, xa.t("settings-done")),
        (Role::ComboBox, xa.t("settings-language-label")),
    ];
    let view = xa.t("settings-view-label");
    if frame.find(Role::ComboBox, &view).is_some() {
        footer.push((Role::ComboBox, view));
    }
    assert_laid_out("Settings footer", &laid_out(&frame, &footer), dock);
    for (direction, label) in [
        (Key::End, System::MegaDrive.info().short.to_owned()),
        (Key::Home, xa.t(GLOBAL_PAGES[0])),
    ] {
        scene.pass(&fixture, key(direction));
        // Let the scroll animation finish before measuring the header.
        for _ in 0..30 {
            scene.pass(&fixture, Vec::new());
        }
        let frame = scene.pass(&fixture, Vec::new());
        let (id, header) = frame.node(Role::DisclosureTriangle, &label);
        assert_eq!(frame.tree.focus, id);
        assert_laid_out("Focused settings header", &[(label, bounds(header))], dock);
    }
}

// ---------------------------------------------------------------------
// Living room.
// ---------------------------------------------------------------------

struct RoomScene {
    script: Script,
    shell: Shell,
}

impl RoomScene {
    fn new() -> Self {
        Self::in_locale(pseudo())
    }

    fn in_locale(locale: LocaleSnapshot) -> Self {
        let mut shell = Shell::default();
        let game = |id, title: &str, system| Game {
            id: GameId(id),
            title: title.into(),
            details: CartridgeDetails::default(),
            sha1: None,
            system: None,
            catalogue_system: system,
            region: None,
            size_bytes: None,
            date_added: Some(1_734_000_000),
            favourite: false,
            last_played: None,
        };
        shell.library.set_games([
            game(1, HARBOR, System::MegaDrive),
            game(2, ORBIT, System::MasterSystem),
        ]);
        Self {
            script: Script::in_locale(locale, [1920, 1080]),
            shell,
        }
    }

    /// One pass with these presses: the accessibility tree, painted text
    /// and the text runs and targets the living room reports.
    fn pass(&mut self, actions: &[PadAction]) -> Vec<String> {
        let model = LivingRoomModel::default();
        let shell = &mut self.shell;
        let frame = self.script.frame(pad(actions), |ui| {
            let _ = shell.show_living_room(ui, &model);
        });
        let report = self.shell.living_room.report();
        let mut strings = frame.strings();
        strings.extend(report.texts.iter().map(|run| run.words.clone()));
        strings.extend(report.targets.iter().map(|target| target.label.clone()));
        strings
    }

    /// Presses each action in its own pass, then reads a quiet pass.
    fn press(&mut self, actions: &[PadAction]) -> Vec<String> {
        for action in actions {
            self.pass(&[*action]);
        }
        self.pass(&[])
    }

    fn screen(&self) -> Screen {
        self.shell.living_room.focus().screen()
    }
}

#[test]
fn living_room_home_game_page_and_menu_are_translated_in_pseudo_locale() {
    let data = library_data();
    let mut room = RoomScene::new();
    room.pass(&[]);
    let home = room.pass(&[]);
    assert_eq!(room.screen(), Screen::Home);
    assert_translated("living room Home", &home, &data);

    let page = room.press(&[PadAction::Confirm]);
    assert!(
        matches!(room.screen(), Screen::Game(_)),
        "{:?}",
        room.screen()
    );
    assert_translated("living room game page", &page, &data);

    room.press(&[PadAction::Back]);
    assert_eq!(room.screen(), Screen::Home);
    let menu = room.press(&[PadAction::Menu]);
    assert_eq!(room.screen(), Screen::Menu);
    assert_translated("living room Home menu", &menu, &data);
}

// ---------------------------------------------------------------------
// German layout bounds (UX-B5, #1043): the pseudo-locale bounds above with
// the real `de` catalogue, and the living room's Home at 1080p.
// ---------------------------------------------------------------------

#[test]
fn game_sidebar_tab_strip_fits_360_pt_in_german() {
    game_sidebar_tab_strip_fits_360_pt(&german());
}

#[test]
fn library_toolbar_fits_a_900_pt_window_in_german() {
    let _ = library_toolbar_fits_a_900_pt_window(&german());
}

#[test]
fn settings_footer_and_page_list_fit_in_german() {
    settings_footer_and_page_list_fit(&german());
}

/// German Home at 1080p: every text run and focus target the living room
/// draws stays inside its safe area, and its top bar is German.
#[test]
fn living_room_home_fits_1080p_in_german() {
    let de = german();
    let mut room = RoomScene::in_locale(de.clone());
    room.pass(&[]);
    let strings = room.pass(&[]);
    assert_eq!(room.screen(), Screen::Home);
    // The top bar names the screen in German, not English.
    let home = LocaleSnapshot::source().t("living-room-home");
    assert!(strings.contains(&de.t("living-room-home")), "{strings:?}");
    assert!(!strings.contains(&home), "{strings:?}");
    let report = room.shell.living_room.report();
    assert!(!report.texts.is_empty() && !report.targets.is_empty());
    let safe = report.safe.expand(0.5);
    assert!(
        window([1920, 1080]).expand(0.5).contains_rect(safe),
        "{safe:?}"
    );
    for run in &report.texts {
        assert!(
            safe.contains_rect(run.rect),
            "{:?} at {:?} leaves the safe area {safe:?}",
            run.words,
            run.rect
        );
    }
    for target in &report.targets {
        assert!(
            target.rect.width() >= 1. && target.rect.height() >= 1.,
            "{:?} has no room: {:?}",
            target.label,
            target.rect
        );
        assert!(
            safe.contains_rect(target.rect),
            "{:?} at {:?} leaves the safe area {safe:?}",
            target.label,
            target.rect
        );
    }
}

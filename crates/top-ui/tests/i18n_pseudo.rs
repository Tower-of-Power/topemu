// SPDX-License-Identifier: MPL-2.0
//! The `en-XA` pseudo-locale harness (ADR-0023 §9).
//!
//! * Per-surface gates fail when a migrated control shows text that did not
//!   come from a catalogue. The gates name the nodes B0 migrated (the
//!   Language picker, Done, and the first-run heading, help, button and list
//!   name), not whole surfaces: the View selector and the first-run
//!   audience question (UX-A1) share them and migrate in UX-B1.
//! * `whole_app_report` never fails: it prints the `AccessKit` names and
//!   painted strings that are still English literals, for UX-B1/B2 to promote
//!   into gates as they migrate.
//! * A live switch (`en-US` to `en-XA`) keeps windows open and widget ids
//!   unchanged.
use std::collections::BTreeMap;

use egui::{
    Role,
    accesskit::{Action, ActionRequest, Node, NodeId, TreeId, TreeUpdate},
};
use top_host_api::{OptionCategory, OptionDef, OptionSet};
use top_i18n::{LanguageSetting, LocaleId, LocaleSnapshot};
use top_ui::{
    UiBridge, UiEvent, UiInput,
    game_list::{GameList, GameListCommand},
    i18n::{is_pseudo_text, record_painted},
    settings::{SettingsEdit, SettingsModel, SettingsWindow},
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
        master_volume: None,
        save_diagnostic_logs: None,
        enhanced_psg_running: None,
        achievements: None,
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
            .find(|(_, node)| node.role() == role && self.name(node).as_deref() == Some(name))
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

    /// Every visible string: node names and values, and painted text.
    fn strings(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (_, node) in &self.tree.nodes {
            out.extend(node.label().map(str::to_owned));
            out.extend(node.value().map(str::to_owned));
        }
        out.extend(self.painted.iter().cloned());
        out.retain(|text| text.chars().any(char::is_alphabetic));
        out.sort();
        out.dedup();
        out
    }
}

#[derive(Default)]
struct Script {
    bridge: UiBridge,
    tick: u32,
}

impl Script {
    fn frame(
        &mut self,
        events: impl IntoIterator<Item = UiEvent>,
        draw: impl FnMut(&mut egui::Ui),
    ) -> Frame {
        self.tick += 1;
        let input = UiInput {
            size: [900, 600],
            scale: 1.,
            time: f64::from(self.tick) / 60.,
            focused: true,
        };
        let (out, painted) = record_painted(|| self.bridge.run(input, events, draw));
        Frame {
            tree: out.accessibility.expect("AccessKit is on"),
            painted,
        }
    }
}

fn pseudo() -> LocaleSnapshot {
    LocaleSnapshot::for_tag("en-XA")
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
        let opener = ui.button("Open");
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
    assert!(is_pseudo_text(value), "{value}");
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
    assert!(is_pseudo_text(picker.value().unwrap_or_default()));
}

#[test]
fn first_run_picker_reports_the_choice() {
    let mut script = Script::default();
    let mut list = GameList::default();
    let mut commands = Vec::new();
    let mut frame = script.frame([], |ui| commands.extend(list.show(ui)));
    // Open the picker, then choose the source locale explicitly.
    let open = frame.click(Role::ComboBox, "Language");
    script.frame([open], |ui| commands.extend(list.show(ui)));
    frame = script.frame([], |ui| commands.extend(list.show(ui)));
    let english = LocaleId::SOURCE.info().endonym;
    let (id, _) = frame
        .tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(english) && node.supports_action(Action::Click))
        .map(|(id, node)| (*id, node))
        .unwrap_or_else(|| panic!("no {english} choice"));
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
    drop(draw);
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
    let mut surface = SettingsSurface::new();
    script.frame([], |ui| surface.draw(ui));
    let frame = script.frame([], |ui| surface.draw(ui));
    let open = frame.click(Role::ComboBox, "Language");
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

// SPDX-License-Identifier: MPL-2.0
//! The cheats side panel shown while a game runs. The host owns the
//! cheat list (the games-index entries for the running ROM plus the
//! user's own codes) and rebuilds [`Panel::entries`] when it changes;
//! the panel reports toggles and new codes back as [`Action`]s. The
//! panel is a plain docked surface: it takes keyboard input only while
//! one of its text fields has focus, which is exactly when the shell
//! already withholds keys from the game.

use egui::{Layout, RichText, Ui};
use top_cheats::{Kind, Support, System, decode, validate};

use crate::design::{self, space, text};

pub(super) fn dock(ui: &mut Ui, draw: &mut dyn FnMut(&mut Ui)) {
    egui::Panel::right("cheats panel")
        .default_size(314.)
        .min_size(270.)
        .resizable(true)
        .show(ui, draw);
}

/// One listed cheat, as the host presents it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    /// The code format's display name, shown under the cheat's name.
    pub detail: String,
    pub enabled: bool,
    /// A code the user added. User entries can be removed; index
    /// entries cannot.
    pub user: bool,
    /// Why this entry cannot be enabled: it does not decode for
    /// this system, its address is out of range, or the session
    /// cannot apply its kind. Shown under the name; the toggle is
    /// disabled while it is set.
    pub error: Option<String>,
}

/// What the panel asks the host to do after a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Toggle the entry at this index in [`Panel::entries`].
    Toggle(usize, bool),
    /// Add a validated user code.
    Add {
        name: String,
        kind: Kind,
        code: String,
    },
    /// Remove the user entry at this index.
    Remove(usize),
}

const KINDS: [(Kind, &str); 3] = [
    (Kind::GameGenie, "Game Genie"),
    (Kind::Par, "Pro Action Replay"),
    (Kind::Ram, "RAM code"),
];

/// Panel state kept by the host between frames. `entries` and
/// `support` are refreshed by the host; the add-code fields belong
/// to the panel.
#[derive(Debug)]
pub struct Panel {
    pub entries: Vec<Entry>,
    /// What the running session can apply. `Support::NONE` on
    /// systems without a cheat engine (for example Neo Geo CD): the
    /// list is shown but nothing can be enabled or edited. A session
    /// without a cartridge reports `rom: false`.
    pub support: Support,
    pub system: System,
    pub persistence_error: Option<String>,
    name: String,
    code: String,
    kind: usize,
    error: Option<String>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            support: Support::FULL,
            system: System::MegaDrive,
            persistence_error: None,
            name: String::new(),
            code: String::new(),
            kind: 0,
            error: None,
        }
    }
}

impl Panel {
    pub fn show(&mut self, ui: &mut Ui) -> Vec<Action> {
        let mut actions = Vec::new();
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(space::SM);
            ui.label(text::heading("Cheats"));
            ui.add_space(space::XS);
            if self.support.is_none() {
                ui.label(text::help(
                    "Cheats are not available for this system yet.",
                ));
                ui.add_space(space::SM);
            } else if !self.support.rom {
                ui.label(text::help(
                    "ROM codes are not available for this session (no cartridge). RAM codes still apply.",
                ));
                ui.add_space(space::SM);
            }
            self.show_entries(ui, &mut actions);
            ui.separator();
            ui.add_space(space::XS);
            ui.label(text::title("Add code"));
            ui.add_enabled(
                !self.support.is_none(),
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text("Name, for example Infinite rings")
                    .desired_width(f32::INFINITY),
            );
            ui.add_enabled(
                !self.support.is_none(),
                egui::TextEdit::singleline(&mut self.code)
                    .hint_text("Code, for example SCRA-BJX0")
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
            egui::ComboBox::from_id_salt("cheat kind")
                .selected_text(KINDS[self.kind].1)
                .show_ui(ui, |ui| {
                    for (index, (_, label)) in KINDS.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, index, *label);
                    }
                });
            for error in [&self.error, &self.persistence_error].into_iter().flatten() {
                ui.label(
                    RichText::new(error)
                        .color(design::DARK.danger)
                        .size(text::SM),
                );
            }
            if ui
                .add_enabled(!self.support.is_none(), egui::Button::new("Add code"))
                .clicked()
            {
                match self.validate() {
                    Ok(action) => {
                        self.error = None;
                        self.name.clear();
                        self.code.clear();
                        actions.push(action);
                    }
                    Err(message) => self.error = Some(message),
                }
            }
            ui.add_space(space::SM);
            ui.label(text::help(
                "Enabled cheats apply from the next field. Your codes are saved with this game, by its ROM SHA-1.",
            ));
        });
        actions
    }

    fn show_entries(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        if self.entries.is_empty() {
            ui.label(text::help("No cheats are known for this game yet."));
            ui.label(text::help(
                "Codes from the game database appear here. You can also add your own below.",
            ));
        }
        for (index, entry) in self.entries.iter_mut().enumerate() {
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    let mut enabled = entry.enabled;
                    let toggle = ui.add_enabled(
                        !self.support.is_none() && entry.error.is_none(),
                        design::Toggle::new(&mut enabled, ""),
                    );
                    if toggle.changed() {
                        entry.enabled = enabled;
                        actions.push(Action::Toggle(index, enabled));
                    }
                    ui.vertical(|ui| {
                        ui.label(text::label(entry.name.clone()));
                        ui.label(text::help(entry.detail.clone()));
                        if let Some(error) = &entry.error {
                            ui.label(
                                RichText::new(error)
                                    .color(design::DARK.danger)
                                    .size(text::SM),
                            );
                        }
                    });
                    if entry.user {
                        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(!self.support.is_none(), egui::Button::new("Remove"))
                                .on_hover_text("Delete this code for this game")
                                .clicked()
                            {
                                actions.push(Action::Remove(index));
                            }
                        });
                    }
                });
            });
            ui.add_space(space::XS);
        }
    }

    fn validate(&self) -> Result<Action, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Give the code a name.".into());
        }
        let kind = KINDS[self.kind].0;
        let patch = decode(self.system, kind, &self.code).map_err(|error| error.to_string())?;
        validate(self.system, patch).map_err(|error| error.to_string())?;
        match kind {
            Kind::GameGenie if !self.support.rom => {
                return Err("ROM codes are not available for this session.".into());
            }
            Kind::Par | Kind::Ram if !self.support.ram => {
                return Err("RAM codes are not available for this session.".into());
            }
            _ => {}
        }
        Ok(Action::Add {
            name: name.to_owned(),
            kind,
            code: self.code.trim().to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_code_validation_reports_inline_errors() {
        let mut panel = Panel {
            code: "SCRA-BJX0".into(),
            ..Panel::default()
        };
        assert_eq!(panel.validate(), Err("Give the code a name.".into()));
        panel.name = "Example".into();
        assert_eq!(
            panel.validate(),
            Ok(Action::Add {
                name: "Example".into(),
                kind: Kind::GameGenie,
                code: "SCRA-BJX0".into(),
            })
        );
        panel.code = "SCRA-BJXI".into();
        assert!(panel.validate().unwrap_err().contains('I'));
    }
}

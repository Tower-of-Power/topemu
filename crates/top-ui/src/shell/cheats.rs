// SPDX-License-Identifier: MPL-2.0
//! The cheats side panel shown while a game runs. The host owns the
//! cheat list (the games-index entries for the running ROM plus the
//! user's own codes) and rebuilds [`Panel::entries`] when it changes;
//! the panel reports toggles and new codes back as [`Action`]s. The
//! panel is a plain docked surface: it takes keyboard input only while
//! one of its text fields has focus, which is exactly when the shell
//! already withholds keys from the game.

use egui::{Layout, RichText, Ui};
use top_cheats::{
    Kind, Support, System, decode,
    gba::{DeviceFormat, decode_list},
    validate,
};
use top_i18n::t;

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

/// The code formats of the consoles that had a Game Genie and a RAM cheat
/// device, each with its name's message id.
const KINDS: [(Kind, &str); 3] = [
    (Kind::GameGenie, "shell-cheats-kind-game-genie"),
    (Kind::Par, "shell-cheats-kind-par"),
    (Kind::Ram, "shell-cheats-kind-ram"),
];

/// A Game Boy Advance code is a list of lines; the first format detects
/// which device wrote it.
const GBA_KINDS: [(Kind, &str); 8] = [
    (Kind::Par, "shell-cheats-kind-gba-auto"),
    (
        Kind::Device(DeviceFormat::CodeBreaker),
        "shell-cheats-kind-code-breaker",
    ),
    (
        Kind::Device(DeviceFormat::ActionReplayV1),
        "shell-cheats-kind-action-replay-v1",
    ),
    (
        Kind::Device(DeviceFormat::ActionReplayV3),
        "shell-cheats-kind-action-replay-v3",
    ),
    (
        Kind::Device(DeviceFormat::RawV1),
        "shell-cheats-kind-action-replay-v1-raw",
    ),
    (
        Kind::Device(DeviceFormat::RawV3),
        "shell-cheats-kind-action-replay-v3-raw",
    ),
    (Kind::Ram, "shell-cheats-kind-ram"),
    (Kind::Rom, "shell-cheats-kind-rom"),
];

/// Consoles without a code device: raw RAM writes only.
const RAM_KINDS: [(Kind, &str); 1] = [(Kind::Ram, "shell-cheats-kind-ram")];

/// Consoles without a code device whose cartridge bytes can be patched
/// while the game runs.
const RAM_ROM_KINDS: [(Kind, &str); 2] = [
    (Kind::Ram, "shell-cheats-kind-ram"),
    (Kind::Rom, "shell-cheats-kind-rom"),
];

/// The formats the add form offers for `system`: those [`decode`] accepts
/// for it and its session can apply to a running game.
fn kinds(system: System) -> &'static [(Kind, &'static str)] {
    match system {
        System::GameBoyAdvance => &GBA_KINDS,
        System::MegaDrive | System::MasterSystem | System::GameBoy | System::Snes | System::Nes => {
            &KINDS
        }
        System::Lynx | System::Atari5200 | System::AtariXegs | System::Odyssey2 => &RAM_ROM_KINDS,
        // Atari 2600 and 7800 ROM codes change the image a session powers on
        // with, so a running game cannot take them.
        System::Atari2600
        | System::Atari7800
        | System::NeoGeo
        | System::NeoGeoPocket
        | System::PcEngine
        | System::Tdo
        | System::Psx
        | System::VirtualBoy
        | System::ChannelF
        | System::Intv => &RAM_KINDS,
    }
}

/// Whether `kind` patches cartridge reads.
const fn patches_rom(kind: Kind) -> bool {
    matches!(kind, Kind::GameGenie | Kind::Rom)
}

/// A well-formed code in the given format, shown in the empty code field.
/// Every example passes the add form for its system.
const fn example(system: System, kind: Kind) -> &'static str {
    match (system, kind) {
        (System::MasterSystem | System::GameBoy, Kind::GameGenie) => "00A-BCD",
        (System::Snes, Kind::GameGenie) => "DDB4-6F07",
        (System::Nes, Kind::GameGenie) => "SXIOPO",
        (_, Kind::GameGenie) => "SCRA-BJX0",
        (System::MasterSystem, Kind::Par) => "00C01005",
        (System::GameBoy, Kind::Par) => "010500C1",
        (System::Snes, Kind::Par) => "7E001005",
        (System::Nes, Kind::Par) => "00001005",
        (System::MasterSystem | System::GameBoy, _) => "C010:05",
        (System::Snes, _) => "7E0010:05",
        (System::NeoGeo, _) => "100010:05",
        (System::NeoGeoPocket, _) => "4010:05",
        (System::PcEngine, _) => "2010:05",
        (System::Atari7800, _) => "1810:05",
        (System::Atari2600, _) => "80:05",
        (System::Atari5200, Kind::Rom) => "0:4010:05",
        (System::Lynx, Kind::Rom) => "0:00:010:05",
        (System::MegaDrive, _) => "FF0010:05",
        (System::VirtualBoy, _) => "05000010:05",
        (System::Intv, _) => "0200:05",
        _ => "0010:05",
    }
}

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
            ui.label(text::heading(t!("shell-cheats-title")));
            ui.add_space(space::XS);
            if self.support.is_none() {
                ui.label(text::help(t!("shell-cheats-unsupported")));
                ui.add_space(space::SM);
            } else if !self.support.rom
                && kinds(self.system)
                    .iter()
                    .any(|&(kind, _)| patches_rom(kind))
            {
                ui.label(text::help(t!("shell-cheats-no-rom")));
                ui.add_space(space::SM);
            }
            self.show_entries(ui, &mut actions);
            ui.separator();
            ui.add_space(space::XS);
            ui.label(text::title(t!("shell-cheats-add-title")));
            ui.add_enabled(
                !self.support.is_none(),
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text(t!("shell-cheats-name-hint"))
                    .desired_width(f32::INFINITY),
            );
            let kinds = kinds(self.system);
            // The host may have swapped systems since the last frame.
            self.kind = self.kind.min(kinds.len() - 1);
            let editor = if self.system == System::GameBoyAdvance {
                egui::TextEdit::multiline(&mut self.code)
                    .desired_rows(4)
                    .hint_text(t!("shell-cheats-list-hint"))
            } else {
                egui::TextEdit::singleline(&mut self.code).hint_text(t!(
                    "shell-cheats-code-hint",
                    code = example(self.system, kinds[self.kind].0)
                ))
            };
            ui.add_enabled(
                !self.support.is_none(),
                editor
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
            egui::ComboBox::from_id_salt("cheat kind")
                .selected_text(t!(kinds[self.kind].1))
                .show_ui(ui, |ui| {
                    for (index, (_, label)) in kinds.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, index, t!(*label));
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
                .add_enabled(
                    !self.support.is_none(),
                    egui::Button::new(t!("shell-cheats-add")),
                )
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
            ui.label(text::help(t!("shell-cheats-footer")));
        });
        actions
    }

    fn show_entries(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        if self.entries.is_empty() {
            ui.label(text::help(t!("shell-cheats-empty")));
            ui.label(text::help(t!("shell-cheats-empty-help")));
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
                            // Always available: a code the session refuses
                            // must not outlive the player's wish to drop it.
                            if ui
                                .button(t!("shell-cheats-remove"))
                                .on_hover_text(t!("shell-cheats-remove-hint"))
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
            return Err(t!("shell-cheats-error-no-name"));
        }
        let kinds = kinds(self.system);
        let kind = kinds[self.kind.min(kinds.len() - 1)].0;
        if self.system == System::GameBoyAdvance {
            decode_list(kind, &self.code).map_err(|error| error.to_string())?;
        } else {
            let patch = decode(self.system, kind, &self.code).map_err(|error| error.to_string())?;
            validate(self.system, patch).map_err(|error| error.to_string())?;
        }
        match kind {
            _ if patches_rom(kind) && !self.support.rom => {
                return Err(t!("shell-cheats-error-no-rom"));
            }
            Kind::Par | Kind::Ram if !self.support.ram => {
                return Err(t!("shell-cheats-error-no-ram"));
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

    #[test]
    fn every_offered_format_accepts_its_example() {
        for system in [
            System::MegaDrive,
            System::MasterSystem,
            System::GameBoy,
            System::Snes,
            System::Nes,
            System::Lynx,
            System::Atari2600,
            System::Atari5200,
            System::Atari7800,
            System::AtariXegs,
            System::Odyssey2,
            System::NeoGeo,
            System::NeoGeoPocket,
            System::PcEngine,
            System::Tdo,
            System::Psx,
            System::VirtualBoy,
            System::ChannelF,
            System::Intv,
        ] {
            for (index, &(kind, _)) in kinds(system).iter().enumerate() {
                let code = example(system, kind);
                let panel = Panel {
                    system,
                    name: "Example".into(),
                    code: code.into(),
                    kind: index,
                    ..Panel::default()
                };
                assert_eq!(
                    panel.validate(),
                    Ok(Action::Add {
                        name: "Example".into(),
                        kind,
                        code: code.into(),
                    }),
                    "{system:?}"
                );
            }
        }
    }

    #[test]
    fn a_rom_code_needs_rom_support() {
        let panel = Panel {
            system: System::AtariXegs,
            support: Support {
                rom: false,
                ram: true,
            },
            name: "Example".into(),
            code: "0010:05".into(),
            kind: 1,
            ..Panel::default()
        };
        assert_eq!(panel.validate(), Err(t!("shell-cheats-error-no-rom")));
    }

    #[test]
    fn a_gba_list_is_added_whole_and_names_the_failing_line() {
        let mut panel = Panel {
            system: System::GameBoyAdvance,
            name: "Example".into(),
            code: "02000000:01\nnot a code".into(),
            kind: 6,
            ..Panel::default()
        };
        assert!(panel.validate().unwrap_err().starts_with("Line 2:"));
        panel.code = "02000000:01\n02000001:02\n".into();
        assert_eq!(
            panel.validate(),
            Ok(Action::Add {
                name: "Example".into(),
                kind: Kind::Ram,
                code: "02000000:01\n02000001:02".into(),
            })
        );
    }
}

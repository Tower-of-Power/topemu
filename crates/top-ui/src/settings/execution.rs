// SPDX-License-Identifier: MPL-2.0
//! Host-side launch preferences. A single supported profile needs no picker.

use super::{SettingsEdit, System, Ui, text};
use top_host_api::ExecutionProfile;
use top_i18n::t;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExecutionEdit {
    Choose {
        system: System,
        game: Option<String>,
        choice: Option<ExecutionProfile>,
        restart: bool,
    },
    Mute(System, bool),
}

#[allow(clippy::struct_excessive_bools)] // Independent preference, scope and session state.
pub struct ExecutionPage {
    /// A paired cartridge appears on the cartridge page but starts as 32X CD.
    pub page: System,
    pub system: System,
    pub game: Option<String>,
    pub choices: Vec<ExecutionProfile>,
    pub selected: ExecutionProfile,
    pub inherited: bool,
    pub locked: bool,
    pub running: bool,
    pub muted: bool,
}

impl ExecutionPage {
    fn choose(&self, choice: Option<ExecutionProfile>, restart: bool) -> SettingsEdit {
        SettingsEdit::Execution(ExecutionEdit::Choose {
            system: self.system,
            game: self.game.clone(),
            choice,
            restart,
        })
    }

    pub(super) fn show(&self, ui: &mut Ui, edits: &mut Vec<SettingsEdit>) {
        if self.choices.len() > 1 {
            ui.label(text::label(t!("execution-profile")));
            ui.add_enabled_ui(!self.locked, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for &profile in &self.choices {
                        let label = match profile {
                            ExecutionProfile::Exact => t!("execution-exact"),
                            ExecutionProfile::Play => t!("execution-play"),
                            ExecutionProfile::Fast => t!("execution-fast"),
                        };
                        if self.running && profile != self.selected {
                            ui.menu_button(label, |ui| {
                                ui.label(t!("execution-restart-help"));
                                if ui.button(t!("execution-restart")).clicked() {
                                    edits.push(self.choose(Some(profile), true));
                                    ui.close();
                                }
                                if ui.button(t!("execution-next")).clicked() {
                                    edits.push(self.choose(Some(profile), false));
                                    ui.close();
                                }
                            });
                        } else if ui
                            .selectable_label(!self.inherited && self.selected == profile, label)
                            .clicked()
                        {
                            edits.push(self.choose(Some(profile), false));
                        }
                    }
                    if self.game.is_some()
                        && ui
                            .selectable_label(self.inherited, t!("settings-use-global"))
                            .clicked()
                    {
                        edits.push(self.choose(None, false));
                    }
                });
            });
            ui.label(text::help(if self.locked {
                t!("execution-locked")
            } else {
                t!("execution-help")
            }));
        }
        let mut muted = self.muted;
        if ui
            .checkbox(
                &mut muted,
                t!("execution-mute", system = self.system.info().short),
            )
            .changed()
        {
            edits.push(SettingsEdit::Execution(ExecutionEdit::Mute(
                self.system,
                muted,
            )));
        }
    }
}

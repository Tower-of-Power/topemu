// SPDX-License-Identifier: MPL-2.0
//! The strength of the motors of one device, on the Controls page (ADR-0065
//! §11).
use egui::{Slider, Ui};
use top_i18n::t;

use super::{BindingEdit, SettingsEdit, focus_ring};
use crate::{adjust::settled, design};

/// The motors of a device in a port, or of a unit that fits in that device.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Vibration {
    /// The section that shows it, an index into
    /// [`ControlsPage::ports`](super::ControlsPage::ports).
    pub port: usize,
    /// The name of a unit in the device. `None` is the device itself.
    pub unit: Option<String>,
    /// In percent.
    pub strength: u8,
    /// In a game's settings: the strength for every game, when this game has
    /// its own.
    pub overrides: Option<u8>,
    /// A controller plays the device, so the strength can be felt.
    pub testable: bool,
}

/// What the player did with one row of
/// [`ControlsPage::vibration`](super::ControlsPage::vibration).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VibrationEdit {
    Strength(u8),
    /// Drop the strength of the game that the window is open for.
    UseGlobal,
    /// Let the player's controller vibrate for a moment.
    Test,
}

/// The slider that the pointer holds, by its row.
pub(super) type Held = Option<(usize, u8)>;

/// The rows of one section. `title` is the section's.
pub(super) fn show(
    ui: &mut Ui,
    (port, title): (usize, &str),
    rows: &[Vibration],
    game: bool,
    held: &mut Held,
    edits: &mut Vec<SettingsEdit>,
) {
    let rows = rows.iter().enumerate().filter(|(_, row)| row.port == port);
    for (index, row) in rows {
        let name = row.unit.as_ref().map_or_else(
            || t!("controls-vibration"),
            |unit| t!("controls-vibration-unit", unit = unit.as_str()),
        );
        let label = t!(
            "controls-row-name",
            action = name.as_str(),
            port = title.to_lowercase()
        );
        let mut push = |edit| {
            edits.push(SettingsEdit::Binding(BindingEdit::Vibration(index, edit)));
        };
        ui.push_id(("vibration", index), |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut mine = held.filter(|&(at, _)| at == index).map(|(_, value)| value);
                let had = mine.is_some();
                let mut value = mine.unwrap_or(row.strength);
                let slider = Slider::new(&mut value, 0..=100).suffix(" %").text(&name);
                let response = design::slider(ui, slider);
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_label(label.as_str());
                });
                if let Some(strength) = settled(&response, value, &mut mine) {
                    push(VibrationEdit::Strength(strength));
                }
                if had || mine.is_some() {
                    *held = mine.map(|value| (index, value));
                }
                let test = ui.add_enabled(
                    row.testable,
                    egui::Button::new(t!("controls-vibration-test")),
                );
                ui.ctx().accesskit_node_builder(test.id, |node| {
                    node.set_label(t!("controls-vibration-test-for", row = label.as_str()));
                });
                focus_ring(ui, &test);
                if test.clicked() {
                    push(VibrationEdit::Test);
                }
                match row.overrides {
                    None if game => {
                        ui.label(egui::RichText::new(t!("controls-source-global")).weak());
                    }
                    None => {}
                    Some(global) => {
                        let button = ui.button(t!("settings-use-global"));
                        ui.ctx().accesskit_node_builder(button.id, |node| {
                            node.set_label(t!("settings-use-global-for", option = label.as_str()));
                            node.set_description(t!(
                                "controls-global-value",
                                value = format!("{global} %")
                            ));
                        });
                        focus_ring(ui, &button);
                        if button.clicked() {
                            push(VibrationEdit::UseGlobal);
                        }
                    }
                }
            });
        });
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 guest-fault page: the switch for the detectors and what they found.
//! The same findings reach the player as a guest notice with a prompt to copy.
use egui::Ui;
use top_host_api::{A2600FaultsView, WorkspaceCommand as Action, guest};

/// The switch, the findings and the state of the RAM rule.
pub(super) fn show(ui: &mut Ui, on: bool, view: Option<&A2600FaultsView>) -> Option<Action> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(if on {
                "Stop detectors"
            } else {
                "Start detectors"
            })
            .clicked()
        {
            action = Some(Action::A2600Faults(!on));
        }
        if on && ui.button("Report again").clicked() {
            action = Some(Action::ClearA2600Faults);
        }
        if on {
            ui.weak("Each rule reports once. Stopping forgets the findings.");
        } else {
            ui.weak("Run or step after starting the detectors to find hardware faults.");
        }
    });
    let Some(view) = view else {
        return action;
    };
    if !view.ram_armed {
        ui.weak("RAM read-before-write waits for the next power cycle.");
    }
    if view.found.is_empty() {
        ui.label("Nothing found yet.");
    }
    for found in &view.found {
        let notice = guest::notice(found);
        ui.separator();
        ui.strong(notice.title);
        ui.label(&notice.body);
    }
    action
}

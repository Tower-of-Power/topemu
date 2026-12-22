// SPDX-License-Identifier: MPL-2.0
//! Passive guest fault controls and retained findings.

use egui::Ui;
use top_host_api::{GuestFaultsView, WorkspaceCommand as Action, guest};

pub(super) fn show(
    ui: &mut Ui,
    on: bool,
    view: Option<&GuestFaultsView>,
    toggle: Action,
    clear: Action,
) -> Option<Action> {
    let track_ram = !matches!(toggle, Action::PcfxFaults(_));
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
            action = Some(toggle);
        }
        if on && ui.button("Report again").clicked() {
            action = Some(clear);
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
    if track_ram && !view.ram_armed {
        ui.weak("Start the detectors before the first instruction to track RAM initialisation.");
    }
    if view.found.is_empty() {
        ui.label("Nothing found yet.");
    }
    for found in &view.found {
        let notice = guest::notice(found);
        ui.separator();
        ui.strong(notice.title);
        ui.label(notice.body);
        if ui.button("Copy prompt").clicked() {
            ui.ctx().copy_text(guest::prompt(
                found,
                &guest::PromptContext {
                    rom_sha1: None,
                    symbol: &|_, _| None,
                },
            ));
        }
    }
    action
}

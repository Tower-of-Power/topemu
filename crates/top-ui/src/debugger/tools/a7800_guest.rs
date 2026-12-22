// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 guest observations. The desktop subscribes while this panel is selected.

use egui::Ui;
use top_host_api::{GuestFaultsView, WorkspaceCommand as Action, guest};
use top_i18n::t;

pub(super) fn show(ui: &mut Ui, view: &GuestFaultsView) -> Option<Action> {
    let report_again = ui.button(t!("debug-a7800-guest-again")).clicked();
    if !view.ram_armed {
        ui.weak(t!("debug-a7800-guest-ram"));
    }
    if view.found.is_empty() {
        ui.label(t!("debug-a7800-guest-empty"));
    }
    for found in &view.found {
        let notice = guest::notice(found);
        ui.separator();
        ui.strong(notice.title);
        ui.label(notice.body);
        if ui.button(t!("debug-a7800-guest-copy")).clicked() {
            ui.ctx().copy_text(guest::prompt(
                found,
                &guest::PromptContext {
                    rom_sha1: None,
                    symbol: &|_, _| None,
                },
            ));
        }
    }
    report_again.then_some(Action::ClearA7800GuestFaults)
}

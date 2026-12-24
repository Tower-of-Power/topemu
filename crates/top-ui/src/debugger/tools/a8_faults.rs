// SPDX-License-Identifier: MPL-2.0
//! Controls and findings for the XEGS Guest faults panel.

use egui::Ui;
use top_host_api::{
    A8Command, A8FaultKind as Kind, A8FaultsView, A8Finding, FamilyCommand,
    WorkspaceCommand as Action,
};
use top_i18n::t;

use super::guest_faults::notice_row;

pub(super) fn show(ui: &mut Ui, on: bool, view: Option<&A8FaultsView>) -> Option<Action> {
    let mut command = None;
    ui.horizontal_wrapped(|ui| {
        let toggle = if on {
            t!("debug-a8-fault-stop")
        } else {
            t!("debug-a8-fault-start")
        };
        if ui.button(toggle).clicked() {
            command = Some(A8Command::Faults(!on));
        }
        if on && ui.button(t!("debug-a8-fault-clear")).clicked() {
            command = Some(A8Command::ClearFaults);
        }
        ui.weak(if on {
            t!("debug-a8-fault-coverage")
        } else {
            t!("debug-a8-fault-hint")
        });
    });
    if let Some(view) = view {
        if view.found.is_empty() {
            ui.label(t!("debug-guest-fault-empty"));
        }
        for found in &view.found {
            let (title, body) = notice(found);
            notice_row(ui, &title, &body, &t!("shell-guest-copy-prompt"), || {
                format!(
                    "{title}\n{body}\n{}\n{}",
                    found.kind.id(),
                    t!("debug-a8-fault-prompt"),
                )
            });
        }
    }
    command.map(|command| Action::Family(FamilyCommand::A8(command)))
}

fn notice(found: &A8Finding) -> (String, String) {
    let address = format!("${:04X}", found.address);
    let value = format!("${:02X}", found.value);
    let (title, mut body) = match found.kind {
        Kind::FirmwareRomWrite => (
            t!("debug-a8-fault-rom"),
            t!("debug-a8-fault-rom-text", value = value, address = address),
        ),
        Kind::EmptyCartridgeWrite => (
            t!("debug-a8-fault-empty-cart"),
            t!(
                "debug-a8-fault-empty-cart-text",
                value = value,
                address = address
            ),
        ),
        Kind::Jam => (
            t!("debug-a8-fault-jam"),
            t!("debug-a8-fault-jam-text", value = value, address = address),
        ),
    };
    body.push('\n');
    if let Some(pc) = found.pc {
        body.push_str(&t!("debug-a8-fault-pc", pc = format!("${pc:04X}")));
        body.push_str(" · ");
    }
    body.push_str(&t!("debug-a8-fault-count", count = found.count.to_string()));
    (title, body)
}

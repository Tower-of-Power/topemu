// SPDX-License-Identifier: MPL-2.0
//! The Atari XEGS guest-fault page: the switch for the detectors and what they
//! found.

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
            ui.label(t!("debug-a8-fault-empty"));
        }
        for found in &view.found {
            let (title, body) = notice(found);
            notice_row(ui, &title, &body, &t!("debug-a8-fault-copy"), || {
                format!(
                    "{title}\n{body}\n{}\n{}\n{}",
                    found.kind.id(),
                    found.kind.evidence(),
                    t!("debug-a8-fault-prompt"),
                )
            });
        }
    }
    command.map(|command| Action::Family(FamilyCommand::A8(command)))
}

/// The title of a finding, and what happened and where.
fn notice(found: &A8Finding) -> (String, String) {
    let address = format!("${:04X}", found.address);
    let value = format!("${:02X}", found.value);
    let (title, mut body) = match found.kind {
        Kind::OsRomWrite => (
            t!("debug-a8-fault-rom"),
            t!("debug-a8-fault-rom-text", value = value, address = address),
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

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::Time;

    #[test]
    fn a_finding_shows_its_address_value_and_instruction() {
        for (kind, address, value) in [(Kind::OsRomWrite, 0xc123, 0x5a), (Kind::Jam, 0xa000, 2)] {
            let (title, body) = notice(&A8Finding {
                kind,
                first: Time::md(1),
                last: Time::md(2),
                count: 7,
                pc: Some(0x812f),
                address,
                value,
            });
            assert!(!title.starts_with("debug-a8"), "{title}");
            for part in [
                format!("${address:04X}"),
                format!("${value:02X}"),
                "$812F".to_owned(),
                "7".to_owned(),
            ] {
                assert!(body.contains(&part), "{part}: {body}");
            }
        }
    }
}

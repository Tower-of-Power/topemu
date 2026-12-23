// SPDX-License-Identifier: MPL-2.0
//! The Master System and Game Gear guest-fault page: the switch for the detectors and
//! what they found.

use egui::Ui;
use top_host_api::{
    FamilyCommand, SmsCommand, SmsFaultKind as Kind, SmsFaultsView, SmsFinding,
    WorkspaceCommand as Action,
};
use top_i18n::t;

use super::guest_faults::notice_row;

pub(super) fn show(ui: &mut Ui, on: bool, view: Option<&SmsFaultsView>) -> Option<Action> {
    let mut command = None;
    ui.horizontal_wrapped(|ui| {
        let toggle = if on {
            t!("debug-sms-fault-stop")
        } else {
            t!("debug-sms-fault-start")
        };
        if ui.button(toggle).clicked() {
            command = Some(SmsCommand::Faults(!on));
        }
        if on && ui.button(t!("debug-sms-fault-clear")).clicked() {
            command = Some(SmsCommand::ClearFaults);
        }
        ui.weak(if on {
            t!("debug-sms-fault-coverage")
        } else {
            t!("debug-sms-fault-hint")
        });
    });
    if let Some(view) = view {
        if view.found.is_empty() {
            ui.label(t!("debug-sms-fault-empty"));
        }
        for found in &view.found {
            let (title, body) = notice(found);
            notice_row(ui, &title, &body, &t!("debug-sms-fault-copy"), || {
                format!(
                    "{title}\n{body}\n{}\n{}\n{}",
                    found.kind.id(),
                    found.kind.evidence(),
                    t!("debug-sms-fault-prompt"),
                )
            });
        }
    }
    command.map(|command| Action::Family(FamilyCommand::Sms(command)))
}

/// The title of a finding, and what was measured and where.
fn notice(found: &SmsFinding) -> (String, String) {
    let (title, mut body) = match found.kind {
        Kind::VdpSpacing => (
            t!("debug-sms-fault-spacing"),
            t!(
                "debug-sms-fault-spacing-text",
                line = found.line.to_string(),
                measured = found.measured.to_string(),
                bound = found.bound.to_string(),
                worst = found.worst.to_string(),
            ),
        ),
        Kind::PaletteInPicture => (
            t!("debug-sms-fault-palette"),
            t!(
                "debug-sms-fault-palette-text",
                line = found.line.to_string(),
                column = found.measured.to_string(),
            ),
        ),
        Kind::UnclaimedPortRead => (
            t!("debug-sms-fault-port"),
            t!(
                "debug-sms-fault-port-text",
                port = format!("${:02X}", found.measured),
            ),
        ),
    };
    body.push('\n');
    if let Some(pc) = found.pc {
        body.push_str(&t!("debug-sms-fault-pc", pc = format!("${pc:04X}")));
        body.push_str(" · ");
    }
    body.push_str(&t!(
        "debug-sms-fault-count",
        count = found.count.to_string()
    ));
    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::Time;

    #[test]
    fn a_finding_shows_its_measurement_line_and_instruction() {
        let (title, body) = notice(&SmsFinding {
            kind: Kind::VdpSpacing,
            first: Time::md(1),
            last: Time::md(2),
            count: 7,
            pc: Some(0x12f),
            line: 41,
            measured: 21,
            bound: 29,
            worst: 16,
        });
        assert!(!title.starts_with("debug-sms"), "{title}");
        for part in ["41", "21", "29", "16", "$012F", "7"] {
            assert!(body.contains(part), "{part}: {body}");
        }
        let (title, body) = notice(&SmsFinding {
            kind: Kind::PaletteInPicture,
            first: Time::md(1),
            last: Time::md(2),
            count: 3,
            pc: None,
            line: 58,
            measured: 134,
            bound: 0,
            worst: 0,
        });
        assert!(!title.starts_with("debug-sms"), "{title}");
        assert!(body.contains("58") && body.contains("134"), "{body}");
        let (title, body) = notice(&SmsFinding {
            kind: Kind::UnclaimedPortRead,
            first: Time::md(1),
            last: Time::md(2),
            count: 5,
            pc: Some(0x40),
            line: 0,
            measured: 0xde,
            bound: 0,
            worst: 0,
        });
        assert!(!title.starts_with("debug-sms"), "{title}");
        assert!(body.contains("$DE") && body.contains("$0040"), "{body}");
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo family guest-fault page: the switch for the detectors and what they
//! found. One page serves the cartridge boards and the Neo Geo CD.

use egui::Ui;
use top_host_api::{NeoFaultKind as Kind, NeoFaultsView, NeoFinding, WorkspaceCommand as Action};
use top_i18n::t;

use super::guest_faults::notice_row;

pub(super) fn show(ui: &mut Ui, on: bool, view: Option<&NeoFaultsView>) -> Option<Action> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        let toggle = if on {
            t!("debug-neo-fault-stop")
        } else {
            t!("debug-neo-fault-start")
        };
        if ui.button(toggle).clicked() {
            action = Some(Action::NeoFaults(!on));
        }
        if on && ui.button(t!("debug-neo-fault-clear")).clicked() {
            action = Some(Action::ClearNeoFaults);
        }
        ui.weak(if on {
            t!("debug-neo-fault-coverage")
        } else {
            t!("debug-neo-fault-hint")
        });
    });
    let Some(view) = view else {
        return action;
    };
    if view.gaps != 0 {
        ui.weak(t!("debug-neo-fault-gaps", count = view.gaps.to_string()));
    }
    if view.found.is_empty() {
        ui.label(t!("debug-neo-fault-empty"));
    }
    for found in &view.found {
        let (title, body) = notice(found);
        notice_row(ui, &title, &body, &t!("debug-neo-fault-copy"), || {
            format!(
                "Neo Geo\n{title}\n{body}\n{}\n{}\n{}",
                found.kind.id(),
                found.kind.evidence(),
                t!("debug-neo-fault-prompt"),
            )
        });
    }
    action
}

/// The title of a finding, and what was measured and where.
fn notice(found: &NeoFinding) -> (String, String) {
    let measured = found.measured.to_string();
    let bound = found.bound.to_string();
    let worst = found.worst.to_string();
    let percent = |ticks: u64| (ticks.saturating_mul(100) / found.bound.max(1)).to_string();
    let (title, mut body) = match found.kind {
        Kind::VramSpacing => (
            t!("debug-neo-fault-vram-spacing"),
            t!(
                "debug-neo-fault-vram-spacing-text",
                measured = measured,
                bound = bound,
                worst = worst,
            ),
        ),
        Kind::WatchdogNearExpiry => (
            t!("debug-neo-fault-watchdog"),
            t!(
                "debug-neo-fault-watchdog-text",
                percent = percent(found.measured),
                worst = percent(found.worst),
            ),
        ),
        Kind::SpriteOverflow => (
            t!("debug-neo-fault-sprites"),
            t!(
                "debug-neo-fault-sprites-text",
                worst = worst,
                line = found.line.unwrap_or_default().to_string(),
                bound = bound,
            ),
        ),
        Kind::CommandNmiDisabled => (
            t!("debug-neo-fault-command"),
            t!(
                "debug-neo-fault-command-text",
                value = format!("${:02X}", found.measured),
            ),
        ),
        Kind::LspcLowByteWrite => (
            t!("debug-neo-fault-low-byte"),
            t!(
                "debug-neo-fault-low-byte-text",
                address = format!("${:06X}", found.measured),
            ),
        ),
        Kind::PaletteInPicture => (
            t!("debug-neo-fault-palette"),
            t!(
                "debug-neo-fault-palette-text",
                address = format!("${:06X}", found.measured),
                line = found.line.unwrap_or_default().to_string(),
            ),
        ),
        Kind::OpenBusRead => (
            t!("debug-neo-fault-open"),
            t!(
                "debug-neo-fault-open-text",
                address = format!("${:06X}", found.measured),
            ),
        ),
    };
    body.push('\n');
    if let Some(pc) = found.pc {
        body.push_str(&t!("debug-neo-fault-pc", pc = format!("${pc:06X}")));
        body.push_str(" · ");
    }
    body.push_str(&t!(
        "debug-neo-fault-count",
        count = found.count.to_string()
    ));
    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::Time;

    fn finding(kind: Kind) -> NeoFinding {
        NeoFinding {
            kind,
            first: Time::ngcd(10),
            last: Time::ngcd(20),
            count: 7,
            source: None,
            pc: None,
            measured: 90,
            bound: 100,
            worst: 95,
            line: Some(41),
            rule: None,
        }
    }

    #[test]
    fn every_detector_has_its_own_text_and_shows_its_measurement() {
        let mut titles = std::collections::BTreeSet::new();
        for kind in Kind::ALL {
            let (title, body) = notice(&finding(kind));
            assert!(!title.starts_with("debug-neo"), "{title}");
            assert!(!body.contains("debug-neo"), "{body}");
            assert!(body.contains('7'), "{body}");
            assert!(titles.insert(title));
        }
        let (_, sprites) = notice(&finding(Kind::SpriteOverflow));
        assert!(sprites.contains("95") && sprites.contains("41"));
        let (_, spacing) = notice(&NeoFinding {
            pc: Some(0x1234),
            ..finding(Kind::VramSpacing)
        });
        assert!(spacing.contains("$001234"), "{spacing}");
    }
}

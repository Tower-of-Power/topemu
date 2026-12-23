// SPDX-License-Identifier: MPL-2.0
//! Passive guest fault controls and retained findings.
//!
//! [`show`] has a button that starts and stops the detectors. [`show_open`] has none: the
//! host starts them when the page opens and stops them when it closes.

use egui::Ui;
use top_host_api::{GuestFaultsView, WorkspaceCommand as Action, guest};
use top_i18n::t;

pub(super) fn notice_row(
    ui: &mut Ui,
    title: &str,
    text: &str,
    copy: &str,
    prompt: impl FnOnce() -> String,
) {
    ui.separator();
    ui.strong(title);
    ui.label(text);
    if ui.button(copy).clicked() {
        ui.ctx().copy_text(prompt());
    }
}

pub(super) fn show(
    ui: &mut Ui,
    on: bool,
    view: Option<&GuestFaultsView>,
    toggle: Action,
    clear: Action,
) -> Option<Action> {
    let jaguar = matches!(toggle, Action::JagFaults(_));
    let track_ram = !jaguar && !matches!(toggle, Action::PcfxFaults(_));
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        let toggle_label = match (jaguar, on) {
            (true, true) => t!("debug-jag-fault-stop"),
            (true, false) => t!("debug-jag-fault-start"),
            (false, true) => "Stop detectors".to_owned(),
            (false, false) => "Start detectors".to_owned(),
        };
        if ui.button(toggle_label).clicked() {
            action = Some(toggle);
        }
        let clear_label = if jaguar {
            t!("debug-jag-fault-again")
        } else {
            "Report again".to_owned()
        };
        if on && ui.button(clear_label).clicked() {
            action = Some(clear);
        }
        if jaguar {
            if on {
                ui.weak(t!("debug-jag-fault-coverage"));
            }
        } else if on {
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
        if jaguar {
            ui.label(t!("debug-jag-fault-empty"));
        } else {
            ui.label("Nothing found yet.");
        }
    }
    for found in &view.found {
        let prompt = || {
            guest::prompt(
                found,
                &guest::PromptContext {
                    rom_sha1: None,
                    symbol: &|_, _| None,
                },
            )
        };
        if jaguar {
            let rule = format!("debug-jag-fault-{}", found.kind.id());
            let mut location = t!(
                "debug-jag-fault-at",
                cpu = found.cpu.name(),
                address = format!("${:06X}", found.address),
            );
            if let guest::GuestDetail::Jag { pc: Some(pc) } = found.detail
                && pc != found.address
            {
                location.push(' ');
                location.push_str(&t!("debug-jag-fault-pc", pc = format!("${pc:06X}")));
            }
            notice_row(
                ui,
                &t!(&rule),
                &location,
                &t!("shell-guest-copy-prompt"),
                prompt,
            );
        } else {
            let notice = guest::notice(found);
            notice_row(ui, notice.title, &notice.body, "Copy prompt", prompt);
        }
    }
    action
}

/// The page of a family whose detectors run while it is open.
pub(super) fn show_open(
    ui: &mut Ui,
    view: Option<&GuestFaultsView>,
    memory_rule: bool,
    clear: &Action,
) -> Option<Action> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        if view.is_some() && ui.button(t!("debug-guest-fault-again")).clicked() {
            action = Some(clear.clone());
        }
        ui.weak(t!("debug-guest-fault-open"));
    });
    let Some(view) = view else {
        return action;
    };
    if memory_rule && !view.ram_armed {
        ui.weak(t!("debug-guest-fault-no-ram"));
    }
    if view.found.is_empty() {
        ui.label(t!("debug-guest-fault-empty"));
    }
    for found in &view.found {
        let notice = guest::notice(found);
        let copy = t!("shell-guest-copy-prompt");
        notice_row(ui, notice.title, &notice.body, &copy, || {
            guest::prompt(
                found,
                &guest::PromptContext {
                    rom_sha1: None,
                    symbol: &|_, _| None,
                },
            )
        });
    }
    action
}

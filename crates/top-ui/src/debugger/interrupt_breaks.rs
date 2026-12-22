// SPDX-License-Identifier: MPL-2.0
//! Interrupt entry controls in the shared CPU breakpoint pane.

use egui::Ui;
use top_host_api::{Probe, Rule, RuleId, RuleOptions, RuleSelector, SourceId};

use super::Command;

pub(super) fn show(
    ui: &mut Ui,
    probe: &dyn Probe,
    source: SourceId,
    rules: &[(RuleId, Rule)],
) -> Option<Command> {
    let events = probe.interrupt_breaks(source);
    if events.is_empty() {
        return None;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Break on entry");
        let mut command = None;
        for &(name, trigger) in events {
            let rule = Rule {
                source,
                selector: RuleSelector::Conditional {
                    trigger,
                    options: RuleOptions::default(),
                },
            };
            let existing = rules.iter().find(|(_, candidate)| *candidate == rule);
            if ui.selectable_label(existing.is_some(), name).clicked() {
                command =
                    Some(existing.map_or(Command::SetRule(rule), |(id, _)| Command::Clear(*id)));
            }
        }
        command
    })
    .inner
}

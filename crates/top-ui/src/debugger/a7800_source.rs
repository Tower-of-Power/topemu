// SPDX-License-Identifier: MPL-2.0
//! Source stepping for SALLY and the shared source pane.

use egui::{Button, Ui};
use top_host_api::{DebugCpu, SourceId, StepUnit};
use top_i18n::t;

use super::Command;

pub(super) fn is_sally(cpu: &DebugCpu) -> bool {
    cpu.name == "SALLY" && cpu.source == SourceId::from(top_host_api::A7800Device::Sally)
}

pub(super) fn step(ui: &mut Ui, stopped: bool, master: SourceId) -> Option<Command> {
    ui.add_enabled(stopped, Button::new(t!("shell-debugger-step-source")))
        .on_hover_text(t!("shell-debugger-step-source-help"))
        .clicked()
        .then_some(Command::Step(StepUnit::Source { master }))
}

pub(super) fn capture(probe: &dyn top_host_api::Probe) -> Vec<(u16, Option<usize>)> {
    probe
        .a7800()
        .and_then(top_session::a7800::debug::symbols::capture)
        .map_or_else(Vec::new, |capture| {
            capture
                .events()
                .iter()
                .rev()
                .take(32)
                .filter_map(|event| event.place())
                .collect()
        })
}

pub(super) fn show(
    pane: &mut super::source::Pane,
    ui: &mut Ui,
    probe: &dyn top_host_api::Probe,
    cpu: &DebugCpu,
    fetches: &[(u16, Option<usize>)],
) -> Option<Command> {
    let current = probe.location(cpu.source).ok();
    let source = probe.source_view(
        cpu.source,
        current.as_ref().map(|at| at.pc),
        pane.interleaved,
    );
    let command = source
        .as_ref()
        .and_then(|source| pane.show(ui, cpu, current.as_ref(), source, &probe.rules()));
    if fetches.is_empty() {
        ui.weak(t!("debug-a7800-fetch-empty"));
        return command;
    }
    egui::Grid::new("a7800 opcode fetches")
        .striped(true)
        .show(ui, |ui| {
            ui.strong(t!("debug-a7800-fetch-address"));
            ui.strong(t!("debug-a7800-fetch-offset"));
            ui.end_row();
            for &(pc, offset) in fetches {
                ui.monospace(format!("${pc:04X}"));
                ui.monospace(offset.map_or_else(|| "—".into(), |offset| format!("${offset:06X}")));
                ui.end_row();
            }
        });
    command
}

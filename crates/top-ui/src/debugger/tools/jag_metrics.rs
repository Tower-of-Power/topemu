// SPDX-License-Identifier: MPL-2.0
//! Jaguar capture panels.

use egui::{Grid, ProgressBar, ScrollArea, TextStyle, Ui};
use top_host_api::{DebugCpu, JagLoadView, ProfileLoss, ProfilerView, WorkspaceCommand as Action};
use top_i18n::t;

fn toggle(ui: &mut Ui, on: bool) -> bool {
    ui.button(if on {
        t!("shell-debugger-capture-stop")
    } else {
        t!("shell-debugger-capture-start")
    })
    .clicked()
}

pub(super) fn profile(ui: &mut Ui, cpu: &DebugCpu, view: Option<&ProfilerView>) -> Option<Action> {
    let action = ui
        .horizontal(|ui| {
            if toggle(ui, view.is_some()) {
                Some(Action::Profiler(view.is_none()))
            } else if view.is_some() && ui.button(t!("shell-debugger-capture-clear")).clicked() {
                Some(Action::ClearProfile)
            } else {
                None
            }
        })
        .inner;
    if let Some(data) = view.and_then(|view| view.cpu(cpu.source)) {
        ui.label(t!(
            "shell-debugger-jag-profile-totals",
            instructions = data.total.executions.to_string(),
            ticks = data.total.ticks.to_string()
        ));
        ui.weak(t!("shell-debugger-jag-profile-time"));
        if data.loss != ProfileLoss::default() {
            ui.label(t!(
                "shell-debugger-jag-profile-loss",
                omitted = data.loss.omitted_pcs.executions.to_string(),
                unpaired = data.loss.unpaired_boundaries.to_string(),
                abandoned = data.loss.abandoned_starts.to_string()
            ));
        }
        let height = ui.text_style_height(&TextStyle::Monospace);
        ui.monospace(t!("shell-debugger-jag-profile-columns"));
        ScrollArea::both()
            .id_salt(("jag_profile", cpu.source))
            .max_height(480.)
            .show_rows(ui, height, data.pcs.len(), |ui, range| {
                for row in &data.pcs[range] {
                    ui.monospace(format!(
                        "${:06X} {:>12} {:>12}",
                        row.address.pc, row.cost.executions, row.cost.ticks
                    ));
                }
            });
    }
    action
}

pub(super) fn load(ui: &mut Ui, on: bool, view: Option<&JagLoadView>) -> Option<Action> {
    let action = toggle(ui, on).then_some(Action::JagLoad(!on));
    if let Some(view) = view {
        let ticks = view.end.edge - view.start.edge;
        ui.label(t!(
            "shell-debugger-jag-load-field",
            ticks = ticks.to_string()
        ));
        occupancy(
            ui,
            ticks,
            [
                ("68000", view.m68k),
                ("GPU", view.gpu),
                ("DSP", view.dsp),
                ("Object Processor", view.object_processor),
                ("Blitter", view.blitter),
            ],
        );
    } else if on {
        ui.label(t!("shell-debugger-jag-load-waiting"));
    }
    action
}

pub(super) fn master_name(name: &str) -> String {
    match name {
        "Object Processor" => t!("shell-debugger-jag-object-processor"),
        "Blitter" => t!("shell-debugger-jag-blitter"),
        "Refresh" => t!("debug-jag-bus-refresh"),
        name => name.to_owned(),
    }
}

pub(super) fn occupancy<'a>(
    ui: &mut Ui,
    ticks: u64,
    rows: impl IntoIterator<Item = (&'a str, top_host_api::JagBusLoad)>,
) {
    Grid::new("jag_load").show(ui, |ui| {
        ui.label(t!("shell-debugger-jag-load-master"));
        ui.label(t!("shell-debugger-jag-load-busy"));
        ui.label(t!("shell-debugger-jag-load-grants"));
        ui.label(t!("shell-debugger-jag-load-wait"));
        ui.end_row();
        for (name, row) in rows {
            ui.label(master_name(name));
            #[expect(
                clippy::cast_precision_loss,
                reason = "The fraction is for a display bar"
            )]
            let share = row.busy as f32 / ticks.max(1) as f32;
            ui.add(
                ProgressBar::new(share)
                    .desired_width(120.)
                    .show_percentage(),
            );
            ui.monospace(row.transfers.to_string());
            ui.monospace(row.wait.to_string());
            ui.end_row();
        }
    });
}

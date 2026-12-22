// SPDX-License-Identifier: MPL-2.0
//! PC Engine bus waits and interrupt timing.

use egui::{Grid, Ui};
use top_host_api::{
    PCE_MASTER_CLOCK_TICKS, PceAddress, PceBankAddress, PceIrqSource, PceTimingView, Time,
    WorkspaceCommand as Action,
};

pub(super) fn show(ui: &mut Ui, view: &PceTimingView) -> Option<Action> {
    let action = ui
        .horizontal(|ui| {
            let mut recording = view.recording;
            if ui
                .checkbox(&mut recording, top_i18n::t!("shell-pce-timing-record"))
                .changed()
            {
                Some(Action::PceTiming(recording))
            } else if ui.button(top_i18n::t!("shell-pce-timing-clear")).clicked() {
                Some(Action::ClearPceTiming)
            } else {
                None
            }
        })
        .inner;
    ui.label(top_i18n::t!(
        "shell-pce-timing-counts",
        gaps = view.gaps.to_string(),
        waits = view.wait_evictions.to_string(),
        instructions = view.instruction_evictions.to_string(),
        irqs = view.irq_evictions.to_string()
    ));
    ui.weak(top_i18n::t!("shell-pce-timing-unit"));
    waits(ui, view);
    instructions(ui, view);
    irqs(ui, view);
    action
}

fn waits(ui: &mut Ui, view: &PceTimingView) {
    ui.collapsing(top_i18n::t!("shell-pce-timing-waits"), |ui| {
        Grid::new("pce_video_waits").striped(true).show(ui, |ui| {
            ui.strong(top_i18n::t!("shell-pce-timing-access"));
            ui.strong(top_i18n::t!("shell-pce-timing-request"));
            ui.strong(top_i18n::t!("shell-pce-timing-strobe"));
            ui.strong(top_i18n::t!("shell-pce-timing-end"));
            ui.strong(top_i18n::t!("shell-pce-timing-fixed"));
            ui.strong(top_i18n::t!("shell-pce-timing-contention"));
            ui.end_row();
            for row in view.waits.iter().rev() {
                let address = match row.address {
                    PceAddress::Mapped { physical, .. } => PceBankAddress::from_physical(physical)
                        .map_or_else(|| format!("{physical:06X}"), |bank| bank.to_string()),
                    PceAddress::St(0) => "ST0".into(),
                    PceAddress::St(2) => "ST1".into(),
                    PceAddress::St(3) => "ST2".into(),
                    PceAddress::St(port) => format!("${port:02X}"),
                };
                let direction = if row.write {
                    top_i18n::t!("shell-pce-timing-write")
                } else {
                    top_i18n::t!("shell-pce-timing-read")
                };
                ui.monospace(format!("{address} {direction}"));
                ui.monospace(clock(row.request));
                ui.monospace(clock(row.strobe));
                ui.monospace(clock(row.end));
                ui.monospace(row.fixed_master_clocks.to_string());
                ui.monospace(row.contention_master_clocks.to_string());
                ui.end_row();
            }
        });
    });
}

fn instructions(ui: &mut Ui, view: &PceTimingView) {
    ui.collapsing(top_i18n::t!("shell-pce-timing-instructions"), |ui| {
        Grid::new("pce_instruction_timing")
            .striped(true)
            .show(ui, |ui| {
                ui.strong(top_i18n::t!("shell-pce-timing-access"));
                ui.strong(top_i18n::t!("shell-pce-timing-start"));
                ui.strong(top_i18n::t!("shell-pce-timing-duration"));
                ui.strong(top_i18n::t!("shell-pce-timing-cycle"));
                ui.strong(top_i18n::t!("shell-pce-timing-block-bytes"));
                ui.strong(top_i18n::t!("shell-pce-timing-waits"));
                ui.end_row();
                for row in view.instructions.iter().rev() {
                    let op = top_probe::huc6280::opcode(row.opcode).mnemonic;
                    ui.monospace(format!("{} {op}", row.bank));
                    ui.monospace(clock(row.start));
                    ui.monospace(delta(row.start, row.end));
                    ui.monospace(row.start_cycle_master_clocks.to_string());
                    ui.monospace(format!("{} / {}", row.block_reads, row.block_writes));
                    ui.monospace(row.video_wait_master_clocks.to_string());
                    ui.end_row();
                }
            });
    });
}

fn irqs(ui: &mut Ui, view: &PceTimingView) {
    ui.collapsing(top_i18n::t!("shell-pce-timing-irqs"), |ui| {
        Grid::new("pce_irq_latency").striped(true).show(ui, |ui| {
            ui.strong(top_i18n::t!("shell-pce-timing-source"));
            ui.strong(top_i18n::t!("shell-pce-timing-asserted"));
            ui.strong(top_i18n::t!("shell-pce-timing-eligible"));
            ui.strong(top_i18n::t!("shell-pce-timing-accepted"));
            ui.strong(top_i18n::t!("shell-pce-timing-handler"));
            ui.strong(top_i18n::t!("shell-pce-timing-duration"));
            ui.end_row();
            for row in view.irqs.iter().rev() {
                let source = match row.source {
                    PceIrqSource::Irq1 => "IRQ1".into(),
                    PceIrqSource::Irq2 => "IRQ2".into(),
                    PceIrqSource::Nmi => "NMI".into(),
                    PceIrqSource::Timer => top_i18n::t!("shell-pce-timing-timer"),
                };
                ui.label(source);
                for at in [row.asserted, row.eligible, row.accepted] {
                    ui.monospace(at.map_or_else(|| "—".into(), clock));
                }
                ui.monospace(format!("{} ${:04X}", clock(row.handler), row.pc));
                ui.monospace(
                    row.asserted
                        .map_or_else(|| "—".into(), |at| delta(at, row.handler)),
                );
                ui.end_row();
            }
        });
    });
}

fn clock(at: Time) -> String {
    (at.edge / PCE_MASTER_CLOCK_TICKS).to_string()
}

fn delta(from: Time, to: Time) -> String {
    (to.edge.saturating_sub(from.edge) / PCE_MASTER_CLOCK_TICKS).to_string()
}

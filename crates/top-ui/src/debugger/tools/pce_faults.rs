// SPDX-License-Identifier: MPL-2.0
//! Passive PC Engine hardware advisories.

use egui::Ui;
use top_host_api::{PceFaultKind, PceFaultsView, WorkspaceCommand as Action};

pub(super) fn show(ui: &mut Ui, view: Option<&PceFaultsView>) -> Option<Action> {
    let enabled = view.is_some();
    let action = ui
        .horizontal(|ui| {
            let mut recording = enabled;
            if ui
                .checkbox(&mut recording, top_i18n::t!("shell-pce-faults-record"))
                .changed()
            {
                Some(Action::PceFaults(recording))
            } else if enabled && ui.button(top_i18n::t!("shell-pce-timing-clear")).clicked() {
                Some(Action::ClearPceFaults)
            } else {
                None
            }
        })
        .inner;
    if let Some(view) = view {
        for row in &view.findings {
            let count = row.count.to_string();
            let clocks = row.interval.unwrap_or_default().to_string();
            let label = match row.kind {
                PceFaultKind::PadSelectInterval => {
                    top_i18n::t!("shell-pce-faults-pad", clocks = clocks, count = count)
                }
                PceFaultKind::ActivePaletteWrite => {
                    top_i18n::t!("shell-pce-faults-palette", count = count)
                }
                PceFaultKind::BlockIrqWithdrawn => top_i18n::t!(
                    "shell-pce-faults-block",
                    irq = if row.source == Some(2) {
                        "IRQ1"
                    } else {
                        "IRQ2"
                    },
                    clocks = clocks,
                    count = count
                ),
                PceFaultKind::UnpopulatedVramWrite => top_i18n::t!(
                    "debug-pce-fault-vram",
                    address = format!("${:04X}", row.vram.unwrap_or_default()),
                    count = count
                ),
                PceFaultKind::EmptyBank => {
                    let physical = row.physical.unwrap_or_default();
                    top_i18n::t!(
                        "debug-pce-fault-bank",
                        address = format!("{:02X}:{:04X}", physical >> 13, physical & 0x1fff),
                        count = count
                    )
                }
            };
            ui.label(label);
            if let Some(address) = row.instruction
                && let Some(bank) = address.bank
            {
                ui.monospace(format!("{bank:02X}:{:04X}", address.pc));
            }
        }
        if view.findings.is_empty() {
            ui.label(top_i18n::t!("shell-pce-faults-empty"));
        }
    }
    action
}

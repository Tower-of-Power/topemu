// SPDX-License-Identifier: MPL-2.0
//! Beam position, programmed video registers and Tom interrupts.

use egui::{Grid, ScrollArea, Ui};
use top_host_api::{JagVideoIrq, JagVideoView};
use top_i18n::t;

pub(super) fn show(ui: &mut Ui, view: &JagVideoView) {
    ui.monospace(position("debug-jag-video-beam", view.hc, view.vc));
    ui.monospace(t!(
        "debug-jag-video-int-enabled",
        sources = sources(view.int1_enabled)
    ));
    ui.monospace(t!(
        "debug-jag-video-int-pending",
        sources = sources(view.int1_pending)
    ));
    ScrollArea::vertical()
        .id_salt("jag video registers")
        .max_height(200.)
        .show(ui, |ui| {
            Grid::new("jag-video-registers")
                .striped(true)
                .show(ui, |ui| {
                    for pairs in view.registers.chunks(4) {
                        for &(name, value) in pairs {
                            ui.label(name);
                            ui.monospace(format!("${value:04X} ({value})"));
                        }
                        ui.end_row();
                    }
                });
        });
    ui.separator();
    ui.label(t!("debug-jag-video-irqs"));
    if view.irqs.is_empty() {
        ui.weak(if view.recording {
            t!("debug-jag-video-irqs-empty")
        } else {
            t!("debug-jag-video-irqs-start")
        });
    }
    let height = ui.text_style_height(&egui::TextStyle::Monospace);
    ScrollArea::vertical()
        .id_salt("jag video irqs")
        .max_height(220.)
        .show_rows(ui, height, view.irqs.len(), |ui, rows| {
            for irq in view.irqs.iter().rev().skip(rows.start).take(rows.len()) {
                ui.monospace(describe(irq));
            }
        });
}

/// HC bit 10 is the half of the line; VC bit 11 is the field.
fn position(id: &str, hc: u16, vc: u16) -> String {
    t!(
        id,
        hc = (hc & 0x3ff).to_string(),
        half = (1 + (hc >> 10 & 1)).to_string(),
        vc = (vc & 0x7ff).to_string(),
        field = (vc >> 11 & 1).to_string()
    )
}

fn sources(bits: u8) -> String {
    let all = [
        t!("debug-jag-video-source-video"),
        "GPU".to_owned(),
        t!("debug-jag-video-source-op-stop"),
        "PIT".to_owned(),
        "Jerry".to_owned(),
    ];
    let names: Vec<_> = all
        .into_iter()
        .enumerate()
        .filter_map(|(bit, name)| (bits >> bit & 1 != 0).then_some(name))
        .collect();
    if names.is_empty() {
        t!("debug-jag-video-none")
    } else {
        names.join(", ")
    }
}

fn describe(irq: &JagVideoIrq) -> String {
    format!(
        "{} · {} · {}",
        irq.at,
        sources(irq.sources),
        position("debug-jag-video-irq-at", irq.hc, irq.vc)
    )
}

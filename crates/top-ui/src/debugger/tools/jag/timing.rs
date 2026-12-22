// SPDX-License-Identifier: MPL-2.0
//! Beam position, programmed video registers and Tom interrupts.

use egui::{Grid, ScrollArea, Ui};
use top_host_api::{JagVideoIrq, JagVideoView};

const SOURCES: [&str; 5] = ["Video", "GPU", "OP stop", "PIT", "Jerry"];

pub(super) fn show(ui: &mut Ui, view: &JagVideoView) {
    ui.monospace(position("Beam", view.hc, view.vc));
    ui.monospace(format!("INT1 enabled: {}", sources(view.int1_enabled)));
    ui.monospace(format!("INT1 pending: {}", sources(view.int1_pending)));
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
    ui.label("Interrupts raised, newest first");
    if view.irqs.is_empty() {
        ui.weak(if view.recording {
            "None recorded."
        } else {
            "Start capture to record them."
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
fn position(label: &str, hc: u16, vc: u16) -> String {
    format!(
        "{label}: HC {} (half {}) · VC {} (field {})",
        hc & 0x3ff,
        1 + (hc >> 10 & 1),
        vc & 0x7ff,
        vc >> 11 & 1
    )
}

fn sources(bits: u8) -> String {
    let names: Vec<_> = SOURCES
        .iter()
        .enumerate()
        .filter_map(|(bit, &name)| (bits >> bit & 1 != 0).then_some(name))
        .collect();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

fn describe(irq: &JagVideoIrq) -> String {
    format!(
        "{} · {} · {}",
        irq.at,
        sources(irq.sources),
        position("at", irq.hc, irq.vc)
    )
}

// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS PIA ports, the memory map they select and who last wrote PORTB.

use egui::{Grid, Ui};
use top_host_api::{A8MapRange, A8PiaPort, A8Storage, A8SystemView, LastWriter, WriterOrigin};
use top_i18n::t;

use crate::{debugger::hardware::table_header, design::text};

pub(super) fn show(ui: &mut Ui, view: Option<&A8SystemView>) {
    let Some(view) = view else {
        ui.label(t!("debug-a8-unavailable"));
        return;
    };
    ui.label(text::title("PIA"));
    Grid::new("a8-pia").striped(true).show(ui, |ui| {
        table_header(
            ui,
            &[
                &t!("debug-a8-port"),
                &t!("debug-a8-read"),
                &t!("debug-a8-latch"),
                &t!("debug-a8-direction"),
                &t!("debug-a8-control"),
                "IRQ",
            ],
        );
        for (name, port) in ["PORTA", "PORTB"].into_iter().zip(view.pia) {
            pia_row(ui, name, port);
        }
    });
    ui.label(t!(
        "debug-a8-mapping",
        value = format!("${:02X}", view.mapping)
    ));
    if let Some(writer) = view.portb_writer {
        ui.label(writer_text(writer));
    } else {
        ui.weak(t!("debug-a8-writer-off"));
    }

    ui.separator();
    ui.label(text::title(t!("debug-a8-map")));
    ui.weak(t!("debug-a8-map-note"));
    Grid::new("a8-map").striped(true).show(ui, |ui| {
        for range in &view.ranges {
            map_row(ui, *range);
        }
    });
}

fn pia_row(ui: &mut Ui, name: &str, port: A8PiaPort) {
    ui.monospace(name);
    for value in [port.read, port.output, port.direction, port.control] {
        ui.monospace(format!("${value:02X}"));
    }
    ui.monospace(if port.irq { "●" } else { "·" });
    ui.end_row();
}

fn map_row(ui: &mut Ui, range: A8MapRange) {
    ui.monospace(format!("${:04X}–${:04X}", range.first, range.last));
    ui.label(storage(range.storage));
    ui.end_row();
}

fn storage(storage: A8Storage) -> String {
    match storage {
        A8Storage::Ram => "RAM".into(),
        A8Storage::Os => t!("debug-a8-os"),
        A8Storage::SelfTest => t!("debug-a8-self-test"),
        A8Storage::Basic => t!("debug-a8-basic"),
        A8Storage::Game => t!("debug-a8-game"),
        A8Storage::Cartridge { bank: Some(bank) } => {
            t!("debug-a8-cartridge-bank", bank = bank.to_string())
        }
        A8Storage::Cartridge { bank: None } => t!("debug-a8-cartridge"),
        A8Storage::CartridgeControl => t!("debug-a8-cartridge-control"),
        A8Storage::Gtia => "GTIA".into(),
        A8Storage::Pokey => "POKEY".into(),
        A8Storage::Pia => "PIA".into(),
        A8Storage::Antic => "ANTIC".into(),
        A8Storage::Expansion => t!("debug-a8-expansion"),
    }
}

fn writer_text(writer: LastWriter) -> String {
    let LastWriter::Covered { write, .. } = writer else {
        return t!("debug-a8-writer-before");
    };
    let value = format!("${:02X}", write.value);
    let tick = write.at.edge.to_string();
    if let WriterOrigin::Instruction { pc } = write.origin {
        t!(
            "debug-a8-writer-pc",
            pc = format!("${pc:04X}"),
            value = value,
            tick = tick
        )
    } else {
        t!("debug-a8-writer-other", value = value, tick = tick)
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Intellivoice debugger. Show the next serial bit beside the address and
//! leave the FIFO in transmission order, including a partly read head.

use egui::{Grid, Ui};
use top_host_api::IntvSpeechView;
use top_i18n::t;

const PARAMETERS: [&str; 16] = [
    "A", "P", "B1", "F1", "B2", "F2", "B3", "F3", "B4", "F4", "B5", "F5", "B6", "F6", "AI", "PI",
];

fn cursor(view: &IntvSpeechView) -> String {
    match view.rom_bit {
        Some(bit) => format!("PC ${:04X}.{bit}", view.address),
        None if view.fifo.is_empty() => format!("PC ${:04X} → FIFO —", view.address),
        None => format!("PC ${:04X} → FIFO[0].{}", view.address, view.fifo_bit),
    }
}

pub(super) fn show(ui: &mut Ui, view: &IntvSpeechView) {
    ui.strong("SP0256-012");
    ui.horizontal_wrapped(|ui| {
        ui.monospace(cursor(view));
        if let Some(address) = view.return_address {
            ui.monospace(format!("RET ${address:04X}"));
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.monospace(format!("$0080 = ${:04X}", view.ports[0]));
        ui.monospace(view.pending_command.map_or_else(
            || "ALD —".to_owned(),
            |command| format!("ALD ${command:02X}"),
        ));
        let standby = if view.standby {
            t!("debug-intv-yes")
        } else {
            t!("debug-intv-no")
        };
        ui.label(format!("SBY {standby}"));
        ui.label(t!("debug-intv-sound-output"));
        ui.monospace(view.output.to_string());
    });

    ui.separator();
    ui.strong(t!("debug-intv-registers"));
    Grid::new("intv-speech-parameters")
        .striped(true)
        .show(ui, |ui| {
            for (names, values) in PARAMETERS.chunks(4).zip(view.parameters.chunks(4)) {
                for (name, value) in names.iter().zip(values) {
                    ui.monospace(format!("{name:2}  ${value:02X}"));
                }
                ui.end_row();
            }
        });

    ui.separator();
    ui.strong("SPB640");
    ui.horizontal_wrapped(|ui| {
        ui.monospace(format!("$0081 = ${:04X}", view.ports[1]));
        ui.monospace(format!("FIFO  {} / 64", view.fifo.len()));
        if let Some(head) = view.fifo.first() {
            ui.monospace(format!("FIFO[0].{}  {head:010b}", view.fifo_bit));
        }
    });
    Grid::new("intv-speech-fifo").striped(true).show(ui, |ui| {
        for (row, words) in view.fifo.chunks(8).enumerate() {
            ui.weak(format!("[{:02}]", row * 8));
            for word in words {
                ui.monospace(format!("${word:03X}"));
            }
            ui.end_row();
        }
    });
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use top_core::intv::{BoardProfile, Firmware, Units};
    use top_session::intv::{IntvBoot, IntvSession};

    use super::super::{Data, Panel, Tools, panels};
    use super::*;

    fn session(voice: bool) -> IntvSession {
        IntvSession::boot(
            IntvBoot {
                profile: BoardProfile {
                    voice,
                    ..BoardProfile::default()
                },
                firmware: Firmware {
                    executive: vec![0; 4096].into(),
                    grom: vec![0; 2048].into(),
                    extension: None,
                    ecs_rom: None,
                },
                units: Units {
                    speech_rom: voice.then(|| vec![0; 2048].into()),
                    cartridge: None,
                },
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    #[test]
    fn speech_panel_is_offered_and_captured_only_with_the_module() {
        let tools = Tools {
            panel: Panel::IntvSpeech,
            ..Tools::default()
        };
        let bare = session(false);
        assert!(panels(&bare).contains(&Panel::IntvSound));
        assert!(!panels(&bare).contains(&Panel::IntvSpeech));
        assert!(tools.request().capture(&bare).is_none());

        let fitted = session(true);
        let offered = panels(&fitted);
        assert!(offered.contains(&Panel::IntvSound));
        assert!(offered.contains(&Panel::IntvSpeech));
        let Some(Data::IntvSpeech(mut view)) = tools.request().capture(&fitted) else {
            panic!("missing Intellivoice snapshot");
        };
        assert!(view.standby);
        assert!(view.fifo.is_empty());
        let context = egui::Context::default();
        let paint = |snapshot: &IntvSpeechView| {
            let mut output = context.run_ui(egui::RawInput::default(), |ui| show(ui, snapshot));
            output.textures_delta.clear();
            assert!(!output.shapes.is_empty());
        };
        paint(&view);
        view.address = 0x1800;
        view.rom_bit = None;
        assert_eq!(cursor(&view), "PC $1800 → FIFO —");
        view.fifo = (0..64).collect();
        view.fifo_bit = 9;
        view.ports = [0x8000, 0x8000];
        view.pending_command = Some(0);
        view.standby = false;
        assert_eq!(cursor(&view), "PC $1800 → FIFO[0].9");
        paint(&view);
        view.address = 0x1004;
        view.rom_bit = Some(6);
        view.return_address = Some(0x1800);
        assert_eq!(cursor(&view), "PC $1004.6");
        paint(&view);
    }
}

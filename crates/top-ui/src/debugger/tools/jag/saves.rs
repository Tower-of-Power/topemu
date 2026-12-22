// SPDX-License-Identifier: MPL-2.0

use egui::{ScrollArea, Ui};
use top_host_api::{JagSaveDevice, JagSaveView};
use top_i18n::t;

use super::super::{a7800_memory::hex_rows, pce_audio_cd::hex};

#[derive(Default)]
pub(super) struct Viewer {
    pub device: JagSaveDevice,
    address: String,
}

impl Viewer {
    pub fn show(&mut self, ui: &mut Ui, device: JagSaveDevice, view: Option<&JagSaveView>) {
        ui.horizontal_wrapped(|ui| {
            for (choice, label) in [
                (JagSaveDevice::Cartridge, t!("debug-jag-cart-eeprom")),
                (JagSaveDevice::CdUnit, t!("debug-jag-cd-eeprom")),
                (JagSaveDevice::MemoryTrack, t!("debug-jag-memory-track")),
            ] {
                if ui.selectable_label(self.device == choice, label).clicked() {
                    self.device = choice;
                    self.address.clear();
                }
            }
        });
        if self.device != device {
            return;
        }
        let Some(view) = view else {
            ui.weak(t!("debug-jag-save-unfitted"));
            return;
        };
        ui.label(t!(
            "debug-jag-save-size",
            bytes = view.bytes.len(),
            generation = view.generation.to_string()
        ));
        let address = ui.add(
            egui::TextEdit::singleline(&mut self.address)
                .desired_width(105.0)
                .hint_text(t!("debug-jag-save-offset")),
        );
        let jump = usize::from_str_radix(self.address.trim().trim_start_matches('$'), 16)
            .ok()
            .filter(|&offset| offset < view.bytes.len());
        let scroll = jump
            .filter(|_| address.changed())
            .and_then(|offset| u16::try_from(offset / 16).ok());
        ScrollArea::horizontal().show(ui, |ui| {
            hex_rows(
                ui,
                ("jag-save", device as u8),
                view.bytes.len().div_ceil(16),
                scroll,
                |ui, rows| {
                    for index in rows {
                        let offset = index * 16;
                        let bytes = &view.bytes[offset..view.bytes.len().min(offset + 16)];
                        let text = format!("{offset:05X}  {}", hex(bytes));
                        if jump.is_some_and(|jump| jump / 16 == index) {
                            ui.strong(egui::RichText::new(text).monospace());
                        } else {
                            ui.monospace(text);
                        }
                    }
                },
            );
        });
    }
}

// SPDX-License-Identifier: MPL-2.0

use egui::Ui;
use top_host_api::{A7800DisassemblyExport, DebugError};

pub(super) type Result = std::result::Result<A7800DisassemblyExport, DebugError>;

#[derive(Default)]
pub(super) struct Controls {
    note: Option<&'static str>,
}

impl Controls {
    pub(super) fn show(&mut self, ui: &mut Ui, pending: &mut bool, result: Option<&Result>) {
        if *pending && let Some(result) = result {
            *pending = false;
            self.note = Some(match result {
                Ok(export) => {
                    ui.ctx().copy_text(export.source.clone());
                    "debug-a7800-dasm-copied"
                }
                Err(_) => "shell-pce-cdl-export-error",
            });
        }
        if ui
            .add_enabled(
                !*pending && result.is_none(),
                egui::Button::new(top_i18n::t!("debug-a7800-dasm-copy")),
            )
            .clicked()
        {
            *pending = true;
            self.note = None;
        }
        if let Some(note) = self.note {
            ui.label(top_i18n::t!(note));
        }
    }
}

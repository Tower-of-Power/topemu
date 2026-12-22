// SPDX-License-Identifier: MPL-2.0
//! Jaguar arbiter timeline and selected DRAM byte provenance.

use egui::{Grid, ScrollArea, TextStyle, Ui};
use top_host_api::{JagBusEntry, JagBusField, JagBusView, LastWriter, SourceId, WriterOrigin};
use top_i18n::t;

use super::super::jag_metrics::{master_name, occupancy};

#[derive(Default)]
pub(super) struct Viewer {
    address: String,
}

impl Viewer {
    pub fn address(&self) -> Option<u32> {
        let address = self.address.trim();
        u32::from_str_radix(address.trim_start_matches('$'), 16)
            .ok()
            .filter(|&address| address <= 0x1f_ffff)
    }

    pub fn show(&mut self, ui: &mut Ui, view: &JagBusView) -> Option<(SourceId, u32)> {
        ui.horizontal(|ui| {
            let label = ui.label(t!("debug-jag-bus-address"));
            ui.text_edit_singleline(&mut self.address)
                .labelled_by(label.id);
        });
        let jump = self.writer(ui, view);

        let Some(field) = &view.field else {
            ui.label(t!("shell-debugger-jag-load-waiting"));
            return jump;
        };
        ui.label(t!(
            "debug-jag-bus-field",
            start = field.start.to_string(),
            end = field.end.to_string()
        ));
        occupancy(
            ui,
            field.end.saturating_sub(field.start),
            field.masters.iter().copied(),
        );
        if field.truncated {
            ui.colored_label(ui.visuals().warn_fg_color, t!("debug-jag-bus-truncated"));
        }
        self.timeline(ui, field);
        jump
    }

    fn writer(&self, ui: &mut Ui, view: &JagBusView) -> Option<(SourceId, u32)> {
        let Some(address) = self.address() else {
            if !self.address.trim().is_empty() {
                ui.label(t!("debug-jag-bus-invalid-address"));
            }
            return None;
        };
        match view.writer.filter(|&(selected, _)| selected == address) {
            Some((_, LastWriter::Covered { write, .. })) => match write.origin {
                WriterOrigin::Instruction { pc } => {
                    let link = ui.link(t!("debug-jag-bus-writer-pc", pc = format!("${pc:06X}")));
                    link.clicked().then_some((write.source, pc))
                }
                WriterOrigin::Dma { beat } => {
                    ui.label(t!(
                        "debug-jag-bus-writer-dma",
                        beat = beat.to_string(),
                        at = write.at.edge.to_string()
                    ));
                    None
                }
                _ => {
                    ui.label(t!("debug-jag-bus-writer-unknown"));
                    None
                }
            },
            Some((_, LastWriter::UnknownBeforeCoverage { from, .. })) => {
                ui.label(t!(
                    "debug-jag-bus-writer-missing",
                    from = from.edge.to_string()
                ));
                None
            }
            None => None,
        }
    }

    fn timeline(&mut self, ui: &mut Ui, field: &JagBusField) {
        let names: Vec<_> = field
            .masters
            .iter()
            .map(|(name, _)| master_name(name))
            .collect();
        ui.weak(t!("debug-jag-bus-columns"));
        let row_height = ui.text_style_height(&TextStyle::Monospace);
        ScrollArea::both()
            .id_salt("jag_bus_rows")
            .max_height(380.0)
            .show_rows(ui, row_height, field.entries.len(), |ui, range| {
                Grid::new("jag_bus_timeline").striped(true).show(ui, |ui| {
                    for &entry in &field.entries[range] {
                        match entry {
                            JagBusEntry::Span {
                                start,
                                end,
                                owner,
                                waiting,
                            } => {
                                ui.monospace(format!("{start}–{end}"));
                                ui.monospace(
                                    owner
                                        .and_then(|owner| names.get(usize::from(owner)))
                                        .cloned()
                                        .unwrap_or_else(|| t!("debug-jag-bus-idle")),
                                );
                                let waiting: Vec<_> = names
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(index, name)| {
                                        (waiting & (1 << index) != 0).then_some(name.as_str())
                                    })
                                    .collect();
                                ui.monospace(waiting.join(", "));
                            }
                            JagBusEntry::Page {
                                at,
                                bank,
                                row,
                                address,
                            } => {
                                ui.monospace(at.to_string());
                                ui.monospace(t!(
                                    "debug-jag-bus-page",
                                    bank = bank.to_string(),
                                    row = row.to_string()
                                ));
                                let hex = format!("${address:06X}");
                                if ui.link(&hex).clicked() {
                                    self.address = hex;
                                }
                            }
                        }
                        ui.end_row();
                    }
                });
            });
    }
}

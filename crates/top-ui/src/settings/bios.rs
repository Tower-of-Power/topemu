// SPDX-License-Identifier: MPL-2.0
use egui::{Align, ComboBox, Layout, RichText, Ui, accesskit::Live};
use std::path::PathBuf;

use super::{SettingsEdit, focus_ring};

#[derive(Debug, Default)]
pub struct BiosPage {
    pub folder: String,
    pub folder_overridden: bool,
    pub note: Option<String>,
    pub rows: Vec<BiosRow>,
}

#[derive(Debug)]
pub struct BiosRow {
    pub key: &'static str,
    pub label: &'static str,
    pub status: String,
    pub detail: String,
    pub overridden: bool,
    pub warning: bool,
    pub alternative_boot: Option<AlternativeBoot>,
    pub candidates: Vec<(PathBuf, String)>,
}

#[derive(Clone, Copy, Debug)]
pub enum AlternativeBoot {
    BuiltinTmss,
    Direct,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BiosEdit {
    UseBuiltinTmss,
    DirectBoot(&'static str),
    BrowseFolder,
    ClearFolder,
    Rescan,
    BrowseFile(&'static str),
    UseFolder(&'static str),
    ChooseCandidate(&'static str, PathBuf),
}

pub(super) fn draw(ui: &mut Ui, model: &BiosPage, edits: &mut Vec<SettingsEdit>) {
    let mut edit = |edit| edits.push(SettingsEdit::Bios(edit));
    ui.label(crate::design::text::title("BIOS"));
    ui.horizontal_wrapped(|ui| {
        ui.strong("BIOS folder");
        ui.label(&model.folder);
        button(ui, "Browse…", "Choose BIOS folder", true, || {
            edit(BiosEdit::BrowseFolder);
        });
        button(
            ui,
            "Reset to default",
            "Reset BIOS folder to default",
            model.folder_overridden,
            || edit(BiosEdit::ClearFolder),
        );
        button(ui, "Rescan", "Rescan BIOS files", true, || {
            edit(BiosEdit::Rescan);
        });
    });
    ui.weak("Changes apply at the next start.");
    if let Some(note) = &model.note {
        let response = ui.label(note);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
    }
    for row in &model.rows {
        ui.separator();
        ui.push_id(row.key, |ui| {
            ui.horizontal_top(|ui| {
                let text_width = (ui.available_width() - 180.).max(0.);
                ui.allocate_ui_with_layout(
                    egui::vec2(text_width, 0.),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.strong(row.label);
                        let status = RichText::new(&row.status);
                        let status = if row.warning {
                            status.color(ui.visuals().warn_fg_color)
                        } else {
                            status
                        };
                        let response = ui.label(status);
                        ui.ctx().accesskit_node_builder(response.id, |node| {
                            node.set_description(&row.detail);
                        });
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    button(
                        ui,
                        "Use folder",
                        &format!("Use BIOS folder for {}", row.label),
                        row.overridden,
                        || edit(BiosEdit::UseFolder(row.key)),
                    );
                    button(
                        ui,
                        "Choose file…",
                        &format!("Choose file for {}", row.label),
                        true,
                        || edit(BiosEdit::BrowseFile(row.key)),
                    );
                });
            });
            if let Some(alternative) = row.alternative_boot {
                boot_button(ui, row, alternative, &mut edit);
            }
            if !row.candidates.is_empty() {
                let response = ComboBox::from_id_salt("size candidates")
                    .selected_text("Choose candidate…")
                    .show_ui(ui, |ui| {
                        for (path, label) in &row.candidates {
                            if ui.selectable_label(false, label).clicked() {
                                edit(BiosEdit::ChooseCandidate(row.key, path.clone()));
                            }
                        }
                    })
                    .response;
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_label(format!("Choose BIOS candidate for {}", row.label));
                });
                focus_ring(ui, &response);
            }
        });
    }
}

fn boot_button(ui: &mut Ui, row: &BiosRow, boot: AlternativeBoot, edit: &mut impl FnMut(BiosEdit)) {
    match boot {
        AlternativeBoot::BuiltinTmss => button(
            ui,
            "Use built-in",
            "Use built-in open boot ROM",
            true,
            || edit(BiosEdit::UseBuiltinTmss),
        ),
        AlternativeBoot::Direct => button(
            ui,
            "Use direct boot",
            &format!("Use direct boot for {}", row.label),
            true,
            || edit(BiosEdit::DirectBoot(row.key)),
        ),
    }
}

fn button(ui: &mut Ui, text: &str, name: &str, enabled: bool, action: impl FnOnce()) {
    let response = ui.add_enabled(enabled, egui::Button::new(text));
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    focus_ring(ui, &response);
    if response.clicked() {
        action();
    }
}

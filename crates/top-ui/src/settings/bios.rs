// SPDX-License-Identifier: MPL-2.0
use egui::{Align, ComboBox, Layout, RichText, Ui, accesskit::Live};
use std::path::PathBuf;

use top_i18n::t;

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
    OpenGbBoot,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BiosEdit {
    UseBuiltinTmss,
    DirectBoot(&'static str),
    UseOpenGb(&'static str),
    BrowseFolder,
    ClearFolder,
    Rescan,
    BrowseFile(&'static str),
    UseFolder(&'static str),
    ChooseCandidate(&'static str, PathBuf),
}

pub(super) fn draw_folder(ui: &mut Ui, model: &BiosPage, edits: &mut Vec<SettingsEdit>) {
    let mut edit = |edit| edits.push(SettingsEdit::Bios(edit));
    ui.label(crate::design::text::label(t!("settings-bios-heading")));
    ui.label(&model.folder);
    ui.horizontal_wrapped(|ui| {
        button(
            ui,
            &t!("settings-bios-browse"),
            &t!("settings-bios-browse-name"),
            true,
            || edit(BiosEdit::BrowseFolder),
        );
        button(
            ui,
            &t!("settings-folder-reset"),
            &t!("settings-bios-reset-name"),
            model.folder_overridden,
            || edit(BiosEdit::ClearFolder),
        );
        button(
            ui,
            &t!("settings-bios-rescan"),
            &t!("settings-bios-rescan-name"),
            true,
            || edit(BiosEdit::Rescan),
        );
    });
    if let Some(note) = &model.note {
        let response = ui.label(note);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
    }
}

pub(super) fn draw_rows(
    ui: &mut Ui,
    model: &BiosPage,
    focus_first: bool,
    edits: &mut Vec<SettingsEdit>,
) {
    let mut edit = |edit| edits.push(SettingsEdit::Bios(edit));
    let heading = ui.label(crate::design::text::label(t!("settings-bios-heading")));
    if focus_first {
        heading.scroll_to_me(Some(Align::TOP));
    }
    ui.weak(t!("settings-bios-applies"));
    if let Some(note) = &model.note {
        let response = ui.label(note);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
    }
    for (index, row) in model.rows.iter().enumerate() {
        // The slot's name by its stable key (UX-B3), else the row's English.
        let label = super::option_text::keyed("settings-bios-slot", row.key, row.label);
        ui.push_id(row.key, |ui| {
            ui.horizontal_top(|ui| {
                let text_width = (ui.available_width() - 180.).max(0.);
                ui.allocate_ui_with_layout(
                    egui::vec2(text_width, 0.),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.strong(label.as_str());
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
                        &t!("settings-bios-use-folder"),
                        &t!("settings-bios-use-folder-for", slot = label.as_str()),
                        row.overridden,
                        || edit(BiosEdit::UseFolder(row.key)),
                    );
                    let choose = button_response(
                        ui,
                        &t!("settings-bios-choose-file"),
                        &t!("settings-bios-choose-file-for", slot = label.as_str()),
                        true,
                        || edit(BiosEdit::BrowseFile(row.key)),
                    );
                    if focus_first && index == 0 {
                        choose.request_focus();
                    }
                });
            });
            if let Some(alternative) = row.alternative_boot {
                boot_button(ui, row, alternative, &mut edit);
            }
            if !row.candidates.is_empty() {
                let response = ComboBox::from_id_salt("size candidates")
                    .selected_text(t!("settings-bios-candidate"))
                    .show_ui(ui, |ui| {
                        for (path, label) in &row.candidates {
                            if ui.selectable_label(false, label).clicked() {
                                edit(BiosEdit::ChooseCandidate(row.key, path.clone()));
                            }
                        }
                    })
                    .response;
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_label(t!("settings-bios-candidate-for", slot = label.as_str()));
                });
                focus_ring(ui, &response);
            }
        });
        if index + 1 < model.rows.len() {
            ui.separator();
        }
    }
}

fn boot_button(ui: &mut Ui, row: &BiosRow, boot: AlternativeBoot, edit: &mut impl FnMut(BiosEdit)) {
    match boot {
        AlternativeBoot::BuiltinTmss => button(
            ui,
            &t!("settings-bios-builtin"),
            &t!("settings-bios-builtin-name"),
            true,
            || edit(BiosEdit::UseBuiltinTmss),
        ),
        AlternativeBoot::Direct => button(
            ui,
            &t!("settings-bios-direct"),
            &t!(
                "settings-bios-direct-for",
                slot = super::option_text::keyed("settings-bios-slot", row.key, row.label)
            ),
            true,
            || edit(BiosEdit::DirectBoot(row.key)),
        ),
        AlternativeBoot::OpenGbBoot => button(
            ui,
            &t!("settings-bios-open-gb"),
            &t!(
                "settings-bios-open-gb-for",
                slot = super::option_text::keyed("settings-bios-slot", row.key, row.label)
            ),
            true,
            || edit(BiosEdit::UseOpenGb(row.key)),
        ),
    }
}

fn button(ui: &mut Ui, text: &str, name: &str, enabled: bool, action: impl FnOnce()) {
    let _ = button_response(ui, text, name, enabled, action);
}

fn button_response(
    ui: &mut Ui,
    text: &str,
    name: &str,
    enabled: bool,
    action: impl FnOnce(),
) -> egui::Response {
    let response = ui.add_enabled(enabled, egui::Button::new(text));
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    focus_ring(ui, &response);
    if response.clicked() {
        action();
    }
    response
}

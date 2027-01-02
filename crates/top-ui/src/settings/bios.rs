// SPDX-License-Identifier: MPL-2.0
use egui::{Align, ComboBox, Layout, RichText, Ui, accesskit::Live};
use std::path::PathBuf;

use top_i18n::t;

use super::{SettingsEdit, focus_ring};

/// How many cloud-only files the page names.
const CLOUD_NAMES: usize = 3;

#[derive(Debug, Default)]
pub struct BiosPage {
    pub folder: String,
    pub folder_overridden: bool,
    pub note: Option<String>,
    /// The files are still being checked, so rows can change.
    pub scan: Option<BiosScan>,
    pub rows: Vec<BiosRow>,
    /// The images a row chooses from by name, for the rows that have them.
    pub images: Vec<BiosImages>,
}

/// How far the check of the BIOS files is.
#[derive(Clone, Debug, Default)]
pub struct BiosScan {
    /// The files read so far.
    pub read: usize,
    /// The files that wait, those of [`Self::cloud`] included.
    pub left: usize,
    /// The names of the files that are only in the cloud. They come last.
    pub cloud: Vec<String>,
}

/// The images one BIOS row can use. A row with this list has a menu that
/// shows the current choice, in place of the menu of candidates.
#[derive(Clone, Debug)]
pub struct BiosImages {
    /// [`BiosRow::key`].
    pub slot: &'static str,
    /// The automatic choice, with the image it picks.
    pub automatic: String,
    pub images: Vec<BiosImage>,
    /// The chosen image. `None` is the automatic choice, or a file that
    /// cannot be used, which the row's status reports.
    pub chosen: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct BiosImage {
    pub path: PathBuf,
    pub label: String,
    pub sha1: String,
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
    draw_notes(ui, model);
}

/// The note of the page and how far the check of the files is.
fn draw_notes(ui: &mut Ui, model: &BiosPage) {
    if let Some(note) = &model.note {
        let response = ui.label(note);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
    }
    let Some(scan) = &model.scan else {
        return;
    };
    // Not a live region: the count changes several times in a second.
    ui.weak(if scan.left == 0 {
        t!("settings-bios-checking")
    } else {
        t!(
            "settings-bios-checking-count",
            done = scan.read,
            total = scan.read + scan.left
        )
    });
    if !scan.cloud.is_empty() {
        let mut names = scan.cloud[..scan.cloud.len().min(CLOUD_NAMES)].join(", ");
        if scan.cloud.len() > CLOUD_NAMES {
            names.push('…');
        }
        ui.weak(t!(
            "settings-bios-cloud",
            count = scan.cloud.len(),
            names = names
        ));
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
    draw_notes(ui, model);
    let mut rule_shown = false;
    let widths = file_button_widths(ui);
    let gap = ui.spacing().item_spacing.x;
    let reserved = widths[0] + widths[1] + 2. * gap;
    for (index, row) in model.rows.iter().enumerate() {
        // The slot's name by its stable key (UX-B3), else the row's English.
        let label = super::option_text::keyed("settings-bios-slot", row.key, row.label);
        ui.push_id(row.key, |ui| {
            let stacked = ui.available_width() < reserved + 140.;
            let layout = if stacked {
                Layout::top_down(Align::Min)
            } else {
                Layout::left_to_right(Align::Min)
            };
            let choose = ui.with_layout(layout, |ui| {
                let text_width = if stacked {
                    ui.available_width()
                } else {
                    ui.available_width() - reserved
                };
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
                let choose = file_buttons(ui, row, &label, widths, &mut edit);
                if focus_first && index == 0 {
                    choose.request_focus();
                }
                choose
            });
            if let Some(alternative) = row.alternative_boot {
                boot_button(ui, row, alternative, &mut edit);
            }
            if let Some(images) = model.images.iter().find(|images| images.slot == row.key) {
                image_menu(ui, row, images, label.as_str(), &mut edit);
                // Once, for the rows of all regions.
                if !std::mem::replace(&mut rule_shown, true) {
                    ui.weak(t!("md-bios-rule"));
                }
            }
            if !row.candidates.is_empty() {
                candidate_menu(ui, row, &label, &choose.inner, &mut edit);
            }
        });
        if index + 1 < model.rows.len() {
            ui.separator();
        }
    }
}

/// "Choose file…" and "Use folder" at the right edge of a row. They are drawn
/// in reading order, which is also the order of the Tab key. Returns the
/// first.
fn file_buttons(
    ui: &mut Ui,
    row: &BiosRow,
    slot: &str,
    widths: [f32; 2],
    edit: &mut impl FnMut(BiosEdit),
) -> egui::Response {
    let width = widths[0] + ui.spacing().item_spacing.x + widths[1];
    let mut area = ui.available_rect_before_wrap();
    area.min.x = (area.max.x - width).max(area.min.x);
    let place = egui::UiBuilder::new()
        .max_rect(area)
        .layout(Layout::left_to_right(Align::Min));
    ui.scope_builder(place, |ui| {
        let first = button_response(
            ui,
            sized(&t!("settings-bios-choose-file"), widths[0]),
            &t!("settings-bios-choose-file-for", slot = slot),
            true,
            || edit(BiosEdit::BrowseFile(row.key)),
        );
        button_response(
            ui,
            sized(&t!("settings-bios-use-folder"), widths[1]),
            &t!("settings-bios-use-folder-for", slot = slot),
            row.overridden,
            || edit(BiosEdit::UseFolder(row.key)),
        );
        first
    })
    .inner
}

/// A button of exactly this width. Left to itself, a focused button is
/// narrower than the others, because its outline is thicker.
fn sized(text: &str, width: f32) -> egui::Button<'static> {
    egui::Button::new(text.to_owned()).min_size(egui::vec2(width, 0.))
}

/// The widths of the two buttons of [`file_buttons`], the same in every row.
fn file_button_widths(ui: &Ui) -> [f32; 2] {
    [
        button_width(ui, &t!("settings-bios-choose-file")),
        button_width(ui, &t!("settings-bios-use-folder")),
    ]
}

/// The width [`egui::Button`] takes for a one-line label.
fn button_width(ui: &Ui, text: &str) -> f32 {
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    galley.size().x + 2. * ui.spacing().button_padding.x
}

/// Whether Escape closes the open menu with this salt in this pass.
fn menu_cancelled(ui: &Ui, salt: &'static str) -> bool {
    // `ComboBox` makes its id from an `IdSalt`, which hashes differently from
    // the bare string.
    ComboBox::is_open(ui.ctx(), ui.make_persistent_id(egui::IdSalt::new(salt)))
        && ui.input(|input| input.key_pressed(egui::Key::Escape))
}

/// The other files that fit this row. The focus returns to the menu when it
/// closes, or to `choose` when the last file in it was picked: the menu goes
/// with it.
fn candidate_menu(
    ui: &mut Ui,
    row: &BiosRow,
    slot: &str,
    choose: &egui::Response,
    edit: &mut impl FnMut(BiosEdit),
) {
    const MENU: &str = "size candidates";
    let cancel = menu_cancelled(ui, MENU);
    let mut picked = false;
    let response = ComboBox::from_id_salt(MENU)
        .selected_text(t!("settings-bios-candidate"))
        .show_ui(ui, |ui| {
            for (path, label) in &row.candidates {
                let item = ui.selectable_label(false, label);
                focus_ring(ui, &item);
                if item.clicked() {
                    picked = true;
                    // The popup closes itself on a pointer click only.
                    ui.close();
                    edit(BiosEdit::ChooseCandidate(row.key, path.clone()));
                }
            }
        })
        .response;
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(t!("settings-bios-candidate-for", slot = slot));
    });
    focus_ring(ui, &response);
    if picked && row.candidates.len() == 1 {
        choose.request_focus();
    } else if picked || cancel {
        response.request_focus();
    }
    if picked || cancel {
        ui.ctx().request_repaint();
    }
}

fn image_menu(
    ui: &mut Ui,
    row: &BiosRow,
    images: &BiosImages,
    slot: &str,
    edit: &mut impl FnMut(BiosEdit),
) {
    let chosen = images.chosen.and_then(|at| images.images.get(at));
    let none = t!("settings-bios-candidate");
    let current = match chosen {
        Some(image) => &image.label,
        None if row.overridden => &none,
        None => &images.automatic,
    };
    let mut closed = menu_cancelled(ui, "images");
    let response = ComboBox::from_id_salt("images")
        .width(ui.available_width().min(420.))
        .selected_text(current)
        .show_ui(ui, |ui| {
            let automatic = !row.overridden;
            let item = ui.selectable_label(automatic, &images.automatic);
            focus_ring(ui, &item);
            if item.clicked() {
                closed = true;
                ui.close();
                if !automatic {
                    edit(BiosEdit::UseFolder(row.key));
                }
            }
            for (at, image) in images.images.iter().enumerate() {
                let selected = images.chosen == Some(at);
                let item = ui.selectable_label(selected, &image.label);
                focus_ring(ui, &item);
                if item.clicked() {
                    closed = true;
                    ui.close();
                    if !selected {
                        edit(BiosEdit::ChooseCandidate(row.key, image.path.clone()));
                    }
                }
            }
        })
        .response;
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(t!("settings-bios-image-for", slot = slot));
        node.set_value(current.as_str());
    });
    focus_ring(ui, &response);
    if closed {
        response.request_focus();
        ui.ctx().request_repaint();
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
    let _ = button_response(ui, egui::Button::new(text), name, enabled, action);
}

fn button_response(
    ui: &mut Ui,
    button: egui::Button<'_>,
    name: &str,
    enabled: bool,
    action: impl FnOnce(),
) -> egui::Response {
    let response = ui.add_enabled(enabled, button);
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    focus_ring(ui, &response);
    if response.clicked() {
        action();
    }
    response
}

// SPDX-License-Identifier: MPL-2.0
//! The global settings' Libretro cores page.
//!
//! Pure view model and edits only: no dependency on `top-libretro-host`,
//! `top-libretro-abi`, or `top-runtime`.

use std::path::PathBuf;

use egui::{Align, ComboBox, IdSalt, Key, Label, Layout, RichText, Ui, accesskit::Live, vec2};
use top_i18n::t;

use super::{SettingsEdit, focus_ring};
use crate::design::{self, DARK, Tone, space, text};

/// One discovered libretro core shown on the Libretro cores page and in the core picker.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LibretroCoreRow {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub version: String,
    pub system_name: String,
    pub extensions: Vec<String>,
    pub supports_no_game: bool,
    pub needs_fullpath: bool,
    pub has_info: bool,
    pub path: PathBuf,
    pub firmware_summary: Option<String>,
    pub status_note: Option<String>,
}

/// Mapping from a ROM file extension to a preferred libretro core path (`None` means Auto / Ask).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LibretroExtensionAssoc {
    pub extension: String,
    pub core_path: Option<PathBuf>,
}

/// View model for the Libretro cores settings page.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LibretroSettingsPage {
    pub cores_dirs: Vec<PathBuf>,
    pub default_cores_dir: PathBuf,
    pub cores: Vec<LibretroCoreRow>,
    pub associations: Vec<LibretroExtensionAssoc>,
    pub scanning: bool,
    pub last_error: Option<String>,
}

/// Edits emitted by the Libretro cores settings page.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LibretroSettingsEdit {
    AddCoresFolder,
    RemoveCoresFolder(PathBuf),
    RescanCores,
    LaunchCoreNoGame(PathBuf),
    OpenRomWithCore(PathBuf),
    SetExtensionCore {
        extension: String,
        core_path: Option<PathBuf>,
    },
}

/// Preferred display name for a core row, falling back to `name` then `id`.
#[must_use]
pub(crate) fn core_label(core: &LibretroCoreRow) -> &str {
    if !core.display_name.is_empty() {
        &core.display_name
    } else if !core.name.is_empty() {
        &core.name
    } else {
        &core.id
    }
}

/// Formats a slice of file extensions as a comma-separated list with leading dots.
#[must_use]
pub(crate) fn format_extensions(extensions: &[String]) -> String {
    extensions
        .iter()
        .map(|ext| format!(".{}", ext.trim_start_matches('.')))
        .collect::<Vec<_>>()
        .join(", ")
}

fn core_supports_extension(core: &LibretroCoreRow, extension: &str) -> bool {
    let target = extension.trim_start_matches('.');
    core.extensions
        .iter()
        .any(|ext| ext.trim_start_matches('.').eq_ignore_ascii_case(target))
}

pub(super) fn draw(ui: &mut Ui, model: &LibretroSettingsPage, edits: &mut Vec<SettingsEdit>) {
    ui.label(text::title(t!("settings-page-libretro")));
    ui.label(text::help(t!("settings-libretro-intro")));

    if let Some(error) = &model.last_error {
        let response = ui.label(RichText::new(error).color(DARK.danger_text));
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
    }
    if model.scanning {
        let response =
            ui.label(RichText::new(t!("settings-libretro-scanning")).color(DARK.accent_text));
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
    }

    draw_folders(ui, model, edits);
    draw_cores(ui, model, edits);
    draw_associations(ui, model, edits);
}

fn draw_folders(ui: &mut Ui, model: &LibretroSettingsPage, edits: &mut Vec<SettingsEdit>) {
    design::divider(ui, space::SM);
    ui.label(text::section(t!("settings-libretro-folders-heading")));
    if !model.default_cores_dir.as_os_str().is_empty() {
        let default_path = model.default_cores_dir.display().to_string();
        ui.label(text::help(t!(
            "settings-libretro-default-dir",
            path = default_path.as_str()
        )));
    }
    if model.cores_dirs.is_empty() {
        ui.label(text::help(t!("settings-libretro-no-folders")));
    }
    for dir in &model.cores_dirs {
        let dir_text = dir.display().to_string();
        let scope = egui::UiBuilder::new()
            .scope_id(ui.make_persistent_id(("libretro cores dir", &dir_text)));
        ui.scope_builder(scope, |ui| {
            ui.horizontal(|ui| {
                let remove_width = 88.;
                let text_width = (ui.available_width() - remove_width - space::MD).max(0.);
                ui.allocate_ui_with_layout(
                    vec2(text_width, 0.),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(text_width);
                        ui.add(Label::new(text::mono(&dir_text)).truncate());
                    },
                );
                let remove_label = t!("settings-libretro-remove-folder");
                let remove = ui.add(design::Button::secondary(&remove_label).small());
                ui.ctx().accesskit_node_builder(remove.id, |node| {
                    node.set_label(t!(
                        "settings-libretro-remove-folder-for",
                        path = dir_text.as_str()
                    ));
                });
                focus_ring(ui, &remove);
                if remove.clicked() {
                    edits.push(SettingsEdit::Libretro(
                        LibretroSettingsEdit::RemoveCoresFolder(dir.clone()),
                    ));
                }
            });
        });
    }

    ui.add_space(space::SM);
    ui.horizontal_wrapped(|ui| {
        let add_label = t!("settings-libretro-add-folder");
        let add = ui.add(design::Button::secondary(&add_label));
        focus_ring(ui, &add);
        if add.clicked() {
            edits.push(SettingsEdit::Libretro(LibretroSettingsEdit::AddCoresFolder));
        }

        let rescan_label = if model.scanning {
            t!("settings-libretro-scanning")
        } else {
            t!("settings-libretro-rescan")
        };
        let rescan = ui.add_enabled(!model.scanning, design::Button::secondary(&rescan_label));
        ui.ctx().accesskit_node_builder(rescan.id, |node| {
            node.set_label(if model.scanning {
                t!("settings-libretro-rescan-scanning")
            } else {
                t!("settings-libretro-rescan")
            });
        });
        focus_ring(ui, &rescan);
        if rescan.clicked() {
            edits.push(SettingsEdit::Libretro(LibretroSettingsEdit::RescanCores));
        }
    });
}

fn draw_cores(ui: &mut Ui, model: &LibretroSettingsPage, edits: &mut Vec<SettingsEdit>) {
    design::divider(ui, space::SM);
    ui.label(text::section(t!("settings-libretro-cores-heading")));
    if model.cores.is_empty() {
        ui.label(text::help(t!("settings-libretro-no-cores")));
        return;
    }

    for core in &model.cores {
        ui.push_id(&core.path, |ui| {
            design::card().show(ui, |ui| {
                draw_core_card(ui, core, edits);
            });
        });
        ui.add_space(space::XS);
    }
}

fn draw_core_card(ui: &mut Ui, core: &LibretroCoreRow, edits: &mut Vec<SettingsEdit>) {
    let label = core_label(core);
    ui.horizontal_wrapped(|ui| {
        ui.label(text::label(label));
        if !core.version.is_empty() {
            ui.label(text::help(&core.version));
        }
        if !core.system_name.is_empty() {
            let _ = design::Chip::new(&core.system_name, Tone::Neutral)
                .small()
                .show(ui);
        }
        if core.has_info {
            let _ = design::Chip::new(&t!("settings-libretro-info-badge"), Tone::Success)
                .small()
                .show(ui);
        } else {
            let _ = design::Chip::new(&t!("settings-libretro-no-info-badge"), Tone::Warning)
                .small()
                .show(ui);
        }
    });

    if !core.extensions.is_empty() {
        let extensions = format_extensions(&core.extensions);
        ui.label(text::help(t!(
            "settings-libretro-extensions",
            extensions = extensions.as_str()
        )));
    }
    if let Some(summary) = &core.firmware_summary {
        ui.label(text::help(t!(
            "settings-libretro-firmware",
            summary = summary.as_str()
        )));
    }
    if let Some(note) = &core.status_note {
        ui.label(RichText::new(note).color(DARK.warning_text));
    }
    let path_text = core.path.display().to_string();
    ui.add(Label::new(text::mono(path_text)).truncate());

    ui.add_space(space::XS);
    ui.horizontal_wrapped(|ui| {
        if core.supports_no_game {
            let launch_label = t!("settings-libretro-launch");
            let launch = ui.add(design::Button::primary(&launch_label).small());
            ui.ctx().accesskit_node_builder(launch.id, |node| {
                node.set_label(t!("settings-libretro-launch-for", core = label));
            });
            focus_ring(ui, &launch);
            if launch.clicked() {
                edits.push(SettingsEdit::Libretro(
                    LibretroSettingsEdit::LaunchCoreNoGame(core.path.clone()),
                ));
            }
        }

        let open_label = t!("settings-libretro-open-rom");
        let open = ui.add(design::Button::secondary(&open_label).small());
        ui.ctx().accesskit_node_builder(open.id, |node| {
            node.set_label(t!("settings-libretro-open-rom-for", core = label));
        });
        focus_ring(ui, &open);
        if open.clicked() {
            edits.push(SettingsEdit::Libretro(
                LibretroSettingsEdit::OpenRomWithCore(core.path.clone()),
            ));
        }
    });
}

fn draw_associations(ui: &mut Ui, model: &LibretroSettingsPage, edits: &mut Vec<SettingsEdit>) {
    design::divider(ui, space::SM);
    ui.label(text::section(t!("settings-libretro-assoc-heading")));
    ui.label(text::help(t!("settings-libretro-assoc-help")));
    if model.associations.is_empty() {
        ui.label(text::help(t!("settings-libretro-no-assoc")));
        return;
    }

    let auto_label = t!("settings-libretro-assoc-auto");
    for assoc in &model.associations {
        draw_association_row(ui, model, assoc, &auto_label, edits);
    }
}

fn draw_association_row(
    ui: &mut Ui,
    model: &LibretroSettingsPage,
    assoc: &LibretroExtensionAssoc,
    auto_label: &str,
    edits: &mut Vec<SettingsEdit>,
) {
    let ext_display = format!(".{}", assoc.extension.trim_start_matches('.'));
    ui.push_id(("libretro assoc", &assoc.extension), |ui| {
        ui.horizontal(|ui| {
            let ext_label = ui.add_sized(vec2(72., 0.), Label::new(text::mono(&ext_display)));
            let selected_text = assoc.core_path.as_ref().map_or_else(
                || auto_label.to_owned(),
                |path| {
                    model
                        .cores
                        .iter()
                        .find(|core| core.path == *path)
                        .map_or_else(
                            || path.display().to_string(),
                            |core| core_label(core).to_owned(),
                        )
                },
            );

            let matching: Vec<&LibretroCoreRow> = model
                .cores
                .iter()
                .filter(|core| core_supports_extension(core, &assoc.extension))
                .collect();
            let candidates: Vec<&LibretroCoreRow> = if matching.is_empty() {
                model.cores.iter().collect()
            } else {
                matching
            };

            let salt = ("libretro ext", assoc.extension.as_str());
            let cancel = ComboBox::is_open(ui.ctx(), ui.make_persistent_id(IdSalt::new(salt)))
                && ui.input(|input| input.key_pressed(Key::Escape));
            let mut picked: Option<Option<PathBuf>> = None;
            let combo = ComboBox::from_id_salt(salt)
                .width((ui.available_width() - space::MD).clamp(140., 300.))
                .truncate()
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    let is_auto = assoc.core_path.is_none();
                    let auto_item = ui.selectable_label(is_auto, auto_label);
                    focus_ring(ui, &auto_item);
                    if auto_item.clicked() {
                        if !is_auto {
                            picked = Some(None);
                        }
                        ui.close();
                        return true;
                    }
                    for core in &candidates {
                        let is_selected = assoc.core_path.as_deref() == Some(core.path.as_path());
                        let item = ui.selectable_label(is_selected, core_label(core));
                        focus_ring(ui, &item);
                        if item.clicked() {
                            if !is_selected {
                                picked = Some(Some(core.path.clone()));
                            }
                            ui.close();
                            return true;
                        }
                    }
                    false
                });
            let response = combo.response.labelled_by(ext_label.id);
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_label(t!(
                    "settings-libretro-assoc-for",
                    extension = ext_display.as_str()
                ));
            });
            if combo.inner == Some(true) || cancel {
                response.request_focus();
                ui.ctx().request_repaint();
            }
            focus_ring(ui, &response);
            if let Some(core_path) = picked {
                edits.push(SettingsEdit::Libretro(
                    LibretroSettingsEdit::SetExtensionCore {
                        extension: assoc.extension.clone(),
                        core_path,
                    },
                ));
            }
        });
    });
}

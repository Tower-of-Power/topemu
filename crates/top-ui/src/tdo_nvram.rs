// SPDX-License-Identifier: MPL-2.0
//! Management of confirmed 3DO profile saves.

use std::path::Path;

use egui::{Button, Id, Ui, Window};
use top_host_api::{TdoNvramStatus, TdoNvramView};
use top_i18n::t;

pub struct Model<'a> {
    pub path: &'a Path,
    pub image: Option<TdoNvramView>,
    pub error: Option<&'a str>,
    pub in_use: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Reload,
    Export(usize),
    Delete(usize),
}

/// Draw a confirmed profile disk and return the user's requested operation.
#[must_use]
pub fn draw(
    ui: &Ui,
    model: Model<'_>,
    open: &mut bool,
    confirm: &mut Option<usize>,
) -> Option<Action> {
    let mut action = None;
    Window::new(t!("tdo-nvram"))
        .id(Id::unique("3do profile NVRAM"))
        .open(open)
        .vscroll(true)
        .show(ui.ctx(), |ui| {
            ui.label(model.path.display().to_string());
            if let Some(error) = model.error {
                ui.label(error);
            }
            if ui.button(t!("tdo-nvram-reload")).clicked() {
                action = Some(Action::Reload);
            }
            if model.in_use {
                ui.label(t!("tdo-nvram-in-use"));
            }
            if let Some(volume) = model.image {
                action = draw_volume(ui, volume, model.in_use, confirm).or(action);
            } else {
                ui.label(t!("tdo-nvram-empty"));
            }
        });
    action
}

fn draw_volume(
    ui: &mut Ui,
    volume: TdoNvramView,
    in_use: bool,
    confirm: &mut Option<usize>,
) -> Option<Action> {
    if volume.status != TdoNvramStatus::Valid {
        ui.label(t!("tdo-nvram-invalid"));
        return None;
    }
    let mut action = None;
    ui.label(t!(
        "tdo-nvram-free",
        bytes = volume.free_bytes.unwrap_or_default().to_string()
    ));
    for file in volume.files {
        let offset = file.block.offset;
        ui.push_id(offset, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(t!(
                    "tdo-nvram-file",
                    name = file.name,
                    bytes = file.byte_len.to_string()
                ));
                if ui.button(t!("tdo-nvram-export")).clicked() {
                    action = Some(Action::Export(offset));
                }
                let deleting = *confirm == Some(offset);
                let label = if deleting {
                    t!("tdo-nvram-confirm")
                } else {
                    t!("tdo-nvram-delete")
                };
                if ui.add_enabled(!in_use, Button::new(label)).clicked() {
                    if deleting {
                        *confirm = None;
                        action = Some(Action::Delete(offset));
                    } else {
                        *confirm = Some(offset);
                    }
                }
            })
        });
    }
    action
}

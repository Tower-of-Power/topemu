// SPDX-License-Identifier: MPL-2.0
//! Modal picker for choosing which libretro core launches a ROM file.
//!
//! Pure view model only: no dependency on `top-libretro-host`,
//! `top-libretro-abi`, or `top-runtime`.

use std::path::PathBuf;

use egui::{Align, Button, Checkbox, Label, Layout, Role, ScrollArea, Sense, Ui, vec2};
use top_i18n::t;

use crate::design::{self, size, space, text};
use crate::settings::{LibretroCoreRow, core_label, format_extensions};

/// Data drawn by [`LibretroPickerWindow`].
#[derive(Clone, Debug)]
pub struct LibretroPickerModel<'a> {
    pub rom_title: &'a str,
    pub extension: &'a str,
    pub cores: &'a [LibretroCoreRow],
    pub default_remember: bool,
}

/// Choice returned by [`LibretroPickerWindow::show`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LibretroPickerAnswer {
    Choose {
        core_path: PathBuf,
        remember_for_extension: bool,
    },
    BrowseCore,
    Cancel,
}

struct OpenPicker {
    selected: usize,
    remember: Option<bool>,
    first_pass: bool,
}

/// Modal dialog that lets the user choose a libretro core for a ROM file.
#[derive(Default)]
pub struct LibretroPickerWindow {
    open: Option<OpenPicker>,
}

impl LibretroPickerWindow {
    /// Opens the picker, resetting selection to the first core.
    pub fn open(&mut self) {
        self.open = Some(OpenPicker {
            selected: 0,
            remember: None,
            first_pass: true,
        });
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Closes the picker without emitting an answer.
    pub fn close(&mut self) {
        self.open = None;
    }

    /// Draws the picker modal when open and returns any answer chosen this pass.
    pub fn show(
        &mut self,
        ui: &Ui,
        model: &LibretroPickerModel<'_>,
    ) -> Option<LibretroPickerAnswer> {
        let open = self.open.as_mut()?;
        if open.selected >= model.cores.len() {
            open.selected = 0;
        }
        let mut remember = open.remember.unwrap_or(model.default_remember);

        let id = ui.make_persistent_id("libretro core picker");
        let title = t!("dialog-libretro-picker-title", title = model.rom_title);
        let mut answer = None;

        let shown = design::modal(id).show(ui.ctx(), |ui| {
            ui.ctx().accesskit_node_builder(id, |node| {
                node.set_role(Role::Dialog);
                node.set_label(title.as_str());
                node.set_modal();
            });
            design::comfortable(ui);
            let width = (ui.ctx().content_rect().width() - 56.).clamp(0., 560.);
            ui.set_width(width);

            answer = draw_picker_body(ui, model, &title, open, &mut remember);
        });
        open.remember = Some(remember);

        if answer.is_none() && shown.should_close() {
            answer = Some(LibretroPickerAnswer::Cancel);
        }
        if answer.is_some() {
            self.open = None;
            ui.ctx().request_repaint();
        }
        answer
    }
}

fn draw_picker_body(
    ui: &mut Ui,
    model: &LibretroPickerModel<'_>,
    title: &str,
    open: &mut OpenPicker,
    remember: &mut bool,
) -> Option<LibretroPickerAnswer> {
    let ext = model.extension.trim_start_matches('.');
    ui.add(Label::new(text::heading(title)).wrap());
    let subtitle = if ext.is_empty() {
        t!("dialog-libretro-picker-subtitle-generic")
    } else {
        t!("dialog-libretro-picker-subtitle", extension = ext)
    };
    ui.add(Label::new(text::help(subtitle)).wrap());
    ui.add_space(space::SM);

    let mut double_clicked = false;
    if model.cores.is_empty() {
        ui.add(Label::new(text::help(t!("dialog-libretro-picker-empty"))).wrap());
    } else {
        ScrollArea::vertical()
            .id_salt("libretro core picker list")
            .max_height(280.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (index, core) in model.cores.iter().enumerate() {
                    let selected = index == open.selected;
                    let (picked, activated) = draw_core_row(ui, core, selected);
                    if picked {
                        open.selected = index;
                    }
                    if activated {
                        open.selected = index;
                        double_clicked = true;
                    }
                }
            });
    }

    if !ext.is_empty() {
        ui.add_space(space::SM);
        let remember_label = t!("dialog-libretro-picker-remember", extension = ext);
        let checkbox = ui.add(Checkbox::new(&mut *remember, remember_label));
        design::focus_ring(ui, &checkbox);
    }

    design::divider(ui, space::SM);

    let mut answer = None;
    let row_layout = Layout::right_to_left(Align::Center).with_main_wrap(true);
    let line = vec2(ui.available_width(), size::CONTROL);
    ui.allocate_ui_with_layout(line, row_layout, |ui| {
        let launch_label = t!("dialog-libretro-picker-launch");
        let can_launch = !model.cores.is_empty();
        let launch_id = ui.next_auto_id();
        if open.first_pass && !ui.is_sizing_pass() && can_launch {
            ui.memory_mut(|m| m.request_focus(launch_id));
            open.first_pass = false;
        }
        let launch = ui.add_enabled(can_launch, design::Button::primary(&launch_label));
        design::focus_ring(ui, &launch);

        let cancel_label = t!("dialog-cancel");
        let cancel = ui.add(design::Button::secondary(&cancel_label));
        design::focus_ring(ui, &cancel);

        let browse_label = t!("dialog-libretro-picker-browse");
        let browse_id = ui.next_auto_id();
        if open.first_pass && !ui.is_sizing_pass() && !can_launch {
            ui.memory_mut(|m| m.request_focus(browse_id));
            open.first_pass = false;
        }
        let browse = ui.add(design::Button::secondary(&browse_label));
        design::focus_ring(ui, &browse);

        if cancel.clicked() {
            answer = Some(LibretroPickerAnswer::Cancel);
        } else if browse.clicked() {
            answer = Some(LibretroPickerAnswer::BrowseCore);
        } else if (launch.clicked() || double_clicked)
            && let Some(core) = model.cores.get(open.selected)
        {
            answer = Some(LibretroPickerAnswer::Choose {
                core_path: core.path.clone(),
                remember_for_extension: !ext.is_empty() && *remember,
            });
        }
    });
    answer
}

/// Draws one selectable core row.
/// Returns `(selected_now, double_clicked)`.
fn draw_core_row(ui: &mut Ui, core: &LibretroCoreRow, selected: bool) -> (bool, bool) {
    let label = core_label(core);
    let primary = if core.version.is_empty() {
        label.to_owned()
    } else {
        format!("{label} ({})", core.version)
    };
    let mut details = Vec::new();
    if !core.system_name.is_empty() {
        details.push(core.system_name.clone());
    }
    if !core.extensions.is_empty() {
        details.push(format_extensions(&core.extensions));
    }
    let detail = details.join(" · ");

    let response = ui
        .push_id(("picker core", &core.path), |ui| {
            let mut button = Button::selectable(selected, primary.as_str())
                .min_size(vec2(ui.available_width(), size::CONTROL))
                .truncate()
                .sense(Sense::click());
            if !core.system_name.is_empty() {
                button = button.shortcut_text(core.system_name.as_str());
            }
            let response = ui.add(button);
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_role(Role::Button);
                node.set_label(primary.as_str());
                node.set_selected(selected);
                if !detail.is_empty() {
                    node.set_description(detail.as_str());
                }
            });
            design::focus_ring(ui, &response);
            if !core.extensions.is_empty() {
                ui.add(Label::new(text::help(format_extensions(&core.extensions))).truncate());
            }
            ui.add_space(space::XXS);
            response
        })
        .inner;

    if response.clicked() {
        response.request_focus();
    }
    (
        response.clicked() || response.has_focus(),
        response.double_clicked(),
    )
}

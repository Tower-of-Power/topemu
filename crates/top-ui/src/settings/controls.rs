// SPDX-License-Identifier: MPL-2.0
//! The Controls page: what each pad button answers to, globally or for one
//! game (Q95), and the Hotkeys page (Q96).
//!
//! A row is chosen with a click, Enter or Space, and then the next key or
//! controller button the shell sees becomes its binding; Escape cancels and
//! Delete clears the row. The page never reads a binding from a text field:
//! the shell captures the physical control from its device layer and calls
//! [`SettingsWindow::finish_capture`](super::SettingsWindow::finish_capture).
use egui::{
    Align, Align2, Button, Color32, CornerRadius, Event, FontId, Layout, RichText, Role, Sense,
    Stroke, StrokeKind, TextWrapMode, Ui, WidgetInfo, WidgetText, accesskit, accesskit::Live, pos2,
    vec2,
};
use std::fmt::Write as _;

use super::{SettingsEdit, focus_ring, keep_in_view};

/// One port's rows, as the shell names them.
#[derive(Clone, Debug)]
pub struct PortBindings {
    /// "Port 1".
    pub title: String,
    /// The schema option that picks the port's device (3-button pad,
    /// 6-button pad, none), drawn above the rows as its settings row is.
    pub device: Option<String>,
    pub rows: Vec<BindingRow>,
}

#[derive(Clone, Debug, Default)]
pub struct BindingRow {
    /// The pad button's name: "Up", "A", "Start".
    pub action: String,
    /// Every key that presses it, joined by the shell, or `None`.
    pub keyboard: Option<String>,
    /// Every controller button that presses it, or `None`.
    pub controller: Option<String>,
    /// A conflict the player should know about, as a sentence: the key is
    /// also a hotkey, or also presses another button.
    pub warning: Option<String>,
    /// The port's device has no such button (X, Y, Z and Mode on a
    /// 3-button pad). The row stays editable and is drawn quieter.
    pub inactive: bool,
    /// In a game's settings: the global row this one overrides, as the
    /// shell words it ("S, Controller 1 West"). `None` is inherited.
    pub overrides: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ControlsPage {
    pub catalog: DeviceCatalog,
    pub ports: Vec<PortBindings>,
    pub options: Vec<top_host_api::OptionDef>,
    /// Global controls can choose which system's bindings are shown.
    pub layouts: Option<(&'static [&'static str], usize)>,
}

#[derive(Clone, Debug, Default)]
pub struct DeviceCatalog {
    pub ports: Vec<usize>,
    pub port: usize,
    pub choices: Vec<(&'static str, &'static str)>,
    pub selected: Option<PortBindings>,
}

/// Capture target for the selected device and port.
pub const PROFILE_BINDINGS: usize = usize::MAX;

/// The row a capture is for: indexes into [`ControlsPage::ports`] and its
/// rows. The game is [`SettingsWindow::game`](super::SettingsWindow::game).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BindingTarget {
    pub port: usize,
    pub row: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BindingEdit {
    SelectLayout(usize),
    SelectProfilePort(usize),
    SelectProfile(Option<usize>),
    /// Return the port at this index to its default bindings (global).
    Reset(usize),
    /// Drop one row's override for the game the window is open for.
    UseGlobal(BindingTarget),
    /// Drop every binding override of that game.
    ResetGame,
}

const PROMPT: &str = "Press a key or a controller button. Escape cancels, Delete clears.";

/// What a capture is for: a pad row, or a hotkey by its index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Capture {
    Row(BindingTarget),
    Hotkey(usize),
    RewindController,
}

#[derive(Default)]
pub(super) struct State {
    capture: Option<Capture>,
    /// The last capture's outcome, or the prompt for the current one.
    note: Option<String>,
    /// Swallow the keys of the pass after a capture ended: the press that
    /// ended it reaches the UI in that pass.
    swallow: bool,
    /// The row whose capture ended takes the focus back.
    refocus: Option<Capture>,
}

impl State {
    pub(super) const fn capturing(&self) -> Option<BindingTarget> {
        match self.capture {
            Some(Capture::Row(target)) => Some(target),
            _ => None,
        }
    }

    pub(super) const fn capturing_hotkey(&self) -> Option<usize> {
        match self.capture {
            Some(Capture::Hotkey(index)) => Some(index),
            _ => None,
        }
    }

    pub(super) const fn capturing_rewind_controller(&self) -> bool {
        matches!(self.capture, Some(Capture::RewindController))
    }

    pub(super) fn rewind_controller(&mut self, ui: &mut Ui, binding: Option<&str>) {
        let waiting = self.capturing_rewind_controller();
        let label = if waiting {
            "Press a controller button…"
        } else {
            binding.unwrap_or("None")
        };
        let response = ui.add(
            Button::new(())
                .left_text(RichText::new("Rewind (controller)").strong())
                .right_text(label)
                .selected(waiting)
                .min_size(vec2(ui.available_width(), 28.)),
        );
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label("Rewind (controller)");
            node.set_description(format!("Binding is {label}."));
        });
        if self.refocus == Some(Capture::RewindController) {
            self.refocus = None;
            response.request_focus();
        }
        focus_ring(ui, &response);
        if response.clicked() {
            self.capture = Some(Capture::RewindController);
            self.note = Some("Press a controller button. Escape cancels, Delete clears.".into());
        }
    }

    /// Another page was chosen: nothing is waiting for a control any more.
    pub(super) fn leave(&mut self) {
        if self.capture.take().is_some() {
            self.note = None;
        }
    }

    pub(super) fn finish(&mut self, outcome: String) {
        if let Some(capture) = self.capture.take() {
            self.refocus = Some(capture);
            self.swallow = true;
            self.note = Some(outcome);
        }
    }

    /// While a row waits for its control, no key may move the focus,
    /// activate a button or close the window: each one is the answer.
    /// Returns the keys taken, for a hotkey capture to read.
    pub(super) fn swallow_keys(&mut self, ui: &Ui) -> Vec<Event> {
        if self.capture.is_none() && !std::mem::take(&mut self.swallow) {
            return Vec::new();
        }
        let mut taken = Vec::new();
        ui.input_mut(|input| {
            input.events.retain(|event| {
                let key = matches!(event, Event::Key { .. } | Event::Text(_) | Event::Ime(_));
                if key {
                    taken.push(event.clone());
                }
                !key
            });
        });
        taken
    }

    pub(super) fn note(&self, ui: &mut Ui) {
        // One live region for the prompt and the outcome, so a screen
        // reader hears both without leaving the row.
        if let Some(note) = &self.note {
            let label = ui.label(RichText::new(note).strong());
            ui.ctx()
                .accesskit_node_builder(label.id, |node| node.set_live(Live::Polite));
        }
    }

    pub(super) fn catalog(
        &mut self,
        ui: &mut Ui,
        catalog: &DeviceCatalog,
        game: bool,
        edits: &mut Vec<SettingsEdit>,
    ) {
        if catalog.choices.is_empty() {
            return;
        }
        let title = catalog
            .selected
            .as_ref()
            .map_or("Choose a device", |port| port.title.as_str());
        ui.horizontal(|ui| {
            let label = ui.label("Configure device");
            let response = egui::ComboBox::from_id_salt("input device profile")
                .selected_text(title)
                .show_ui(ui, |ui| {
                    let mut group = "";
                    for (index, &(section, name)) in catalog.choices.iter().enumerate() {
                        if section != group {
                            ui.label(RichText::new(section).strong());
                            group = section;
                        }
                        if ui.selectable_label(name == title, name).clicked() {
                            self.leave();
                            edits.push(SettingsEdit::Binding(BindingEdit::SelectProfile(Some(
                                index,
                            ))));
                        }
                    }
                })
                .response
                .labelled_by(label.id);
            focus_ring(ui, &response);
        });
        if let Some(port) = &catalog.selected {
            if catalog.ports.len() > 1 {
                ui.horizontal(|ui| {
                    for &index in &catalog.ports {
                        if ui
                            .selectable_label(index == catalog.port, format!("Port {}", index + 1))
                            .clicked()
                        {
                            self.leave();
                            edits
                                .push(SettingsEdit::Binding(BindingEdit::SelectProfilePort(index)));
                        }
                    }
                });
            } else if let Some(index) = catalog.ports.first() {
                ui.label(format!("Port {}", index + 1));
            }
            self.port(ui, PROFILE_BINDINGS, port, game, edits);
            if ui.button("Back to port assignments").clicked() {
                self.leave();
                edits.push(SettingsEdit::Binding(BindingEdit::SelectProfile(None)));
            }
        }
    }

    pub(super) fn choose_layout(
        &mut self,
        ui: &mut Ui,
        page: &ControlsPage,
        edits: &mut Vec<SettingsEdit>,
    ) {
        if let Some((layouts, selected)) = page.layouts {
            ui.horizontal(|ui| {
                let label = ui.label("System");
                let response = egui::ComboBox::from_id_salt("controls system")
                    .selected_text(layouts[selected])
                    .show_ui(ui, |ui| {
                        for (index, &name) in layouts.iter().enumerate() {
                            if ui.selectable_label(index == selected, name).clicked() {
                                self.leave();
                                edits.push(SettingsEdit::Binding(BindingEdit::SelectLayout(index)));
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
                focus_ring(ui, &response);
            });
        }
    }

    /// One port's table, under its device row. `game` is true in a game's
    /// settings, where each row inherits or overrides the global one.
    pub(super) fn port(
        &mut self,
        ui: &mut Ui,
        port: usize,
        bindings: &PortBindings,
        game: bool,
        edits: &mut Vec<SettingsEdit>,
    ) {
        ui.push_id(("port", port), |ui| {
            if !game {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let reset = ui.button("Reset to defaults");
                        ui.ctx().accesskit_node_builder(reset.id, |node| {
                            node.set_label(format!("Reset {} to defaults", bindings.title));
                        });
                        focus_ring(ui, &reset);
                        if reset.clicked() {
                            self.capture = None;
                            self.note =
                                Some(format!("{} uses its default bindings.", bindings.title));
                            edits.push(SettingsEdit::Binding(BindingEdit::Reset(port)));
                        }
                    });
                });
            }
            let widths = columns(ui.available_width(), game);
            header(ui, &widths, game);
            for (row, binding) in bindings.rows.iter().enumerate() {
                let target = BindingTarget { port, row };
                let response = self.row(ui, &bindings.title, binding, target, &widths, edits);
                if response.clicked() {
                    self.capture = Some(Capture::Row(target));
                    let prompt = if port == PROFILE_BINDINGS && bindings.title == "SC-3000 keyboard" && binding.action == "Reset" {
                        "Press a key or controller button. Delete binds SC Reset, Backspace clears, Escape cancels."
                    } else { PROMPT };
                    self.note = Some(format!(
                        "{prompt} Binding {} on {}.",
                        binding.action,
                        bindings.title.to_lowercase()
                    ));
                    ui.ctx().request_repaint();
                }
                if let Some(warning) = &binding.warning {
                    ui.horizontal(|ui| {
                        ui.add_space(widths[0]);
                        ui.label(RichText::new(warning).color(ui.visuals().warn_fg_color));
                    });
                }
            }
        });
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        port: &str,
        binding: &BindingRow,
        target: BindingTarget,
        widths: &[f32; 4],
        edits: &mut Vec<SettingsEdit>,
    ) -> egui::Response {
        let width: f32 = widths[..3].iter().sum();
        let mut response = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            response = Some(self.cells(ui, port, binding, target, width, widths));
            if widths[3] > 0. {
                ui.allocate_ui_with_layout(
                    vec2(widths[3], 28.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add_space(6.);
                        match &binding.overrides {
                            None => {
                                ui.label(RichText::new("Global").weak());
                            }
                            Some(global) => {
                                let button = ui.button("Use global");
                                let row = format!("{} on {}", binding.action, port.to_lowercase());
                                ui.ctx().accesskit_node_builder(button.id, |node| {
                                    node.set_label(format!("Use global for {row}"));
                                    node.set_description(format!("Global: {global}."));
                                });
                                focus_ring(ui, &button);
                                if button.clicked() {
                                    edits.push(SettingsEdit::Binding(BindingEdit::UseGlobal(
                                        target,
                                    )));
                                }
                            }
                        }
                    },
                );
            }
        });
        response.expect("drawn")
    }

    #[allow(clippy::too_many_lines)] // One row's cells and its accessible text.
    fn cells(
        &mut self,
        ui: &mut Ui,
        port: &str,
        binding: &BindingRow,
        target: BindingTarget,
        width: f32,
        widths: &[f32; 4],
    ) -> egui::Response {
        let (id, rect) = ui.allocate_space(vec2(width, 28.));
        let response = ui.interact(rect, id, Sense::click());
        if self.refocus == Some(Capture::Row(target)) {
            self.refocus = None;
            response.request_focus();
        }
        // Tab, the arrows or a pad moved the focus here: bring the row into
        // view before the visibility check below skips painting it.
        keep_in_view(ui, &response);
        let waiting = self.capture == Some(Capture::Row(target));
        let keyboard = binding.keyboard.as_deref().unwrap_or("None");
        let controller = binding.controller.as_deref().unwrap_or("None");
        let label = format!("{} on {}", binding.action, port.to_lowercase());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &label));
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_description(if waiting {
                PROMPT.to_owned()
            } else {
                let mut text = format!("Keyboard: {keyboard}. Controller: {controller}.");
                if binding.inactive {
                    text.push_str(" The 6-button pad only.");
                }
                match &binding.overrides {
                    Some(global) => {
                        let _ = write!(text, " This game's own. Global: {global}.");
                    }
                    None if widths[3] > 0. => text.push_str(" From the global settings."),
                    None => {}
                }
                if let Some(warning) = &binding.warning {
                    text.push(' ');
                    text.push_str(warning);
                }
                text
            });
            if waiting {
                node.set_busy();
            }
            node.add_action(accesskit::Action::Focus);
        });
        if !ui.is_rect_visible(rect) {
            return response;
        }

        let visuals = ui.visuals();
        let painter = ui.painter();
        let focused = response.has_focus();
        let fill = if waiting || focused {
            visuals.selection.bg_fill
        } else if response.hovered() {
            visuals.widgets.hovered.weak_bg_fill
        } else if target.row.is_multiple_of(2) {
            visuals.faint_bg_color
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(rect, CornerRadius::ZERO, fill);
        if focused || waiting {
            painter.rect_stroke(
                rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, visuals.selection.stroke.color),
                StrokeKind::Inside,
            );
        }
        let (strong, text, absent) = if focused || waiting {
            let on = visuals.selection.stroke.color;
            (on, on, on.gamma_multiply(0.7))
        } else if binding.inactive {
            let quiet = visuals.weak_text_color();
            (quiet, quiet, quiet)
        } else {
            (
                visuals.strong_text_color(),
                visuals.text_color(),
                visuals.weak_text_color(),
            )
        };
        let tint = |set: bool| if set { text } else { absent };
        let cells: [(&str, Color32, f32); 3] = if waiting {
            [
                (&binding.action, strong, widths[0]),
                (
                    "Press a key or a controller button…",
                    strong,
                    widths[1] + widths[2],
                ),
                ("", text, 0.),
            ]
        } else {
            [
                (&binding.action, strong, widths[0]),
                (keyboard, tint(binding.keyboard.is_some()), widths[1]),
                (controller, tint(binding.controller.is_some()), widths[2]),
            ]
        };
        let mut x = rect.left();
        for (value, color, width) in cells {
            if width > 0. {
                let galley = WidgetText::from(RichText::new(value)).into_galley(
                    ui,
                    Some(TextWrapMode::Truncate),
                    (width - 12.).max(0.),
                    FontId::proportional(14.),
                );
                let at = Align2::LEFT_CENTER
                    .anchor_size(pos2(x + 6., rect.center().y), galley.size())
                    .min;
                painter.galley(at, galley, color);
            }
            x += width;
        }
        response
    }

    /// The Hotkeys page's table: one row per action, captured from the
    /// keyboard as an egui shortcut.
    pub(super) fn hotkeys(&mut self, ui: &mut Ui, rows: &[HotkeyRow]) {
        let widths = [
            (ui.available_width() * 0.5).max(120.),
            ui.available_width() * 0.5,
        ];
        for (index, hotkey) in rows.iter().enumerate() {
            let waiting = self.capture == Some(Capture::Hotkey(index));
            let text = if waiting {
                "Press the new shortcut…".to_owned()
            } else {
                hotkey.key.clone().unwrap_or_else(|| "None".into())
            };
            let response = ui.add(
                egui::Button::new(())
                    .left_text(RichText::new(&hotkey.action).strong())
                    .right_text(text)
                    .selected(waiting)
                    .min_size(vec2(widths[0] + widths[1], 28.)),
            );
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_label(hotkey.action.as_str());
                let mut said = format!("Shortcut: {}.", hotkey.key.as_deref().unwrap_or("none"));
                if let Some(warning) = &hotkey.warning {
                    said.push(' ');
                    said.push_str(warning);
                }
                node.set_description(said);
            });
            if self.refocus == Some(Capture::Hotkey(index)) {
                self.refocus = None;
                response.request_focus();
            }
            focus_ring(ui, &response);
            if response.clicked() {
                self.capture = Some(Capture::Hotkey(index));
                self.note = Some(format!(
                    "Press the new shortcut for {}. Escape cancels, Delete clears.",
                    hotkey.action
                ));
            }
            if let Some(warning) = &hotkey.warning {
                ui.label(RichText::new(warning).color(ui.visuals().warn_fg_color));
            }
        }
    }
}

/// One hotkey action as the Hotkeys page lists it.
#[derive(Clone, Debug)]
pub struct HotkeyRow {
    pub action: String,
    /// The shortcut, as the shell writes it, or `None`.
    pub key: Option<String>,
    /// The key also presses a pad button, as a sentence.
    pub warning: Option<String>,
}

/// The button's name, the keys, the controller buttons, and in a game's
/// settings where the row comes from.
fn columns(width: f32, game: bool) -> [f32; 4] {
    let source = if game { 110. } else { 0. };
    let action = (width * 0.18).clamp(60., 100.);
    let rest = (width - action - source).max(0.);
    [action, rest * 0.45, rest * 0.55, source]
}

fn header(ui: &mut Ui, widths: &[f32; 4], game: bool) {
    // Painted at the rows' column edges, so each title sits over its column.
    let (_, rect) = ui.allocate_space(vec2(widths.iter().sum(), 20.));
    let titles = [
        "Button",
        "Keyboard",
        "Controller",
        if game { "From" } else { "" },
    ];
    let color = ui.visuals().weak_text_color();
    let mut x = rect.left();
    for (title, width) in titles.into_iter().zip(widths) {
        if *width > 0. && !title.is_empty() {
            ui.painter().text(
                pos2(x + 6., rect.center().y),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(13.),
                color,
            );
        }
        x += width;
    }
}

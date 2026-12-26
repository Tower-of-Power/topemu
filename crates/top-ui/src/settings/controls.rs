// SPDX-License-Identifier: MPL-2.0
//! The Controls page: one card per player, what each pad button answers
//! to, globally or for one game (Q95), and the Hotkeys page (Q96).
//!
//! A row is chosen with a click, Enter or Space, and then the next key or
//! controller button the shell sees becomes its binding; Escape cancels and
//! Delete clears the row. The page never reads a binding from a text field:
//! the shell captures the physical control from its device layer and calls
//! [`SettingsWindow::finish_capture`](super::SettingsWindow::finish_capture).
//!
//! Each port is a player card (UX-A10, issue #1225): the controller behind
//! it, "Assign by press", "Swap", "Set up all buttons", the peripheral it
//! configures with a "How to use" card, and the binding rows. Test mode
//! lights the row of the last control pressed. The cards' model lives in
//! [`controls_model`](super::controls_model), shared with the living room.
use egui::{
    Align, Align2, Button, Color32, CornerRadius, Event, FontId, Layout, Rect, RichText, Role,
    ScrollArea, Sense, Stroke, StrokeKind, TextWrapMode, Ui, WidgetInfo, WidgetText, accesskit,
    accesskit::Live, pos2, vec2,
};
use std::fmt::Write as _;
use top_host_api::{DeviceKeys, keys::KeySize};

use super::controls_model::{
    Conflict, ConflictChoice, GuidedSetup, GuidedStep, HowToUse, PeripheralChoice, PlayerCard,
    glyph_family, player_title,
};
use super::{SettingsEdit, Vibration, VibrationEdit, focus_ring, keep_in_view, vibration::Held};
use crate::design::{self, Tone, radius, space, text};
use crate::keypad;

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
#[allow(clippy::struct_excessive_bools)] // Independent facts of one row.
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
    /// Test mode: the last control pressed presses this row.
    pub pressed: bool,
    /// The printed label of the row's controller button on the player's
    /// pad ("A", "×"), drawn as a badge. Visual only: the accessible text
    /// keeps [`Self::controller`]'s positional name.
    pub badge: Option<String>,
    /// The row also takes the move of a stick or a trigger.
    pub analog: bool,
    /// The row offers the adjustments of its control.
    pub adjust: bool,
}

/// Whether a declared keyboard maps host keys by physical position or by the
/// character the host layout produces (ADR-0067 §4.4, H12–H15).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum KeyLayoutChoice {
    #[default]
    Position,
    Character,
}

/// One device's declared keys on the Controls page: a clickable panel above a
/// list of all its keys for screen readers and search (ADR-0067 §7).
#[derive(Clone, Debug)]
pub struct KeySection {
    /// Index into [`ControlsPage::ports`], or [`PROFILE_BINDINGS`] for
    /// [`DeviceCatalog::selected`].
    pub port: usize,
    /// The declaration, used to draw the clickable panel above the list.
    pub device: &'static DeviceKeys,
    /// One row per key in `device.keys`, in declaration order.
    pub rows: Vec<BindingRow>,
    /// Row index in `BindingTarget { port, row }` where `rows[0]` begins.
    pub row_offset: usize,
    /// When the device has non-quick keys (ADR-0067 §4.2 H11), whether typing
    /// mode starts automatically when the game starts. `None` for pure keypads.
    pub typing_start: Option<bool>,
    /// When the device declares a character table (ADR-0067 §4.4 H13), whether
    /// host keys are mapped by position or by character. `None` otherwise.
    pub layout: Option<KeyLayoutChoice>,
    /// The binding row for this device's in-play key picker (ADR-0067 §5.3, §7),
    /// at row index `row_offset + rows.len()`. `None` when the device has no
    /// quick keys.
    pub picker: Option<BindingRow>,
}

#[derive(Clone, Debug, Default)]
pub struct ControlsPage {
    pub catalog: DeviceCatalog,
    pub ports: Vec<PortBindings>,
    pub options: Vec<top_host_api::OptionDef>,
    /// One card per player port, by index into [`Self::ports`]. A port
    /// without a card (the Master System's console buttons) is drawn as a
    /// plain section.
    pub players: Vec<PlayerCard>,
    /// The last capture moved a control away from another row.
    pub conflict: Option<Conflict>,
    /// The strength of the motors, for the sections that have some.
    pub vibration: Vec<Vibration>,
    /// Declared keypads and keyboards of the page, one per device with keys
    /// (ADR-0067 §7).
    pub keys: Vec<KeySection>,
}

/// The peripherals a player card can configure besides its port's own
/// device, and the one being configured.
#[derive(Clone, Debug, Default)]
pub struct DeviceCatalog {
    /// The port whose card shows [`Self::selected`].
    pub port: usize,
    pub choices: Vec<PeripheralChoice>,
    /// The chosen peripheral's rows; captures for them target
    /// [`PROFILE_BINDINGS`].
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
    /// The player card of `port` configures the peripheral at this index in
    /// [`DeviceCatalog::choices`], or its port's own device (`None`).
    SelectPeripheral { port: usize, choice: Option<usize> },
    /// Open the adjustments of this row's control.
    Adjust(BindingTarget),
    /// Return the port at this index to its default bindings (global).
    Reset(usize),
    /// Drop one row's override for the game the window is open for.
    UseGlobal(BindingTarget),
    /// Drop every binding override of that game.
    ResetGame,
    /// The players on these two ports exchange controllers.
    SwapPlayers(usize, usize),
    /// Settle [`ControlsPage::conflict`].
    ResolveConflict(ConflictChoice),
    /// An edit of the row at this index of [`ControlsPage::vibration`].
    Vibration(usize, VibrationEdit),
    /// Toggle **Type when the game starts** (ADR-0067 §4.2 H11) for the keyed
    /// device at `port`.
    SetTypingStart { port: usize, start: bool },
    /// Choose **By position** or **By character** (ADR-0067 §4.4 H12–H15) for
    /// the keyed device at `port`.
    SetKeyLayout {
        port: usize,
        layout: KeyLayoutChoice,
    },
}

/// The note while a row waits for its key or controller button.
fn prompt(analog: bool) -> String {
    if analog {
        top_i18n::t!("controls-capture-prompt-analog")
    } else {
        top_i18n::t!("controls-capture-prompt")
    }
}

/// What a capture is for: a pad row, a hotkey by its index, the rewind
/// button, or a player's controller by the next pad press.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Capture {
    Row(BindingTarget),
    Hotkey(usize),
    RewindController,
    /// "Assign by press": the next controller button pressed plays for the
    /// port at this index.
    AssignPad(usize),
}

/// A button of the guided setup's panel.
#[derive(Clone, Copy)]
enum Guide {
    Back,
    Skip,
    Cancel,
}

#[derive(Default)]
pub(crate) struct State {
    capture: Option<Capture>,
    /// Binding buttons in display order, across all ports in this pass.
    binding_rows: Vec<egui::Id>,
    /// The last capture's outcome, or the prompt for the current one.
    note: Option<String>,
    /// Swallow the keys of the pass after a capture ended: the press that
    /// ended it reaches the UI in that pass.
    swallow: bool,
    /// The row whose capture ended takes the focus back.
    refocus: Option<Capture>,
    /// "Set up all buttons" in progress. Its current row is `capture`.
    guided: Option<GuidedSetup>,
    /// Test mode: every press lights the rows it presses and none moves
    /// the focus. The shell ends it on Escape.
    testing: bool,
    pub(super) vibration: Held,
}

impl State {
    pub(super) const fn owns_input(&self) -> bool {
        self.capture.is_some() || self.testing || self.swallow
    }

    /// Spatial focus can jump from an offscreen binding to the fixed
    /// footer or the library. Follow the table until its first or last row.
    pub(super) fn finish_rows(&mut self, ui: &Ui) {
        let rows = &mut self.binding_rows;
        if !egui::Popup::is_any_open(ui.ctx())
            && let Some(focus) = ui.memory(egui::Memory::focused)
            && let Some(index) = rows.iter().position(|id| *id == focus)
        {
            for (key, step) in [(egui::Key::ArrowUp, -1), (egui::Key::ArrowDown, 1)] {
                if let Some(&next) = index.checked_add_signed(step).and_then(|i| rows.get(i))
                    && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key))
                {
                    ui.memory_mut(|m| {
                        m.move_focus(egui::FocusDirection::None);
                        m.request_focus(next);
                    });
                    ui.ctx().request_repaint();
                    break;
                }
            }
        }
        rows.clear();
    }

    pub(crate) const fn capturing(&self) -> Option<BindingTarget> {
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

    /// The port waiting for "Assign by press".
    pub(crate) const fn assigning_pad(&self) -> Option<usize> {
        match self.capture {
            Some(Capture::AssignPad(port)) => Some(port),
            _ => None,
        }
    }

    pub(crate) const fn testing(&self) -> bool {
        self.testing
    }

    pub(crate) const fn guided(&self) -> Option<&GuidedSetup> {
        self.guided.as_ref()
    }

    pub(super) fn rewind_controller(&mut self, ui: &mut Ui, binding: Option<&str>) {
        let waiting = self.capturing_rewind_controller();
        let label = if waiting {
            top_i18n::t!("controls-rewind-waiting")
        } else {
            binding.map_or_else(|| top_i18n::t!("controls-binding-none"), str::to_owned)
        };
        let name = top_i18n::t!("controls-rewind-controller");
        let response = ui.add(
            Button::new(())
                .left_text(RichText::new(name.as_str()).strong())
                .right_text(label.as_str())
                .selected(waiting)
                .min_size(vec2(ui.available_width(), 28.)),
        );
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(name);
            node.set_description(top_i18n::t!("controls-binding-is", binding = label));
        });
        if self.refocus == Some(Capture::RewindController) {
            self.refocus = None;
            response.request_focus();
        }
        focus_ring(ui, &response);
        if response.clicked() {
            self.capture = Some(Capture::RewindController);
            self.note = Some(top_i18n::t!("controls-rewind-prompt"));
        }
    }

    /// Another page was chosen: nothing is waiting for a control any more.
    pub(crate) fn leave(&mut self) {
        self.guided = None;
        // A capture's prompt or test mode's hint no longer applies.
        let testing = std::mem::take(&mut self.testing);
        if self.capture.take().is_some() || testing {
            self.note = None;
        }
    }

    /// The shell answered the capture. In a guided setup the next row
    /// waits for its control at once.
    pub(crate) fn finish(&mut self, outcome: String) {
        let Some(capture) = self.capture.take() else {
            return;
        };
        self.swallow = true;
        if let Capture::Row(target) = capture
            && let Some(guided) = &mut self.guided
            && guided.target() == Some(target)
        {
            let next = guided.captured();
            self.guide(next, outcome);
            return;
        }
        self.refocus = Some(capture);
        self.note = Some(outcome);
    }

    /// Escape: end the capture, and a guided setup with it. Rows already
    /// set keep their controls.
    pub(crate) fn cancel(&mut self, outcome: String) {
        let guided = self.guided.take().is_some();
        if let Some(capture) = self.capture.take() {
            self.refocus = Some(capture);
            self.swallow = true;
        }
        self.note = Some(if guided {
            top_i18n::t!("controls-guided-cancelled")
        } else {
            outcome
        });
    }

    /// Leave test mode; the key that ended it does not reach the page.
    pub(crate) fn stop_testing(&mut self) {
        if std::mem::take(&mut self.testing) {
            self.swallow = true;
            self.note = Some(top_i18n::t!("controls-test-mode-off"));
        }
    }

    fn guide(&mut self, step: GuidedStep, outcome: String) {
        match step {
            GuidedStep::Capture(target) => {
                self.capture = Some(Capture::Row(target));
                self.note = (!outcome.is_empty()).then_some(outcome);
            }
            GuidedStep::Done { set, skipped } => {
                self.guided = None;
                self.capture = None;
                let done = top_i18n::t!("controls-guided-done", set = set, skipped = skipped);
                self.note = Some(if outcome.is_empty() {
                    done
                } else {
                    format!("{outcome} {done}")
                });
            }
        }
    }

    /// Say `note` in the page's live region, without a capture.
    pub(crate) fn say(&mut self, note: String) {
        self.note = Some(note);
    }

    pub(crate) fn start_testing(&mut self) {
        self.leave();
        self.testing = true;
        self.note = Some(top_i18n::t!("controls-test-mode-hint"));
    }

    pub(crate) fn start_guided(&mut self, port: usize, rows: &[BindingRow]) {
        self.testing = false;
        self.capture = None;
        self.guided = GuidedSetup::new(port, rows);
        if let Some(target) = self.guided.as_ref().and_then(GuidedSetup::target) {
            self.capture = Some(Capture::Row(target));
            self.note = None;
        }
    }

    /// Wait for the control of one row, as clicking it does; `prompt` is
    /// the note shown while waiting.
    pub(crate) fn start_row(&mut self, target: BindingTarget, prompt: String) {
        self.guided = None;
        self.testing = false;
        self.capture = Some(Capture::Row(target));
        self.note = Some(prompt);
    }

    /// The last outcome, or the prompt of the capture waiting now.
    pub(crate) fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// Whether a capture or test mode ended since the last call: the press
    /// that ended it must not also act on the page.
    pub(crate) fn take_swallow(&mut self) -> bool {
        std::mem::take(&mut self.swallow)
    }

    pub(crate) fn start_assign(&mut self, port: usize) {
        self.leave();
        self.capture = Some(Capture::AssignPad(port));
        self.note = Some(top_i18n::t!(
            "controls-assign-listening",
            player = player_title(port)
        ));
    }

    /// While a row waits for its control, no key may move the focus,
    /// activate a button or close the window: each one is the answer.
    /// Test mode takes every key too. Returns the keys taken, for a hotkey
    /// capture to read.
    pub(super) fn swallow_keys(&mut self, ui: &Ui) -> Vec<Event> {
        if self.capture.is_none() && !self.testing && !std::mem::take(&mut self.swallow) {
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

    pub(super) fn show_note(&self, ui: &mut Ui) {
        // One live region for the prompt and the outcome, so a screen
        // reader hears both without leaving the row.
        if let Some(note) = &self.note {
            let label = ui.label(RichText::new(note).strong());
            ui.ctx()
                .accesskit_node_builder(label.id, |node| node.set_live(Live::Polite));
        }
    }

    /// The page's test mode switch: presses light their rows.
    pub(super) fn test_mode(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let label = if self.testing {
                top_i18n::t!("controls-test-mode-stop")
            } else {
                top_i18n::t!("controls-test-mode")
            };
            let button = ui.add(Button::new(label).selected(self.testing));
            focus_ring(ui, &button);
            if button.clicked() {
                if self.testing {
                    self.stop_testing();
                } else {
                    self.start_testing();
                }
            }
        });
    }

    /// The top of a player's card: the player, the controller behind the
    /// port, and what can be done with it. `setup_port` is the capture
    /// target's port for the rows shown ([`PROFILE_BINDINGS`] for a chosen
    /// peripheral).
    pub(super) fn player_header(
        &mut self,
        ui: &mut Ui,
        card: &PlayerCard,
        swap_with: Option<usize>,
        (setup_port, rows): (usize, &[BindingRow]),
        edits: &mut Vec<SettingsEdit>,
    ) {
        let player = card.title();
        ui.horizontal_wrapped(|ui| {
            ui.label(text::label(player.as_str()));
            let line = card.controller();
            ui.label(text::help(line));
            let family = glyph_family(card.glyphs());
            let _ = design::Chip::new(&family, Tone::Neutral).small().show(ui);
            if card.slot.is_some() && !card.connected() {
                let _ =
                    design::Chip::new(&top_i18n::t!("controls-pad-disconnected"), Tone::Warning)
                        .small()
                        .show(ui);
            }
            if card.active {
                let _ = design::Chip::new(&top_i18n::t!("controls-test-pressed"), Tone::Accent)
                    .small()
                    .show(ui);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let waiting = self.capture == Some(Capture::AssignPad(card.port));
            let assign = ui.add(Button::new(top_i18n::t!("controls-assign")).selected(waiting));
            let name = top_i18n::t!("controls-assign-for", player = player.as_str());
            ui.ctx()
                .accesskit_node_builder(assign.id, |node| node.set_label(name.as_str()));
            focus_ring(ui, &assign);
            if assign.clicked() {
                self.start_assign(card.port);
            }
            if let Some(other) = swap_with {
                let swap = ui.button(top_i18n::t!("controls-swap", other = player_title(other)));
                let name = top_i18n::t!(
                    "controls-swap-for",
                    player = player.as_str(),
                    other = player_title(other)
                );
                ui.ctx()
                    .accesskit_node_builder(swap.id, |node| node.set_label(name.as_str()));
                focus_ring(ui, &swap);
                if swap.clicked() {
                    self.leave();
                    edits.push(SettingsEdit::Binding(BindingEdit::SwapPlayers(
                        card.port, other,
                    )));
                }
            }
            let active = rows.iter().any(|row| !row.inactive);
            let guide = ui.add_enabled(active, Button::new(top_i18n::t!("controls-guided-start")));
            let name = top_i18n::t!("controls-guided-start-for", player = player.as_str());
            ui.ctx()
                .accesskit_node_builder(guide.id, |node| node.set_label(name.as_str()));
            focus_ring(ui, &guide);
            if guide.clicked() {
                self.start_guided(setup_port, rows);
            }
        });
    }

    /// The guided setup's prompt and its Back, Skip and Cancel buttons,
    /// under the card of the port it is setting up.
    pub(super) fn guided_panel(&mut self, ui: &mut Ui, port: usize, rows: &[BindingRow]) {
        let Some(guided) = &self.guided else {
            return;
        };
        if guided.port() != port {
            return;
        }
        let (step, total) = guided.progress();
        let action = guided
            .target()
            .and_then(|target| rows.get(target.row))
            .map_or("", |row| row.action.as_str());
        let prompt = top_i18n::t!(
            "controls-guided-step",
            step = step,
            total = total,
            action = action
        );
        let mut choice = None;
        let _ = design::card().show(ui, |ui| {
            let label = ui.label(text::label(prompt.as_str()));
            ui.ctx()
                .accesskit_node_builder(label.id, |node| node.set_live(Live::Polite));
            ui.horizontal(|ui| {
                for (id, which) in [
                    ("controls-guided-back", Guide::Back),
                    ("controls-guided-skip", Guide::Skip),
                    ("controls-guided-cancel", Guide::Cancel),
                ] {
                    let button = ui.button(top_i18n::t!(id));
                    focus_ring(ui, &button);
                    if button.clicked() {
                        choice = Some(which);
                    }
                }
            });
        });
        let Some(guided) = &mut self.guided else {
            return;
        };
        let next = match choice {
            Some(Guide::Back) => guided.back(),
            Some(Guide::Skip) => guided.skip(),
            Some(Guide::Cancel) => {
                self.cancel(String::new());
                return;
            }
            None => return,
        };
        self.guide(next, String::new());
    }

    /// The peripheral the card configures: the port's own device, or one
    /// from the catalogue that plugs into this port.
    pub(super) fn peripheral_picker(
        &mut self,
        ui: &mut Ui,
        port: usize,
        catalog: &DeviceCatalog,
        edits: &mut Vec<SettingsEdit>,
    ) {
        let choices: Vec<(usize, &PeripheralChoice)> = catalog
            .choices
            .iter()
            .enumerate()
            .filter(|(_, choice)| choice.ports.contains(&port))
            .collect();
        if choices.is_empty() {
            return;
        }
        let selected = catalog
            .selected
            .as_ref()
            .filter(|_| catalog.port == port)
            .map(|bindings| bindings.title.as_str());
        let own = top_i18n::t!("controls-peripheral-port-device");
        ui.horizontal(|ui| {
            ui.label(top_i18n::t!("controls-peripheral"));
            let response = egui::ComboBox::from_id_salt(("player peripheral", port))
                .selected_text(selected.unwrap_or(own.as_str()))
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(selected.is_none(), own.as_str())
                        .clicked()
                    {
                        self.leave();
                        edits.push(SettingsEdit::Binding(BindingEdit::SelectPeripheral {
                            port,
                            choice: None,
                        }));
                    }
                    let mut group = "";
                    for &(index, choice) in &choices {
                        if choice.section != group {
                            ui.label(RichText::new(choice.section).strong());
                            group = choice.section;
                        }
                        if ui
                            .selectable_label(selected == Some(choice.name), choice.name)
                            .clicked()
                        {
                            self.leave();
                            edits.push(SettingsEdit::Binding(BindingEdit::SelectPeripheral {
                                port,
                                choice: Some(index),
                            }));
                        }
                    }
                })
                .response;
            let name = top_i18n::t!("controls-peripheral-for", player = player_title(port));
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_label(name.as_str()));
            focus_ring(ui, &response);
        });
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
                self.reset_button(ui, port, &bindings.title, edits);
            }
            self.rows_table(
                ui,
                port,
                &bindings.title,
                &bindings.rows,
                None,
                0,
                game,
                edits,
            );
        });
    }

    /// A device's declared keys: a clickable panel at the top where a click on
    /// a cap starts capture, and a list of every key below (ADR-0067 §7).
    pub(super) fn keys_section(
        &mut self,
        ui: &mut Ui,
        port_title: &str,
        section: &KeySection,
        (game, has_controls): (bool, bool),
        edits: &mut Vec<SettingsEdit>,
    ) {
        ui.push_id(("keys", section.port, section.device.key), |ui| {
            if !has_controls && !game {
                self.reset_button(ui, section.port, port_title, edits);
            }
            if has_controls {
                ui.add_space(space::SM);
                ui.label(text::label(keypad::title(section.device)));
            }
            if let Some(mut start) = section.typing_start {
                let toggle = ui.checkbox(&mut start, top_i18n::t!("controls-type-on-start"));
                focus_ring(ui, &toggle);
                if toggle.changed() {
                    edits.push(SettingsEdit::Binding(BindingEdit::SetTypingStart {
                        port: section.port,
                        start,
                    }));
                }
                ui.add_space(space::XS);
            }
            if let Some(layout) = section.layout {
                let mut selected = layout;
                let label = top_i18n::t!("controls-key-layout");
                let text_for = |choice| match choice {
                    KeyLayoutChoice::Position => top_i18n::t!("controls-key-layout-position"),
                    KeyLayoutChoice::Character => top_i18n::t!("controls-key-layout-character"),
                };
                ui.horizontal(|ui| {
                    ui.label(text::label(&label));
                    let response = egui::ComboBox::from_id_salt(("key-layout", section.port))
                        .selected_text(text_for(selected))
                        .show_ui(ui, |ui| {
                            for choice in [KeyLayoutChoice::Position, KeyLayoutChoice::Character] {
                                ui.selectable_value(&mut selected, choice, text_for(choice));
                            }
                        })
                        .response;
                    ui.ctx()
                        .accesskit_node_builder(response.id, |node| node.set_label(label.as_str()));
                    focus_ring(ui, &response);
                });
                if selected != layout {
                    edits.push(SettingsEdit::Binding(BindingEdit::SetKeyLayout {
                        port: section.port,
                        layout: selected,
                    }));
                }
                ui.add_space(space::XS);
            }
            self.key_panel(ui, port_title, section);
            ui.add_space(space::XS);
            self.rows_table(
                ui,
                section.port,
                port_title,
                &section.rows,
                section.picker.as_ref(),
                section.row_offset,
                game,
                edits,
            );
        });
    }

    fn reset_button(
        &mut self,
        ui: &mut Ui,
        port: usize,
        port_title: &str,
        edits: &mut Vec<SettingsEdit>,
    ) {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let reset = ui.button(top_i18n::t!("controls-reset"));
                ui.ctx().accesskit_node_builder(reset.id, |node| {
                    node.set_label(top_i18n::t!("controls-reset-for", port = port_title));
                });
                focus_ring(ui, &reset);
                if reset.clicked() {
                    self.leave();
                    self.note = Some(top_i18n::t!("controls-reset-done", port = port_title));
                    edits.push(SettingsEdit::Binding(BindingEdit::Reset(port)));
                }
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn rows_table(
        &mut self,
        ui: &mut Ui,
        port: usize,
        port_title: &str,
        rows: &[BindingRow],
        extra: Option<&BindingRow>,
        row_offset: usize,
        game: bool,
        edits: &mut Vec<SettingsEdit>,
    ) {
        let adjusts = rows.iter().chain(extra).any(|row| row.adjust);
        let widths = columns(ui.available_width(), game, adjusts);
        header(ui, &widths, game);
        for (index, binding) in rows.iter().chain(extra).enumerate() {
            let target = BindingTarget {
                port,
                row: row_offset + index,
            };
            let response = self.row(ui, port_title, binding, target, &widths, edits);
            self.binding_rows.push(response.id);
            if response.clicked() {
                self.begin_capture(ui, target, port_title, binding);
            }
            if let Some(warning) = &binding.warning {
                ui.horizontal(|ui| {
                    ui.add_space(widths[0]);
                    ui.label(RichText::new(warning).color(ui.visuals().warn_fg_color));
                });
            }
        }
    }

    fn begin_capture(
        &mut self,
        ui: &Ui,
        target: BindingTarget,
        port_title: &str,
        binding: &BindingRow,
    ) {
        self.guided = None;
        self.testing = false;
        self.capture = Some(Capture::Row(target));
        // The host names these rows; the comparison is on its words.
        let prompt = if target.port == PROFILE_BINDINGS
            && port_title == "SC-3000 keyboard"
            && binding.action == "Reset"
        {
            top_i18n::t!("controls-capture-prompt-sc3000")
        } else {
            prompt(binding.analog)
        };
        let label = top_i18n::t!(
            "controls-capture-binding",
            action = binding.action.as_str(),
            port = port_title.to_lowercase()
        );
        self.note = Some(format!("{prompt} {label}"));
        ui.ctx().request_repaint();
    }

    /// Clickable key panel above the key list: clicking any cap starts capture
    /// for that key (ADR-0067 §7).
    fn key_panel(&mut self, ui: &mut Ui, port_title: &str, section: &KeySection) {
        const PAD_CAP: egui::Vec2 = vec2(72., 44.);
        const WIDE_CAP: egui::Vec2 = vec2(50., 38.);
        const MIN_CAP: f32 = 44.;
        const GAP: f32 = space::XS;
        let device = section.device;
        match device.size {
            KeySize::Pad => self.draw_key_caps(ui, port_title, section, PAD_CAP, GAP),
            KeySize::Wide => {
                let room = ui.available_width().max(MIN_CAP);
                let across = f32::from(keypad::quarters(device).max(1)) / 4.;
                let fits = (room + GAP) / across - GAP;
                let cap = vec2(fits.clamp(MIN_CAP, WIDE_CAP.x), WIDE_CAP.y);
                if fits < MIN_CAP {
                    ScrollArea::horizontal()
                        .id_salt(("key panel", section.port, device.key))
                        .max_width(room)
                        .show(ui, |ui| {
                            self.draw_key_caps(ui, port_title, section, cap, GAP);
                        });
                } else {
                    self.draw_key_caps(ui, port_title, section, cap, GAP);
                }
            }
        }
    }

    fn draw_key_caps(
        &mut self,
        ui: &mut Ui,
        port_title: &str,
        section: &KeySection,
        cap: egui::Vec2,
        gap: f32,
    ) {
        let device = section.device;
        #[allow(clippy::cast_precision_loss)] // A handful of rows.
        let top = |row: usize| row as f32 * (cap.y + gap);
        let total = vec2(
            keypad::width(keypad::quarters(device), cap.x),
            (top(device.rows.len()) - gap).max(0.),
        );
        let (_, all) = ui.allocate_space(total);
        for place in keypad::places(device) {
            let Some(key_index) = device.keys.iter().position(|key| key.code == place.code) else {
                continue;
            };
            let Some(binding) = section.rows.get(key_index) else {
                continue;
            };
            let target = BindingTarget {
                port: section.port,
                row: section.row_offset + key_index,
            };
            let rect = Rect::from_min_size(
                all.min + vec2(f32::from(place.left) / 4. * (cap.x + gap), top(place.row)),
                vec2(keypad::width(place.width, cap.x), cap.y),
            );
            let response = ui.interact(
                rect,
                ui.scope_id().with((place.row, place.column)),
                Sense::click(),
            );
            let waiting = self.capture == Some(Capture::Row(target));
            let mark = keypad::legend(device, place);
            paint_key_cap(ui, &response, port_title, &mark, binding, waiting);
            if response.clicked() {
                self.begin_capture(ui, target, port_title, binding);
            }
        }
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        port: &str,
        binding: &BindingRow,
        target: BindingTarget,
        widths: &[f32; 5],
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
                                ui.label(
                                    RichText::new(top_i18n::t!("controls-source-global")).weak(),
                                );
                            }
                            Some(global) => {
                                let button = ui.button(top_i18n::t!("settings-use-global"));
                                let row = row_name(binding, port);
                                ui.ctx().accesskit_node_builder(button.id, |node| {
                                    node.set_label(top_i18n::t!(
                                        "settings-use-global-for",
                                        option = row
                                    ));
                                    node.set_description(top_i18n::t!(
                                        "controls-global-value",
                                        value = global.as_str()
                                    ));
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
            if binding.adjust {
                ui.add_space(6.);
                let button = ui.button(top_i18n::t!("controls-adjust"));
                let row = row_name(binding, port);
                ui.ctx().accesskit_node_builder(button.id, |node| {
                    node.set_label(top_i18n::t!("controls-adjust-for", row = row));
                });
                focus_ring(ui, &button);
                if button.clicked() {
                    self.leave();
                    edits.push(SettingsEdit::Binding(BindingEdit::Adjust(target)));
                }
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
        widths: &[f32; 5],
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
        let none = top_i18n::t!("controls-binding-none");
        let keyboard = binding.keyboard.as_deref().unwrap_or(&none);
        let controller = binding.controller.as_deref().unwrap_or(&none);
        let label = row_name(binding, port);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &label));
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_description(if waiting {
                prompt(binding.analog)
            } else {
                let mut text = top_i18n::t!(
                    "controls-row-description",
                    keyboard = keyboard,
                    controller = controller
                );
                if binding.inactive {
                    let _ = write!(text, " {}", top_i18n::t!("controls-row-six-button"));
                }
                match &binding.overrides {
                    Some(global) => {
                        let own = top_i18n::t!("controls-row-game-own", global = global.as_str());
                        let _ = write!(text, " {own}");
                    }
                    None if widths[3] > 0. => {
                        let _ = write!(text, " {}", top_i18n::t!("controls-row-from-global"));
                    }
                    None => {}
                }
                if let Some(warning) = &binding.warning {
                    text.push(' ');
                    text.push_str(warning);
                }
                if binding.pressed {
                    text.push(' ');
                    text.push_str(&top_i18n::t!("controls-row-pressed"));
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
        let fill = if waiting || focused || binding.pressed {
            visuals.selection.bg_fill
        } else if response.hovered() {
            visuals.widgets.hovered.weak_bg_fill
        } else if target.row.is_multiple_of(2) {
            visuals.faint_bg_color
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(rect, CornerRadius::ZERO, fill);
        if focused || waiting || binding.pressed {
            painter.rect_stroke(
                rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, visuals.selection.stroke.color),
                StrokeKind::Inside,
            );
        }
        let (strong, text, absent) = if focused || waiting || binding.pressed {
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
        // The pad's printed label first, as a badge; the positional name
        // stays for the accessible description above.
        let shown;
        let controller = match &binding.badge {
            Some(badge) if binding.controller.is_some() => {
                shown = format!("{badge} · {controller}");
                shown.as_str()
            }
            _ => controller,
        };
        let pressing = if binding.analog {
            top_i18n::t!("controls-row-waiting-analog")
        } else {
            top_i18n::t!("controls-row-waiting")
        };
        let cells: [(&str, Color32, f32); 3] = if waiting {
            [
                (&binding.action, strong, widths[0]),
                (pressing.as_str(), strong, widths[1] + widths[2]),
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
                top_i18n::t!("controls-hotkey-waiting")
            } else {
                hotkey
                    .key
                    .clone()
                    .unwrap_or_else(|| top_i18n::t!("controls-binding-none"))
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
                let mut said = match &hotkey.key {
                    Some(key) => top_i18n::t!("controls-hotkey-description", key = key.as_str()),
                    None => top_i18n::t!("controls-hotkey-description-none"),
                };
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
                self.note = Some(top_i18n::t!(
                    "controls-hotkey-prompt",
                    action = hotkey.action.as_str()
                ));
            }
            if let Some(warning) = &hotkey.warning {
                ui.label(RichText::new(warning).color(ui.visuals().warn_fg_color));
            }
        }
    }
}

/// Paint one clickable cap on the Controls page's key panel.
fn paint_key_cap(
    ui: &Ui,
    response: &egui::Response,
    port_title: &str,
    mark: &str,
    binding: &BindingRow,
    waiting: bool,
) {
    let spoken = top_i18n::t!(
        "controls-key-cap",
        key = mark,
        port = port_title.to_lowercase()
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &spoken));
    let rect = response.rect;
    let visuals = ui.visuals();
    let active = waiting || binding.pressed;
    let (fill, stroke, ink) = if active {
        (
            visuals.selection.bg_fill,
            Stroke::new(1.5, visuals.selection.stroke.color),
            visuals.selection.stroke.color,
        )
    } else {
        let widget = ui.style().interact(response);
        (widget.weak_bg_fill, widget.bg_stroke, widget.text_color())
    };
    let painter = ui.painter();
    painter.rect(rect, radius::MD, fill, stroke, StrokeKind::Inside);
    focus_ring(ui, response);
    let sub = if waiting {
        Some("…")
    } else {
        binding
            .keyboard
            .as_deref()
            .or(binding.controller.as_deref())
    };
    let font = egui::TextStyle::Button.resolve(ui.style());
    if let Some(sub) = sub {
        painter.text(
            rect.center_top() + vec2(0., space::XXS),
            Align2::CENTER_TOP,
            mark,
            font,
            ink,
        );
        let small = egui::TextStyle::Small.resolve(ui.style());
        let galley = WidgetText::from(RichText::new(sub)).into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            (rect.width() - space::XS).max(0.),
            small,
        );
        let at = Align2::CENTER_BOTTOM
            .anchor_size(
                pos2(rect.center().x, rect.bottom() - space::XXS),
                galley.size(),
            )
            .min;
        let sub_ink = if active {
            ink
        } else {
            visuals.weak_text_color()
        };
        painter.galley(at, galley, sub_ink);
    } else {
        painter.text(rect.center(), Align2::CENTER_CENTER, mark, font, ink);
    }
}

/// A binding row's name, "B on port 1": the host's action and port names.
fn row_name(binding: &BindingRow, port: &str) -> String {
    top_i18n::t!(
        "controls-row-name",
        action = binding.action.as_str(),
        port = port.to_lowercase()
    )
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

/// The button's name, the keys, the controller buttons, in a game's settings
/// where the row comes from, and the adjustments where a row has some.
fn columns(width: f32, game: bool, adjusts: bool) -> [f32; 5] {
    let source = if game { 110. } else { 0. };
    let adjust = if adjusts { 90. } else { 0. };
    let action = (width * 0.18).clamp(60., 100.);
    let rest = (width - action - source - adjust).max(0.);
    [action, rest * 0.45, rest * 0.55, source, adjust]
}

fn header(ui: &mut Ui, widths: &[f32; 5], game: bool) {
    // Painted at the rows' column edges, so each title sits over its column.
    let (_, rect) = ui.allocate_space(vec2(widths.iter().sum(), 20.));
    let titles = [
        top_i18n::t!("controls-column-button"),
        top_i18n::t!("controls-column-keyboard"),
        top_i18n::t!("controls-column-controller"),
        if game {
            top_i18n::t!("controls-column-from")
        } else {
            String::new()
        },
    ];
    let color = ui.visuals().weak_text_color();
    let mut x = rect.left();
    for (title, width) in titles.into_iter().zip(widths) {
        if *width > 0. && !title.is_empty() {
            crate::i18n::paint_text(
                ui.painter(),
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

/// The "How to use" card of a player's peripheral: its fixed facts, then
/// what to press for each action, with the controls configured now.
pub(super) fn how_to_use(ui: &mut Ui, card: &HowToUse) {
    if card.notes.is_empty() && card.steps.is_empty() {
        return;
    }
    let _ = design::card().show(ui, |ui| {
        ui.label(text::label(card.title.as_str()));
        for note in &card.notes {
            ui.label(text::help(note.as_str()));
        }
        for step in &card.steps {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(step.action.as_str()).strong());
                ui.label(step.press.as_str());
            });
        }
    });
}

/// A capture moved a control from another row: say so, and offer to swap
/// the two rows' controls or to keep the control on both.
pub(super) fn conflict(ui: &mut Ui, conflict: &Conflict, edits: &mut Vec<SettingsEdit>) {
    let _ = design::card().show(ui, |ui| {
        let label =
            ui.label(RichText::new(conflict.message.as_str()).color(ui.visuals().warn_fg_color));
        ui.ctx()
            .accesskit_node_builder(label.id, |node| node.set_live(Live::Polite));
        ui.horizontal(|ui| {
            let choices = [
                (
                    conflict.can_swap,
                    "controls-conflict-swap",
                    ConflictChoice::Swap,
                ),
                (
                    true,
                    "controls-conflict-keep-both",
                    ConflictChoice::KeepBoth,
                ),
            ];
            for (shown, id, choice) in choices {
                if !shown {
                    continue;
                }
                let button = ui.button(top_i18n::t!(id));
                focus_ring(ui, &button);
                if button.clicked() {
                    edits.push(SettingsEdit::Binding(BindingEdit::ResolveConflict(choice)));
                }
            }
        });
    });
}

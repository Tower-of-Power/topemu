// SPDX-License-Identifier: MPL-2.0
//! The switches and knobs of a running console, on screen (ADR-0065 §11).
//!
//! # Overview
//!
//! A console has controls on its own case that a player sets and leaves: a
//! speed knob, a difficulty switch. Some have buttons there that choose and
//! start a game. This floating window shows where each switch and knob is and
//! moves it, and it presses the buttons. The game plays on under it, as under
//! the keypad.
//!
//! # Rules
//!
//! 1. The host sends the position that the machine holds. A row shows what
//!    the player asked for until that position changes, which is at the next
//!    field that the game runs.
//! 2. The keyboard stays with the game: no row keeps the focus. Escape closes
//!    the window.
//! 3. The controllers move in the window only when it was opened for one. Up
//!    and Down choose a row, Left and Right move it, South changes a switch or
//!    puts a knob in its middle, or presses a button, East or Guide closes. The
//!    first pointer press on the window gives the controllers back to the game.
//! 4. While a movie plays, the movie sets the controls and the rows are off.
//! 5. A button is pressed for a few fields, which the runtime counts. Beside it
//!    is what presses it on the host, so that the player can go on without the
//!    window.
//!
//! # References
//!
//! * `docs/adr/0065-controls-pointers-and-vibration.md` §11.

use egui::{Align2, Context, Grid, Id, Key, Modifiers, Slider, Ui, Window, vec2};
use top_host_api::DevicePath;
use top_i18n::t;

use crate::design::{self, Button, Toggle, radius, space, text};
use crate::pad::{PadAction, pad_actions};

/// One press of Left or Right on a knob, in percent of its range.
const STEP: f32 = 5.;

/// The least width of a button, so that those of one console are alike.
const BUTTON: f32 = 120.;

/// The positions of a control, in the units of the machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleLevel {
    Switch,
    Knob {
        low: i32,
        high: i32,
    },
    /// It comes back when it is let go.
    Button,
}

/// One control of the console.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConsoleRow {
    pub path: DevicePath,
    pub control: &'static str,
    pub name: String,
    pub level: ConsoleLevel,
    /// Where the machine has it. A switch that is on is not 0.
    pub value: i32,
    /// The keys and controller buttons that press a button, or nothing.
    pub sources: String,
}

/// What the player asked for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleAction {
    Set {
        path: DevicePath,
        control: &'static str,
        value: i32,
    },
    Close,
}

/// A position that the machine does not have yet.
#[derive(Clone, Copy, Debug)]
struct Asked {
    path: DevicePath,
    control: &'static str,
    /// Percent of a knob's range, or 0 and 100 for a switch.
    percent: f32,
    /// What the machine had when it was asked.
    before: i32,
}

/// The window's own state.
#[derive(Debug, Default)]
pub struct ConsolePanel {
    open: bool,
    takes_pad: bool,
    selected: usize,
    asked: Vec<Asked>,
}

/// A press on the selected row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Press {
    Less,
    More,
    Main,
}

impl ConsoleRow {
    /// The position in percent.
    #[allow(clippy::cast_possible_truncation)] // A share of a hundred.
    fn percent(&self) -> f32 {
        match self.level {
            ConsoleLevel::Switch | ConsoleLevel::Button => {
                f32::from(u8::from(self.value != 0)) * 100.
            }
            ConsoleLevel::Knob { low, high } => {
                let (low, high) = (f64::from(low), f64::from(high));
                ((f64::from(self.value) - low) / (high - low) * 100.) as f32
            }
        }
    }

    /// The machine's value at `percent`.
    #[allow(clippy::cast_possible_truncation)] // Between two whole ends.
    fn at(&self, percent: f32) -> i32 {
        match self.level {
            ConsoleLevel::Switch | ConsoleLevel::Button => i32::from(percent >= 50.),
            ConsoleLevel::Knob { low, high } => {
                let (low, high) = (f64::from(low), f64::from(high));
                (low + (high - low) * f64::from(percent.clamp(0., 100.)) / 100.).round() as i32
            }
        }
    }

    /// A press of a button. Each one is sent: the machine moves no position
    /// that a second press could wait for.
    fn press(&self) -> ConsoleAction {
        ConsoleAction::Set {
            path: self.path,
            control: self.control,
            value: 1,
        }
    }

    fn is(&self, asked: &Asked) -> bool {
        asked.path == self.path && asked.control == self.control
    }

    /// Where a press leads from `percent`.
    fn pressed(&self, percent: f32, press: Press) -> f32 {
        match (self.level, press) {
            (ConsoleLevel::Switch, Press::Less) => 0.,
            (ConsoleLevel::Switch, Press::More) => 100.,
            (ConsoleLevel::Switch, Press::Main) => 100. - percent,
            (ConsoleLevel::Knob { .. }, Press::Less) => (percent - STEP).max(0.),
            (ConsoleLevel::Knob { .. }, Press::More) => (percent + STEP).min(100.),
            (ConsoleLevel::Knob { .. }, Press::Main) => 50.,
            (ConsoleLevel::Button, _) => percent,
        }
    }
}

impl ConsolePanel {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Whether controllers move in this window instead of playing the game.
    #[must_use]
    pub const fn takes_pad(&self) -> bool {
        self.open && self.takes_pad
    }

    /// Open the window. `takes_pad` hands it the controllers.
    pub fn open(&mut self, takes_pad: bool) {
        *self = Self {
            open: true,
            takes_pad,
            ..Self::default()
        };
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// Draw the window and return what the player asked for this pass. It
    /// closes when the machine has no such control. `movie` is whether a movie
    /// sets the controls.
    pub fn show(&mut self, ctx: &Context, rows: &[ConsoleRow], movie: bool) -> Vec<ConsoleAction> {
        let mut actions = Vec::new();
        if !self.open {
            return actions;
        }
        // The machine moved a control, so it is no longer where it was asked
        // from: the machine's own position shows.
        self.asked.retain(|asked| {
            !movie
                && rows
                    .iter()
                    .any(|row| row.is(asked) && row.value == asked.before)
        });
        self.selected = self.selected.min(rows.len().saturating_sub(1));
        let (mut presses, mut close) = (Vec::new(), rows.is_empty());
        if self.takes_pad {
            close |= self.navigate(ctx, rows.len(), &mut presses);
        }
        close |= ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if !movie {
            for (index, press) in presses {
                let row = &rows[index];
                if row.level == ConsoleLevel::Button {
                    if press == Press::Main {
                        actions.push(row.press());
                    }
                    continue;
                }
                let percent = row.pressed(self.percent(row), press);
                self.ask(row, percent, &mut actions);
            }
        }
        let mut open = true;
        let shown = Window::new(t!("console-panel-title"))
            .id(Id::unique("console panel"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::RIGHT_CENTER, vec2(-space::LG, 0.))
            .show(ctx, |ui| {
                design::comfortable(ui);
                if movie {
                    ui.label(text::help(t!("console-panel-movie")));
                }
                ui.add_enabled_ui(!movie, |ui| {
                    Grid::new("console panel rows")
                        .num_columns(3)
                        .show(ui, |ui| {
                            for (index, row) in rows.iter().enumerate() {
                                self.row(ui, index, row, &mut actions);
                                ui.end_row();
                            }
                        });
                });
                if self.takes_pad {
                    let buttons = rows.iter().all(|row| row.level == ConsoleLevel::Button);
                    ui.label(text::help(if buttons {
                        t!("console-panel-pad-hint-buttons")
                    } else {
                        t!("console-panel-pad-hint")
                    }));
                }
            });
        // A pointer press on the window means the player is using the mouse.
        if let Some(shown) = shown
            && ctx.input(|input| {
                input.pointer.any_pressed()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|at| shown.response.rect.contains(at))
            })
        {
            self.takes_pad = false;
        }
        if close || !open {
            self.close();
            actions.push(ConsoleAction::Close);
        }
        actions
    }

    fn percent(&self, row: &ConsoleRow) -> f32 {
        self.asked
            .iter()
            .find(|asked| row.is(asked))
            .map_or_else(|| row.percent(), |asked| asked.percent)
    }

    fn ask(&mut self, row: &ConsoleRow, percent: f32, actions: &mut Vec<ConsoleAction>) {
        let value = row.at(percent);
        if value != row.at(self.percent(row)) {
            actions.push(ConsoleAction::Set {
                path: row.path,
                control: row.control,
                value,
            });
        }
        self.asked.retain(|asked| !row.is(asked));
        self.asked.push(Asked {
            path: row.path,
            control: row.control,
            percent,
            before: row.value,
        });
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        index: usize,
        row: &ConsoleRow,
        actions: &mut Vec<ConsoleAction>,
    ) {
        let selected = self.takes_pad && self.selected == index;
        if row.level == ConsoleLevel::Button {
            let button = ui.add(Button::secondary(&row.name).min_width(BUTTON));
            if selected {
                design::focus_ring_at(ui, button.rect, radius::MD);
            }
            if button.clicked() {
                actions.push(row.press());
            }
            if button.has_focus() {
                button.surrender_focus();
            }
            ui.label(text::help(row.sources.as_str()));
            return;
        }
        let name = ui.label(text::label(row.name.as_str()));
        if selected {
            design::focus_ring_at(ui, name.rect.expand(space::XXS), radius::SM);
        }
        let mut percent = self.percent(row);
        let (response, center) = match row.level {
            ConsoleLevel::Button => return,
            ConsoleLevel::Switch => {
                let mut on = percent >= 50.;
                let says = if on {
                    t!("console-panel-on")
                } else {
                    t!("console-panel-off")
                };
                let toggle = ui.add(Toggle::new(&mut on, &says));
                percent = if on { 100. } else { 0. };
                (toggle, None)
            }
            ConsoleLevel::Knob { .. } => {
                let slider = Slider::new(&mut percent, 0.0..=100.)
                    .fixed_decimals(0)
                    .suffix(" %");
                let slider = design::slider(ui, slider);
                let label = t!("console-panel-center");
                let center = ui.add(Button::ghost(&label));
                ui.ctx().accesskit_node_builder(center.id, |node| {
                    node.set_label(t!("console-panel-center-for", control = row.name.as_str()));
                });
                (slider, Some(center))
            }
        };
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(row.name.as_str());
        });
        if response.changed() {
            self.ask(row, percent, actions);
        }
        if center.as_ref().is_some_and(egui::Response::clicked) {
            self.ask(row, 50., actions);
        }
        for widget in [Some(response), center].into_iter().flatten() {
            if widget.has_focus() {
                widget.surrender_focus();
            }
        }
    }

    /// Move and press with a controller; returns whether to close. The pads
    /// also send keys to the interface, which are taken here.
    fn navigate(&mut self, ctx: &Context, rows: usize, presses: &mut Vec<(usize, Press)>) -> bool {
        ctx.input_mut(|input| {
            for key in [
                Key::ArrowUp,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::Enter,
                Key::Escape,
            ] {
                input.consume_key(Modifiers::NONE, key);
            }
        });
        if rows == 0 {
            return false;
        }
        for event in pad_actions(ctx).into_iter().filter(|event| event.pressed) {
            let press = match event.action {
                PadAction::Up => {
                    self.selected = self.selected.saturating_sub(1);
                    continue;
                }
                PadAction::Down => {
                    self.selected = (self.selected + 1).min(rows - 1);
                    continue;
                }
                PadAction::Left => Press::Less,
                PadAction::Right => Press::More,
                PadAction::Confirm if !event.repeat => Press::Main,
                PadAction::Back | PadAction::QuickMenu if !event.repeat => return true,
                _ => continue,
            };
            presses.push((self.selected, press));
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knob(low: i32, high: i32, value: i32) -> ConsoleRow {
        ConsoleRow {
            path: DevicePath::CONSOLE,
            control: "speed",
            name: "Speed".into(),
            level: ConsoleLevel::Knob { low, high },
            value,
            sources: String::new(),
        }
    }

    #[test]
    fn a_knob_keeps_its_ends_in_both_directions() {
        for (low, high) in [(0, 65_535), (85, -85), (i32::MIN, i32::MAX)] {
            let row = knob(low, high, low);
            assert_eq!((row.at(0.), row.at(100.)), (low, high));
            assert!(row.percent().abs() < 1e-3);
            assert!((knob(low, high, high).percent() - 100.).abs() < 1e-3);
        }
        assert_eq!(knob(0, 100, 0).at(50.), 50);
    }

    /// Small steps on a control with few positions add up, although the
    /// machine does not move at once.
    #[test]
    fn what_was_asked_shows_until_the_machine_moves() {
        let mut panel = ConsolePanel::default();
        let mut actions = Vec::new();
        let row = knob(0, 3, 0);
        for _ in 0..3 {
            let percent = row.pressed(panel.percent(&row), Press::More);
            panel.ask(&row, percent, &mut actions);
        }
        assert_eq!(actions, [], "15 % is still the first position");
        let percent = row.pressed(panel.percent(&row), Press::More);
        panel.ask(&row, percent, &mut actions);
        assert_eq!(
            actions,
            [ConsoleAction::Set {
                path: DevicePath::CONSOLE,
                control: "speed",
                value: 1
            }]
        );
        assert!((panel.percent(&row) - 20.).abs() < 1e-3);
    }
}

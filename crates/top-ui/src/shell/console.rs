// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 console switches: a bar under the picture and a menu.
//!
//! The console has five switches besides its power. Game Reset and Select are
//! momentary. TV type and the two difficulty switches stay where they are put
//! and are shown as they read on the machine, so a loaded state or a rewind
//! cannot leave the bar out of step. Every switch also has a hotkey.
use egui::{Panel, Role, Ui, accesskit::Toggled};
use top_i18n::t;

use super::{Hotkey, Shell, ShellCommand, ShellModel};
use crate::design::{self, Button, space, text};

/// A switch on the console that the shell operates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleSwitch {
    /// Momentary: Game Reset.
    GameReset,
    /// Momentary: Select.
    Select,
    /// TV type, Color or B&W.
    Colour,
    /// Left difficulty, A or B.
    LeftDifficulty,
    /// Right difficulty, A or B.
    RightDifficulty,
}

/// The switches as the running machine reads them. One byte, so that the
/// shell's model stays small enough to pass by value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConsoleReading(core::num::NonZeroU8);

impl ConsoleReading {
    const RESET: u8 = 1;
    const SELECT: u8 = 2;
    const COLOUR: u8 = 4;
    const WIRED: u8 = 8;
    const LEFT_A: u8 = 16;
    const RIGHT_A: u8 = 32;
    /// Always set, so that an absent reading takes no extra byte.
    const PRESENT: u8 = 128;

    /// `difficulty_a` is true for position A, left then right. `colour_wired`
    /// is false on a SECAM console, where TV type changes nothing.
    #[must_use]
    #[allow(clippy::fn_params_excessive_bools)] // Five independent switches.
    pub const fn new(
        reset: bool,
        select: bool,
        colour: bool,
        colour_wired: bool,
        difficulty_a: [bool; 2],
    ) -> Self {
        const fn bit(on: bool, mask: u8) -> u8 {
            if on { mask } else { 0 }
        }
        let bits = Self::PRESENT
            | bit(reset, Self::RESET)
            | bit(select, Self::SELECT)
            | bit(colour, Self::COLOUR)
            | bit(colour_wired, Self::WIRED)
            | bit(difficulty_a[0], Self::LEFT_A)
            | bit(difficulty_a[1], Self::RIGHT_A);
        match core::num::NonZeroU8::new(bits) {
            Some(bits) => Self(bits),
            None => unreachable!(),
        }
    }

    const fn has(self, mask: u8) -> bool {
        self.0.get() & mask != 0
    }

    /// Game Reset is down.
    #[must_use]
    pub const fn reset(self) -> bool {
        self.has(Self::RESET)
    }

    /// Select is down.
    #[must_use]
    pub const fn select(self) -> bool {
        self.has(Self::SELECT)
    }

    /// TV type is Color.
    #[must_use]
    pub const fn colour(self) -> bool {
        self.has(Self::COLOUR)
    }

    /// The TV type switch changes the picture.
    #[must_use]
    pub const fn colour_wired(self) -> bool {
        self.has(Self::WIRED)
    }

    /// Whether a difficulty switch is in position A, left then right.
    #[must_use]
    pub const fn difficulty_a(self) -> [bool; 2] {
        [self.has(Self::LEFT_A), self.has(Self::RIGHT_A)]
    }
}

/// Why a switch is dimmed on a SECAM console.
fn secam_note() -> String {
    t!("shell-console-secam")
}

impl ConsoleReading {
    fn position(self, switch: ConsoleSwitch) -> Option<bool> {
        match switch {
            ConsoleSwitch::GameReset | ConsoleSwitch::Select => None,
            ConsoleSwitch::Colour => Some(self.colour()),
            ConsoleSwitch::LeftDifficulty => Some(self.difficulty_a()[0]),
            ConsoleSwitch::RightDifficulty => Some(self.difficulty_a()[1]),
        }
    }
}

impl ConsoleSwitch {
    const fn hotkey(self) -> Hotkey {
        match self {
            Self::GameReset => Hotkey::GameReset,
            Self::Select => Hotkey::ConsoleSelect,
            Self::Colour => Hotkey::ConsoleColour,
            Self::LeftDifficulty => Hotkey::LeftDifficulty,
            Self::RightDifficulty => Hotkey::RightDifficulty,
        }
    }

    /// The name the bar, the menu and a screen reader use.
    fn name(self) -> String {
        t!(match self {
            Self::GameReset => "shell-console-game-reset",
            Self::Select => "shell-console-select",
            Self::Colour => "shell-console-tv-type",
            Self::LeftDifficulty => "shell-console-left-difficulty",
            Self::RightDifficulty => "shell-console-right-difficulty",
        })
    }

    /// The two positions of a latched switch: the one that reads true, then
    /// the one that reads false.
    fn positions(self) -> (String, String) {
        match self {
            Self::Colour => (t!("shell-console-color"), t!("shell-console-bw")),
            _ => (t!("shell-console-a"), t!("shell-console-b")),
        }
    }

    /// A position as a tooltip or a menu says it.
    fn position_name(self, first: bool) -> String {
        t!(match (self, first) {
            (Self::Colour, true) => "shell-console-color",
            (Self::Colour, false) => "shell-console-bw",
            (_, true) => "shell-console-a-pro",
            (_, false) => "shell-console-b-amateur",
        })
    }
}

impl Shell {
    /// The switches under the picture, when an Atari 2600 is running.
    pub(super) fn console_bar(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        out: &mut Vec<ShellCommand>,
    ) {
        let Some(console) = model.status.console() else {
            return;
        };
        let frame = design::bar(ui);
        Panel::bottom("console switches")
            .frame(frame)
            .show(ui, |ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(Role::Toolbar);
                    node.set_label(t!("shell-console-region"));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(space::SM, space::XS);
                    ui.label(text::label(t!("shell-console-label")));
                    if ui
                        .add(Button::secondary(&t!("shell-menu-power")).small())
                        .on_hover_text(self.switch_hint(
                            ui,
                            Hotkey::Reset,
                            &t!("shell-console-power-hint"),
                        ))
                        .clicked()
                    {
                        out.push(ShellCommand::Reset);
                    }
                    for switch in [ConsoleSwitch::GameReset, ConsoleSwitch::Select] {
                        let down = match switch {
                            ConsoleSwitch::GameReset => console.reset(),
                            _ => console.select(),
                        };
                        let name = switch.name();
                        let response = ui.add(if down {
                            Button::primary(&name).small()
                        } else {
                            Button::secondary(&name).small()
                        });
                        let hint =
                            self.switch_hint(ui, switch.hotkey(), &t!("shell-console-press-hint"));
                        if response.on_hover_text(hint).clicked() {
                            out.push(ShellCommand::Console(switch));
                        }
                    }
                    ui.separator();
                    for switch in [
                        ConsoleSwitch::Colour,
                        ConsoleSwitch::LeftDifficulty,
                        ConsoleSwitch::RightDifficulty,
                    ] {
                        self.latched(ui, console, switch, out);
                    }
                });
            });
    }

    /// One latched switch: its name and a button for each position.
    fn latched(
        &self,
        ui: &mut Ui,
        console: ConsoleReading,
        switch: ConsoleSwitch,
        out: &mut Vec<ShellCommand>,
    ) {
        let at = console.position(switch).unwrap_or_default();
        let wired = switch != ConsoleSwitch::Colour || console.colour_wired();
        let (first, second) = switch.positions();
        let switch_name = switch.name();
        ui.label(text::help(switch_name.as_str()));
        for (position, label) in [(true, first), (false, second)] {
            let chosen = at == position;
            let button = if chosen && wired {
                Button::primary(&label)
            } else {
                Button::secondary(&label)
            };
            let response = ui.add_enabled(wired, button.small().min_width(space::XXXL));
            let name = t!(
                "shell-console-switch-position",
                switch = switch_name.as_str(),
                position = label.as_str()
            );
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_label(name);
                node.set_toggled(if chosen {
                    Toggled::True
                } else {
                    Toggled::False
                });
            });
            let hint = if wired {
                let what = t!(
                    "shell-console-flip-hint",
                    switch = switch_name.as_str(),
                    position = switch.position_name(position)
                );
                self.switch_hint(ui, switch.hotkey(), &what)
            } else {
                secam_note()
            };
            if response.on_hover_text(hint).clicked() && !chosen {
                out.push(ShellCommand::Console(switch));
            }
        }
    }

    /// A tooltip line: what it does, then the key that does it.
    fn switch_hint(&self, ui: &Ui, action: Hotkey, what: &str) -> String {
        match self.hotkeys.binding(action) {
            Some(key) => t!(
                "shell-console-shortcut-hint",
                what = what,
                key = ui.ctx().format_shortcut(&key)
            ),
            None => what.to_owned(),
        }
    }

    /// The Console menu. It lists every switch, so a keyboard player finds
    /// the same controls as the bar.
    pub(super) fn console_menu(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        out: &mut Vec<ShellCommand>,
    ) {
        let Some(console) = model.status.console() else {
            return;
        };
        let menu = super::bar_menu(ui, &t!("shell-menu-console"), |ui| {
            self.hotkey_item(ui, model, Hotkey::Reset, out);
            self.hotkey_item(ui, model, Hotkey::GameReset, out);
            self.hotkey_item(ui, model, Hotkey::ConsoleSelect, out);
            if let Some(tape) = model.status.tape() {
                ui.separator();
                Self::tape_menu_items(ui, &tape, out);
            }
            ui.separator();
            for switch in [
                ConsoleSwitch::Colour,
                ConsoleSwitch::LeftDifficulty,
                ConsoleSwitch::RightDifficulty,
            ] {
                let at = console.position(switch).unwrap_or_default();
                let wired = switch != ConsoleSwitch::Colour || console.colour_wired();
                ui.add_enabled_ui(wired, |ui| {
                    ui.menu_button(switch.name(), |ui| {
                        for position in [true, false] {
                            let chosen = wired && at == position;
                            let label = switch.position_name(position);
                            if design::menu_indent(ui, |ui| ui.radio(chosen, label)).clicked() {
                                if !chosen {
                                    out.push(ShellCommand::Console(switch));
                                }
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_disabled_hover_text(secam_note());
                });
            }
        });
        super::menu_title(ui, &menu);
    }
}

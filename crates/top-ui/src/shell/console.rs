// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600, 7800 and XEGS console switches: a bar under the picture and
//! a menu.
//!
//! The 2600 has five switches besides its power. Game Reset and Select are
//! momentary. TV type and the two difficulty switches stay where they are put
//! and are shown as they read on the machine, so a loaded state or a rewind
//! cannot leave the bar out of step. The 7800 has Reset, Select, Pause (all
//! momentary) and the two difficulty switches, and no TV type. Each of those
//! switches also has a hotkey.
//!
//! The XEGS has Reset, Start, Select and Option, all momentary, and its
//! keyboard is a unit of its own: the bar plugs it in and out and opens the
//! on-screen keyboard. Start and Option are also mappable controls.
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
    /// Momentary: the Atari 7800's Pause, read by the game.
    Pause,
    /// Momentary: the Atari XEGS's Start.
    Start,
    /// Momentary: the Atari XEGS's Option.
    Option,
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
    /// An Atari 7800, whose Pause bit is [`Self::COLOUR`].
    const A7800: u8 = 64;
    /// Always set, so that an absent reading takes no extra byte.
    const PRESENT: u8 = 128;
    /// An Atari XEGS. No other console has both of these bits.
    const XEGS: u8 = Self::A7800 | Self::WIRED;
    /// The XEGS keyboard is attached, in [`Self::LEFT_A`]'s bit.
    const KEYBOARD: u8 = Self::LEFT_A;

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

    /// The switches of an Atari 7800.
    #[must_use]
    #[allow(clippy::fn_params_excessive_bools)] // Independent switches.
    pub const fn a7800(reset: bool, select: bool, pause: bool, difficulty_a: [bool; 2]) -> Self {
        // The 7800 has no TV type, so its Pause takes that bit, unwired.
        let base = Self::new(reset, select, pause, false, difficulty_a);
        match core::num::NonZeroU8::new(base.0.get() | Self::A7800) {
            Some(bits) => Self(bits),
            None => unreachable!(),
        }
    }

    /// An Atari XEGS, with its keyboard attached or not.
    #[must_use]
    pub const fn xegs(keyboard: bool) -> Self {
        let keyboard = if keyboard { Self::KEYBOARD } else { 0 };
        match core::num::NonZeroU8::new(Self::PRESENT | Self::XEGS | keyboard) {
            Some(bits) => Self(bits),
            None => unreachable!(),
        }
    }

    /// The console is an Atari 7800.
    #[must_use]
    pub const fn is_7800(self) -> bool {
        self.has(Self::A7800) && !self.is_xegs()
    }

    /// The console is an Atari XEGS.
    #[must_use]
    pub const fn is_xegs(self) -> bool {
        self.0.get() & Self::XEGS == Self::XEGS
    }

    /// The XEGS keyboard is attached.
    #[must_use]
    pub const fn keyboard(self) -> bool {
        self.is_xegs() && self.has(Self::KEYBOARD)
    }

    /// The 7800's Pause button is down.
    #[must_use]
    pub const fn pause(self) -> bool {
        self.is_7800() && self.has(Self::COLOUR)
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
        self.has(Self::WIRED) && !self.is_xegs()
    }

    /// Whether a difficulty switch is in position A, left then right.
    #[must_use]
    pub const fn difficulty_a(self) -> [bool; 2] {
        [self.has(Self::LEFT_A), self.has(Self::RIGHT_A)]
    }
}

/// The switches that stay where they are put.
const fn latched_switches(console: ConsoleReading) -> &'static [ConsoleSwitch] {
    if console.is_xegs() {
        &[]
    } else if console.is_7800() {
        &[
            ConsoleSwitch::LeftDifficulty,
            ConsoleSwitch::RightDifficulty,
        ]
    } else {
        &[
            ConsoleSwitch::Colour,
            ConsoleSwitch::LeftDifficulty,
            ConsoleSwitch::RightDifficulty,
        ]
    }
}

/// Why a switch is dimmed on a SECAM console.
fn secam_note() -> String {
    t!("shell-console-secam")
}

impl ConsoleReading {
    fn position(self, switch: ConsoleSwitch) -> Option<bool> {
        match switch {
            ConsoleSwitch::GameReset
            | ConsoleSwitch::Select
            | ConsoleSwitch::Pause
            | ConsoleSwitch::Start
            | ConsoleSwitch::Option => None,
            ConsoleSwitch::Colour => Some(self.colour()),
            ConsoleSwitch::LeftDifficulty => Some(self.difficulty_a()[0]),
            ConsoleSwitch::RightDifficulty => Some(self.difficulty_a()[1]),
        }
    }
}

impl ConsoleSwitch {
    /// The shell's own shortcut. The XEGS keys Start and Option are bound on
    /// the controls page instead.
    const fn hotkey(self) -> Option<Hotkey> {
        Some(match self {
            Self::GameReset => Hotkey::GameReset,
            Self::Select => Hotkey::ConsoleSelect,
            Self::Colour => Hotkey::ConsoleColour,
            Self::LeftDifficulty => Hotkey::LeftDifficulty,
            Self::RightDifficulty => Hotkey::RightDifficulty,
            Self::Pause => Hotkey::ConsolePause,
            Self::Start | Self::Option => return None,
        })
    }

    /// The name the bar, the menu and a screen reader use.
    fn name(self) -> String {
        t!(match self {
            Self::GameReset => "shell-console-game-reset",
            Self::Select => "shell-console-select",
            Self::Colour => "shell-console-tv-type",
            Self::LeftDifficulty => "shell-console-left-difficulty",
            Self::RightDifficulty => "shell-console-right-difficulty",
            Self::Pause => "shell-console-pause",
            Self::Start => "a8-console-start",
            Self::Option => "a8-console-option",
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
    /// The switches under the picture, when an Atari console is running.
    pub(super) fn console_bar(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        out: &mut Vec<ShellCommand>,
    ) {
        let Some(console) = model.status.console() else {
            return;
        };
        if console.is_xegs() {
            self.xegs_bar(ui, model, console, out);
            return;
        }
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
                        .add_enabled(
                            Hotkey::Reset.enabled(model, self.slot),
                            Button::secondary(&t!("shell-menu-power")).small(),
                        )
                        .on_hover_text(self.switch_hint(
                            ui,
                            Some(Hotkey::Reset),
                            &t!("shell-console-power-hint"),
                        ))
                        .clicked()
                    {
                        out.push(ShellCommand::Reset);
                    }
                    let momentary: &[ConsoleSwitch] = if console.is_7800() {
                        &[
                            ConsoleSwitch::GameReset,
                            ConsoleSwitch::Select,
                            ConsoleSwitch::Pause,
                        ]
                    } else {
                        &[ConsoleSwitch::GameReset, ConsoleSwitch::Select]
                    };
                    for &switch in momentary {
                        let down = match switch {
                            ConsoleSwitch::GameReset => console.reset(),
                            ConsoleSwitch::Pause => console.pause(),
                            _ => console.select(),
                        };
                        // The 7800 prints "Reset" where the 2600 prints "Game Reset".
                        let name = if console.is_7800() && switch == ConsoleSwitch::GameReset {
                            t!("shell-console-reset")
                        } else {
                            switch.name()
                        };
                        let response = ui.add(if down {
                            Button::primary(&name).small()
                        } else {
                            Button::secondary(&name).small()
                        });
                        let what = if switch == ConsoleSwitch::Pause {
                            t!("shell-console-pause-hint")
                        } else {
                            t!("shell-console-press-hint")
                        };
                        let hint = self.switch_hint(ui, switch.hotkey(), &what);
                        if response.on_hover_text(hint).clicked() {
                            out.push(ShellCommand::Console(switch));
                        }
                    }
                    ui.separator();
                    for &switch in latched_switches(console) {
                        self.latched(ui, console, switch, out);
                    }
                });
            });
    }

    /// The XEGS console keys, its keyboard and the on-screen keyboard.
    fn xegs_bar(
        &self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        console: ConsoleReading,
        out: &mut Vec<ShellCommand>,
    ) {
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
                    let enabled = Hotkey::Reset.enabled(model, self.slot);
                    let reset =
                        self.switch_hint(ui, Some(Hotkey::Reset), &t!("a8-console-reset-hint"));
                    if ui
                        .add_enabled(
                            enabled,
                            Button::secondary(&t!("shell-console-reset")).small(),
                        )
                        .on_hover_text(reset)
                        .clicked()
                    {
                        out.push(ShellCommand::Reset);
                    }
                    for switch in [
                        ConsoleSwitch::Start,
                        ConsoleSwitch::Select,
                        ConsoleSwitch::Option,
                    ] {
                        let hint =
                            self.switch_hint(ui, switch.hotkey(), &t!("shell-console-press-hint"));
                        if ui
                            .add(Button::secondary(&switch.name()).small())
                            .on_hover_text(hint)
                            .clicked()
                        {
                            out.push(ShellCommand::Console(switch));
                        }
                    }
                    ui.separator();
                    let mut attached = console.keyboard();
                    if ui
                        .checkbox(&mut attached, t!("a8-console-keyboard"))
                        .on_hover_text(t!("a8-console-keyboard-hint"))
                        .changed()
                    {
                        out.push(ShellCommand::XegsKeyboard(attached));
                    }
                    if ui
                        .add(Button::secondary(&t!("a8-console-screen-keyboard")).small())
                        .clicked()
                    {
                        out.push(ShellCommand::ShowXegsKeyboard);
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
    fn switch_hint(&self, ui: &Ui, action: Option<Hotkey>, what: &str) -> String {
        match action.and_then(|action| self.hotkeys.binding(action)) {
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
            if console.is_xegs() {
                self.xegs_menu_items(ui, model, console, out);
                return;
            }
            self.hotkey_item(ui, model, Hotkey::GameReset, out);
            self.hotkey_item(ui, model, Hotkey::ConsoleSelect, out);
            if console.is_7800() {
                self.hotkey_item(ui, model, Hotkey::ConsolePause, out);
            }
            if let Some(tape) = model.status.tape() {
                ui.separator();
                Self::tape_menu_items(ui, &tape, out);
            }
            ui.separator();
            for &switch in latched_switches(console) {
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

    /// The XEGS half of the Console menu, after Reset.
    fn xegs_menu_items(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        console: ConsoleReading,
        out: &mut Vec<ShellCommand>,
    ) {
        super::menu_item(
            ui,
            &ConsoleSwitch::Start.name(),
            true,
            ShellCommand::Console(ConsoleSwitch::Start),
            out,
        );
        self.hotkey_item(ui, model, Hotkey::ConsoleSelect, out);
        super::menu_item(
            ui,
            &ConsoleSwitch::Option.name(),
            true,
            ShellCommand::Console(ConsoleSwitch::Option),
            out,
        );
        ui.separator();
        let mut attached = console.keyboard();
        if ui
            .checkbox(&mut attached, t!("a8-console-keyboard"))
            .changed()
        {
            out.push(ShellCommand::XegsKeyboard(attached));
            ui.close();
        }
        super::menu_item(
            ui,
            &t!("a8-console-screen-keyboard"),
            true,
            ShellCommand::ShowXegsKeyboard,
            out,
        );
    }
}

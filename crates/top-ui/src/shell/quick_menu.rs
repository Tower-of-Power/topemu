// SPDX-License-Identifier: MPL-2.0
//! The quick menu over a running game (UX-A4, #1035; ADR-0024 §6).
//!
//! # Overview
//!
//! A pad-first list of what the player can do without leaving the game:
//! Resume, Save state, Load state, Rewind, Reset, Keypad, Console, Controls,
//! Settings and Back to library, in that order. Keypad and Console are listed
//! only for a machine with keys, or with switches and knobs that stay. The host owns the menu: it opens it,
//! pauses the session for it and says when the pause is acknowledged
//! ([`QuickMenuModel::ready`]). This widget only draws the list and reports
//! the item the player chose. The desktop shell and the living room (D3)
//! draw the same widget.
//!
//! # Input
//!
//! 1. Keyboard: Up and Down move, Enter or Space chooses, Escape resumes.
//! 2. Controller ([`crate::pad_actions`]): Up and Down move (with the
//!    router's repeat), South chooses, East or Guide resumes.
//! 3. A pad that drives the interface also sends the keyboard adapter's
//!    keys (`UiEvent::PadKey`): one press arrives twice in a pass, once as
//!    a key and once as an action. Each direction therefore moves by the
//!    larger of its key presses and its first action presses, plus the
//!    action's repeats; a choice or a resume counts once.
//! 4. Items are never keyboard-focusable: the menu keeps its own selection
//!    and draws the focus ring on it, so egui's arrow and Tab focus moves
//!    cannot fight it. Screen readers get each item as a menu item, the
//!    selected one marked selected.
//! 5. Disabled items are skipped by the selection. Until the session
//!    acknowledges the pause the menu shows only that it is pausing, and
//!    Escape, East and Guide still resume.
//!
//! # References
//!
//! * `docs/adr/0024-living-room.md` §5.3 (button table), §5.4 (glyphs and
//!   positional names), §6 (quick menu and background session).
//! * `crates/top-ui/src/pad.rs` (`PadActionEvent`, `PadGlyphSet`).
//! * `crates/top-platform-sdl/src/events.rs` (`pad_navigation`, the
//!   keyboard adapter that doubles a pad press).

use egui::{Id, Key, Modifiers, Response, Role, Sense, Ui, accesskit::Live, vec2};
use top_i18n::t;

use crate::design::{self, radius, size, space, text};
use crate::pad::{PadAction, PadControl, pad_actions, pad_glyphs};

/// One entry of the quick menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuickMenuItem {
    Resume,
    SaveState,
    LoadState,
    Rewind,
    Reset,
    Keypad,
    /// Give or take back the host keyboard (ADR-0067 §4.2, H4).
    TypeInGame,
    /// Second keyboard device when two are attached (H4).
    TypeInGameSecond,
    /// The switches and knobs of the console.
    Console,
    Controls,
    Settings,
    BackToLibrary,
}

impl QuickMenuItem {
    /// Every item, in the order the menu lists them.
    pub const ALL: [Self; 12] = [
        Self::Resume,
        Self::SaveState,
        Self::LoadState,
        Self::Rewind,
        Self::Reset,
        Self::Keypad,
        Self::TypeInGame,
        Self::TypeInGameSecond,
        Self::Console,
        Self::Controls,
        Self::Settings,
        Self::BackToLibrary,
    ];

    /// The catalogue message that names the item (`locales/en-US/shell.ftl`).
    #[must_use]
    pub const fn message_id(self) -> &'static str {
        match self {
            Self::Resume => "shell-quick-menu-resume",
            Self::SaveState => "shell-menu-save-state",
            Self::LoadState => "shell-menu-load-state",
            Self::Rewind => "shell-menu-rewind",
            Self::Reset => "shell-quick-menu-reset",
            Self::Keypad => "shell-menu-keypad",
            Self::TypeInGame | Self::TypeInGameSecond => "shell-menu-type-in-game",
            Self::Console => "shell-menu-console-panel",
            Self::Controls => "shell-menu-controls",
            Self::Settings => "shell-quick-menu-settings",
            Self::BackToLibrary => "shell-menu-back-to-library",
        }
    }

    /// The item's name in the interface language.
    #[must_use]
    pub fn label(self) -> String {
        t!(self.message_id())
    }

    /// Listed only for a machine that has it.
    #[must_use]
    pub const fn optional(self) -> bool {
        matches!(
            self,
            Self::Keypad | Self::TypeInGame | Self::TypeInGameSecond | Self::Console
        )
    }

    const fn index(self) -> usize {
        match self {
            Self::Resume => 0,
            Self::SaveState => 1,
            Self::LoadState => 2,
            Self::Rewind => 3,
            Self::Reset => 4,
            Self::Keypad => 5,
            Self::TypeInGame => 6,
            Self::TypeInGameSecond => 7,
            Self::Console => 8,
            Self::Controls => 9,
            Self::Settings => 10,
            Self::BackToLibrary => 11,
        }
    }
}

/// What the host tells the menu each pass while it is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuickMenuModel {
    /// The session acknowledged the pause the menu asked for (its published
    /// paused state, not a timer). Until then the menu shows only that the
    /// game is pausing (ADR-0024 §6.2).
    pub ready: bool,
    /// A save waits for the next completed field, which comes once the
    /// game resumes (UX-A3): the menu says so until it is written.
    pub save_queued: bool,
}

/// The item the player chose this pass, and the widget it was chosen on:
/// the opener a window such as Settings returns the keyboard to.
#[derive(Clone, Debug)]
pub struct QuickMenuChoice {
    pub item: QuickMenuItem,
    pub response: Option<Response>,
}

/// The quick menu's own state: its selection while it is open.
#[derive(Debug, Default)]
pub struct QuickMenu {
    selected: usize,
    open: bool,
    /// The keypad item opens the on-screen keyboard instead.
    screen_keyboard: bool,
    /// Labels for up to two typing-mode entries (H4).
    typing_labels: [Option<String>; 2],
}

/// One pass's navigation, from the keyboard and the controller.
#[derive(Debug, Default, PartialEq, Eq)]
struct Navigation {
    up: usize,
    down: usize,
    choose: bool,
    resume: bool,
}

impl QuickMenu {
    /// Name the keypad item for a console that has a keyboard there.
    pub fn set_screen_keyboard(&mut self, screen_keyboard: bool) {
        self.screen_keyboard = screen_keyboard;
    }

    /// Set the display labels for the typing-mode quick menu entries.
    pub fn set_typing_labels(&mut self, labels: [Option<String>; 2]) {
        self.typing_labels = labels;
    }

    /// The menu was put away: the next opening starts on Resume.
    pub fn close(&mut self) {
        self.open = false;
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// The selected item.
    #[must_use]
    pub const fn selected(&self) -> QuickMenuItem {
        QuickMenuItem::ALL[self.selected]
    }

    /// Draw the menu over everything, centred, and return the item chosen
    /// this pass. `enabled` follows [`QuickMenuItem::ALL`]; Resume is always
    /// available. Escape, East, Guide and a click on the backdrop choose
    /// Resume. While a window the host draws later in the pass is over the
    /// menu (`interactive` false), the menu takes no keys and no actions:
    /// they are that window's.
    pub fn show(
        &mut self,
        ui: &Ui,
        model: QuickMenuModel,
        mut enabled: [bool; QuickMenuItem::ALL.len()],
        interactive: bool,
    ) -> Option<QuickMenuChoice> {
        enabled[QuickMenuItem::Resume.index()] = true;
        if !self.open {
            self.open = true;
            self.selected = QuickMenuItem::Resume.index();
        }
        if !enabled[self.selected] {
            self.selected = QuickMenuItem::Resume.index();
        }
        let navigation = if interactive {
            take_navigation(ui)
        } else {
            Navigation::default()
        };
        if model.ready {
            for _ in 0..navigation.up {
                self.step(enabled, false);
            }
            for _ in 0..navigation.down {
                self.step(enabled, true);
            }
        }
        let mut chosen = None;
        let id = Id::unique("shell quick menu");
        let shown = design::modal(id).show(ui.ctx(), |ui| {
            ui.ctx().accesskit_node_builder(id, |node| {
                node.set_label(t!("shell-quick-menu-title"));
                node.set_modal();
            });
            design::comfortable(ui);
            ui.set_width(size::DIALOG * 0.6);
            ui.label(text::heading(t!("shell-quick-menu-title")));
            ui.add_space(space::SM);
            if !model.ready {
                let pausing = ui.label(text::help(t!("shell-quick-menu-pausing")));
                ui.ctx()
                    .accesskit_node_builder(pausing.id, |node| node.set_live(Live::Polite));
                // The acknowledgement arrives without input.
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(16));
                return None;
            }
            // A window above the menu owns the pointer as well as the keys.
            let moved = interactive && ui.input(|input| input.pointer.delta() != egui::Vec2::ZERO);
            let mut responses = Vec::with_capacity(QuickMenuItem::ALL.len());
            for item in QuickMenuItem::ALL {
                let index = item.index();
                if item.optional() && !enabled[index] {
                    continue;
                }
                let selected = index == self.selected;
                let label = if item == QuickMenuItem::Keypad && self.screen_keyboard {
                    t!("a8-console-screen-keyboard")
                } else if item == QuickMenuItem::TypeInGame
                    && let Some(label) = &self.typing_labels[0]
                {
                    label.clone()
                } else if item == QuickMenuItem::TypeInGameSecond
                    && let Some(label) = &self.typing_labels[1]
                {
                    label.clone()
                } else {
                    item.label()
                };
                let button = egui::Button::selectable(selected, label)
                    .min_size(vec2(ui.available_width(), size::CONTROL))
                    .sense(Sense::CLICK);
                let response = ui.add_enabled(enabled[index], button);
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_role(Role::MenuItem);
                    node.set_selected(selected);
                });
                if selected {
                    design::focus_ring_at(ui, response.rect, radius::MD);
                }
                if response.hovered() && moved && enabled[index] {
                    self.selected = index;
                }
                if interactive && response.clicked() {
                    self.selected = index;
                    chosen = Some(item);
                }
                responses.push((item, response));
            }
            if model.save_queued {
                ui.add_space(space::SM);
                let queued = ui.label(text::help(t!("shell-quick-menu-save-queued")));
                ui.ctx()
                    .accesskit_node_builder(queued.id, |node| node.set_live(Live::Polite));
            }
            design::divider(ui, space::SM);
            hints(ui);
            Some(responses)
        });
        let close = interactive && shown.should_close();
        let responses = shown.inner;
        if navigation.resume || close {
            chosen = Some(QuickMenuItem::Resume);
        } else if navigation.choose && model.ready && chosen.is_none() {
            chosen = Some(self.selected());
        }
        let item = chosen?;
        let response = responses.and_then(|responses| {
            responses
                .into_iter()
                .find_map(|(drawn, response)| (drawn == item).then_some(response))
        });
        Some(QuickMenuChoice { item, response })
    }

    /// Move the selection one enabled item up or down, stopping at the ends.
    fn step(&mut self, enabled: [bool; QuickMenuItem::ALL.len()], down: bool) {
        let mut next = self.selected;
        loop {
            next = if down {
                next + 1
            } else if let Some(previous) = next.checked_sub(1) {
                previous
            } else {
                return;
            };
            if next >= enabled.len() {
                return;
            }
            if enabled[next] {
                self.selected = next;
                return;
            }
        }
    }
}

/// Take this pass's keys and controller actions for the menu. See the
/// module notes, item 3, for how a doubled pad press counts once.
fn take_navigation(ui: &Ui) -> Navigation {
    let mut keys = Navigation::default();
    ui.input_mut(|input| {
        input.events.retain(|event| {
            let egui::Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            if !modifiers.matches_exact(Modifiers::NONE) {
                return true;
            }
            match key {
                Key::ArrowUp => keys.up += 1,
                Key::ArrowDown => keys.down += 1,
                Key::Enter | Key::Space if !repeat => keys.choose = true,
                Key::Escape if !repeat => keys.resume = true,
                // Held Enter, Space or Escape repeat nothing.
                Key::Enter | Key::Space | Key::Escape => {}
                _ => return true,
            }
            false
        });
    });
    let (mut up_edges, mut up_repeats, mut down_edges, mut down_repeats) = (0, 0, 0, 0);
    let mut pad = Navigation::default();
    for event in pad_actions(ui.ctx())
        .into_iter()
        .filter(|event| event.pressed)
    {
        match (event.action, event.repeat) {
            (PadAction::Up, false) => up_edges += 1,
            (PadAction::Up, true) => up_repeats += 1,
            (PadAction::Down, false) => down_edges += 1,
            (PadAction::Down, true) => down_repeats += 1,
            (PadAction::Confirm, false) => pad.choose = true,
            (PadAction::Back | PadAction::QuickMenu, false) => pad.resume = true,
            _ => {}
        }
    }
    Navigation {
        up: keys.up.max(up_edges) + up_repeats,
        down: keys.down.max(down_edges) + down_repeats,
        choose: keys.choose || pad.choose,
        resume: keys.resume || pad.resume,
    }
}

/// The controller hints under the list, in the owning pad's glyphs. A
/// screen reader hears each control by its position (ADR-0024 §5.4).
fn hints(ui: &mut Ui) {
    let glyphs = pad_glyphs(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        for (control, message) in [
            (PadControl::DPad, "shell-quick-menu-hint-move"),
            (PadControl::South, "shell-quick-menu-hint-select"),
            (PadControl::East, "shell-quick-menu-hint-resume"),
        ] {
            let action = t!(message);
            let hint = ui.label(text::help(format!("{} {action}", glyphs.label(control))));
            let spoken = t!(
                "shell-quick-menu-hint",
                control = glyphs.accessible_name(control),
                action = action
            );
            ui.ctx()
                .accesskit_node_builder(hint.id, |node| node.set_label(spoken));
            ui.add_space(space::MD);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{QuickMenu, QuickMenuItem};

    #[test]
    fn items_keep_the_adr_order_and_their_indices() {
        for (position, item) in QuickMenuItem::ALL.into_iter().enumerate() {
            assert_eq!(item.index(), position, "{item:?}");
        }
        assert_eq!(QuickMenuItem::ALL[0], QuickMenuItem::Resume);
        assert_eq!(
            *QuickMenuItem::ALL.last().unwrap(),
            QuickMenuItem::BackToLibrary
        );
    }

    #[test]
    fn the_selection_skips_disabled_items_and_stops_at_the_ends() {
        let mut menu = QuickMenu::default();
        let mut enabled = [true; QuickMenuItem::ALL.len()];
        enabled[QuickMenuItem::SaveState.index()] = false;
        enabled[QuickMenuItem::LoadState.index()] = false;
        enabled[QuickMenuItem::TypeInGame.index()] = false;
        enabled[QuickMenuItem::TypeInGameSecond.index()] = false;
        menu.step(enabled, false);
        assert_eq!(menu.selected(), QuickMenuItem::Resume);
        enabled[QuickMenuItem::Keypad.index()] = false;
        menu.step(enabled, true);
        assert_eq!(menu.selected(), QuickMenuItem::Rewind);
        for _ in 0..12 {
            menu.step(enabled, true);
        }
        assert_eq!(menu.selected(), QuickMenuItem::BackToLibrary);
        enabled[QuickMenuItem::Resume.index()] = true;
        for _ in 0..12 {
            menu.step(enabled, false);
        }
        assert_eq!(menu.selected(), QuickMenuItem::Resume);
    }
}

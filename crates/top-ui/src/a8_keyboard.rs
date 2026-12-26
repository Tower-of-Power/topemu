// SPDX-License-Identifier: MPL-2.0
//! The on-screen keyboard of the Atari XEGS (ADR-0039 §3).
//!
//! # Overview
//!
//! The XEGS keyboard is a separate unit that plugs into the console. This
//! floating window draws its keys over the running game, so that a player
//! with a mouse, a touch screen or a controller can type in BASIC or answer a
//! game. The game is not paused and the host keyboard stays where it was.
//!
//! # Input
//!
//! 1. Pointer: a key is down while the pointer holds it, and at least for
//!    [`MIN_HOLD`] seconds, so that the firmware's keyboard scan sees a quick
//!    click.
//! 2. Shift and Control latch: they go down with the next key and come up
//!    with it.
//! 3. Controller: only while the window owns the pads
//!    ([`A8Keyboard::takes_pad`]), which it does when opened from the quick
//!    menu. The D-pad moves, South presses the key and East or Guide closes.
//!    The window stays open after a key, so that words can be typed. The
//!    first pointer press on it gives the pads back to the game.
//! 4. Escape closes the window. A screen reader's activation taps a key.
//!
//! The legends are the ones printed on the keys and are not translated. The
//! cursor arrows are the second legend of `-`, `=`, `+` and `*`, reached with
//! Control.

use egui::{Align2, Context, Id, Key, Modifiers, Response, Sense, Ui, Window, vec2};
use top_host_api::a8::{
    self,
    keyboard::{Position, by_position},
};
use top_i18n::t;

use crate::design::{self, Button, radius, space, text};
use crate::pad::{PadAction, pad_actions};

/// The shortest time a key stays down, in seconds: several fields of either
/// television standard.
pub const MIN_HOLD: f64 = 0.1;

const UNIT: f32 = 40.;
const KEY_HEIGHT: f32 = 44.;

/// One key: its switch, its legend, the legend above it and its width in
/// units.
#[derive(Clone, Copy)]
struct Cap {
    position: Position,
    legend: &'static str,
    second: &'static str,
    width: f32,
}

const fn cap(position: Position, legend: &'static str) -> Cap {
    Cap {
        position,
        legend,
        second: "",
        width: 1.,
    }
}

const fn wide(position: Position, legend: &'static str, width: f32) -> Cap {
    Cap {
        position,
        legend,
        second: "",
        width,
    }
}

const fn arrow(position: Position, legend: &'static str, second: &'static str) -> Cap {
    Cap {
        position,
        legend,
        second,
        width: 1.,
    }
}

/// The keys as the XE keyboard lays them out.
const ROWS: [&[Cap]; 5] = [
    &[
        wide(Position::Escape, "Esc", 1.25),
        cap(Position::NumberRow(0), "1"),
        cap(Position::NumberRow(1), "2"),
        cap(Position::NumberRow(2), "3"),
        cap(Position::NumberRow(3), "4"),
        cap(Position::NumberRow(4), "5"),
        cap(Position::NumberRow(5), "6"),
        cap(Position::NumberRow(6), "7"),
        cap(Position::NumberRow(7), "8"),
        cap(Position::NumberRow(8), "9"),
        cap(Position::NumberRow(9), "0"),
        cap(Position::TopRow(10), "<"),
        cap(Position::TopRow(11), ">"),
        wide(Position::Backspace, "Back Sp", 1.75),
    ],
    &[
        wide(Position::Tab, "Tab", 1.75),
        cap(Position::TopRow(0), "Q"),
        cap(Position::TopRow(1), "W"),
        cap(Position::TopRow(2), "E"),
        cap(Position::TopRow(3), "R"),
        cap(Position::TopRow(4), "T"),
        cap(Position::TopRow(5), "Y"),
        cap(Position::TopRow(6), "U"),
        cap(Position::TopRow(7), "I"),
        cap(Position::TopRow(8), "O"),
        cap(Position::TopRow(9), "P"),
        arrow(Position::NumberRow(10), "-", "↑"),
        arrow(Position::NumberRow(11), "=", "↓"),
        wide(Position::Return, "Return", 1.25),
    ],
    &[
        wide(Position::Control, "Control", 2.),
        cap(Position::HomeRow(0), "A"),
        cap(Position::HomeRow(1), "S"),
        cap(Position::HomeRow(2), "D"),
        cap(Position::HomeRow(3), "F"),
        cap(Position::HomeRow(4), "G"),
        cap(Position::HomeRow(5), "H"),
        cap(Position::HomeRow(6), "J"),
        cap(Position::HomeRow(7), "K"),
        cap(Position::HomeRow(8), "L"),
        cap(Position::HomeRow(9), ";"),
        arrow(Position::HomeRow(10), "+", "←"),
        arrow(Position::TopRow(12), "*", "→"),
        wide(Position::Caps, "Caps", 1.),
    ],
    &[
        wide(Position::Shift, "Shift", 2.5),
        cap(Position::BottomRow(0), "Z"),
        cap(Position::BottomRow(1), "X"),
        cap(Position::BottomRow(2), "C"),
        cap(Position::BottomRow(3), "V"),
        cap(Position::BottomRow(4), "B"),
        cap(Position::BottomRow(5), "N"),
        cap(Position::BottomRow(6), "M"),
        cap(Position::BottomRow(7), ","),
        cap(Position::BottomRow(8), "."),
        cap(Position::BottomRow(9), "/"),
        wide(Position::Inverse, "Inverse", 1.5),
        wide(Position::Shift, "Shift", 1.),
    ],
    &[
        wide(Position::Help, "Help", 2.),
        wide(Position::Space, "Space", 11.5),
        wide(Position::Break, "Break", 2.),
    ],
];

/// What the host tells the window each pass.
#[derive(Clone, Copy, Debug)]
pub struct A8KeyboardModel {
    /// The keyboard peripheral is plugged into the console.
    pub attached: bool,
    /// Typing mode is currently active on the keyboard (ADR-0067 §4.2, H4).
    pub typing: bool,
}

/// What the player asked for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum A8KeyboardAction {
    /// A switch of the keyboard changed.
    Input(a8::Input),
    /// Plug the keyboard in.
    Attach,
    /// Toggle typing mode on the keyboard (H4).
    SetTyping(bool),
    Close,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    position: Position,
    since: f64,
    shift: bool,
    control: bool,
}

/// Whether the window is up, and who moves in it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Shown {
    #[default]
    Closed,
    /// The mouse works it; controllers keep playing the game.
    Pointer,
    /// Controllers move in it.
    Pad,
}

/// The window's own state.
#[derive(Debug, Default)]
pub struct A8Keyboard {
    shown: Shown,
    /// The controller's selection, as `(row, column)`.
    selected: (usize, usize),
    /// Modifiers latched for the next key.
    shift: bool,
    control: bool,
    held: Option<Held>,
}

impl A8Keyboard {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        !matches!(self.shown, Shown::Closed)
    }

    /// Whether controllers move in this window instead of playing the game.
    #[must_use]
    pub const fn takes_pad(&self) -> bool {
        matches!(self.shown, Shown::Pad)
    }

    /// Open the window. `takes_pad` hands it the controllers.
    pub fn open(&mut self, takes_pad: bool) {
        self.shown = if takes_pad {
            Shown::Pad
        } else {
            Shown::Pointer
        };
        self.selected = (1, 1);
        self.shift = false;
        self.control = false;
    }

    /// Close without drawing, returning the releases the host still owes.
    pub fn close(&mut self) -> Vec<A8KeyboardAction> {
        let mut actions = Vec::new();
        self.release(&mut actions);
        self.shown = Shown::Closed;
        self.shift = false;
        self.control = false;
        actions
    }

    /// Draw the window and return what the player asked for this pass.
    pub fn show(&mut self, ctx: &Context, model: A8KeyboardModel) -> Vec<A8KeyboardAction> {
        let mut actions = Vec::new();
        if !self.is_open() {
            return actions;
        }
        let mut close = false;
        let mut tapped = None;
        if self.takes_pad() {
            (tapped, close) = self.navigate(ctx);
        }
        close |= ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let mut open = true;
        let mut down = None;
        let shown = Window::new(t!("a8-keyboard-title"))
            .id(Id::unique("a8 keyboard"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_BOTTOM, vec2(0., -space::LG))
            .show(ctx, |ui| {
                design::comfortable(ui);
                if !model.attached {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t!("a8-keyboard-detached"));
                        if ui.add(Button::primary(&t!("a8-keyboard-attach"))).clicked() {
                            actions.push(A8KeyboardAction::Attach);
                        }
                    });
                }
                ui.add_enabled_ui(model.attached, |ui| {
                    self.keys(ui, &mut down, &mut tapped);
                });
                if model.attached {
                    design::divider(ui, space::SM);
                    let label = if model.typing {
                        t!("shell-menu-stop-typing-plain")
                    } else {
                        t!("shell-menu-type-in-game")
                    };
                    if ui.add(Button::ghost(&label)).clicked() {
                        actions.push(A8KeyboardAction::SetTyping(!model.typing));
                    }
                }
                ui.label(text::help(t!("a8-keyboard-hint")));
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
            self.shown = Shown::Pointer;
        }
        if model.attached {
            let now = ctx.input(|input| input.time);
            self.report(now, down, tapped, &mut actions);
            if self.held.is_some() {
                ctx.request_repaint();
            }
        } else {
            self.held = None;
        }
        if close || !open {
            actions.extend(self.close());
            actions.push(A8KeyboardAction::Close);
        }
        actions
    }

    /// Turn this pass's pointer and tap into switch changes.
    fn report(
        &mut self,
        now: f64,
        down: Option<Position>,
        tapped: Option<Position>,
        actions: &mut Vec<A8KeyboardAction>,
    ) {
        let before = self.held.map(|held| held.position);
        if let Some(held) = self.held
            && down != Some(held.position)
            && now - held.since >= MIN_HOLD
        {
            self.release(actions);
        }
        // A click ends in the pass its key comes up; that key was typed.
        let wanted = down.or_else(|| tapped.filter(|&position| Some(position) != before));
        let Some(position) = wanted else { return };
        if self.held.map(|held| held.position) == Some(position) {
            return;
        }
        self.release(actions);
        let held = Held {
            position,
            since: now,
            shift: std::mem::take(&mut self.shift),
            control: std::mem::take(&mut self.control),
        };
        for (latched, modifier) in [
            (held.shift, Position::Shift),
            (held.control, Position::Control),
        ] {
            if latched {
                push(actions, modifier, true);
            }
        }
        push(actions, position, true);
        self.held = Some(held);
    }

    fn release(&mut self, actions: &mut Vec<A8KeyboardAction>) {
        let Some(held) = self.held.take() else { return };
        push(actions, held.position, false);
        for (latched, modifier) in [
            (held.control, Position::Control),
            (held.shift, Position::Shift),
        ] {
            if latched {
                push(actions, modifier, false);
            }
        }
    }

    fn latch(&mut self, position: Position) -> Option<&mut bool> {
        match position {
            Position::Shift => Some(&mut self.shift),
            Position::Control => Some(&mut self.control),
            _ => None,
        }
    }

    fn keys(&mut self, ui: &mut Ui, down: &mut Option<Position>, tapped: &mut Option<Position>) {
        // A controller's press arrives as `tapped` before the keys are drawn.
        if let Some(position) = *tapped
            && let Some(latched) = self.latch(position)
        {
            *latched = !*latched;
            *tapped = None;
        }
        ui.spacing_mut().item_spacing = vec2(space::XXS, space::XXS);
        for (row, caps) in ROWS.into_iter().enumerate() {
            ui.horizontal(|ui| {
                for (column, &cap) in caps.iter().enumerate() {
                    let selected = self.takes_pad() && self.selected == (row, column);
                    let latched = self.latch(cap.position).map(|latched| *latched);
                    let response = key_button(ui, cap, selected, latched);
                    if let Some(latched) = self.latch(cap.position) {
                        if response.clicked() {
                            *latched = !*latched;
                        }
                    } else {
                        if response.is_pointer_button_down_on() {
                            *down = Some(cap.position);
                        }
                        if response.clicked() {
                            *tapped = Some(cap.position);
                        }
                    }
                }
            });
        }
    }

    /// Move and press with a controller. The pads also send arrow, Enter and
    /// Escape keys to the interface; those are taken here so that they do not
    /// act a second time on the window underneath.
    fn navigate(&mut self, ctx: &Context) -> (Option<Position>, bool) {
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
        let mut pressed = None;
        let mut close = false;
        for event in pad_actions(ctx).into_iter().filter(|event| event.pressed) {
            let (row, column) = self.selected;
            match event.action {
                PadAction::Up => self.move_to_row(row.saturating_sub(1)),
                PadAction::Down => self.move_to_row((row + 1).min(ROWS.len() - 1)),
                PadAction::Left => self.selected.1 = column.saturating_sub(1),
                PadAction::Right => self.selected.1 = (column + 1).min(ROWS[row].len() - 1),
                PadAction::Confirm if !event.repeat => {
                    pressed = Some(ROWS[self.selected.0][self.selected.1].position);
                }
                PadAction::Back | PadAction::QuickMenu if !event.repeat => close = true,
                _ => {}
            }
        }
        (pressed, close)
    }

    /// Change row, keeping the key under the same spot.
    fn move_to_row(&mut self, row: usize) {
        let (from, column) = self.selected;
        let middle = |row: usize, column: usize| {
            ROWS[row][..column].iter().map(|cap| cap.width).sum::<f32>()
                + ROWS[row][column].width / 2.
        };
        let at = middle(from, column);
        let nearest = (0..ROWS[row].len())
            .min_by(|&a, &b| {
                (middle(row, a) - at)
                    .abs()
                    .total_cmp(&(middle(row, b) - at).abs())
            })
            .unwrap_or(0);
        self.selected = (row, nearest);
    }
}

fn push(actions: &mut Vec<A8KeyboardAction>, position: Position, pressed: bool) {
    actions.extend(by_position(position, pressed).map(A8KeyboardAction::Input));
}

/// One key, with its second legend above the first.
fn key_button(ui: &mut Ui, cap: Cap, selected: bool, latched: Option<bool>) -> Response {
    let size = vec2(cap.width * UNIT, KEY_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::CLICK);
    let enabled = ui.is_enabled();
    let label = format!("{} {}", cap.legend, cap.second);
    let label = label.trim_end();
    response.widget_info(|| match latched {
        Some(on) => egui::WidgetInfo::selected(egui::Role::Button, enabled, on, label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, label),
    });
    let visuals = if latched == Some(true) {
        &ui.visuals().widgets.active
    } else {
        ui.style().interact(&response)
    };
    ui.painter().rect(
        rect,
        radius::MD,
        visuals.weak_bg_fill,
        visuals.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let ink = visuals.text_color();
    let font = egui::TextStyle::Button.resolve(ui.style());
    if cap.second.is_empty() {
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, cap.legend, font, ink);
    } else {
        let small = egui::TextStyle::Small.resolve(ui.style());
        ui.painter().text(
            rect.center_top() + vec2(0., space::XXS),
            Align2::CENTER_TOP,
            cap.second,
            small,
            ink,
        );
        ui.painter().text(
            rect.center_bottom() - vec2(0., space::XS),
            Align2::CENTER_BOTTOM,
            cap.legend,
            font,
            ink,
        );
    }
    if selected {
        design::focus_ring_at(ui, rect, radius::MD);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(actions: Vec<A8KeyboardAction>) -> Vec<a8::Input> {
        actions
            .into_iter()
            .filter_map(|action| match action {
                A8KeyboardAction::Input(input) => Some(input),
                _ => None,
            })
            .collect()
    }

    fn change(position: Position, pressed: bool) -> a8::Input {
        by_position(position, pressed).unwrap()
    }

    #[test]
    fn a_quick_click_stays_down_long_enough_for_the_scan() {
        let mut keyboard = A8Keyboard::default();
        keyboard.open(false);
        let q = Position::TopRow(0);
        let mut actions = Vec::new();
        keyboard.report(1.0, None, Some(q), &mut actions);
        assert_eq!(inputs(actions), [change(q, true)]);
        let mut actions = Vec::new();
        keyboard.report(1.0 + MIN_HOLD / 2., None, None, &mut actions);
        assert!(actions.is_empty());
        keyboard.report(1.0 + MIN_HOLD, None, None, &mut actions);
        assert_eq!(inputs(actions), [change(q, false)]);
    }

    #[test]
    fn a_held_key_is_typed_once() {
        let mut keyboard = A8Keyboard::default();
        keyboard.open(false);
        let q = Position::TopRow(0);
        let mut actions = Vec::new();
        keyboard.report(1.0, Some(q), None, &mut actions);
        keyboard.report(2.0, Some(q), None, &mut actions);
        // The pointer comes up, which egui also reports as a click.
        keyboard.report(2.1, None, Some(q), &mut actions);
        assert_eq!(inputs(actions), [change(q, true), change(q, false)]);
    }

    #[test]
    fn latched_modifiers_go_down_and_up_around_one_key() {
        let mut keyboard = A8Keyboard::default();
        keyboard.open(false);
        keyboard.shift = true;
        keyboard.control = true;
        let up = Position::NumberRow(10);
        let mut actions = Vec::new();
        keyboard.report(1.0, None, Some(up), &mut actions);
        keyboard.report(2.0, None, None, &mut actions);
        assert_eq!(
            inputs(actions),
            [
                change(Position::Shift, true),
                change(Position::Control, true),
                change(up, true),
                change(up, false),
                change(Position::Control, false),
                change(Position::Shift, false),
            ]
        );
        assert!(!keyboard.shift && !keyboard.control);
    }

    #[test]
    fn closing_releases_the_key_it_holds() {
        let mut keyboard = A8Keyboard::default();
        keyboard.open(true);
        let mut actions = Vec::new();
        keyboard.report(1.0, Some(Position::Space), None, &mut actions);
        assert_eq!(inputs(keyboard.close()), [change(Position::Space, false)]);
        assert!(!keyboard.is_open() && !keyboard.takes_pad());
    }

    #[test]
    fn every_key_has_a_switch_and_every_switch_a_key() {
        let all: Vec<_> = ROWS.into_iter().flatten().map(|cap| cap.position).collect();
        for &position in &all {
            assert!(by_position(position, true).is_some(), "{position:?}");
        }
        for position in [
            (0..12).map(Position::NumberRow).collect::<Vec<_>>(),
            (0..13).map(Position::TopRow).collect(),
            (0..11).map(Position::HomeRow).collect(),
            (0..10).map(Position::BottomRow).collect(),
        ]
        .into_iter()
        .flatten()
        {
            assert!(all.contains(&position), "{position:?}");
        }
    }

    #[test]
    fn a_controller_moves_to_the_key_under_the_same_spot() {
        let mut keyboard = A8Keyboard::default();
        keyboard.open(true);
        keyboard.selected = (4, 1); // Space
        keyboard.move_to_row(3);
        assert!(matches!(
            ROWS[keyboard.selected.0][keyboard.selected.1].position,
            Position::BottomRow(_)
        ));
    }
}

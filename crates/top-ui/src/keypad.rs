// SPDX-License-Identifier: MPL-2.0
//! The on-screen keypad or keyboard of a running game, drawn from the
//! device's [`DeviceKeys`] (ADR-0067 section 5).
//!
//! # Overview
//!
//! Many games of the Atari 5200, the Jaguar and the Odyssey² do not start
//! without a key that a gamepad does not have. This floating window offers
//! them over the running game: the game is not paused and the keyboard stays
//! with the game. Nothing here belongs to one console. The declaration gives
//! the caps, their widths and the size of the keys. Keys carry the game's own
//! names when the catalogue knows them. The player may add a picture of their
//! own above the keys, such as a scan of the game's overlay card.
//!
//! # Text
//!
//! 1. A mark is drawn as declared. A key with one cap may have a translation,
//!    `key-<device key>-<key>`, in the family's file.
//! 2. The title is `<device key>-title` where a family has one, and otherwise
//!    the word for the size of the panel.
//!
//! # Input
//!
//! 1. Pointer: a key is down while the pointer holds it, so a game that
//!    repeats a held key sees it held. A click on a modifier holds it until
//!    the next other key was pressed and released, or until a second click.
//! 2. Controller: only while the window owns the pads
//!    ([`Keypad::takes_pad`]), which it does when opened from the quick menu.
//!    The D-pad moves, South presses the key and closes the window, East or
//!    Guide closes it. South on a modifier holds it and leaves the window
//!    open. The first pointer press on the window gives the pads back to the
//!    game.
//! 3. Escape closes the window. A screen reader's activation taps a key.
//!
//! # Known unknowns
//!
//! * Two fingers on two keys: the interface toolkit reports one pointer, so
//!   only the first finger holds a key (ADR-0067 §5.2).
//!
//! # References
//!
//! * `docs/adr/0067-keypads-and-keyboards.md` section 5.
//! * `docs/adr/0036-atari-5200-family.md` sections 6 and 8.

use egui::{
    Align2, Context, Frame, Id, Key, Modifiers, Rect, Response, ScrollArea, Sense, TextureHandle,
    Ui, Window, pos2, vec2,
};
use top_host_api::{
    DeviceKeys, DevicePath, KeySet,
    keys::{Cap, KeySize, KeySpec},
};
use top_i18n::{active, t, tr};

use crate::design::{self, Button, radius, space, text};
use crate::pad::{PadAction, pad_actions};

/// A key of a [`KeySize::Pad`] panel.
const PAD_KEY: egui::Vec2 = vec2(92., 52.);
/// A key of a [`KeySize::Wide`] panel, where the window has room for it.
const WIDE_KEY: egui::Vec2 = vec2(56., 40.);
/// The narrowest a normal key gets before the panel scrolls: the target for a
/// finger of WCAG 2.2 §2.5.5.
const LEAST_WIDTH: f32 = 44.;
/// The gap between two keys.
const GAP: f32 = space::XS;
/// The widest and tallest the player's picture is drawn.
const PICTURE: egui::Vec2 = vec2(3. * PAD_KEY.x, 180.);

/// One cap of a panel where the panel draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    row: usize,
    /// Counts the caps of the row, not its gaps.
    column: usize,
    mark: &'static str,
    code: u8,
    /// The left edge and the width, in quarters of a key.
    left: u16,
    width: u16,
}

impl Place {
    /// Twice the middle, which has no fraction.
    const fn middle(self) -> u16 {
        2 * self.left + self.width
    }
}

/// Every cap of a panel, row by row.
fn places(keys: &'static DeviceKeys) -> impl Iterator<Item = Place> {
    keys.rows.iter().enumerate().flat_map(|(row, caps)| {
        let (mut left, mut column) = (0, 0);
        caps.iter().filter_map(move |cap| {
            let (Cap::Key { width, .. } | Cap::Gap { width }) = *cap;
            let start = left;
            left += u16::from(width);
            let Cap::Key { mark, code, width } = *cap else {
                return None;
            };
            column += 1;
            Some(Place {
                row,
                column: column - 1,
                mark,
                code,
                left: start,
                width: width.into(),
            })
        })
    })
}

/// The width of the widest row, in quarters of a key.
fn quarters(keys: &DeviceKeys) -> u16 {
    keys.rows
        .iter()
        .map(|caps| {
            caps.iter()
                .map(|cap| {
                    let (Cap::Key { width, .. } | Cap::Gap { width }) = *cap;
                    u16::from(width)
                })
                .sum()
        })
        .max()
        .unwrap_or(0)
}

/// How wide so many quarters of a key are. A key of two widths also covers
/// the gap between two normal keys.
fn width(quarters: u16, key: f32) -> f32 {
    f32::from(quarters) / 4. * (key + GAP) - GAP
}

fn spec(keys: &'static DeviceKeys, code: u8) -> Option<&'static KeySpec> {
    keys.keys.iter().find(|key| key.code == code)
}

/// What a cap says: its translation, if it is the only cap of its key and has
/// one, and otherwise its mark.
fn legend(keys: &'static DeviceKeys, place: Place) -> String {
    let only = places(keys)
        .filter(|other| other.code == place.code)
        .count()
        == 1;
    spec(keys, place.code)
        .filter(|_| only)
        .and_then(|key| translated(&format!("key-{}-{}", keys.key, key.key)))
        .unwrap_or_else(|| place.mark.to_owned())
}

fn translated(id: &str) -> Option<String> {
    active().has_message(id).then(|| tr(id))
}

fn title(keys: &DeviceKeys) -> String {
    translated(&format!("{}-title", keys.key)).unwrap_or_else(|| match keys.size {
        KeySize::Pad => t!("keypad-title"),
        KeySize::Wide => t!("keyboard-title"),
    })
}

/// The name of a place in the row of devices.
fn device_name(path: DevicePath) -> String {
    if path == DevicePath::CONSOLE {
        return t!("keypad-console");
    }
    let port = i64::from(path.port) + 1;
    let sockets: Vec<_> = path
        .sockets
        .iter()
        .take_while(|&&socket| socket != 0)
        .map(|socket| format!("-{socket}"))
        .collect();
    if sockets.is_empty() {
        t!("keypad-port", port = port)
    } else {
        t!("keypad-port", port = format!("{port}{}", sockets.concat()))
    }
}

/// Where the window sits. A wide keyboard leaves the top of the picture free,
/// where games print what is typed.
const fn anchor(size: KeySize) -> (Align2, egui::Vec2) {
    match size {
        KeySize::Pad => (Align2::RIGHT_CENTER, vec2(-space::LG, 0.)),
        KeySize::Wide => (Align2::CENTER_BOTTOM, vec2(0., -space::LG)),
    }
}

fn joined(one: KeySet, other: KeySet) -> KeySet {
    KeySet(std::array::from_fn(|word| one.0[word] | other.0[word]))
}

/// The keys of `one` that `other` does not have.
fn without(one: KeySet, other: KeySet) -> KeySet {
    KeySet(std::array::from_fn(|word| one.0[word] & !other.0[word]))
}

/// The game's name for a key, from the catalogue's `mark=name|mark=name`
/// text. The names are the manual's own and are not translated.
fn name_of<'a>(labels: &'a str, mark: &str) -> Option<&'a str> {
    labels
        .split('|')
        .filter_map(|entry| entry.split_once('='))
        .find_map(|(key, name)| (key == mark).then_some(name))
}

/// What the host tells the window each pass.
#[derive(Clone, Copy)]
pub struct KeypadModel<'a> {
    /// The devices with keys, in the order of the row that selects one. The
    /// window closes when there is none.
    pub devices: &'a [(DevicePath, &'static DeviceKeys)],
    /// The catalogue's key names for this game.
    pub labels: Option<&'a str>,
    /// The player's own picture for this game.
    pub picture: Option<&'a TextureHandle>,
    /// Why the chosen picture cannot be shown.
    pub picture_problem: Option<&'a str>,
    /// Offer the calibration of the device's stick.
    pub calibrate: bool,
}

/// What the player asked for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeypadAction {
    /// The keys now held on one device; none releases them.
    Keys {
        path: DevicePath,
        keys: KeySet,
    },
    ChoosePicture,
    RemovePicture,
    Calibrate {
        path: DevicePath,
    },
    Close,
}

/// The window's own state.
#[derive(Debug)]
pub struct Keypad {
    open: bool,
    takes_pad: bool,
    path: DevicePath,
    /// The keys last reported as held.
    held: KeySet,
    /// Modifiers held by a click, for the next key.
    latched: KeySet,
    /// The controller's selection, as `(row, column)`.
    selected: (usize, usize),
}

impl Default for Keypad {
    fn default() -> Self {
        Self {
            open: false,
            takes_pad: false,
            path: DevicePath::port(0),
            held: KeySet::EMPTY,
            latched: KeySet::EMPTY,
            selected: (0, 0),
        }
    }
}

impl Keypad {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// The device whose keys are on screen.
    #[must_use]
    pub const fn path(&self) -> DevicePath {
        self.path
    }

    /// Whether controllers move in this window instead of playing the game.
    #[must_use]
    pub const fn takes_pad(&self) -> bool {
        self.open && self.takes_pad
    }

    /// Open the window. `takes_pad` hands it the controllers. If the window is
    /// open already, a key that is down stays owed to the host.
    pub fn open(&mut self, takes_pad: bool) {
        self.open = true;
        self.takes_pad = takes_pad;
        // Start: what a player most often needs.
        self.selected = (0, 0);
    }

    /// Close without drawing, returning the release the host still owes.
    pub fn close(&mut self) -> Option<KeypadAction> {
        self.open = false;
        self.release()
    }

    /// Draw the window and return what the player asked for this pass.
    pub fn show(&mut self, ctx: &Context, model: &KeypadModel<'_>) -> Vec<KeypadAction> {
        let mut actions = Vec::new();
        if !self.open {
            return actions;
        }
        let shown = model
            .devices
            .iter()
            .find(|(path, _)| *path == self.path)
            .or(model.devices.first());
        let Some(&(path, keys)) = shown else {
            actions.extend(self.close());
            actions.push(KeypadAction::Close);
            return actions;
        };
        if path != self.path {
            actions.extend(self.release());
            self.path = path;
        }
        let mut pressed = None;
        let mut close = false;
        if self.takes_pad {
            (pressed, close) = self.navigate(ctx, keys);
        }
        close |= ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let mut open = true;
        let mut down = KeySet::EMPTY;
        let mut tapped = KeySet::EMPTY;
        let (align, offset) = anchor(keys.size);
        let shown = Window::new(title(keys))
            .id(Id::unique(("keypad", keys.key)))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(align, offset)
            .show(ctx, |ui| {
                design::comfortable(ui);
                if model.devices.len() > 1 {
                    self.device_row(ui, model.devices, &mut actions);
                }
                if let Some(picture) = model.picture {
                    ui.add(
                        egui::Image::new(picture)
                            .max_size(PICTURE)
                            .alt_text(t!("keypad-picture-alt")),
                    );
                }
                self.keys(ui, keys, model.labels, &mut down, &mut tapped);
                if let Some(problem) = model.picture_problem {
                    ui.label(text::help(problem));
                }
                self.footer(ui, model, &mut actions);
                if self.takes_pad {
                    ui.label(text::help(t!("keypad-pad-hint")));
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
        if let Some(code) = pressed {
            tapped = tapped.with(code);
            close |= !spec(keys, code).is_some_and(|key| key.modifier);
        }
        // Another device was selected in this pass: its keys start up.
        if self.path == path {
            self.report(keys, down, tapped, &mut actions);
        }
        if close || !open {
            actions.extend(self.close());
            actions.push(KeypadAction::Close);
        }
        actions
    }

    /// Let go of every key.
    fn release(&mut self) -> Option<KeypadAction> {
        self.latched = KeySet::EMPTY;
        (std::mem::take(&mut self.held) != KeySet::EMPTY).then_some(KeypadAction::Keys {
            path: self.path,
            keys: KeySet::EMPTY,
        })
    }

    /// Report the held keys when they change, and a tap the host would miss
    /// because the key went down and up within one pass. `down` is what the
    /// pointer holds and `tapped` what a click ended on.
    fn report(
        &mut self,
        keys: &DeviceKeys,
        down: KeySet,
        tapped: KeySet,
        actions: &mut Vec<KeypadAction>,
    ) {
        let path = self.path;
        let modifiers = keys
            .keys
            .iter()
            .filter(|key| key.modifier)
            .fold(KeySet::EMPTY, |set, key| set.with(key.code));
        // A second click on a held modifier lets it go.
        let clicked = without(tapped, without(tapped, modifiers));
        self.latched = joined(
            without(self.latched, clicked),
            without(clicked, self.latched),
        );
        let tapped = without(tapped, modifiers);
        let missed = without(tapped, joined(self.held, down));
        if missed != KeySet::EMPTY {
            actions.push(KeypadAction::Keys {
                path,
                keys: joined(joined(down, self.latched), missed),
            });
        }
        let released = without(without(self.held, modifiers), down);
        if missed != KeySet::EMPTY || released != KeySet::EMPTY {
            self.latched = KeySet::EMPTY;
        }
        let down = joined(down, self.latched);
        if missed != KeySet::EMPTY || down != self.held {
            actions.push(KeypadAction::Keys { path, keys: down });
        }
        self.held = down;
    }

    fn device_row(
        &mut self,
        ui: &mut Ui,
        devices: &[(DevicePath, &'static DeviceKeys)],
        actions: &mut Vec<KeypadAction>,
    ) {
        ui.horizontal(|ui| {
            for &(path, _) in devices {
                let chosen = self.path == path;
                if ui.selectable_label(chosen, device_name(path)).clicked() && !chosen {
                    actions.extend(self.release());
                    self.path = path;
                }
            }
        });
        ui.add_space(space::XS);
    }

    /// The caps. A wide keyboard gets narrower keys where the window has less
    /// room, down to [`LEAST_WIDTH`], and then scrolls sideways.
    fn keys(
        &self,
        ui: &mut Ui,
        keys: &'static DeviceKeys,
        labels: Option<&str>,
        down: &mut KeySet,
        tapped: &mut KeySet,
    ) {
        match keys.size {
            KeySize::Pad => {
                self.caps(ui, keys, PAD_KEY, labels, down, tapped);
            }
            KeySize::Wide => {
                let frame = Frame::window(ui.style()).total_margin().sum().x;
                let room = ui.ctx().content_rect().width() - 2. * space::LG - frame;
                let across = f32::from(quarters(keys).max(1)) / 4.;
                let fits = (room + GAP) / across - GAP;
                let key = vec2(fits.clamp(LEAST_WIDTH, WIDE_KEY.x), WIDE_KEY.y);
                if fits < LEAST_WIDTH {
                    ScrollArea::horizontal().max_width(room).show(ui, |ui| {
                        // The controller's selection stays in sight.
                        if let Some(at) = self.caps(ui, keys, key, labels, down, tapped) {
                            ui.scroll_to_rect(at, None);
                        }
                    });
                } else {
                    self.caps(ui, keys, key, labels, down, tapped);
                }
            }
        }
    }

    /// Draw the caps. Returns where the controller's selection is.
    fn caps(
        &self,
        ui: &mut Ui,
        keys: &'static DeviceKeys,
        key: egui::Vec2,
        labels: Option<&str>,
        down: &mut KeySet,
        tapped: &mut KeySet,
    ) -> Option<Rect> {
        #[allow(clippy::cast_precision_loss)] // A handful of rows.
        let top = |row: usize| row as f32 * (key.y + GAP);
        let size = vec2(width(quarters(keys), key.x), top(keys.rows.len()) - GAP);
        let (_, all) = ui.allocate_space(size);
        let mut selected = None;
        for place in places(keys) {
            let rect = Rect::from_min_size(
                all.min + vec2(f32::from(place.left) / 4. * (key.x + GAP), top(place.row)),
                vec2(width(place.width, key.x), key.y),
            );
            let at = (place.row, place.column);
            let response = ui.interact(rect, ui.scope_id().with(at), Sense::CLICK);
            let name = labels.and_then(|labels| name_of(labels, place.mark));
            let latched = self.latched.contains(place.code);
            let response = key_button(ui, response, &legend(keys, place), name, latched);
            if self.takes_pad && self.selected == at {
                design::focus_ring_at(ui, rect, radius::MD);
                selected = Some(rect);
            }
            if response.is_pointer_button_down_on() {
                *down = down.with(place.code);
            }
            if response.clicked() {
                *tapped = tapped.with(place.code);
            }
        }
        selected
    }

    fn footer(&self, ui: &mut Ui, model: &KeypadModel<'_>, actions: &mut Vec<KeypadAction>) {
        design::divider(ui, space::SM);
        ui.horizontal_wrapped(|ui| {
            if model.calibrate && ui.add(Button::ghost(&t!("keypad-calibrate"))).clicked() {
                actions.push(KeypadAction::Calibrate { path: self.path });
            }
            if ui
                .add(Button::ghost(&t!("keypad-choose-picture")))
                .clicked()
            {
                actions.push(KeypadAction::ChoosePicture);
            }
            if (model.picture.is_some() || model.picture_problem.is_some())
                && ui
                    .add(Button::ghost(&t!("keypad-remove-picture")))
                    .clicked()
            {
                actions.push(KeypadAction::RemovePicture);
            }
        });
    }

    /// Move and press with a controller; returns the code of the key pressed
    /// and whether to close. The pads also send arrow, Enter and Escape keys
    /// to the interface; those are taken here so that they do not act a second
    /// time on the window underneath.
    fn navigate(&mut self, ctx: &Context, keys: &'static DeviceKeys) -> (Option<u8>, bool) {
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
        let Some(mut at) = selection(keys, self.selected) else {
            return (None, false);
        };
        for event in pad_actions(ctx).into_iter().filter(|event| event.pressed) {
            match event.action {
                PadAction::Up | PadAction::Down | PadAction::Left | PadAction::Right => {
                    at = beside(keys, at, event.action).unwrap_or(at);
                }
                // What follows in the same pass was meant for another window.
                PadAction::Confirm if !event.repeat => {
                    pressed = Some(at.code);
                    break;
                }
                PadAction::Back | PadAction::QuickMenu if !event.repeat => {
                    close = true;
                    break;
                }
                _ => {}
            }
        }
        self.selected = (at.row, at.column);
        (pressed, close)
    }
}

/// The selected cap. A selection left from another device moves to the
/// nearest one that this device has.
fn selection(keys: &'static DeviceKeys, selected: (usize, usize)) -> Option<Place> {
    places(keys)
        .take_while(|place| (place.row, place.column) <= selected)
        .last()
        .or_else(|| places(keys).next())
}

/// The cap that a direction leads to: the next one of the row, or the one
/// nearest in the next row that has a cap.
fn beside(keys: &'static DeviceKeys, from: Place, way: PadAction) -> Option<Place> {
    let row = match way {
        PadAction::Up => {
            places(keys)
                .filter(|place| place.row < from.row)
                .last()?
                .row
        }
        PadAction::Down => places(keys).find(|place| place.row > from.row)?.row,
        PadAction::Left => {
            return places(keys)
                .filter(|place| place.row == from.row && place.column < from.column)
                .last();
        }
        _ => {
            return places(keys).find(|place| place.row == from.row && place.column > from.column);
        }
    };
    places(keys)
        .filter(|place| place.row == row)
        .min_by_key(|place| place.middle().abs_diff(from.middle()))
}

/// One key: its mark, and the game's name for it below. A modifier held by a
/// click looks pressed.
fn key_button(
    ui: &Ui,
    response: Response,
    mark: &str,
    name: Option<&str>,
    latched: bool,
) -> Response {
    let spoken = match name {
        Some(name) => t!("keypad-key-named", key = mark, name = name),
        None => mark.to_owned(),
    };
    let rect = response.rect;
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &spoken));
    let visuals = if latched {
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
    if let Some(name) = name {
        ui.painter().text(
            rect.center_top() + vec2(0., space::XS),
            Align2::CENTER_TOP,
            mark,
            font,
            ink,
        );
        let small = egui::TextStyle::Small.resolve(ui.style());
        let mut job =
            egui::text::LayoutJob::simple(name.to_owned(), small, ink, rect.width() - space::XS);
        job.wrap.max_rows = 2;
        job.halign = egui::Align::Center;
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(
            pos2(
                rect.center().x,
                rect.bottom() - galley.size().y - space::XXS,
            ),
            galley,
            ink,
        );
    } else {
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, mark, font, ink);
    }
    match name {
        // The key may be too narrow for the whole name.
        Some(name) => response.on_hover_text(name),
        None => response,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use top_host_api::controls::Hint;

    use super::*;

    const SHIFT: u8 = 200;
    const A: u8 = 70;

    const fn cap(mark: &'static str, code: u8, width: u8) -> Cap {
        Cap::Key { mark, code, width }
    }

    const fn key(code: u8, key: &'static str, modifier: bool) -> KeySpec {
        KeySpec {
            code,
            key,
            label: key,
            usage: [0; 2],
            hint: Hint::None,
            quick: false,
            modifier,
        }
    }

    /// Wide keys, a hole, a row without keys and a key with two caps.
    const KEYBOARD: DeviceKeys = DeviceKeys {
        key: "test-keyboard",
        size: KeySize::Wide,
        rows: &[
            &[
                Cap::Gap { width: 2 },
                cap("A", A, 4),
                cap("B", 1, 4),
                Cap::Gap { width: 4 },
                cap("C", 2, 4),
            ],
            &[Cap::Gap { width: 4 }],
            &[cap("SHIFT", SHIFT, 9), cap("SHIFT", SHIFT, 9)],
        ],
        keys: &[
            key(SHIFT, "shift", true),
            key(A, "a", false),
            key(1, "b", false),
            key(2, "c", false),
        ],
        characters: &[],
        serial: false,
        tap: 1,
    };

    fn set(codes: &[u8]) -> KeySet {
        codes
            .iter()
            .fold(KeySet::EMPTY, |set, &code| set.with(code))
    }

    /// The sets reported for one pass after another.
    fn reported(keypad: &mut Keypad, passes: &[(&[u8], &[u8])]) -> Vec<KeySet> {
        let mut actions = Vec::new();
        for (down, tapped) in passes {
            keypad.report(&KEYBOARD, set(down), set(tapped), &mut actions);
        }
        actions
            .into_iter()
            .map(|action| match action {
                KeypadAction::Keys { path, keys } => {
                    assert_eq!(path, DevicePath::port(0));
                    keys
                }
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn opened() -> Keypad {
        let mut keypad = Keypad::default();
        keypad.open(false);
        keypad
    }

    #[test]
    fn a_game_names_only_the_keys_it_uses() {
        let labels = "*=Easy|#=1-2 Players|0=Joystick/Keypad";
        assert_eq!(name_of(labels, "#"), Some("1-2 Players"));
        assert_eq!(name_of(labels, "0"), Some("Joystick/Keypad"));
        assert_eq!(name_of(labels, "1"), None);
        assert_eq!(name_of(labels, "Start"), None);
    }

    #[test]
    fn a_quick_click_still_reaches_the_game() {
        assert_eq!(
            reported(&mut opened(), &[(&[], &[A])]),
            [set(&[A]), KeySet::EMPTY]
        );
    }

    #[test]
    fn a_held_key_is_reported_once_and_released_on_close() {
        let mut keypad = opened();
        assert_eq!(
            reported(&mut keypad, &[(&[A], &[]), (&[A], &[])]),
            [set(&[A])]
        );
        assert_eq!(
            keypad.close(),
            Some(KeypadAction::Keys {
                path: DevicePath::port(0),
                keys: KeySet::EMPTY
            })
        );
        assert_eq!(keypad.close(), None);
    }

    #[test]
    fn opening_an_open_panel_does_not_forget_a_held_key() {
        let mut keypad = opened();
        assert_eq!(reported(&mut keypad, &[(&[A], &[])]), [set(&[A])]);
        keypad.open(true);
        assert_eq!(reported(&mut keypad, &[(&[], &[])]), [KeySet::EMPTY]);
    }

    #[test]
    fn a_clicked_modifier_holds_for_one_key() {
        // Shift down and up, a held for two passes, then b alone.
        assert_eq!(
            reported(
                &mut opened(),
                &[
                    (&[SHIFT], &[]),
                    (&[], &[SHIFT]),
                    (&[A], &[]),
                    (&[A], &[]),
                    (&[], &[A]),
                    (&[1], &[]),
                ]
            ),
            [set(&[SHIFT]), set(&[SHIFT, A]), KeySet::EMPTY, set(&[1])]
        );
        // The same with a click inside one pass.
        assert_eq!(
            reported(&mut opened(), &[(&[], &[SHIFT]), (&[], &[A])]),
            [set(&[SHIFT]), set(&[SHIFT, A]), KeySet::EMPTY]
        );
    }

    #[test]
    fn a_second_click_lets_a_modifier_go() {
        assert_eq!(
            reported(&mut opened(), &[(&[], &[SHIFT]), (&[], &[SHIFT])]),
            [set(&[SHIFT]), KeySet::EMPTY]
        );
        let mut keypad = opened();
        reported(&mut keypad, &[(&[], &[SHIFT])]);
        assert!(keypad.close().is_some());
        keypad.open(false);
        assert_eq!(reported(&mut keypad, &[(&[A], &[])]), [set(&[A])]);
    }

    #[test]
    fn a_direction_leads_to_the_nearest_cap() {
        let at = |code| places(&KEYBOARD).find(|place| place.code == code).unwrap();
        let to = |from, way| beside(&KEYBOARD, from, way).map(|place| (place.row, place.column));
        // Over the row that has no key, by the middle of the caps.
        assert_eq!(to(at(A), PadAction::Down), Some((2, 0)));
        assert_eq!(to(at(2), PadAction::Down), Some((2, 1)));
        assert_eq!(to(at(SHIFT), PadAction::Up), Some((0, 0)));
        assert_eq!(to(at(1), PadAction::Right), Some((0, 2)));
        assert_eq!(to(at(2), PadAction::Right), None);
        assert_eq!(to(at(A), PadAction::Left), None);
        assert_eq!(to(at(A), PadAction::Up), None);
    }

    #[test]
    fn a_controller_reaches_every_cap() {
        let all: BTreeSet<_> = places(&KEYBOARD)
            .map(|place| (place.row, place.column))
            .collect();
        let mut seen = BTreeSet::new();
        let mut next = vec![selection(&KEYBOARD, (0, 0)).unwrap()];
        while let Some(place) = next.pop() {
            if seen.insert((place.row, place.column)) {
                next.extend(
                    [
                        PadAction::Up,
                        PadAction::Down,
                        PadAction::Left,
                        PadAction::Right,
                    ]
                    .into_iter()
                    .filter_map(|way| beside(&KEYBOARD, place, way)),
                );
            }
        }
        assert_eq!(seen, all);
    }

    #[test]
    fn a_selection_from_another_device_stays_inside() {
        let at = |selected| selection(&KEYBOARD, selected).map(|place| (place.row, place.column));
        assert_eq!(at((2, 1)), Some((2, 1)));
        assert_eq!(at((9, 9)), Some((2, 1)));
        assert_eq!(at((1, 5)), Some((0, 2)));
    }

    #[test]
    fn a_wide_key_covers_the_gaps_it_replaces() {
        let same = |one: f32, other: f32| assert!((one - other).abs() < 0.001, "{one} {other}");
        same(width(4, 56.), 56.);
        same(width(8, 56.), 2. * 56. + GAP);
        assert_eq!(quarters(&KEYBOARD), 18);
    }
}

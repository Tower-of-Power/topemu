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
//! own above the keys, such as a scan of the game's overlay card, or turn on
//! **Keys on the picture** to place the caps as outlines inside four insets on
//! the picture (ADR-0067 C5).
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
//!    Guide closes it. A detachable keyboard stays open to type words.
//!    South on a modifier holds it and leaves the window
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
    Align2, Area, Color32, Context, Frame, Id, Key, Modifiers, Order, Rect, Response, ScrollArea,
    Sense, Slider, Stroke, StrokeKind, TextureHandle, Ui, Window, pos2, vec2,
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
/// A compact key inside the borderless in-play key picker (ADR-0067 §5.3).
const PICKER_KEY: egui::Vec2 = vec2(60., 38.);
/// The narrowest a normal key gets before the panel scrolls: the target for a
/// finger of WCAG 2.2 §2.5.5.
const LEAST_WIDTH: f32 = 44.;
/// The smallest a key gets on the player's picture: the target of WCAG 2.2
/// §2.5.8.
const LEAST_ON_PICTURE: f32 = 24.;
/// What a key on the player's picture leaves free on each side of its cell.
const CELL_MARGIN: f32 = 1.5;
/// The gap between two keys.
const GAP: f32 = space::XS;
/// The widest and tallest the player's picture is drawn.
const PICTURE: egui::Vec2 = vec2(3. * PAD_KEY.x, 180.);

/// One cap of a panel where the panel draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub(crate) row: usize,
    /// Counts the caps of the row, not its gaps.
    pub(crate) column: usize,
    pub(crate) mark: &'static str,
    pub(crate) code: u8,
    /// The left edge and the width, in quarters of a key.
    pub(crate) left: u16,
    pub(crate) width: u16,
}

impl Place {
    /// Twice the middle, which has no fraction.
    const fn middle(self) -> u16 {
        2 * self.left + self.width
    }
}

/// Every cap of a panel, row by row.
pub(crate) fn places(keys: &'static DeviceKeys) -> impl Iterator<Item = Place> {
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
pub(crate) fn quarters(keys: &DeviceKeys) -> u16 {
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
pub(crate) fn width(quarters: u16, key: f32) -> f32 {
    f32::from(quarters) / 4. * (key + GAP) - GAP
}

fn spec(keys: &'static DeviceKeys, code: u8) -> Option<&'static KeySpec> {
    keys.keys.iter().find(|key| key.code == code)
}

/// What a cap says: its translation, if it is the only cap of its key and has
/// one, and otherwise its mark.
pub(crate) fn legend(keys: &'static DeviceKeys, place: Place) -> String {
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

pub(crate) fn title(keys: &DeviceKeys) -> String {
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

/// A game's printed-card key names for one device (and optionally one port),
/// keyed by [`KeySpec::key`] (ADR-0067 C1, C2). Names are not translated.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyCardNames {
    pub device: &'static str,
    pub port: Option<u32>,
    pub names: &'static [(&'static str, &'static str)],
}

/// Look up the printed-card name of `code` on `keys` at `path`, preferring a
/// port-specific card over a shared one (ADR-0067 C1, C2).
#[must_use]
pub fn card_name(
    cards: &[KeyCardNames],
    keys: &DeviceKeys,
    path: DevicePath,
    code: u8,
) -> Option<&'static str> {
    let key = keys
        .keys
        .iter()
        .find(|spec| spec.code == code)
        .map(|spec| spec.key)?;
    let find = |port| {
        cards
            .iter()
            .filter(|card| card.device == keys.key && card.port == port)
            .find_map(|card| {
                card.names
                    .iter()
                    .find_map(|&(k, name)| (k == key).then_some(name))
            })
    };
    if path != DevicePath::CONSOLE
        && let Some(name) = find(Some(path.port))
    {
        return Some(name);
    }
    find(None)
}

/// The game's name for a key, from the catalogue's `mark=name|mark=name`
/// text. The names are the manual's own and are not translated.
fn name_of<'a>(labels: &'a str, mark: &str) -> Option<&'a str> {
    labels
        .split('|')
        .filter_map(|entry| entry.split_once('='))
        .find_map(|(key, name)| (key == mark).then_some(name))
}

fn cap_card_name<'a>(
    cards: &'a [KeyCardNames],
    labels: Option<&'a str>,
    keys: &'static DeviceKeys,
    path: DevicePath,
    place: Place,
) -> Option<&'a str> {
    card_name(cards, keys, path, place.code)
        .or_else(|| labels.and_then(|labels| name_of(labels, place.mark)))
}

/// Four insets from the edges of a card picture to its key area, in
/// thousandths of the picture's width and height (ADR-0067 C5).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CardArea {
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
}

impl CardArea {
    /// Whole picture along one axis, in thousandths.
    pub const SCALE: u16 = 1000;
    /// Smallest remaining span for the key area along one axis, in thousandths.
    pub const MIN_SPAN: u16 = 50;
    /// Largest sum of two opposite insets, in thousandths.
    pub const MAX_SUM: u16 = Self::SCALE - Self::MIN_SPAN;

    /// Parse four space-separated fractions of the picture (`left top right bottom`).
    #[must_use]
    pub fn read(value: &str) -> Option<Self> {
        let mut parts = value.split_whitespace();
        let left = parse_fraction(parts.next()?)?;
        let top = parse_fraction(parts.next()?)?;
        let right = parse_fraction(parts.next()?)?;
        let bottom = parse_fraction(parts.next()?)?;
        (parts.next().is_none() && left + right <= Self::MAX_SUM && top + bottom <= Self::MAX_SUM)
            .then_some(Self {
                left,
                top,
                right,
                bottom,
            })
    }

    /// Clamp each inset so at least [`Self::MIN_SPAN`] remains on each axis.
    #[must_use]
    pub const fn clamped(self) -> Self {
        let left = if self.left > Self::MAX_SUM {
            Self::MAX_SUM
        } else {
            self.left
        };
        let max_right = Self::MAX_SUM - left;
        let right = if self.right > max_right {
            max_right
        } else {
            self.right
        };
        let top = if self.top > Self::MAX_SUM {
            Self::MAX_SUM
        } else {
            self.top
        };
        let max_bottom = Self::MAX_SUM - top;
        let bottom = if self.bottom > max_bottom {
            max_bottom
        } else {
            self.bottom
        };
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Format the four insets as decimal fractions of the picture.
    #[must_use]
    pub fn write(self) -> String {
        let Self {
            left,
            top,
            right,
            bottom,
        } = self.clamped();
        format!("0.{left:03} 0.{top:03} 0.{right:03} 0.{bottom:03}")
    }

    /// The key area inside `outer`.
    #[must_use]
    pub fn rect_in(self, outer: Rect) -> Rect {
        let area = self.clamped();
        let scale = f32::from(Self::SCALE);
        let w = outer.width();
        let h = outer.height();
        Rect::from_min_max(
            pos2(
                outer.left() + f32::from(area.left) / scale * w,
                outer.top() + f32::from(area.top) / scale * h,
            ),
            pos2(
                outer.right() - f32::from(area.right) / scale * w,
                outer.bottom() - f32::from(area.bottom) / scale * h,
            ),
        )
    }
}

/// Parse one decimal fraction in `0..=0.950` as thousandths.
fn parse_fraction(token: &str) -> Option<u16> {
    let (whole, frac) = match token.split_once('.') {
        Some((whole, frac)) => (whole, frac),
        None => (token, ""),
    };
    if (whole.is_empty() && frac.is_empty())
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || !frac.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    if whole.bytes().any(|byte| byte != b'0') {
        return None;
    }
    let digit = |index: usize| {
        frac.as_bytes()
            .get(index)
            .map_or(0_u16, |&byte| u16::from(byte - b'0'))
    };
    let mut thousandths = digit(0) * 100 + digit(1) * 10 + digit(2);
    if digit(3) >= 5 {
        thousandths += 1;
    }
    (thousandths <= CardArea::MAX_SUM).then_some(thousandths)
}

/// What the host tells the window each pass.
#[derive(Clone, Copy)]
pub struct KeypadModel<'a> {
    /// The devices with keys, in the order of the row that selects one. The
    /// window closes when there is none.
    pub devices: &'a [(DevicePath, &'static DeviceKeys)],
    /// The catalogue's key names for this game.
    pub labels: Option<&'a str>,
    /// Declared printed-card key names for this game (ADR-0067 C1, C2).
    pub key_names: &'a [KeyCardNames],
    /// The player's own picture for this game.
    pub picture: Option<&'a TextureHandle>,
    /// Why the chosen picture cannot be shown.
    pub picture_problem: Option<&'a str>,
    /// When set, the caps are drawn as outlines on the picture inside these
    /// insets (ADR-0067 C5). Ignored when there is no picture.
    pub card_area: Option<CardArea>,
    /// Offer the calibration of the device's stick.
    pub calibrate: bool,
    /// When the active device has non-quick keys (H4), whether typing mode is
    /// currently on (`Some(true)` / `Some(false)`). `None` for pure keypads.
    pub typing: Option<bool>,
    /// Connection state of a detachable keyboard. These panels stay open for
    /// typing and hold each chord long enough for a firmware scan.
    pub attached: Option<bool>,
}

/// What the player asked for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeypadAction {
    /// The keys now held on one device; none releases them.
    Keys {
        path: DevicePath,
        keys: KeySet,
    },
    /// Toggle typing mode on `path` (ADR-0067 §4.2, H4).
    SetTyping {
        path: DevicePath,
        active: bool,
    },
    /// Connect the detachable keyboard shown in this window.
    Attach,
    ChoosePicture,
    RemovePicture,
    /// Change **Keys on the picture** for the active device. `None` puts the
    /// picture above the keys; `settled` is false while a slider is dragged.
    SetCardArea {
        path: DevicePath,
        area: Option<CardArea>,
        settled: bool,
    },
    Calibrate {
        path: DevicePath,
    },
    Close,
}

/// Pointer presses gathered in one pass of drawing the keys.
#[derive(Clone, Copy, Default)]
struct KeyPresses {
    down: KeySet,
    tapped: KeySet,
}

/// Short pointer, controller and accessibility taps wait their turn so
/// successive letters never shorten or overlap an earlier chord.
#[derive(Debug, Default)]
struct Typing {
    pointer: KeySet,
    pending: std::collections::VecDeque<KeySet>,
    release_at: f64,
}

/// State of the **Keys on the picture** controls in the open window.
#[derive(Debug, Default)]
struct AreaEdit {
    open: bool,
    moving: bool,
    last: CardArea,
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
    typing: Typing,
    /// The controller's selection, as `(row, column)`.
    selected: (usize, usize),
    /// State of the **Keys on the picture** editor.
    area: AreaEdit,
}

impl Default for Keypad {
    fn default() -> Self {
        Self {
            open: false,
            takes_pad: false,
            path: DevicePath::port(0),
            held: KeySet::EMPTY,
            latched: KeySet::EMPTY,
            typing: Typing::default(),
            selected: (0, 0),
            area: AreaEdit::default(),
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
        self.area.open = false;
        self.area.moving = false;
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
            self.area = AreaEdit::default();
            self.path = path;
        }
        let mut pressed = None;
        let mut close = false;
        if self.takes_pad {
            (pressed, close) = self.navigate(ctx, keys);
        }
        close |= ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let mut open = true;
        let mut pointer = KeyPresses::default();
        let original_area = model.card_area.map(CardArea::clamped);
        let mut edited_area = original_area;
        if let Some(area) = edited_area {
            self.area.last = area;
        }
        let mut dragged = false;
        let (align, offset) = anchor(keys.size);
        let shown = Window::new(title(keys))
            .id(Id::unique(("keypad", keys.key)))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(align, offset)
            .show(ctx, |ui| {
                self.window_body(
                    ui,
                    keys,
                    model,
                    &mut pointer,
                    &mut edited_area,
                    &mut dragged,
                    &mut actions,
                );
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
            if model.attached == Some(false) {
                actions.push(KeypadAction::Attach);
            } else {
                pointer.tapped = pointer.tapped.with(code);
                close |=
                    model.attached.is_none() && !spec(keys, code).is_some_and(|key| key.modifier);
            }
        }
        let closing = close || !open;
        // Another device was selected in this pass: its keys start up.
        if self.path == path {
            self.report_panel(ctx, model, keys, pointer, &mut actions);
            if model.picture.is_some() {
                let dragged = dragged && !closing;
                let settling = std::mem::replace(&mut self.area.moving, dragged) && !dragged;
                if settling || edited_area != original_area {
                    actions.push(KeypadAction::SetCardArea {
                        path,
                        area: edited_area,
                        settled: !dragged,
                    });
                }
            } else {
                self.area.moving = false;
            }
        }
        if closing {
            actions.extend(self.close());
            actions.push(KeypadAction::Close);
        }
        actions
    }

    #[allow(clippy::too_many_arguments)]
    fn window_body(
        &mut self,
        ui: &mut Ui,
        keys: &'static DeviceKeys,
        model: &KeypadModel<'_>,
        pointer: &mut KeyPresses,
        edited_area: &mut Option<CardArea>,
        dragged: &mut bool,
        actions: &mut Vec<KeypadAction>,
    ) {
        design::comfortable(ui);
        if model.devices.len() > 1 {
            self.device_row(ui, model.devices, actions);
        }
        if model.attached == Some(false) {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(&format!("{}-detached", keys.key)));
                let label = tr(&format!("{}-attach", keys.key));
                if ui.add(Button::primary(&label)).clicked() {
                    actions.push(KeypadAction::Attach);
                }
            });
            ui.add_enabled_ui(false, |ui| {
                self.keys(ui, keys, model.labels, model.key_names, pointer);
            });
            return;
        }
        if let Some(picture) = model.picture {
            let fits = keys_fit_picture(ui, keys, picture);
            if let Some(area) = edited_area.filter(|_| fits) {
                self.caps_on_picture(
                    ui,
                    keys,
                    picture,
                    area,
                    model.labels,
                    model.key_names,
                    pointer,
                );
            } else {
                ui.add(
                    egui::Image::new(picture)
                        .max_size(PICTURE)
                        .alt_text(t!("keypad-picture-alt")),
                );
                self.keys(ui, keys, model.labels, model.key_names, pointer);
            }
            if fits {
                self.area_controls(ui, edited_area, dragged);
            }
        } else {
            self.keys(ui, keys, model.labels, model.key_names, pointer);
        }
        if let Some(problem) = model.picture_problem {
            ui.label(text::help(problem));
        }
        self.footer(ui, model, actions);
        if model.attached.is_some() {
            ui.label(text::help(tr(&format!("{}-hint", keys.key))));
        } else if self.takes_pad {
            ui.label(text::help(t!("keypad-pad-hint")));
        }
    }

    /// Let go of every key.
    fn release(&mut self) -> Option<KeypadAction> {
        self.latched = KeySet::EMPTY;
        self.typing = Typing::default();
        (std::mem::take(&mut self.held) != KeySet::EMPTY).then_some(KeypadAction::Keys {
            path: self.path,
            keys: KeySet::EMPTY,
        })
    }

    fn report_panel(
        &mut self,
        ctx: &Context,
        model: &KeypadModel<'_>,
        keys: &DeviceKeys,
        pointer: KeyPresses,
        actions: &mut Vec<KeypadAction>,
    ) {
        match model.attached {
            None => self.report(keys, pointer.down, pointer.tapped, actions),
            Some(false) => actions.extend(self.release()),
            Some(true) => {
                let now = ctx.input(|input| input.time);
                self.type_chord(keys, now, pointer, actions);
                if self.held != KeySet::EMPTY || !self.typing.pending.is_empty() {
                    ctx.request_repaint();
                }
            }
        }
    }

    /// Keep a modifier local until a letter arrives. A pointer click on
    /// release belongs to the press we already saw, even if it is queued.
    fn type_chord(
        &mut self,
        keys: &DeviceKeys,
        now: f64,
        pointer: KeyPresses,
        actions: &mut Vec<KeypadAction>,
    ) {
        const MIN_HOLD: f64 = 0.1;
        let modifiers = self.latch_modifiers(keys, pointer.tapped);
        let down = without(pointer.down, modifiers);
        let pressed = without(
            joined(down, without(pointer.tapped, modifiers)),
            self.typing.pointer,
        );
        self.typing.pointer = down;
        if pressed != KeySet::EMPTY {
            self.typing
                .pending
                .push_back(joined(pressed, std::mem::take(&mut self.latched)));
        }
        if self.held != KeySet::EMPTY {
            if now < self.typing.release_at || without(self.held, modifiers) == down {
                return;
            }
            self.held = KeySet::EMPTY;
        } else if let Some(chord) = self.typing.pending.pop_front() {
            self.held = chord;
            self.typing.release_at = now + MIN_HOLD;
        } else {
            return;
        }
        actions.push(KeypadAction::Keys {
            path: self.path,
            keys: self.held,
        });
    }

    fn latch_modifiers(&mut self, keys: &DeviceKeys, tapped: KeySet) -> KeySet {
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
        modifiers
    }

    /// Report held keys when they change, including a tap that began and
    /// ended within one pass.
    fn report(
        &mut self,
        keys: &DeviceKeys,
        down: KeySet,
        tapped: KeySet,
        actions: &mut Vec<KeypadAction>,
    ) {
        let path = self.path;
        let modifiers = self.latch_modifiers(keys, tapped);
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
                    self.area = AreaEdit::default();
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
        key_names: &[KeyCardNames],
        presses: &mut KeyPresses,
    ) {
        match keys.size {
            KeySize::Pad => {
                self.caps(ui, keys, PAD_KEY, labels, key_names, presses);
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
                        if let Some(at) = self.caps(ui, keys, key, labels, key_names, presses) {
                            ui.scroll_to_rect(at, None);
                        }
                    });
                } else {
                    self.caps(ui, keys, key, labels, key_names, presses);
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
        key_names: &[KeyCardNames],
        presses: &mut KeyPresses,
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
            let name = cap_card_name(key_names, labels, keys, self.path, place);
            let latched = self.latched.contains(place.code);
            let response = key_button(ui, response, &legend(keys, place), name, latched);
            if self.takes_pad && self.selected == at {
                design::focus_ring_at(ui, rect, radius::MD);
                selected = Some(rect);
            }
            if response.is_pointer_button_down_on() {
                presses.down = presses.down.with(place.code);
            }
            if response.clicked() {
                presses.tapped = presses.tapped.with(place.code);
            }
        }
        selected
    }

    /// Draw the player's card picture with the caps as outlines inside `area`
    /// (ADR-0067 C5).
    #[allow(clippy::too_many_arguments)]
    fn caps_on_picture(
        &self,
        ui: &mut Ui,
        keys: &'static DeviceKeys,
        picture: &TextureHandle,
        area: CardArea,
        labels: Option<&str>,
        key_names: &[KeyCardNames],
        presses: &mut KeyPresses,
    ) {
        let size = card_picture_size(ui, keys, picture.size_vec2());
        let (_, outer) = ui.allocate_space(size);
        egui::Image::new((picture.id(), size)).paint_at(ui, outer);
        let inner = with_room(area.rect_in(outer), outer, least_key_area(keys));
        if self.area.open {
            ui.painter().rect_stroke(
                inner,
                0,
                Stroke::new(1.5, design::DARK.accent),
                StrokeKind::Inside,
            );
        }
        let total_quarters = f32::from(quarters(keys).max(1));
        #[allow(clippy::cast_precision_loss)] // A handful of rows.
        let rows = keys.rows.len().max(1) as f32;
        for place in places(keys) {
            let x0 = inner.left() + f32::from(place.left) / total_quarters * inner.width();
            let x1 =
                inner.left() + f32::from(place.left + place.width) / total_quarters * inner.width();
            #[allow(clippy::cast_precision_loss)] // A handful of rows.
            let y0 = inner.top() + place.row as f32 / rows * inner.height();
            #[allow(clippy::cast_precision_loss)] // A handful of rows.
            let y1 = inner.top() + (place.row + 1) as f32 / rows * inner.height();
            let cell = Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
            let rect = cell.shrink(CELL_MARGIN);
            let at = (place.row, place.column);
            let response = ui.interact(rect, ui.scope_id().with(at), Sense::CLICK);
            let name = cap_card_name(key_names, labels, keys, self.path, place);
            let latched = self.latched.contains(place.code);
            let response = key_outline(ui, response, &legend(keys, place), name, latched);
            if self.takes_pad && self.selected == at {
                design::focus_ring_at(ui, rect, radius::SM);
            }
            if response.is_pointer_button_down_on() {
                presses.down = presses.down.with(place.code);
            }
            if response.clicked() {
                presses.tapped = presses.tapped.with(place.code);
            }
        }
    }

    /// Checkbox for **Keys on the picture** and its four inset sliders.
    fn area_controls(&mut self, ui: &mut Ui, edited: &mut Option<CardArea>, dragged: &mut bool) {
        ui.add_space(space::XS);
        ui.horizontal(|ui| {
            let mut on = edited.is_some();
            let toggle = ui.checkbox(&mut on, t!("keypad-keys-on-picture"));
            design::focus_ring(ui, &toggle);
            if toggle.changed() {
                if on {
                    *edited = Some(self.area.last);
                    self.area.open = true;
                } else {
                    *edited = None;
                    self.area.open = false;
                }
            }
            if edited.is_some() {
                let button = ui.add(Button::ghost(&t!("keypad-key-area")));
                design::focus_ring(ui, &button);
                if button.clicked() {
                    self.area.open = !self.area.open;
                }
            }
        });
        if self.area.open
            && let Some(area) = edited.as_mut()
        {
            *dragged |= area_sliders(ui, area);
        }
    }

    fn footer(&self, ui: &mut Ui, model: &KeypadModel<'_>, actions: &mut Vec<KeypadAction>) {
        design::divider(ui, space::SM);
        ui.horizontal_wrapped(|ui| {
            if let Some(active) = model.typing {
                let label = if active {
                    t!("shell-menu-stop-typing-plain")
                } else {
                    t!("shell-menu-type-in-game")
                };
                if ui.add(Button::ghost(&label)).clicked() {
                    actions.push(KeypadAction::SetTyping {
                        path: self.path,
                        active: !active,
                    });
                }
            }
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

/// Size of the card picture when keys are drawn on it, keeping its aspect ratio.
fn card_picture_size(ui: &Ui, keys: &DeviceKeys, natural: egui::Vec2) -> egui::Vec2 {
    let content = ui.ctx().content_rect();
    let frame = Frame::window(ui.style()).total_margin().sum().x;
    let room_x = (content.width() - 2. * space::LG - frame).max(200.);
    let max_x = match keys.size {
        KeySize::Pad => (3. * PAD_KEY.x).min(room_x),
        KeySize::Wide => width(quarters(keys).max(4), WIDE_KEY.x).min(room_x),
    };
    let max_y = (content.height() * 0.65).clamp(180., 420.);
    let tex_x = natural.x.max(1.);
    let tex_y = natural.y.max(1.);
    let scale = (max_x / tex_x).min(max_y / tex_y);
    vec2(tex_x * scale, tex_y * scale)
}

/// Whether the whole picture has room for the keys. A picture that is much
/// wider or taller than the panel does not: it stays above the keys.
fn keys_fit_picture(ui: &Ui, keys: &'static DeviceKeys, picture: &TextureHandle) -> bool {
    let size = card_picture_size(ui, keys, picture.size_vec2());
    let least = least_key_area(keys);
    size.x >= least.x && size.y >= least.y
}

/// The smallest key area where the part of every key that takes a click is
/// [`LEAST_ON_PICTURE`] or more a side.
fn least_key_area(keys: &'static DeviceKeys) -> egui::Vec2 {
    let cell = LEAST_ON_PICTURE + 2. * CELL_MARGIN;
    let narrowest = places(keys).map(|place| place.width).min().unwrap_or(4);
    let across = f32::from(quarters(keys).max(1)) / f32::from(narrowest.max(1));
    #[allow(clippy::cast_precision_loss)] // A handful of rows.
    let rows = keys.rows.len().max(1) as f32;
    vec2(across * cell, rows * cell)
}

/// `inner`, made as large as `least` where the insets leave less, around the
/// same middle as far as `outer` allows.
fn with_room(inner: Rect, outer: Rect, least: egui::Vec2) -> Rect {
    let span = |from: f32, to: f32, start: f32, end: f32, least: f32| {
        if to - from >= least {
            return (from, to);
        }
        let from = (f32::midpoint(from, to) - least / 2.)
            .min(end - least)
            .max(start);
        (from, from + least)
    };
    let (left, right) = span(
        inner.left(),
        inner.right(),
        outer.left(),
        outer.right(),
        least.x,
    );
    let (top, bottom) = span(
        inner.top(),
        inner.bottom(),
        outer.top(),
        outer.bottom(),
        least.y,
    );
    Rect::from_min_max(pos2(left, top), pos2(right, bottom))
}

/// Four inset sliders for **Keys on the picture**. Returns whether one is
/// being dragged.
fn area_sliders(ui: &mut Ui, area: &mut CardArea) -> bool {
    let mut dragged = false;
    let mut row = |value: &mut u16, max: u16, label: String| {
        let slider = Slider::new(value, 0..=max)
            .custom_formatter(|value, _| format!("{:.1} %", value / 10.))
            .custom_parser(|text| {
                let number = text.trim().trim_end_matches('%').trim_end();
                Some(number.replace(',', ".").parse::<f64>().ok()? * 10.)
            });
        let response = design::slider(ui, slider.text(label.as_str()));
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(label.as_str());
        });
        design::focus_ring(ui, &response);
        dragged |= response.dragged();
    };
    let max_left = CardArea::MAX_SUM.saturating_sub(area.right);
    row(&mut area.left, max_left, t!("keypad-area-left"));
    let max_top = CardArea::MAX_SUM.saturating_sub(area.bottom);
    row(&mut area.top, max_top, t!("keypad-area-top"));
    let max_right = CardArea::MAX_SUM.saturating_sub(area.left);
    row(&mut area.right, max_right, t!("keypad-area-right"));
    let max_bottom = CardArea::MAX_SUM.saturating_sub(area.top);
    row(&mut area.bottom, max_bottom, t!("keypad-area-bottom"));
    dragged
}

/// One key drawn as an outline over the player's card picture (ADR-0067 C5).
fn key_outline(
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
    let active = latched || response.is_pointer_button_down_on();
    let fill = if active {
        design::DARK.accent.gamma_multiply(0.35)
    } else if response.hovered() {
        Color32::from_white_alpha(36)
    } else {
        Color32::TRANSPARENT
    };
    let outer_stroke = Stroke::new(2., Color32::from_black_alpha(150));
    let inner_stroke = if active {
        Stroke::new(2., design::DARK.accent)
    } else if response.hovered() {
        Stroke::new(1.5, Color32::from_white_alpha(230))
    } else {
        Stroke::new(1., Color32::from_white_alpha(170))
    };
    let painter = ui.painter();
    painter.rect(rect, radius::SM, fill, outer_stroke, StrokeKind::Outside);
    painter.rect_stroke(rect, radius::SM, inner_stroke, StrokeKind::Inside);
    response.on_hover_text(spoken)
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

/// One open in-play key picker to draw without a window at the player's side
/// of the screen (ADR-0067 §5.3, C2).
#[derive(Clone, Copy)]
pub struct KeyPickerModel<'a> {
    /// Host player index (0 = left side, 1 = right side, …).
    pub player: u8,
    pub path: DevicePath,
    pub keys: &'static DeviceKeys,
    /// Selected index into the device's quick caps (row-major order).
    pub selected: u16,
    /// Guest key code currently held down by the picker, if any.
    pub held: Option<u8>,
    /// Declared printed-card key names for this game (ADR-0067 C1, C2).
    pub key_names: &'a [KeyCardNames],
    /// Legacy Atari 5200 `mark=name|...` catalogue labels.
    pub labels: Option<&'a str>,
}

/// Compact row-major layout of only the `quick` caps of `keys`.
///
/// Order matches `quick_caps` in `top-runtime` so `KeyPickerModel::selected`
/// indexes the exact same cap.
fn quick_places(keys: &'static DeviceKeys) -> (Vec<Place>, usize, u16) {
    let raw: Vec<Place> = places(keys)
        .filter(|place| spec(keys, place.code).is_some_and(|spec| spec.quick))
        .collect();
    if raw.is_empty() {
        return (Vec::new(), 0, 0);
    }
    let min_left = raw.iter().map(|place| place.left).min().unwrap_or(0);
    let mut compact_rows: Vec<usize> = raw.iter().map(|place| place.row).collect();
    compact_rows.dedup();
    let mut max_right = 0u16;
    let packed: Vec<Place> = raw
        .into_iter()
        .map(|place| {
            let row = compact_rows
                .iter()
                .position(|&orig| orig == place.row)
                .unwrap_or(0);
            let left = place.left - min_left;
            max_right = max_right.max(left + place.width);
            Place { row, left, ..place }
        })
        .collect();
    (packed, compact_rows.len(), max_right)
}

/// Draw every open in-play key picker without a window, at each picking
/// player's side of `game_rect` (in physical pixels, falling back to the full
/// viewport) (ADR-0067 §5.3, C2).
pub fn show_key_pickers(
    ctx: &Context,
    game_rect: Option<top_gfx::Rect>,
    pickers: &[KeyPickerModel<'_>],
) {
    show_key_pickers_for(ctx, 0, game_rect, pickers);
}

/// Same as [`show_key_pickers`], scoped to `screen` so Compare screen 1 and
/// screen 2 use distinct overlay IDs when both show pickers at once.
pub fn show_key_pickers_for(
    ctx: &Context,
    screen: u8,
    game_rect: Option<top_gfx::Rect>,
    pickers: &[KeyPickerModel<'_>],
) {
    if pickers.is_empty() {
        return;
    }
    let raw_scale = ctx.pixels_per_point();
    let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
        raw_scale
    } else {
        1.0
    };
    let bounds = game_rect
        .filter(|rect| rect.width > 0 && rect.height > 0)
        .map_or_else(
            || ctx.content_rect(),
            |rect| {
                #[allow(clippy::cast_precision_loss)] // Viewport coordinates fit in f32.
                Rect::from_min_size(
                    pos2(rect.x as f32 / scale, rect.y as f32 / scale),
                    vec2(rect.width as f32 / scale, rect.height as f32 / scale),
                )
            },
        );
    let max_width = (bounds.width() * 0.42).max(120.);
    for right_side in [false, true] {
        let mut side: Vec<_> = pickers
            .iter()
            .filter(|picker| picker.player.is_multiple_of(2) != right_side)
            .filter_map(|picker| {
                let (caps, row_count, span_quarters) = quick_places(picker.keys);
                (!caps.is_empty() && row_count > 0).then_some((
                    picker,
                    caps,
                    row_count,
                    span_quarters,
                ))
            })
            .collect();
        if side.is_empty() {
            continue;
        }
        side.sort_by_key(|(picker, ..)| picker.player);
        let count = side.len();
        #[allow(clippy::cast_precision_loss)] // At most a few players per side.
        let slot_h = ((bounds.height() - (count + 1) as f32 * space::XS) / count as f32).max(40.);
        for (slot_idx, (picker, caps, row_count, span_quarters)) in side.into_iter().enumerate() {
            let across = f32::from(span_quarters.max(4)) / 4.;
            let fit_w =
                ((max_width - 2. * space::SM + GAP) / across - GAP).clamp(28., PICKER_KEY.x);
            #[allow(clippy::cast_precision_loss)] // A handful of rows.
            let rows_f = row_count as f32;
            let fit_h = ((slot_h - 2. * space::SM + GAP) / rows_f - GAP).clamp(18., PICKER_KEY.y);
            let key = vec2(fit_w, fit_h);
            #[allow(clippy::cast_precision_loss)] // A handful of rows.
            let top = |row: usize| row as f32 * (key.y + GAP);
            let grid_size = vec2(
                width(span_quarters.max(4), key.x).max(key.x),
                (top(row_count) - GAP).max(key.y),
            );
            let plate_size = grid_size + vec2(2. * space::SM, 2. * space::SM);
            let x = if right_side {
                (bounds.right() - space::MD - plate_size.x).max(bounds.left() + space::XS)
            } else {
                bounds.left() + space::MD
            };
            #[allow(clippy::cast_precision_loss)] // Small player count.
            let slot_top = bounds.top() + space::XS + slot_idx as f32 * (slot_h + space::XS);
            let y = slot_top + ((slot_h - plate_size.y) * 0.5).max(0.);
            Area::new(Id::unique((
                "key_picker",
                screen,
                picker.player,
                picker.path,
            )))
            .interactable(false)
            .order(Order::Foreground)
            .fixed_pos(pos2(x, y))
            .show(ctx, |ui| {
                paint_picker_plate(ui, picker, &caps, key, plate_size);
            });
        }
    }
}

fn paint_picker_plate(
    ui: &mut Ui,
    picker: &KeyPickerModel<'_>,
    caps: &[Place],
    key: egui::Vec2,
    plate_size: egui::Vec2,
) {
    let (_, plate) = ui.allocate_space(plate_size);
    let painter = ui.painter();
    painter.rect(
        plate,
        radius::MD,
        Color32::from_black_alpha(205),
        Stroke::new(1., Color32::from_white_alpha(64)),
        StrokeKind::Inside,
    );
    let origin = plate.min + vec2(space::SM, space::SM);
    #[allow(clippy::cast_precision_loss)] // A handful of rows.
    let top = |row: usize| row as f32 * (key.y + GAP);
    let selected = usize::from(picker.selected);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let small = egui::TextStyle::Small.resolve(ui.style());
    for (index, &place) in caps.iter().enumerate() {
        let cap_rect = Rect::from_min_size(
            origin + vec2(f32::from(place.left) / 4. * (key.x + GAP), top(place.row)),
            vec2(width(place.width, key.x), key.y),
        );
        let is_selected = index == selected;
        let is_pressed = picker.held == Some(place.code);
        let (fill, stroke, ink) = if is_pressed {
            (
                design::DARK.accent,
                Stroke::new(2., Color32::WHITE),
                Color32::BLACK,
            )
        } else if is_selected {
            (
                design::DARK.accent.gamma_multiply(0.35),
                Stroke::new(2., design::DARK.accent),
                Color32::WHITE,
            )
        } else {
            (
                Color32::from_white_alpha(20),
                Stroke::new(1., Color32::from_white_alpha(70)),
                Color32::from_gray(235),
            )
        };
        painter.rect(cap_rect, radius::SM, fill, stroke, StrokeKind::Inside);
        let mark = legend(picker.keys, place);
        let name = cap_card_name(
            picker.key_names,
            picker.labels,
            picker.keys,
            picker.path,
            place,
        );
        if let Some(name) = name {
            painter.text(
                cap_rect.center_top() + vec2(0., space::XXS),
                Align2::CENTER_TOP,
                mark,
                font.clone(),
                ink,
            );
            let mut job = egui::text::LayoutJob::simple(
                name.to_owned(),
                small.clone(),
                ink,
                (cap_rect.width() - space::XS).max(8.),
            );
            job.wrap.max_rows = 1;
            job.halign = egui::Align::Center;
            let galley = painter.layout_job(job);
            painter.galley(
                pos2(
                    cap_rect.center().x,
                    cap_rect.bottom() - galley.size().y - space::XXS,
                ),
                galley,
                ink,
            );
        } else {
            painter.text(
                cap_rect.center(),
                Align2::CENTER_CENTER,
                mark,
                font.clone(),
                ink,
            );
        }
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
    fn typing_holds_quick_clicks_for_a_tenth_of_a_second_and_queues_the_next_letter() {
        let mut keypad = opened();
        let mut actions = Vec::new();
        let mut pass = |now, down: &[u8], tapped: &[u8]| {
            keypad.type_chord(
                &KEYBOARD,
                now,
                KeyPresses {
                    down: set(down),
                    tapped: set(tapped),
                },
                &mut actions,
            );
            std::mem::take(&mut actions)
        };
        let held = |codes: &[u8]| KeypadAction::Keys {
            path: DevicePath::port(0),
            keys: set(codes),
        };
        assert!(pass(0., &[], &[SHIFT]).is_empty());
        assert_eq!(pass(1., &[A], &[]), [held(&[SHIFT, A])]);
        assert!(pass(1.01, &[], &[A]).is_empty());
        assert!(pass(1.02, &[], &[1]).is_empty());
        assert!(pass(1.099, &[], &[]).is_empty());
        assert_eq!(pass(1.1, &[], &[]), [held(&[])]);
        assert_eq!(pass(1.11, &[], &[]), [held(&[1])]);
        assert!(pass(1.20, &[], &[]).is_empty());
        assert_eq!(pass(1.22, &[], &[]), [held(&[])]);
        assert_eq!(pass(2., &[A], &[]), [held(&[A])]);
        assert!(pass(3., &[A], &[]).is_empty());
        assert_eq!(pass(4., &[], &[A]), [held(&[])]);
        assert!(pass(5., &[], &[]).is_empty());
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

    #[test]
    fn card_area_insets_round_trip_and_reject_bad_values() {
        let area = CardArea {
            left: 50,
            top: 225,
            right: 75,
            bottom: 100,
        };
        assert_eq!(area.write(), "0.050 0.225 0.075 0.100");
        assert_eq!(CardArea::read(&area.write()), Some(area));
        assert_eq!(CardArea::read("0 0 0 0"), Some(CardArea::default()));
        assert_eq!(
            CardArea::read(".1 0.25 0.05 0.1235"),
            Some(CardArea {
                left: 100,
                top: 250,
                right: 50,
                bottom: 124,
            })
        );
        for bad in [
            "",
            "0.1 0.2 0.3",
            "0.1 0.2 0.3 0.4 0.5",
            "-0.1 0 0 0",
            "1.0 0 0 0",
            "0.5 0 0.5 0",
            "0 0.6 0 0.4",
            "0.96 0 0 0",
            ". 0 0 0",
            "0.1.2 0 0 0",
            "NaN 0 0 0",
        ] {
            assert_eq!(CardArea::read(bad), None, "should reject {bad:?}");
        }
    }

    #[test]
    fn a_key_area_too_small_for_its_keys_grows_inside_the_picture() {
        let outer = Rect::from_min_max(pos2(10., 20.), pos2(210., 420.));
        let least = vec2(80., 100.);
        let rect =
            |left, top, right, bottom| Rect::from_min_max(pos2(left, top), pos2(right, bottom));
        for (inner, expected) in [
            // Enough room: the insets decide.
            (rect(30., 120., 200., 380.), rect(30., 120., 200., 380.)),
            // Too narrow, and too low.
            (rect(100., 120., 120., 380.), rect(70., 120., 150., 380.)),
            (rect(30., 200., 200., 220.), rect(30., 160., 200., 260.)),
            // At two corners of the picture.
            (rect(200., 400., 210., 420.), rect(130., 320., 210., 420.)),
            (rect(10., 20., 20., 40.), rect(10., 20., 90., 120.)),
        ] {
            assert_eq!(with_room(inner, outer, least), expected, "{inner:?}");
        }
    }

    #[test]
    fn card_area_rect_in_applies_the_four_insets() {
        let outer = Rect::from_min_max(pos2(10., 20.), pos2(210., 420.));
        let area = CardArea {
            left: 100,
            top: 250,
            right: 50,
            bottom: 100,
        };
        let inner = area.rect_in(outer);
        assert!((inner.left() - 30.).abs() < 0.001);
        assert!((inner.top() - 120.).abs() < 0.001);
        assert!((inner.right() - 200.).abs() < 0.001);
        assert!((inner.bottom() - 380.).abs() < 0.001);
        assert_eq!(
            CardArea {
                left: 800,
                top: 999,
                right: 400,
                bottom: 50,
            }
            .clamped(),
            CardArea {
                left: 800,
                top: 950,
                right: 150,
                bottom: 0,
            }
        );
    }
}

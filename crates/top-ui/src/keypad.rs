// SPDX-License-Identifier: MPL-2.0
//! The on-screen controller keypad of the Atari 5200 (ADR-0036 section 6), the
//! Jaguar and the `ColecoVision`, and the keyboard of the Odyssey².
//!
//! # Overview
//!
//! Every 5200 controller has Start, Pause, Reset and twelve number keys, and
//! many games do not start without them. A Jaguar pad and a `ColecoVision`
//! controller have the twelve number keys. The Odyssey² has a membrane keyboard on the console, and every game
//! starts with a digit. This floating window offers them over the running game: the game is
//! not paused and the keyboard stays with the game. Keys carry the game's own
//! names when the catalogue knows them. The player may add a picture of their
//! own above the keys, such as a scan of the game's overlay card.
//!
//! # Input
//!
//! 1. Pointer: a key is down while the pointer holds it, so a game that
//!    repeats a held key sees it held.
//! 2. Controller: only while the window owns the pads
//!    ([`Keypad::takes_pad`]), which it does when opened from the quick menu.
//!    The D-pad moves, South presses the key and closes the window, East or
//!    Guide closes it. The first pointer press on the window gives the pads
//!    back to the game.
//! 3. Escape closes the window. A screen reader's activation taps a key.
//!
//! # References
//!
//! * `docs/adr/0036-atari-5200-family.md` sections 6 and 8.

use egui::{Align2, Context, Id, Key, Modifiers, Response, Sense, TextureHandle, Ui, Window, vec2};
use top_host_api::a5200::Key as PadKey;
use top_i18n::t;

use crate::design::{self, Button, radius, space, text};
use crate::pad::{PadAction, pad_actions};

/// Which console's controller the window draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeypadKind {
    /// Start, Pause and Reset over the twelve number keys; key masks are
    /// [`top_host_api::a5200::Key::mask`].
    #[default]
    Atari5200,
    /// The twelve number keys; bit 0 is `1`, then across and down to `#` at
    /// bit 11.
    Jaguar,
    /// The keys and bits of [`Self::Jaguar`].
    ColecoVision,
    /// The 48 keys of the Odyssey² keyboard and RESET. A bit is a key code
    /// (`row × 8 + column`), and bit 48 is RESET.
    Odyssey2,
}

/// The Jaguar and `ColecoVision` keys as the controllers lay them out.
const TWELVE_MARKS: [[&str; 3]; 4] = [
    ["1", "2", "3"],
    ["4", "5", "6"],
    ["7", "8", "9"],
    ["*", "0", "#"],
];

/// The Odyssey² keyboard as printed on the console, with the key code of each
/// mark. Y and YES are one contact, and so are N and NO.
const ODYSSEY2_KEYS: [&[(&str, u8)]; 5] = [
    &[
        ("1", 1),
        ("2", 2),
        ("3", 3),
        ("4", 4),
        ("5", 5),
        ("6", 6),
        ("7", 7),
        ("8", 8),
        ("9", 9),
        ("0", 0),
    ],
    &[
        ("+", 16),
        ("-", 40),
        ("×", 41),
        ("÷", 42),
        ("=", 43),
        ("YES", 44),
        ("NO", 45),
        ("CLEAR", 46),
        ("ENTER", 47),
        ("RESET", 48),
    ],
    &[
        ("Q", 24),
        ("W", 17),
        ("E", 18),
        ("R", 19),
        ("T", 20),
        ("Y", 44),
        ("U", 21),
        ("I", 22),
        ("O", 23),
        ("P", 15),
    ],
    &[
        ("A", 32),
        ("S", 25),
        ("D", 26),
        ("F", 27),
        ("G", 28),
        ("H", 29),
        ("J", 30),
        ("K", 31),
        ("L", 14),
        ("?", 13),
    ],
    &[
        ("Z", 33),
        ("X", 34),
        ("C", 35),
        ("V", 36),
        ("B", 37),
        ("N", 45),
        ("M", 38),
        (".", 39),
        ("SPACE", 12),
    ],
];

impl KeypadKind {
    const fn rows(self) -> usize {
        match self {
            Self::Atari5200 => ROWS.len(),
            Self::Jaguar | Self::ColecoVision => TWELVE_MARKS.len(),
            Self::Odyssey2 => ODYSSEY2_KEYS.len(),
        }
    }

    const fn columns(self, row: usize) -> usize {
        match self {
            Self::Atari5200 | Self::Jaguar | Self::ColecoVision => 3,
            Self::Odyssey2 => ODYSSEY2_KEYS[row].len(),
        }
    }

    const fn key_size(self) -> egui::Vec2 {
        match self {
            Self::Atari5200 | Self::Jaguar | Self::ColecoVision => vec2(KEY_WIDTH, KEY_HEIGHT),
            Self::Odyssey2 => vec2(56., 40.),
        }
    }

    /// Where the window sits. The wide keyboard leaves the top of the picture
    /// free, where games print what is typed.
    const fn place(self) -> (Align2, egui::Vec2) {
        match self {
            Self::Atari5200 | Self::Jaguar | Self::ColecoVision => {
                (Align2::RIGHT_CENTER, vec2(-space::LG, 0.))
            }
            Self::Odyssey2 => (Align2::CENTER_BOTTOM, vec2(0., -space::LG)),
        }
    }

    fn title(self) -> String {
        match self {
            Self::Atari5200 | Self::Jaguar | Self::ColecoVision => t!("keypad-title"),
            Self::Odyssey2 => t!("odyssey2-keyboard-title"),
        }
    }

    /// The mark printed on a key and the bit it reports.
    fn cap(self, row: usize, column: usize) -> (String, u64) {
        match self {
            Self::Atari5200 => {
                let key = ROWS[row][column];
                (face(key), key.mask().into())
            }
            Self::Jaguar | Self::ColecoVision => {
                (TWELVE_MARKS[row][column].into(), 1 << (row * 3 + column))
            }
            Self::Odyssey2 => {
                let (mark, code) = ODYSSEY2_KEYS[row][column];
                (mark.into(), 1 << code)
            }
        }
    }
}

/// The 5200 keys as the controller lays them out.
const ROWS: [[PadKey; 3]; 5] = [
    [PadKey::Start, PadKey::Pause, PadKey::Reset],
    [PadKey::One, PadKey::Two, PadKey::Three],
    [PadKey::Four, PadKey::Five, PadKey::Six],
    [PadKey::Seven, PadKey::Eight, PadKey::Nine],
    [PadKey::Star, PadKey::Zero, PadKey::Hash],
];

const KEY_WIDTH: f32 = 92.;
const KEY_HEIGHT: f32 = 52.;
/// The widest and tallest the player's picture is drawn.
const PICTURE: egui::Vec2 = vec2(3. * KEY_WIDTH, 180.);

/// The mark printed on a key. The three words are translated.
fn face(key: PadKey) -> String {
    match key {
        PadKey::Start => t!("keypad-start"),
        PadKey::Pause => t!("keypad-pause"),
        PadKey::Reset => t!("keypad-reset"),
        PadKey::One => "1".into(),
        PadKey::Two => "2".into(),
        PadKey::Three => "3".into(),
        PadKey::Four => "4".into(),
        PadKey::Five => "5".into(),
        PadKey::Six => "6".into(),
        PadKey::Seven => "7".into(),
        PadKey::Eight => "8".into(),
        PadKey::Nine => "9".into(),
        PadKey::Star => "*".into(),
        PadKey::Zero => "0".into(),
        PadKey::Hash => "#".into(),
    }
}

/// What the game calls a key, from the catalogue's `key=name|key=name` text.
/// The names are the manual's own and are not translated.
#[must_use]
pub fn key_name(labels: &str, key: PadKey) -> Option<&str> {
    let mark = match key {
        PadKey::Start | PadKey::Pause | PadKey::Reset => return None,
        PadKey::One => "1",
        PadKey::Two => "2",
        PadKey::Three => "3",
        PadKey::Four => "4",
        PadKey::Five => "5",
        PadKey::Six => "6",
        PadKey::Seven => "7",
        PadKey::Eight => "8",
        PadKey::Nine => "9",
        PadKey::Star => "*",
        PadKey::Zero => "0",
        PadKey::Hash => "#",
    };
    name_of(labels, mark)
}

fn name_of<'a>(labels: &'a str, mark: &str) -> Option<&'a str> {
    labels
        .split('|')
        .filter_map(|entry| entry.split_once('='))
        .find_map(|(key, name)| (key == mark).then_some(name))
}

/// What the host tells the window each pass.
#[derive(Clone, Copy)]
pub struct KeypadModel<'a> {
    pub kind: KeypadKind,
    /// The controller ports with something plugged in, counted from 0.
    pub ports: &'a [u8],
    /// The catalogue's key names for this game.
    pub labels: Option<&'a str>,
    /// The player's own picture for this game.
    pub picture: Option<&'a TextureHandle>,
    /// Why the chosen picture cannot be shown.
    pub picture_problem: Option<&'a str>,
}

/// What the player asked for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeypadAction {
    /// The keys now held on one port; zero releases them.
    Keys {
        port: u8,
        keys: u64,
    },
    ChoosePicture,
    RemovePicture,
    Calibrate {
        port: u8,
    },
    Close,
}

/// The window's own state.
#[derive(Debug, Default)]
pub struct Keypad {
    open: bool,
    takes_pad: bool,
    port: u8,
    /// The keys last reported as held.
    held: u64,
    /// The controller's selection, as `(row, column)`.
    selected: (usize, usize),
}

impl Keypad {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// The controller port whose keys are on screen.
    #[must_use]
    pub const fn port(&self) -> u8 {
        self.port
    }

    /// Whether controllers move in this window instead of playing the game.
    #[must_use]
    pub const fn takes_pad(&self) -> bool {
        self.open && self.takes_pad
    }

    /// Open the window. `takes_pad` hands it the controllers.
    pub fn open(&mut self, takes_pad: bool) {
        self.open = true;
        self.takes_pad = takes_pad;
        self.held = 0;
        // Start: what a player most often needs.
        self.selected = (0, 0);
    }

    /// Close without drawing, returning the release the host still owes.
    pub fn close(&mut self) -> Option<KeypadAction> {
        let held = std::mem::take(&mut self.held);
        self.open = false;
        (held != 0).then_some(KeypadAction::Keys {
            port: self.port,
            keys: 0,
        })
    }

    /// Draw the window and return what the player asked for this pass.
    pub fn show(&mut self, ctx: &Context, model: &KeypadModel<'_>) -> Vec<KeypadAction> {
        let mut actions = Vec::new();
        if !self.open {
            return actions;
        }
        if !model.ports.contains(&self.port) {
            actions.extend(self.release());
            self.port = model.ports.first().copied().unwrap_or(0);
        }
        let mut pressed = None;
        let mut close = false;
        if self.takes_pad {
            (pressed, close) = self.navigate(ctx, model.kind);
        }
        close |= ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let mut open = true;
        let mut down = 0;
        let mut tapped = 0;
        let id = match model.kind {
            KeypadKind::Atari5200 => "a5200 keypad",
            KeypadKind::Jaguar => "jaguar keypad",
            KeypadKind::ColecoVision => "coleco keypad",
            KeypadKind::Odyssey2 => "odyssey2 keyboard",
        };
        let (align, offset) = model.kind.place();
        let shown = Window::new(model.kind.title())
            .id(Id::unique(id))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(align, offset)
            .show(ctx, |ui| {
                design::comfortable(ui);
                if model.ports.len() > 1 {
                    self.port_row(ui, model.ports, &mut actions);
                }
                if let Some(picture) = model.picture {
                    ui.add(
                        egui::Image::new(picture)
                            .max_size(PICTURE)
                            .alt_text(t!("keypad-picture-alt")),
                    );
                }
                self.keys(ui, model, &mut down, &mut tapped);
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
        if let Some((row, column)) = pressed {
            tapped |= model.kind.cap(row, column).1;
            close = true;
        }
        self.report(down, tapped, &mut actions);
        if close || !open {
            actions.extend(self.close());
            actions.push(KeypadAction::Close);
        }
        actions
    }

    fn release(&mut self) -> Option<KeypadAction> {
        (std::mem::take(&mut self.held) != 0).then_some(KeypadAction::Keys {
            port: self.port,
            keys: 0,
        })
    }

    /// Report the held keys when they change, and a tap the host would miss
    /// because the key went down and up within one pass.
    fn report(&mut self, down: u64, tapped: u64, actions: &mut Vec<KeypadAction>) {
        let port = self.port;
        let missed = tapped & !(self.held | down);
        if missed != 0 {
            actions.push(KeypadAction::Keys {
                port,
                keys: down | missed,
            });
        }
        if missed != 0 || down != self.held {
            actions.push(KeypadAction::Keys { port, keys: down });
        }
        self.held = down;
    }

    fn port_row(&mut self, ui: &mut Ui, ports: &[u8], actions: &mut Vec<KeypadAction>) {
        ui.horizontal(|ui| {
            for &port in ports {
                let number = i64::from(port) + 1;
                let label = t!("keypad-port", port = number);
                if ui.selectable_label(self.port == port, label).clicked() && self.port != port {
                    actions.extend(self.release());
                    self.port = port;
                }
            }
        });
        ui.add_space(space::XS);
    }

    fn keys(&self, ui: &mut Ui, model: &KeypadModel<'_>, down: &mut u64, tapped: &mut u64) {
        egui::Grid::new("a5200 keypad keys")
            .spacing(vec2(space::XS, space::XS))
            .show(ui, |ui| {
                for row in 0..model.kind.rows() {
                    for column in 0..model.kind.columns(row) {
                        let (legend, bits) = model.kind.cap(row, column);
                        let name = model.labels.and_then(|labels| name_of(labels, &legend));
                        let selected = self.takes_pad && self.selected == (row, column);
                        let response =
                            key_button(ui, model.kind.key_size(), &legend, name, selected);
                        if response.is_pointer_button_down_on() {
                            *down |= bits;
                        }
                        if response.clicked() {
                            *tapped |= bits;
                        }
                    }
                    ui.end_row();
                }
            });
    }

    fn footer(&self, ui: &mut Ui, model: &KeypadModel<'_>, actions: &mut Vec<KeypadAction>) {
        design::divider(ui, space::SM);
        ui.horizontal_wrapped(|ui| {
            if model.kind == KeypadKind::Atari5200
                && ui.add(Button::ghost(&t!("keypad-calibrate"))).clicked()
            {
                actions.push(KeypadAction::Calibrate { port: self.port });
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

    /// Move and press with a controller. The pads also send arrow, Enter and
    /// Escape keys to the interface; those are taken here so that they do not
    /// act a second time on the window underneath.
    fn navigate(&mut self, ctx: &Context, kind: KeypadKind) -> (Option<(usize, usize)>, bool) {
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
        // A keypad left on the last row of a longer layout stays inside.
        let rows = kind.rows();
        self.selected.0 = self.selected.0.min(rows - 1);
        for event in pad_actions(ctx).into_iter().filter(|event| event.pressed) {
            let (row, column) = self.selected;
            match event.action {
                PadAction::Up => self.selected.0 = row.saturating_sub(1),
                PadAction::Down => self.selected.0 = (row + 1).min(rows - 1),
                PadAction::Left => self.selected.1 = column.saturating_sub(1),
                PadAction::Right => self.selected.1 = column + 1,
                PadAction::Confirm if !event.repeat => pressed = Some(self.selected),
                PadAction::Back | PadAction::QuickMenu if !event.repeat => close = true,
                _ => {}
            }
            let last = kind.columns(self.selected.0) - 1;
            self.selected.1 = self.selected.1.min(last);
        }
        (pressed, close)
    }
}

/// One key: its mark, and the game's name for it below.
fn key_button(
    ui: &mut Ui,
    size: egui::Vec2,
    mark: &str,
    name: Option<&str>,
    selected: bool,
) -> Response {
    let spoken = match name {
        Some(name) => t!("keypad-key-named", key = mark, name = name),
        None => mark.to_owned(),
    };
    let (rect, response) = ui.allocate_exact_size(size, Sense::CLICK);
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &spoken));
    let visuals = ui.style().interact(&response);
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
            egui::text::LayoutJob::simple(name.to_owned(), small, ink, size.x - space::XS);
        job.wrap.max_rows = 2;
        job.halign = egui::Align::Center;
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(
            egui::pos2(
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
    if selected {
        design::focus_ring_at(ui, rect, radius::MD);
    }
    match name {
        // The key may be too narrow for the whole name.
        Some(name) => response.on_hover_text(name),
        None => response,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_names_only_the_keys_it_uses() {
        let labels = "*=Easy|#=1-2 Players|0=Joystick/Keypad";
        assert_eq!(key_name(labels, PadKey::Hash), Some("1-2 Players"));
        assert_eq!(key_name(labels, PadKey::Zero), Some("Joystick/Keypad"));
        assert_eq!(key_name(labels, PadKey::One), None);
        assert_eq!(key_name(labels, PadKey::Start), None);
    }

    #[test]
    fn jaguar_keys_report_one_bit_each_from_1_to_the_hash() {
        let kind = KeypadKind::Jaguar;
        assert_eq!(kind.rows(), 4);
        assert_eq!(kind.cap(0, 0), ("1".to_owned(), 1));
        assert_eq!(kind.cap(3, 1), ("0".to_owned(), 1 << 10));
        assert_eq!(kind.cap(3, 2), ("#".to_owned(), 1 << 11));
    }

    #[test]
    fn the_odyssey2_keyboard_offers_every_contact() {
        let kind = KeypadKind::Odyssey2;
        let marks = (0..kind.rows())
            .flat_map(|row| (0..kind.columns(row)).map(move |column| kind.cap(row, column)));
        let (count, bits) = marks.fold((0, 0), |(count, bits), (_, bit)| (count + 1, bits | bit));
        // 49 marks on 46 contacts of the matrix and RESET.
        assert_eq!(count, 49);
        assert_eq!(bits, (1 << 49) - 1 - (0b11 << 10));
    }

    #[test]
    fn a_quick_click_still_reaches_the_game() {
        let mut keypad = Keypad::default();
        keypad.open(false);
        let mut actions = Vec::new();
        let five = u64::from(PadKey::Five.mask());
        keypad.report(0, five, &mut actions);
        assert_eq!(
            actions,
            [
                KeypadAction::Keys {
                    port: 0,
                    keys: five
                },
                KeypadAction::Keys { port: 0, keys: 0 },
            ]
        );
    }

    #[test]
    fn a_held_key_is_reported_once_and_released_on_close() {
        let mut keypad = Keypad::default();
        keypad.open(true);
        let mut actions = Vec::new();
        keypad.report(PadKey::Two.mask().into(), 0, &mut actions);
        keypad.report(PadKey::Two.mask().into(), 0, &mut actions);
        assert_eq!(actions.len(), 1);
        assert_eq!(
            keypad.close(),
            Some(KeypadAction::Keys { port: 0, keys: 0 })
        );
        assert!(!keypad.takes_pad());
    }
}

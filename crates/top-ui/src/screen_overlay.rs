// SPDX-License-Identifier: MPL-2.0
//! The screen overlay: the player's own image over the picture of a game
//! (ADR-0074).
//!
//! # Overview
//!
//! Some consoles were played with a translucent printed sheet on the
//! television. This module has the settings of an entry's sheets
//! ([`Overlays`]), the floating window that edits them ([`ScreenOverlay`]) and
//! the drawing of the sheet shown ([`Film`]). It is final presentation: no
//! machine, state, movie or native screenshot knows about it. It is not a
//! content overlay (ADR-0043), which changes what the guest reads.
//!
//! # Settings
//!
//! In the options of one game: `screen_overlay` is the slot shown, 1 to
//! [`SLOTS`], and absent for none. `screen_overlay.<n>` is the file of a slot,
//! and `.place`, `.opacity` and `.room` after it are its own settings, written
//! only when they differ from the default. A value that cannot be read counts
//! as the default.
//!
//! # References
//!
//! * `docs/adr/0074-screen-overlay.md`

mod film;

use std::{collections::BTreeMap, path::Path};

use egui::{Align2, ComboBox, Context, Id, Key, Modifiers, Slider, Ui, Window, vec2};
use top_i18n::t;

use crate::design::{self, Button, space, text};
pub use film::{Film, Sheet};

/// The sheets one entry can hold.
pub const SLOTS: u8 = 8;
/// The option that names the slot shown, and the start of all the others.
const KEY: &str = "screen_overlay";

/// Where a sheet lies on the picture, in thousandths of the picture's width
/// and height.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Place {
    pub left: i16,
    pub top: i16,
    pub width: i16,
    pub height: i16,
}

impl Place {
    /// How far an edge can lie outside the picture.
    const EDGE: i16 = 1000;
    const SMALLEST: i16 = 50;
    const LARGEST: i16 = 2000;

    fn read(value: &str) -> Option<Self> {
        let mut numbers = value.split_whitespace().map(str::parse);
        let mut next = || numbers.next()?.ok();
        let place = Self {
            left: next()?,
            top: next()?,
            width: next()?,
            height: next()?,
        };
        let edges = -Self::EDGE..=Self::EDGE;
        let sizes = Self::SMALLEST..=Self::LARGEST;
        (numbers.next().is_none()
            && edges.contains(&place.left)
            && edges.contains(&place.top)
            && sizes.contains(&place.width)
            && sizes.contains(&place.height))
        .then_some(place)
    }

    fn write(self) -> String {
        let Self {
            left,
            top,
            width,
            height,
        } = self;
        format!("{left} {top} {width} {height}")
    }
}

impl Default for Place {
    /// The whole picture.
    fn default() -> Self {
        Self {
            left: 0,
            top: 0,
            width: 1000,
            height: 1000,
        }
    }
}

/// How a sheet is shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Look {
    pub place: Place,
    /// Percent of the file's own opacity.
    pub opacity: u8,
    /// The light that falls on the front of the sheet, in percent.
    pub room: u8,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            place: Place::default(),
            opacity: 100,
            room: 35,
        }
    }
}

/// One slot with a file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Slot {
    pub file: String,
    pub look: Look,
}

/// The sheets of one entry.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Overlays {
    /// The slot shown, counted from 0. It may have no file.
    pub shown: Option<u8>,
    pub slots: [Option<Slot>; SLOTS as usize],
}

impl Overlays {
    /// Read an entry's sheets from the options of its game.
    #[must_use]
    pub fn read(options: &BTreeMap<String, String>) -> Self {
        let percent = |key: &str, default| {
            options
                .get(key)
                .and_then(|value| value.parse().ok())
                .filter(|percent| *percent <= 100)
                .unwrap_or(default)
        };
        let default = Look::default();
        Self {
            shown: options
                .get(KEY)
                .and_then(|slot| slot.parse::<u8>().ok())
                .filter(|slot| (1..=SLOTS).contains(slot))
                .map(|slot| slot - 1),
            slots: std::array::from_fn(|slot| {
                let key = format!("{KEY}.{}", slot + 1);
                Some(Slot {
                    file: options.get(&key)?.clone(),
                    look: Look {
                        place: options
                            .get(&format!("{key}.place"))
                            .and_then(|place| Place::read(place))
                            .unwrap_or_default(),
                        opacity: percent(&format!("{key}.opacity"), default.opacity),
                        room: percent(&format!("{key}.room"), default.room),
                    },
                })
            }),
        }
    }

    /// Put the sheets in the options of the game, in place of the ones there.
    pub fn write(&self, options: &mut BTreeMap<String, String>) {
        options.retain(|key, _| {
            key.strip_prefix(KEY)
                .is_none_or(|rest| !rest.is_empty() && !rest.starts_with('.'))
        });
        if let Some(slot) = self.shown {
            options.insert(KEY.into(), (slot + 1).to_string());
        }
        let default = Look::default();
        for (number, slot) in (1..).zip(&self.slots) {
            let Some(Slot { file, look }) = slot else {
                continue;
            };
            let key = format!("{KEY}.{number}");
            if look.place != default.place {
                options.insert(format!("{key}.place"), look.place.write());
            }
            if look.opacity != default.opacity {
                options.insert(format!("{key}.opacity"), look.opacity.to_string());
            }
            if look.room != default.room {
                options.insert(format!("{key}.room"), look.room.to_string());
            }
            options.insert(key, file.clone());
        }
    }

    /// The slot that is drawn.
    #[must_use]
    pub fn drawn(&self) -> Option<&Slot> {
        self.slots.get(usize::from(self.shown?))?.as_ref()
    }

    /// Put a file in a slot and show it. The slot keeps its look.
    pub fn choose(&mut self, slot: u8, file: String) {
        if let Some(place) = self.slots.get_mut(usize::from(slot)) {
            let look = place.as_ref().map(|old| old.look).unwrap_or_default();
            *place = Some(Slot { file, look });
            self.shown = Some(slot);
        }
    }
}

/// What the host tells the window each pass.
#[derive(Clone, Copy, Debug)]
pub struct ScreenOverlayModel<'a> {
    /// The sheets of the game.
    pub overlays: &'a Overlays,
    /// The file of the slot shown cannot be read.
    pub unreadable: bool,
}

/// What the player asked for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScreenOverlayAction {
    /// Ask for a file for this slot.
    Choose(u8),
    /// Show these sheets. `settled` is false while a slider is dragged, when
    /// there is no need to save them yet.
    Change {
        overlays: Box<Overlays>,
        settled: bool,
    },
}

/// The window's own state.
#[derive(Debug, Default)]
pub struct ScreenOverlay {
    open: bool,
    /// The slot that the window edits.
    slot: u8,
    /// A slider moved and the last change was not yet settled.
    moving: bool,
}

impl ScreenOverlay {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Open the window on the slot shown, or close it.
    pub fn toggle(&mut self, overlays: &Overlays) {
        self.open = !self.open;
        self.slot = overlays.shown.unwrap_or(0);
    }

    /// Draw the window and return what the player asked for this pass.
    pub fn show(
        &mut self,
        ctx: &Context,
        model: &ScreenOverlayModel<'_>,
    ) -> Option<ScreenOverlayAction> {
        if !self.open {
            return None;
        }
        // A slot chosen elsewhere, such as on the other side of a split
        // screen, is the one to edit.
        if let Some(shown) = model.overlays.shown {
            self.slot = shown;
        }
        let mut edited = model.overlays.clone();
        let mut open = true;
        let mut choose = false;
        let mut dragged = false;
        Window::new(t!("screen-overlay-title"))
            .id(Id::unique("screen overlay"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::RIGHT_CENTER, vec2(-space::LG, 0.))
            .show(ctx, |ui| {
                design::comfortable(ui);
                self.slot_row(ui, &mut edited);
                choose = file_row(ui, &mut edited, self.slot);
                if model.unreadable {
                    ui.label(text::help(t!("screen-overlay-unreadable")));
                }
                match edited
                    .slots
                    .get_mut(usize::from(self.slot))
                    .and_then(Option::as_mut)
                {
                    Some(slot) => dragged = look(ui, &mut slot.look),
                    None => {
                        ui.label(text::help(t!("screen-overlay-empty-help")));
                    }
                }
            });
        // Read after the window, so that a combo box or a value that is being
        // typed takes Escape first.
        if !open || ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.open = false;
            dragged = false;
        }
        if choose {
            return Some(ScreenOverlayAction::Choose(self.slot));
        }
        // The pass after a drag ends reports it once more, to be saved.
        let settling = std::mem::replace(&mut self.moving, dragged) && !dragged;
        (settling || edited != *model.overlays).then_some(ScreenOverlayAction::Change {
            overlays: Box::new(edited),
            settled: !dragged,
        })
    }

    /// Whether a sheet is shown, and which.
    fn slot_row(&mut self, ui: &mut Ui, overlays: &mut Overlays) {
        ui.horizontal(|ui| {
            let mut on = overlays.shown.is_some();
            let toggle = ui.checkbox(&mut on, t!("screen-overlay-show"));
            design::focus_ring(ui, &toggle);
            if toggle.changed() {
                overlays.shown = on.then_some(self.slot);
            }
            let combo = ComboBox::from_id_salt("screen overlay slot")
                .width(220.)
                .selected_text(slot_name(overlays, self.slot))
                .show_ui(ui, |ui| {
                    for slot in 0..SLOTS {
                        let name = slot_name(overlays, slot);
                        if ui.selectable_label(self.slot == slot, name).clicked() {
                            self.slot = slot;
                            overlays.shown = Some(slot);
                        }
                    }
                });
            let label = t!("screen-overlay-slot");
            ui.ctx()
                .accesskit_node_builder(combo.response.id, |node| node.set_label(label));
        });
    }
}

/// A slot's number and the name of its file.
fn slot_name(overlays: &Overlays, slot: u8) -> String {
    let file = overlays.slots[usize::from(slot)]
        .as_ref()
        .and_then(|slot| Path::new(&slot.file).file_stem())
        .map_or_else(
            || t!("screen-overlay-empty"),
            |name| name.to_string_lossy().into_owned(),
        );
    t!("screen-overlay-named", slot = slot + 1, file = file)
}

/// The buttons for the file. Returns whether to ask for one.
fn file_row(ui: &mut Ui, overlays: &mut Overlays, slot: u8) -> bool {
    ui.horizontal(|ui| {
        let choose = ui.add(Button::secondary(&t!("screen-overlay-choose")));
        design::focus_ring(ui, &choose);
        let place = &mut overlays.slots[usize::from(slot)];
        if place.is_some() {
            let remove = ui.add(Button::ghost(&t!("screen-overlay-remove")));
            design::focus_ring(ui, &remove);
            if remove.clicked() {
                *place = None;
                overlays.shown = None;
            }
        }
        choose.clicked()
    })
    .inner
}

/// The sliders of a sheet. Returns whether one is being dragged.
fn look(ui: &mut Ui, look: &mut Look) -> bool {
    design::divider(ui, space::SM);
    let place = &mut look.place;
    let edge = -Place::EDGE..=Place::EDGE;
    let size = Place::SMALLEST..=Place::LARGEST;
    let mut dragged = false;
    let mut add = |ui: &mut Ui, slider: Slider<'_>, label: String| {
        let response = design::slider(ui, slider.text(label));
        design::focus_ring(ui, &response);
        dragged |= response.dragged();
    };
    // Thousandths, shown as percent with one decimal.
    for (value, range, label) in [
        (&mut place.left, edge.clone(), t!("screen-overlay-left")),
        (&mut place.top, edge, t!("screen-overlay-top")),
        (&mut place.width, size.clone(), t!("screen-overlay-width")),
        (&mut place.height, size, t!("screen-overlay-height")),
    ] {
        let slider = Slider::new(value, range)
            .custom_formatter(|value, _| format!("{:.1} %", value / 10.))
            .custom_parser(|text| {
                let number = text.trim().trim_end_matches('%').trim_end();
                Some(number.replace(',', ".").parse::<f64>().ok()? * 10.)
            });
        add(ui, slider, label);
    }
    for (value, label) in [
        (&mut look.opacity, t!("screen-overlay-opacity")),
        (&mut look.room, t!("screen-overlay-room")),
    ] {
        add(ui, Slider::new(value, 0..=100).suffix(" %"), label);
    }
    ui.label(text::help(t!("screen-overlay-room-help")));
    let whole = Place::default();
    let reset = ui.add_enabled(
        look.place != whole,
        Button::ghost(&t!("screen-overlay-reset")),
    );
    design::focus_ring(ui, &reset);
    if reset.clicked() {
        look.place = whole;
    }
    dragged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(rows: &[(&str, &str)]) -> BTreeMap<String, String> {
        rows.iter()
            .map(|&(key, value)| (key.into(), value.into()))
            .collect()
    }

    #[test]
    fn the_settings_of_an_entry_come_back() {
        let mut overlays = Overlays::default();
        overlays.choose(0, "/sheets/tennis.png".into());
        overlays.choose(7, "/sheets/ski run.png".into());
        overlays.slots[7].as_mut().unwrap().look = Look {
            place: Place {
                left: -25,
                top: 40,
                width: 950,
                height: 1100,
            },
            opacity: 80,
            room: 0,
        };
        let mut kept = options(&[("region", "pal"), ("screen_overlays", "other")]);
        overlays.write(&mut kept);
        assert_eq!(
            kept,
            options(&[
                ("region", "pal"),
                ("screen_overlay", "8"),
                ("screen_overlay.1", "/sheets/tennis.png"),
                ("screen_overlay.8", "/sheets/ski run.png"),
                ("screen_overlay.8.opacity", "80"),
                ("screen_overlay.8.place", "-25 40 950 1100"),
                ("screen_overlay.8.room", "0"),
                ("screen_overlays", "other"),
            ])
        );
        assert_eq!(Overlays::read(&kept), overlays);
        // Removing everything leaves only what is not a sheet.
        Overlays::default().write(&mut kept);
        assert_eq!(
            kept,
            options(&[("region", "pal"), ("screen_overlays", "other")])
        );
    }

    #[test]
    fn nothing_is_drawn_by_default_or_from_a_slot_with_no_file() {
        assert_eq!(Overlays::read(&options(&[])).drawn(), None);
        for shown in ["0", "9", "x", "2"] {
            let read = Overlays::read(&options(&[
                ("screen_overlay", shown),
                ("screen_overlay.1", "a.png"),
            ]));
            assert_eq!(read.drawn(), None, "{shown}");
        }
    }

    #[test]
    fn a_value_that_cannot_be_read_is_the_default() {
        for place in ["", "1 2 3", "0 0 1000 1000 1", "0 0 0 1000", "0 0 9000 10"] {
            let read = Overlays::read(&options(&[
                ("screen_overlay", "1"),
                ("screen_overlay.1", "a.png"),
                ("screen_overlay.1.place", place),
                ("screen_overlay.1.opacity", "101"),
                ("screen_overlay.1.room", "-1"),
            ]));
            assert_eq!(read.drawn().unwrap().look, Look::default(), "{place}");
        }
    }

    #[test]
    fn another_file_in_a_slot_keeps_its_place() {
        let mut overlays = Overlays::default();
        overlays.choose(2, "a.png".into());
        let look = Look {
            opacity: 50,
            ..Look::default()
        };
        overlays.slots[2].as_mut().unwrap().look = look;
        overlays.shown = None;
        overlays.choose(2, "b.png".into());
        assert_eq!(
            overlays.drawn(),
            Some(&Slot {
                file: "b.png".into(),
                look
            })
        );
    }
}

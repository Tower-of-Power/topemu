// SPDX-License-Identifier: MPL-2.0
//! The memory cards of a game (ADR-0070 step 8): one row for each slot of the
//! console, with the card in it and the files on that card.
//!
//! # Rules
//!
//! 1. The library's Saves tab and the window over a running game draw the same
//!    rows ([`rows`]).
//! 2. Nothing here names a console. The host gives the slots that the family
//!    declares, with their names.
//! 3. The list of files is for reading. Deleting and copying single files is
//!    not part of it yet.

use egui::{ComboBox, Response, Ui, Window};
use top_i18n::t;

use crate::design::{self, Button, space, text};

/// What the player can put into a slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pick {
    /// The card that every game has in this slot until the player chooses.
    Shared,
    Empty,
    /// A new card, for this game.
    New,
    /// The card with this id.
    Card([u8; 16]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    /// Put this into the slot with this place in the list.
    Choose(usize, Pick),
    Import(usize),
    Export(usize),
}

/// One file on a card. The blocks are the unit of its console.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct File {
    pub title: String,
    pub blocks: u32,
}

/// What is on the card of a slot.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum Contents {
    /// There is no card.
    #[default]
    Empty,
    /// Nothing formatted the card yet.
    New,
    Files {
        files: Vec<File>,
        used: u32,
        free: u32,
    },
    /// The console's cards have no list that can be read here.
    Unlisted,
    /// Why the card cannot be used.
    Refused(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Slot {
    /// "Memory card slot 1", in the interface language.
    pub label: String,
    pub chosen: Pick,
    /// The titles of the cards that exist, for [`Pick::Card`].
    pub cards: Vec<([u8; 16], String)>,
    pub contents: Contents,
}

impl Slot {
    fn name(&self, pick: Pick) -> String {
        match pick {
            Pick::Shared => t!("memory-cards-shared"),
            Pick::Empty => t!("memory-cards-none"),
            Pick::New => t!("memory-cards-new"),
            Pick::Card(id) => self
                .cards
                .iter()
                .find(|(card, _)| *card == id)
                .map_or_else(|| t!("memory-cards-missing"), |(_, title)| title.clone()),
        }
    }
}

/// Draws the rows. The second result has the controls in their order, for a
/// parent that moves the focus itself.
pub fn rows(ui: &mut Ui, slots: &[Slot]) -> (Option<Action>, Vec<Response>) {
    let mut action = None;
    let mut controls = Vec::new();
    for (index, slot) in slots.iter().enumerate() {
        if index > 0 {
            ui.add_space(space::MD);
        }
        ui.push_id(("memory card slot", index), |ui| {
            action = row(ui, index, slot, &mut controls).or(action);
        });
    }
    (action, controls)
}

fn row(ui: &mut Ui, index: usize, slot: &Slot, controls: &mut Vec<Response>) -> Option<Action> {
    let mut action = None;
    let label = ui.label(text::label(&slot.label));
    let mut pick = slot.chosen;
    let chooser = ComboBox::from_id_salt("card")
        .width(ui.available_width().min(260.))
        .truncate()
        .selected_text(slot.name(slot.chosen))
        .show_ui(ui, |ui| {
            for choice in [Pick::Shared, Pick::Empty, Pick::New]
                .into_iter()
                .chain(slot.cards.iter().map(|&(id, _)| Pick::Card(id)))
            {
                ui.selectable_value(&mut pick, choice, slot.name(choice));
            }
        })
        .response
        .labelled_by(label.id);
    design::focus_ring(ui, &chooser);
    controls.push(chooser);
    if pick != slot.chosen {
        action = Some(Action::Choose(index, pick));
    }
    contents(ui, &slot.contents);
    ui.horizontal_wrapped(|ui| {
        let import = t!("memory-cards-import");
        let import = ui.add(Button::secondary(&import).small());
        if import.clicked() {
            action = Some(Action::Import(index));
        }
        controls.push(import);
        let there = matches!(slot.contents, Contents::Files { .. } | Contents::Unlisted);
        let export = t!("memory-cards-export");
        let export = ui.add_enabled(there, Button::secondary(&export).small());
        if export.clicked() {
            action = Some(Action::Export(index));
        }
        controls.push(export);
    });
    action
}

fn contents(ui: &mut Ui, contents: &Contents) {
    match contents {
        Contents::Empty | Contents::Unlisted => {}
        Contents::New => {
            ui.label(text::help(t!("memory-cards-unformatted")));
        }
        Contents::Refused(why) => {
            ui.label(text::body(why).color(ui.visuals().warn_fg_color));
        }
        Contents::Files { files, used, free } => {
            ui.label(text::help(t!(
                "memory-cards-blocks",
                used = *used,
                free = *free
            )));
            for file in files {
                let line = t!(
                    "memory-cards-file",
                    title = file.title.as_str(),
                    blocks = file.blocks
                );
                ui.add(egui::Label::new(text::body(&line)).truncate())
                    .on_hover_text(line);
            }
        }
    }
}

/// The window over a running game. The game goes on behind it.
#[derive(Default)]
pub struct CardsWindow {
    open: bool,
}

impl CardsWindow {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    pub const fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    pub fn show(&mut self, ctx: &egui::Context, slots: &[Slot]) -> Option<Action> {
        let mut action = None;
        Window::new(t!("memory-cards-title"))
            .id(egui::Id::unique("memory cards"))
            .open(&mut self.open)
            .collapsible(false)
            .default_width(320.)
            .vscroll(true)
            .show(ctx, |ui| {
                design::comfortable(ui);
                action = rows(ui, slots).0;
            });
        action
    }
}

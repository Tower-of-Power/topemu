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
//! 3. A file can be deleted, copied and moved in the library only: a running
//!    game would not know that its card changed. Deleting and moving ask first.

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
    /// Change a file of the card in this slot.
    File(usize, FileId, FileAction),
}

/// Names a file of a card. The host reads it.
pub type FileId = [u8; 32];

/// The other card is [`Pick::Shared`] or [`Pick::Card`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileAction {
    Delete,
    Copy(Pick),
    Move(Pick),
}

/// One file on a card. The blocks are the unit of its console.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct File {
    pub id: FileId,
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

/// What a row keeps between two frames.
#[derive(Clone, Copy, Default)]
struct Chosen {
    file: Option<FileId>,
    /// The other card for a copy.
    target: Option<Pick>,
    /// Asks before this.
    asking: Option<FileAction>,
}

/// Draws the rows. `edit` lets the player change the files on the cards. The
/// second result has the controls in their order, for a parent that moves the
/// focus itself.
pub fn rows(ui: &mut Ui, slots: &[Slot], edit: bool) -> (Option<Action>, Vec<Response>) {
    let mut action = None;
    let mut controls = Vec::new();
    for (index, slot) in slots.iter().enumerate() {
        if index > 0 {
            ui.add_space(space::MD);
        }
        ui.push_id(("memory card slot", index), |ui| {
            action = row(ui, index, slot, edit, &mut controls).or(action);
        });
    }
    (action, controls)
}

fn row(
    ui: &mut Ui,
    index: usize,
    slot: &Slot,
    edit: bool,
    controls: &mut Vec<Response>,
) -> Option<Action> {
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
    if let Some((file, change)) = contents(ui, slot, edit, controls) {
        action = Some(Action::File(index, file, change));
    }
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

fn contents(
    ui: &mut Ui,
    slot: &Slot,
    edit: bool,
    controls: &mut Vec<Response>,
) -> Option<(FileId, FileAction)> {
    match &slot.contents {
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
            let memory = ui.scope_id().with("chosen file");
            let mut chosen = ui.data(|data| data.get_temp::<Chosen>(memory).unwrap_or_default());
            let mut change = None;
            for file in files {
                let line = t!(
                    "memory-cards-file",
                    title = file.title.as_str(),
                    blocks = file.blocks
                );
                if !edit {
                    ui.add(egui::Label::new(text::body(&line)).truncate())
                        .on_hover_text(line);
                    continue;
                }
                let is_chosen = chosen.file == Some(file.id);
                let button = egui::Button::selectable(is_chosen, text::body(&line)).truncate();
                let button = ui.add(button).on_hover_text(&line);
                design::focus_ring(ui, &button);
                if button.clicked() {
                    chosen = Chosen {
                        file: (!is_chosen).then_some(file.id),
                        ..Chosen::default()
                    };
                }
                controls.push(button);
                if is_chosen {
                    change = change_file(ui, slot, file, &mut chosen, controls);
                }
            }
            ui.data_mut(|data| data.insert_temp(memory, chosen));
            return change;
        }
    }
    None
}

/// The buttons below the chosen file.
fn change_file(
    ui: &mut Ui,
    slot: &Slot,
    file: &File,
    chosen: &mut Chosen,
    controls: &mut Vec<Response>,
) -> Option<(FileId, FileAction)> {
    let mut button = |ui: &mut Ui, button: Button<'_>| {
        let response = ui.add(button.small());
        design::focus_ring(ui, &response);
        let clicked = response.clicked();
        controls.push(response);
        clicked
    };
    if let Some(asking) = chosen.asking {
        let title = file.title.as_str();
        let (question, confirm) = match asking {
            FileAction::Move(card) => (
                t!(
                    "memory-cards-move-question",
                    title = title,
                    card = slot.name(card)
                ),
                t!("memory-cards-move-confirm"),
            ),
            _ => (
                t!("memory-cards-delete-question", title = title),
                t!("memory-cards-delete-confirm"),
            ),
        };
        ui.label(text::body(question));
        return ui
            .horizontal_wrapped(|ui| {
                let confirmed = button(ui, Button::danger(&confirm));
                if button(ui, Button::secondary(&t!("dialog-cancel"))) || confirmed {
                    chosen.asking = None;
                }
                confirmed.then_some((file.id, asking))
            })
            .inner;
    }
    let targets: Vec<_> = std::iter::once(Pick::Shared)
        .chain(slot.cards.iter().map(|&(id, _)| Pick::Card(id)))
        .filter(|&card| card != slot.chosen)
        .collect();
    let target = chosen.target.filter(|target| targets.contains(target));
    let mut change = None;
    if button(ui, Button::secondary(&t!("memory-cards-delete"))) {
        chosen.asking = Some(FileAction::Delete);
    }
    let Some(mut target) = target.or_else(|| targets.first().copied()) else {
        return None;
    };
    let label = ui.label(text::help(t!("memory-cards-other-card")));
    let chooser = ComboBox::from_id_salt("other card")
        .width(ui.available_width().min(260.))
        .truncate()
        .selected_text(slot.name(target))
        .show_ui(ui, |ui| {
            for &card in &targets {
                ui.selectable_value(&mut target, card, slot.name(card));
            }
        })
        .response
        .labelled_by(label.id);
    design::focus_ring(ui, &chooser);
    chosen.target = Some(target);
    let mut buttons = Vec::new();
    ui.horizontal_wrapped(|ui| {
        let copy = ui.add(Button::secondary(&t!("memory-cards-copy")).small());
        if copy.clicked() {
            change = Some((file.id, FileAction::Copy(target)));
        }
        let moved = ui.add(Button::secondary(&t!("memory-cards-move")).small());
        if moved.clicked() {
            chosen.asking = Some(FileAction::Move(target));
        }
        buttons.extend([copy, moved]);
    });
    for button in &buttons {
        design::focus_ring(ui, button);
    }
    controls.push(chooser);
    controls.extend(buttons);
    change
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
                action = rows(ui, slots, false).0;
            });
        action
    }
}

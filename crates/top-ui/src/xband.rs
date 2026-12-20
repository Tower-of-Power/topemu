// SPDX-License-Identifier: MPL-2.0
use egui::{Key, Modifiers, Response, ScrollArea, TextEdit, Ui, vec2};

use crate::{
    ListFocus,
    design::{self, Button, Dialog, space, text},
    game_list::cover,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Console {
    #[default]
    MegaDrive,
    Snes,
}

impl Console {
    const fn cover_label(self) -> &'static str {
        match self {
            Self::MegaDrive => "Mega Drive",
            Self::Snes => "Super Nintendo",
        }
    }

    const fn other_heading(self) -> &'static str {
        match self {
            Self::MegaDrive => "Other Mega Drive games",
            Self::Snes => "Other Super Nintendo games",
        }
    }

    const fn other_warning(self) -> &'static str {
        match self {
            Self::MegaDrive => {
                "Other games show “Game not available” offline without service patches."
            }
            Self::Snes => {
                "Other games may show “Game not available” offline without service patches. Coprocessor boards such as SA-1, Super FX, Cx4, ST018, S-DD1, and SPC7110 are not supported."
            }
        }
    }

    const fn no_other_games(self) -> &'static str {
        match self {
            Self::MegaDrive => "No other Mega Drive games in the library.",
            Self::Snes => "No other Super Nintendo games in the library.",
        }
    }
}

pub struct Candidate {
    pub title: String,
    pub compatible: bool,
    pub incompatible_board: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    Start(usize),
    ChooseFile,
    Cancel,
}

pub enum Validation {
    Checking,
    Refused(String),
}

#[derive(Default)]
pub struct Picker {
    console: Console,
    compatible: ListFocus<usize>,
    other: ListFocus<usize>,
    search: String,
    selected: Option<usize>,
    focus: Option<usize>,
    pub validation: Option<Validation>,
}

impl Picker {
    #[must_use]
    pub fn for_console(console: Console) -> Self {
        Self {
            console,
            ..Self::default()
        }
    }

    #[must_use]
    pub const fn selected(&self) -> Option<usize> {
        self.selected
    }

    #[must_use]
    pub fn search(&self) -> &str {
        &self.search
    }

    pub fn select(&mut self, index: usize) {
        self.select_keeping_search(index);
        self.search.clear();
    }

    /// Select a row without clearing what the user typed in the search field.
    pub fn select_keeping_search(&mut self, index: usize) {
        self.selected = Some(index);
        self.focus = Some(index);
    }

    /// Reconcile list positions after a library scan without changing the query.
    pub fn replace_rows(&mut self, selected: Option<usize>) {
        self.compatible = ListFocus::default();
        self.other = ListFocus::default();
        self.selected = selected;
        self.focus = selected;
    }

    pub fn show(
        &mut self,
        ui: &Ui,
        games: &[Candidate],
        installed: Option<usize>,
    ) -> Option<Answer> {
        let title = "Insert a game into XBAND";
        let restart = installed.is_some();
        let action = if restart { "Restart now" } else { "Start" };
        if self.selected.is_none()
            && let Some(index) = games
                .iter()
                .position(|game| game.compatible && game.incompatible_board.is_none())
                .or_else(|| {
                    games
                        .iter()
                        .position(|game| game.incompatible_board.is_none())
                })
                .or_else(|| (!games.is_empty()).then_some(0))
        {
            self.selected = Some(index);
            self.focus = Some(index);
        }
        let checking = matches!(self.validation, Some(Validation::Checking));
        let selected_incompatible = self
            .selected
            .and_then(|index| games.get(index))
            .and_then(|game| game.incompatible_board.as_deref())
            .map(str::to_owned);
        let enabled = !checking
            && selected_incompatible.is_none()
            && self.selected.is_some_and(|index| Some(index) != installed);
        let shown = Dialog::new(ui.make_persistent_id("xband cartridge"), title)
            .width(510.)
            .show(
                ui.ctx(),
                |ui| self.draw_lists(ui, games, installed),
                |ui| {
                    let start = ui.add_enabled(enabled, Button::primary(action));
                    design::focus_ring(ui, &start);
                    let start = if !enabled && (restart || selected_incompatible.is_some()) {
                        let hint = if checking {
                            "Checking the selected cartridge.".to_owned()
                        } else if let Some(board) = &selected_incompatible {
                            format!("{board} cartridge boards cannot be used with XBAND.")
                        } else {
                            "Choose a different game to restart XBAND.".to_owned()
                        };
                        ui.ctx().accesskit_node_builder(start.id, |node| {
                            node.set_description(hint.clone());
                        });
                        start.on_disabled_hover_text(hint)
                    } else {
                        start
                    };
                    let cancel = ui.add(Button::secondary("Cancel"));
                    design::focus_ring(ui, &cancel);
                    let choose = ui.add_enabled(!checking, Button::secondary("Choose file…"));
                    design::focus_ring(ui, &choose);
                    (start.clicked(), cancel.clicked(), choose.clicked())
                },
            );
        if shown.should_close || shown.actions.1 {
            Some(Answer::Cancel)
        } else if shown.actions.2 {
            Some(Answer::ChooseFile)
        } else if !checking && (shown.body || shown.actions.0) {
            self.selected
                .filter(|&index| {
                    Some(index) != installed
                        && games
                            .get(index)
                            .is_some_and(|game| game.incompatible_board.is_none())
                })
                .map(Answer::Start)
        } else {
            None
        }
    }

    fn draw_status(&self, ui: &mut Ui, games: &[Candidate], installed: Option<usize>) {
        if installed.is_some() {
            ui.label(text::help(
                "Restart to let XBAND read the new cartridge at power-on.",
            ));
        }
        match &self.validation {
            Some(Validation::Checking) => {
                ui.label(text::help("Checking the selected cartridge…"));
            }
            Some(Validation::Refused(reason)) => {
                ui.colored_label(ui.visuals().warn_fg_color, reason);
            }
            None => {
                if let Some(board) = self
                    .selected
                    .and_then(|index| games.get(index))
                    .and_then(|game| game.incompatible_board.as_deref())
                {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("{board} cartridge boards cannot be used with XBAND."),
                    );
                }
            }
        }
    }

    fn draw_lists(&mut self, ui: &mut Ui, games: &[Candidate], installed: Option<usize>) -> bool {
        let mut start = false;
        let budget = (ui.ctx().content_rect().height() - 294.).clamp(72., 440.);
        self.draw_status(ui, games, installed);
        ui.label(text::title("Compatible offline"));
        let compatible: Vec<_> = (0..games.len())
            .filter(|&index| games[index].compatible && games[index].incompatible_board.is_none())
            .collect();
        if compatible.is_empty() {
            ui.label(text::help("No compatible games in the library."));
        }
        let search_id = ui.make_persistent_id("xband search");
        let preferred = if ui.is_sizing_pass() || ui.memory(|memory| memory.has_focus(search_id)) {
            None
        } else {
            self.focus.take()
        };
        if let Some(index) = preferred.filter(|&index| {
            games
                .get(index)
                .is_some_and(|game| game.compatible && game.incompatible_board.is_none())
        }) {
            self.compatible.request(index);
        }
        if !compatible.is_empty() {
            start |= list(
                ui,
                self.console,
                &mut self.compatible,
                &compatible,
                games,
                budget * 0.45,
                &mut self.selected,
                installed,
            );
        }
        ui.add_space(space::SM);
        ui.label(text::title(self.console.other_heading()));
        ui.label(text::help(self.console.other_warning()));
        let search = search_field(ui, search_id, &mut self.search);
        // Single-line TextEdit surrenders focus on Enter before returning its response.
        let submit_search = search.lost_focus()
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let query = self.search.trim().to_lowercase();
        let other: Vec<_> = (0..games.len())
            .filter(|&index| {
                let game = &games[index];
                (!game.compatible || game.incompatible_board.is_some())
                    && (query.is_empty() || game.title.to_lowercase().contains(&query))
            })
            .collect();
        if let Some(index) = preferred.filter(|index| other.contains(index)) {
            self.other.request(index);
        }
        if other.is_empty() {
            ui.label(text::help(if query.is_empty() {
                self.console.no_other_games()
            } else {
                "No matching games."
            }));
        } else {
            start |= list(
                ui,
                self.console,
                &mut self.other,
                &other,
                games,
                if compatible.is_empty() {
                    budget
                } else {
                    budget * 0.55
                },
                &mut self.selected,
                installed,
            );
        }
        if submit_search
            && !query.is_empty()
            && let Some(index) = other.into_iter().find(|&index| {
                Some(index) != installed && games[index].incompatible_board.is_none()
            })
        {
            self.selected = Some(index);
            start = true;
        }
        start
    }
}

fn search_field(ui: &mut Ui, id: egui::Id, query: &mut String) -> Response {
    ui.horizontal(|ui| {
        let label = ui.label("Search other games");
        let show_hint = query.is_empty() && !ui.memory(|memory| memory.has_focus(id));
        let mut field = TextEdit::singleline(query).id(id);
        if show_hint {
            field = field.hint_text("Game title");
        }
        let response = ui.add(field).labelled_by(label.id);
        design::focus_ring(ui, &response);
        response
    })
    .inner
}

#[allow(clippy::too_many_arguments)]
fn list(
    ui: &mut Ui,
    console: Console,
    focus: &mut ListFocus<usize>,
    rows: &[usize],
    games: &[Candidate],
    height: f32,
    selected: &mut Option<usize>,
    installed: Option<usize>,
) -> bool {
    let mut start = false;
    focus.show_rows(
        ui,
        ScrollArea::vertical()
            .id_salt(games[rows[0]].compatible && games[rows[0]].incompatible_board.is_none())
            .max_height(height),
        rows,
        32.,
        true,
        |ui, &index, _, _| {
            let game = &games[index];
            let response = row(
                ui,
                console,
                &game.title,
                *selected == Some(index),
                installed == Some(index),
                game.incompatible_board.as_deref(),
            );
            if response.clicked() {
                response.request_focus();
            }
            if response.has_focus() || response.clicked() {
                *selected = Some(index);
            }
            if game.incompatible_board.is_none() {
                start |= response.double_clicked()
                    || (response.has_focus()
                        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter)));
            }
            response
        },
    );
    if focus.has_focus(ui) {
        *selected = focus.row().copied();
    }
    start
}

fn row(
    ui: &mut Ui,
    console: Console,
    title: &str,
    selected: bool,
    installed: bool,
    incompatible_board: Option<&str>,
) -> Response {
    ui.horizontal(|ui| {
        let (cover_rect, _) = ui.allocate_exact_size(vec2(24., 30.), egui::Sense::hover());
        cover::placeholder(ui.painter(), cover_rect, console.cover_label(), title);
        let button = egui::Button::selectable(selected, (title, egui::Atom::grow())).truncate();
        let button = if installed {
            button.right_text("Inserted")
        } else if let Some(board) = incompatible_board {
            button.right_text(format!("Unsupported ({board})"))
        } else {
            button
        };
        let response = ui.add_sized([ui.available_width(), 32.], button);
        if installed {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description("Currently inserted");
            });
        } else if let Some(board) = incompatible_board {
            let note = format!("{board} cartridge boards cannot be used with XBAND.");
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(note);
            });
        }
        design::focus_ring(ui, &response);
        if let Some(board) = incompatible_board {
            response.on_hover_text(format!(
                "{title} — {board} cartridge boards cannot be used with XBAND."
            ))
        } else {
            response.on_hover_text(title)
        }
    })
    .inner
}

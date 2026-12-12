// SPDX-License-Identifier: MPL-2.0
use egui::{Key, Modifiers, Response, ScrollArea, TextEdit, Ui, vec2};

use crate::{
    ListFocus,
    design::{self, Button, Dialog, space, text},
    game_list::cover,
};

pub struct Candidate {
    pub title: String,
    pub compatible: bool,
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
    compatible: ListFocus<usize>,
    other: ListFocus<usize>,
    search: String,
    selected: Option<usize>,
    focus: Option<usize>,
    pub validation: Option<Validation>,
}

impl Picker {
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
                .position(|game| game.compatible)
                .or_else(|| (!games.is_empty()).then_some(0))
        {
            self.selected = Some(index);
            self.focus = Some(index);
        }
        let checking = matches!(self.validation, Some(Validation::Checking));
        let enabled = !checking && self.selected.is_some_and(|index| Some(index) != installed);
        let shown = Dialog::new(ui.make_persistent_id("xband cartridge"), title)
            .width(510.)
            .show(
                ui.ctx(),
                |ui| self.draw_lists(ui, games, installed),
                |ui| {
                    let start = ui.add_enabled(enabled, Button::primary(action));
                    design::focus_ring(ui, &start);
                    let start = if restart && !enabled {
                        let hint = if checking {
                            "Checking the selected cartridge."
                        } else {
                            "Choose a different game to restart XBAND."
                        };
                        ui.ctx()
                            .accesskit_node_builder(start.id, |node| node.set_description(hint));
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
                .filter(|&index| Some(index) != installed)
                .map(Answer::Start)
        } else {
            None
        }
    }

    fn draw_lists(&mut self, ui: &mut Ui, games: &[Candidate], installed: Option<usize>) -> bool {
        let mut start = false;
        let budget = (ui.ctx().content_rect().height() - 294.).clamp(72., 440.);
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
            None => (),
        }
        ui.label(text::title("Compatible offline"));
        let compatible: Vec<_> = (0..games.len())
            .filter(|&index| games[index].compatible)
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
        if let Some(index) =
            preferred.filter(|&index| games.get(index).is_some_and(|game| game.compatible))
        {
            self.compatible.request(index);
        }
        if !compatible.is_empty() {
            start |= list(
                ui,
                &mut self.compatible,
                &compatible,
                games,
                budget * 0.45,
                &mut self.selected,
                installed,
            );
        }
        ui.add_space(space::SM);
        ui.label(text::title("Other Mega Drive games"));
        ui.label(text::help(
            "Other games show “Game not available” offline without service patches.",
        ));
        let search = search_field(ui, search_id, &mut self.search);
        // Single-line TextEdit surrenders focus on Enter before returning its response.
        let submit_search = search.lost_focus()
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let query = self.search.trim().to_lowercase();
        let other: Vec<_> = (0..games.len())
            .filter(|&index| {
                let game = &games[index];
                !game.compatible && (query.is_empty() || game.title.to_lowercase().contains(&query))
            })
            .collect();
        if let Some(index) = preferred.filter(|index| other.contains(index)) {
            self.other.request(index);
        }
        if other.is_empty() {
            ui.label(text::help(if query.is_empty() {
                "No other Mega Drive games in the library."
            } else {
                "No matching games."
            }));
        } else {
            start |= list(
                ui,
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
            && let Some(index) = other.into_iter().find(|&index| Some(index) != installed)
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

fn list(
    ui: &mut Ui,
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
            .id_salt(games[rows[0]].compatible)
            .max_height(height),
        rows,
        32.,
        true,
        |ui, &index, _, _| {
            let response = row(
                ui,
                &games[index].title,
                *selected == Some(index),
                installed == Some(index),
            );
            if response.clicked() {
                response.request_focus();
            }
            if response.has_focus() || response.clicked() {
                *selected = Some(index);
            }
            start |= response.double_clicked()
                || (response.has_focus()
                    && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter)));
            response
        },
    );
    if focus.has_focus(ui) {
        *selected = focus.row().copied();
    }
    start
}

fn row(ui: &mut Ui, title: &str, selected: bool, installed: bool) -> Response {
    ui.horizontal(|ui| {
        let (cover_rect, _) = ui.allocate_exact_size(vec2(24., 30.), egui::Sense::hover());
        cover::placeholder(ui.painter(), cover_rect, "Mega Drive", title);
        let button = egui::Button::selectable(selected, (title, egui::Atom::grow())).truncate();
        let button = if installed {
            button.right_text("Inserted")
        } else {
            button
        };
        let response = ui.add_sized([ui.available_width(), 32.], button);
        if installed {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description("Currently inserted");
            });
        }
        design::focus_ring(ui, &response);
        response.on_hover_text(title)
    })
    .inner
}

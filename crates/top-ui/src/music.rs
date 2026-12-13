// SPDX-License-Identifier: MPL-2.0
//! Desktop tracker scene and project editing. The host owns the native dialogs
//! and audio device. The compiler remains the authority on tracker semantics.
mod edit;
mod grid;
mod project;

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use egui::Ui;
use top_music::{Effect, Id, Instrument, Note, Song, compatible, compiler, format};

use crate::{
    ListFocus,
    notice::{self, Answer, Message},
};
use edit::{Edit, Field};
use project::{Project, blank, remove_backup};

pub const CHANNEL_NAMES: [&str; 10] = [
    "FM1", "FM2", "FM3", "FM4", "FM5", "FM6", "PSG1", "PSG2", "PSG3", "Noise",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub subsong: usize,
    pub order: usize,
    pub row: usize,
    pub channel: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    Song,
    Pattern,
    Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Library,
    Open,
    SaveAs,
    Play(Play),
    Stop,
    Loop(bool),
    Changed,
    Audition(Note, usize, Id),
    ReleaseAudition,
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
enum TreeRow {
    Subsong(usize),
    Instruments,
    Instrument(Id),
    Samples,
    Sample(Id),
}

#[derive(Clone, Copy)]
enum Replace {
    New,
    Open,
}

enum Prompt {
    Replace(Replace),
    Restore(Option<PathBuf>),
}

struct Diagnostic {
    text: String,
    position: Option<Position>,
}

#[derive(Default)]
struct GridState {
    focus: Option<egui::Id>,
    reveal: bool,
    viewport: std::ops::Range<f32>,
}

#[allow(clippy::struct_excessive_bools)] // Independent controls and focus state.
pub struct Music {
    project: Project,
    cursor: Position,
    field: Field,
    playhead: Option<Position>,
    looping: bool,
    follow: bool,
    record: bool,
    octave: u8,
    step: u8,
    clone_on_edit: bool,
    instrument: Option<Id>,
    tree: ListFocus<TreeRow>,
    pattern: GridState,
    orders: GridState,
    orders_focused: bool,
    digits: String,
    prompt: Option<Prompt>,
    diagnostic: Option<Diagnostic>,
    status: Option<String>,
    actions: Vec<Action>,
}

impl Music {
    #[must_use]
    pub fn new(unsaved_backup: PathBuf) -> Self {
        Self {
            project: Project::new(unsaved_backup),
            cursor: Position::default(),
            field: Field::Note,
            playhead: None,
            looping: false,
            follow: true,
            record: false,
            octave: 4,
            step: 1,
            clone_on_edit: true,
            instrument: None,
            tree: ListFocus::default(),
            pattern: GridState {
                reveal: true,
                ..Default::default()
            },
            orders: GridState::default(),
            orders_focused: false,
            digits: String::new(),
            prompt: None,
            diagnostic: None,
            status: None,
            actions: Vec::new(),
        }
    }

    #[must_use]
    pub const fn song(&self) -> &Song {
        &self.project.song
    }

    #[must_use]
    pub const fn cursor(&self) -> Position {
        self.cursor
    }

    #[must_use]
    pub const fn looping(&self) -> bool {
        self.looping
    }

    pub fn set_playhead(&mut self, playhead: Option<Position>) {
        if self.playhead != playhead
            && self.follow
            && let Some(at) = playhead
        {
            if (self.cursor.subsong, self.cursor.order) != (at.subsong, at.order) {
                self.orders.reveal = true;
            }
            self.cursor.subsong = at.subsong;
            self.cursor.order = at.order;
            self.cursor.row = at.row;
            self.digits.clear();
            self.pattern.reveal = true;
        }
        self.playhead = playhead;
    }

    pub fn set_diagnostic(&mut self, error: Option<&compiler::Error>) {
        self.diagnostic = error.map(|error| {
            use compiler::Error;
            let position = match error {
                Error::Break { at, .. } | Error::Budget { at, .. } => Some((*at, 0)),
                Error::Voice { at, channel, .. } => Some((*at, *channel)),
                Error::InvalidSong(error) => error.row().and_then(|at| {
                    let sub = &self.song().subsongs[at.subsong];
                    let order = sub
                        .orders
                        .iter()
                        .position(|order| order[at.channel] == at.pattern)?;
                    Some((
                        compiler::Location {
                            subsong: at.subsong,
                            order,
                            row: at.row,
                            tick: 0,
                        },
                        at.channel,
                    ))
                }),
                Error::Subsong(_) => None,
            }
            .map(|(at, channel)| Position {
                subsong: at.subsong,
                order: at.order,
                row: at.row,
                channel,
            });
            Diagnostic {
                text: error.to_string(),
                position,
            }
        });
    }

    pub fn status(&mut self, text: impl Into<String>) {
        self.status = Some(text.into());
    }

    pub fn check_unsaved_recovery(&mut self) {
        if self.project.path.is_none() && !self.project.dirty && self.project.backup(None).is_file()
        {
            self.prompt = Some(Prompt::Restore(None));
        }
    }

    pub fn autosave(&mut self, now: Instant, force: bool) {
        if let Err(error) = self.project.autosave(now, force) {
            self.status(format!("Autosave failed. {error}"));
        }
    }

    pub fn open(&mut self, path: PathBuf, now: Instant) {
        if self.project.backup(Some(&path)).is_file() {
            self.prompt = Some(Prompt::Restore(Some(path)));
        } else {
            self.load(Some(path), false, now);
        }
    }

    pub fn save_as(&mut self, mut path: PathBuf) {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("topsong"))
        {
            path.set_extension("topsong");
        }
        let message = match self.project.save(path) {
            Ok(()) => "Project saved".to_owned(),
            Err(error) => format!("Could not finish saving. {error}"),
        };
        self.status(message);
    }

    #[must_use]
    pub fn suggested_name(&self) -> &str {
        self.project
            .path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .unwrap_or("Untitled.topsong")
    }

    #[must_use]
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// Build a small one-shot project so audition uses the same compiler and
    /// chip state as transport without editing the open song.
    #[must_use]
    pub fn audition(&self, note: Note, channel: usize, instrument: Id) -> Option<Song> {
        let patch = self.song().instruments.get(&instrument)?;
        let mut song = blank(2);
        song.render_profile = self.song().render_profile;
        song.instruments.clear();
        song.instruments.insert(instrument, patch.clone());
        let rows = song
            .subsongs
            .first_mut()?
            .patterns
            .get_mut(channel)?
            .get_mut(&Id(0))?;
        rows.get_mut(1)?.note = Note::Off;
        let row = rows.first_mut()?;
        row.note = note;
        row.instrument = Some(instrument);
        if let Instrument::Dac(dac) = patch {
            song.samples
                .insert(dac.sample, self.song().samples.get(&dac.sample)?.clone());
            *row.effects.first_mut()? = Some(Effect {
                command: 0x17,
                value: 1,
            });
        }
        Some(song)
    }

    fn load(&mut self, path: Option<PathBuf>, restored: bool, now: Instant) {
        let result = if restored {
            format::load_song(&self.project.backup(path.as_deref()))
        } else if let Some(path) = &path {
            format::load_song(path)
        } else {
            Ok(blank(64))
        };
        match result {
            Ok(song) => {
                self.project.replace(song, path, restored, now);
                self.cursor = Position::default();
                self.instrument = None;
                self.field = Field::Note;
                self.digits.clear();
                self.tree = ListFocus::default();
                self.pattern.reveal = true;
                self.orders.reveal = true;
                self.playhead = None;
                self.status =
                    restored.then(|| "Recovered autosave. Save to keep the project.".into());
                self.actions.extend([Action::Stop, Action::Changed]);
            }
            Err(error) => self.status(format!("Could not open project. {error}")),
        }
    }

    fn replace(&mut self, what: Replace, now: Instant) {
        if self.project.dirty {
            self.prompt = Some(Prompt::Replace(what));
        } else {
            self.finish_replace(what, now);
        }
    }

    fn finish_replace(&mut self, what: Replace, now: Instant) {
        match what {
            Replace::New => self.load(None, false, now),
            Replace::Open => self.actions.push(Action::Open),
        }
    }

    fn prompts(&mut self, ui: &Ui, now: Instant) {
        let Some(prompt) = &self.prompt else { return };
        let answer = match prompt {
            Prompt::Replace(_) => notice::ask(
                ui,
                &Message {
                    title: "Switch music project?",
                    lines: &[
                        "Keep a recovery copy of the current changes before switching projects."
                            .into(),
                    ],
                    detail: None,
                    action: Some("Back up and continue"),
                    secondary: None,
                    dismiss: Some("Cancel"),
                },
            ),
            Prompt::Restore(_) => notice::ask(
                ui,
                &Message {
                    title: "Recover music project?",
                    lines: &["An autosave is available for this project.".into()],
                    detail: None,
                    action: Some("Restore autosave"),
                    secondary: Some("Discard autosave"),
                    dismiss: Some("Cancel"),
                },
            ),
        };
        if matches!(answer, Answer::Open) {
            return;
        }
        match (self.prompt.take().unwrap(), answer) {
            (Prompt::Replace(what), Answer::Action(_)) => match self.project.autosave(now, true) {
                Ok(()) => self.finish_replace(what, now),
                Err(error) => self.status(format!("Could not back up project. {error}")),
            },
            (Prompt::Restore(path), Answer::Action(_)) => self.load(path, true, now),
            (Prompt::Restore(path), Answer::Secondary(_)) => {
                match remove_backup(&self.project.backup(path.as_deref())) {
                    Ok(()) => self.load(path, false, now),
                    Err(error) => self.status(format!("Could not discard autosave. {error}")),
                }
            }
            _ => {}
        }
    }

    fn changed(&mut self, now: Instant) {
        self.project.changed(now);
        self.status = None;
        self.actions.push(Action::Changed);
    }

    fn relocate(&mut self, position: Position, pattern_focus: bool) {
        self.cursor = position;
        self.digits.clear();
        self.field = Field::Note;
        self.pattern.reveal = true;
        self.orders.reveal = true;
        self.orders_focused = !pattern_focus;
    }

    fn selected_instrument(&self) -> Option<Id> {
        let at = self.cursor;
        let song = self.song();
        let sub = &song.subsongs[at.subsong];
        let usable = |id: &Id| {
            song.instruments
                .get(id)
                .is_some_and(|patch| compatible(patch, at.channel))
        };
        self.instrument
            .filter(usable)
            .or_else(|| {
                edit::pattern(sub, at.order, at.channel)
                    .iter()
                    .take(at.row + 1)
                    .rev()
                    .find_map(|row| row.instrument.filter(usable))
            })
            .or_else(|| song.instruments.keys().copied().find(usable))
    }

    fn note(&mut self, note: Note, now: Instant) {
        let instrument = self.selected_instrument();
        if note == Note::Off {
            self.actions.push(Action::ReleaseAudition);
        } else if let Some(id) = instrument {
            self.actions
                .push(Action::Audition(note, self.cursor.channel, id));
        }
        if self.record {
            self.edit(
                Edit::Note(note, if note == Note::Off { None } else { instrument }),
                true,
                now,
            );
        }
    }

    fn edit(&mut self, edit: Edit, advance: bool, now: Instant) {
        let at = self.cursor;
        let row = edit.row(
            edit::pattern(&self.song().subsongs[at.subsong], at.order, at.channel)
                .get(at.row)
                .cloned()
                .unwrap_or_default(),
        );
        if let Err(error) = format::validate_tracker_row(self.song(), at.subsong, at.channel, &row)
        {
            self.status(format!(
                "{} row {:02X}. {error}",
                CHANNEL_NAMES[at.channel], at.row
            ));
            return;
        }
        let sub = &mut self.project.song.subsongs[at.subsong];
        let id = sub.orders[at.order][at.channel];
        let clone = self.clone_on_edit && edit::links(sub, at.channel)[usize::from(id.0)] > 1;
        match edit::apply(sub, at.order, at.channel, at.row, row, clone) {
            Err(error) => self.status(error),
            Ok(changed) => {
                if changed {
                    self.changed(now);
                }
                if advance {
                    self.move_row(isize::from(self.step));
                }
            }
        }
    }

    fn move_row(&mut self, delta: isize) {
        let at = self.cursor;
        let count = edit::row_count(&self.song().subsongs[at.subsong], at.order);
        self.cursor.row = at.row.saturating_add_signed(delta).min(count - 1);
        self.pattern.reveal = true;
    }

    fn order_edit(&mut self, id: Id, now: Instant) {
        let at = self.cursor;
        let sub = &mut self.project.song.subsongs[at.subsong];
        if sub.orders[at.order][at.channel] != id {
            let count = edit::row_count(sub, at.order);
            sub.patterns[at.channel]
                .entry(id)
                .or_insert_with(|| vec![top_music::Row::default(); count]);
            sub.orders[at.order][at.channel] = id;
            self.cursor.row = at.row.min(edit::row_count(sub, at.order) - 1);
            self.changed(now);
        }
    }

    fn reorder(&mut self, insert: bool, now: Instant) {
        let at = self.cursor;
        let sub = &mut self.project.song.subsongs[at.subsong];
        if insert && sub.orders.len() < 256 {
            sub.orders.insert(at.order + 1, sub.orders[at.order]);
            self.cursor.order += 1;
        } else if !insert && sub.orders.len() > 1 {
            sub.orders.remove(at.order);
            self.cursor.order = at.order.min(sub.orders.len() - 1);
        } else {
            return;
        }
        let last = sub.orders.len() - 1;
        for effect in sub
            .patterns
            .iter_mut()
            .flat_map(|table| table.values_mut())
            .flatten()
            .flat_map(|row| row.effects.iter_mut().flatten())
            .filter(|effect| effect.command == 0xB)
        {
            let target = usize::from(effect.value);
            let target = if target > at.order {
                if insert { target + 1 } else { target - 1 }
            } else {
                target.min(last)
            };
            effect.value = u8::try_from(target).unwrap();
        }
        self.cursor.row = 0;
        self.pattern.reveal = true;
        self.orders.reveal = true;
        self.changed(now);
    }
}

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: MPL-2.0
//! Desktop tracker scene and project editing. The host owns the native dialogs
//! and audio device. The compiler remains the authority on tracker semantics.
mod block;
mod edit;
mod grid;
mod history;
mod inspector;
mod project;
mod roll;

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use egui::Ui;
use top_music::{
    Effect, Expansion, Id, Instrument, Note, RenderProfile, Song, System, compiler, format,
};

use crate::{
    ListFocus,
    notice::{self, Answer, Message},
};
use edit::{Edit, Field};
use project::{Project, blank, blank_for, remove_backup};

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
    ImportWav(Option<Id>),
    Play(Play),
    Stop,
    Loop(bool),
    HardwarePreview,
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
    ImportWav,
    Sample(Id),
}

#[derive(Clone, Copy)]
enum Replace {
    New(System, RenderProfile, Expansion),
    Open,
}

enum Prompt {
    Replace(Replace),
    Restore(Option<PathBuf>),
    ExitBlocked(String),
}

struct Diagnostic {
    text: String,
    position: Option<Position>,
    highlight_cell: bool,
}

#[derive(Default)]
struct GridState {
    focus: Option<egui::Id>,
    reveal: bool,
    viewport: std::ops::Range<f32>,
    horizontal: f32,
}

#[allow(clippy::struct_excessive_bools)] // Independent controls and focus state.
pub struct Music {
    project: Project,
    cursor: Position,
    field: Field,
    playhead: Option<Position>,
    looping: bool,
    hardware_preview: bool,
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
    history: history::History,
    inspector: inspector::Inspector,
    block: block::Block,
    roll: roll::Roll,
    play_origin: Option<Position>,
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
            hardware_preview: false,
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
            history: history::History::new(),
            inspector: inspector::Inspector::default(),
            block: block::Block::default(),
            roll: roll::Roll::default(),
            play_origin: None,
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

    #[must_use]
    pub const fn hardware_preview(&self) -> bool {
        self.hardware_preview
    }

    pub fn set_playhead(&mut self, playhead: Option<Position>) {
        if self.playhead != playhead
            && self.follow
            && !self.roll.dragging()
            && let Some(at) = playhead
        {
            if (self.cursor.subsong, self.cursor.order) != (at.subsong, at.order) {
                self.orders.reveal = true;
                self.block.anchor = None;
                self.block.pitch_selection = None;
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
                Error::InvalidSong { error, at } => error.row().and_then(|row| {
                    if let Some(at) = at {
                        return Some((*at, row.channel));
                    }
                    let sub = &self.song().subsongs[row.subsong];
                    let uses_pattern =
                        |order: &Vec<Id>| order.get(row.channel) == Some(&row.pattern);
                    let cursor = self.cursor;
                    let order = (cursor.subsong == row.subsong
                        && sub.orders.get(cursor.order).is_some_and(uses_pattern))
                    .then_some(cursor.order)
                    .or_else(|| sub.orders.iter().position(uses_pattern))?;
                    Some((
                        compiler::Location {
                            subsong: row.subsong,
                            order,
                            row: row.row,
                            tick: 0,
                        },
                        row.channel,
                    ))
                }),
                Error::Subsong(_) | Error::Target => None,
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
                highlight_cell: matches!(error, Error::Voice { .. } | Error::InvalidSong { .. }),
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

    /// # Errors
    /// Returns an error if the requested recovery copy could not be written.
    pub fn autosave(&mut self, now: Instant, force: bool) -> std::io::Result<()> {
        self.project.autosave(now, force)
    }

    #[must_use]
    pub fn confirm_exit(&mut self, now: Instant) -> bool {
        match self.autosave(now, true) {
            Ok(()) => true,
            Err(error) => {
                self.prompt = Some(Prompt::ExitBlocked(error.to_string()));
                false
            }
        }
    }

    pub fn started_playback(&mut self, origin: Position) {
        self.play_origin = Some(origin);
    }

    pub fn stopped_playback(&mut self) {
        if let Some(at) = self.play_origin.take()
            && !self.follow
            && at.subsong == self.cursor.subsong
        {
            let sub = &self.song().subsongs[at.subsong];
            let order = at.order.min(sub.orders.len() - 1);
            let row = at.row.min(edit::row_count(sub, order) - 1);
            self.relocate(Position { order, row, ..at }, true);
        }
        self.set_playhead(None);
    }

    pub fn open(&mut self, path: PathBuf, now: Instant) {
        if self.project.recovery_path(Some(&path)).is_file() {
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
            Ok(warning) => {
                self.mark_saved();
                warning.map_or_else(
                    || "Project saved".to_owned(),
                    |error| format!("Project saved. Could not remove stale recovery copy. {error}"),
                )
            }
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
        if !self.song().compatible(patch, channel) {
            return None;
        }
        let mut song = blank_for(
            2,
            self.song().target,
            self.song().render_profile,
            self.song().expansion,
        );
        song.pwm_rate = self.song().pwm_rate;
        song.instruments.clear();
        let mut audition = patch.clone();
        if let Instrument::Fm(fm) = &mut audition {
            let muted = self
                .inspector
                .muted
                .get(&instrument)
                .copied()
                .unwrap_or_default();
            for ((operator, lane), mute) in fm.operators.iter_mut().zip(inspector::TL).zip(muted) {
                if mute {
                    operator.tl = 127;
                    fm.macros.remove(&lane);
                }
            }
        }
        song.instruments.insert(instrument, audition);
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
        if let Some(dac) = patch.sample_patch() {
            song.samples
                .insert(dac.sample, self.song().samples.get(&dac.sample)?.clone());
        }
        if matches!(patch, Instrument::Dac(_)) {
            *row.effects.first_mut()? = Some(Effect {
                command: 0x17,
                value: 1,
            });
        }
        Some(song)
    }

    fn load(&mut self, path: Option<PathBuf>, restored: bool, now: Instant) {
        let result = if restored {
            format::load_song(&self.project.recovery_path(path.as_deref()))
        } else if let Some(path) = &path {
            format::load_song(path)
        } else {
            Ok(blank(64))
        };
        self.accept_project(result, path, restored, now);
    }

    fn accept_project(
        &mut self,
        result: Result<Song, format::Error>,
        path: Option<PathBuf>,
        restored: bool,
        now: Instant,
    ) {
        match result {
            Ok(song) => {
                self.hardware_preview &= song.target == System::Md && song.expansion.is_none();
                self.project.replace(song, path, restored, now);
                self.cursor = Position::default();
                self.instrument = None;
                self.history = history::History::default();
                if !restored {
                    self.mark_saved();
                }
                self.inspector.reset_project();
                self.block = block::Block::default();
                self.roll.reset_project();
                self.play_origin = None;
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
            Replace::New(target, profile, expansion) => {
                self.accept_project(
                    Ok(blank_for(64, target, profile, expansion)),
                    None,
                    false,
                    now,
                );
            }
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
            Prompt::ExitBlocked(error) => notice::ask(
                ui,
                &Message {
                    title: "Music project is still open",
                    lines: &[
                        "Could not write a recovery copy. Save the project before trying again."
                            .into(),
                    ],
                    detail: Some(error),
                    action: None,
                    secondary: None,
                    dismiss: Some("OK"),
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
                match remove_backup(&self.project.recovery_path(path.as_deref())) {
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
        self.block.anchor = None;
        self.block.pitch_selection = None;
        self.roll.reveal();
        self.digits.clear();
        self.field = Field::Note;
        self.pattern.reveal = true;
        self.orders.reveal = true;
        self.orders_focused = !pattern_focus;
    }

    fn inspected_instrument(&self) -> Option<Id> {
        self.instrument
            .filter(|id| self.song().instruments.contains_key(id))
            .or_else(|| self.selected_instrument())
    }

    fn selected_instrument(&self) -> Option<Id> {
        let at = self.cursor;
        let song = self.song();
        let sub = &song.subsongs[at.subsong];
        let usable = |id: &Id| {
            song.instruments
                .get(id)
                .is_some_and(|patch| song.compatible(patch, at.channel))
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

    fn audition_channel(&self, id: Id) -> usize {
        let song = self.song();
        let patch = &song.instruments[&id];
        let channel = self.cursor.channel;
        if song.compatible(patch, channel) {
            channel
        } else {
            (0..song.channel_names().len())
                .find(|&channel| song.compatible(patch, channel))
                .unwrap_or(channel)
        }
    }

    fn note(&mut self, note: Note, inspector: bool, now: Instant) {
        let instrument = if inspector {
            self.inspected_instrument()
        } else {
            self.selected_instrument()
        };
        if note == Note::Off {
            self.actions.push(Action::ReleaseAudition);
        } else if let Some(id) = instrument {
            self.actions
                .push(Action::Audition(note, self.audition_channel(id), id));
        }
        let instrument = instrument.filter(|id| {
            self.song()
                .compatible(&self.song().instruments[id], self.cursor.channel)
        });
        if self.record
            && (inspector || self.field == Field::Note)
            && (note == Note::Off || instrument.is_some())
        {
            self.edit(
                Edit::Note(note, if note == Note::Off { None } else { instrument }),
                true,
                now,
            );
        }
    }

    fn edit(&mut self, edit: Edit, advance: bool, now: Instant) {
        let at = self.cursor;
        let row = edit.row(self.cell_row(at.row, at.channel));
        if self.apply_rows([(at.row, at.channel, row)], now) && advance {
            self.move_row(isize::from(self.step));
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
            let before = sub.clone();
            let count = edit::row_count(sub, at.order);
            sub.patterns[at.channel]
                .entry(id)
                .or_insert_with(|| vec![top_music::Row::default(); count]);
            sub.orders[at.order][at.channel] = id;
            self.cursor.row = at.row.min(edit::row_count(sub, at.order) - 1);
            self.record_arrangement(before, at, now);
        }
    }

    fn reorder(&mut self, insert: bool, now: Instant) {
        let at = self.cursor;
        let sub = &mut self.project.song.subsongs[at.subsong];
        let before = sub.clone();
        if insert && sub.orders.len() < 256 {
            sub.orders
                .insert(at.order + 1, sub.orders[at.order].clone());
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
        self.order_changed(before, at, now);
    }

    fn move_order(&mut self, delta: isize, now: Instant) {
        let at = self.cursor;
        let sub = &mut self.project.song.subsongs[at.subsong];
        let next = at
            .order
            .saturating_add_signed(delta)
            .min(sub.orders.len() - 1);
        if next == at.order {
            return;
        }
        let before = sub.clone();
        sub.orders.swap(at.order, next);
        for effect in sub
            .patterns
            .iter_mut()
            .flat_map(|table| table.values_mut())
            .flatten()
            .flat_map(|row| row.effects.iter_mut().flatten())
            .filter(|effect| effect.command == 0xB)
        {
            let target = usize::from(effect.value);
            if target == at.order || target == next {
                effect.value =
                    u8::try_from(if target == at.order { next } else { at.order }).unwrap();
            }
        }
        self.cursor.order = next;
        self.order_changed(before, at, now);
    }

    fn order_changed(&mut self, before: top_music::Subsong, at: Position, now: Instant) {
        self.cursor.row = 0;
        self.block.anchor = None;
        self.pattern.reveal = true;
        self.orders.reveal = true;
        self.record_arrangement(before, at, now);
    }
}

#[cfg(test)]
mod tests;

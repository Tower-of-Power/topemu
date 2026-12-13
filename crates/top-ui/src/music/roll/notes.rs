// SPDX-License-Identifier: MPL-2.0
use std::{collections::BTreeMap, ops::Range};

use top_music::{Effect, Id, Note, Row, Subsong};

use super::super::{
    Position,
    edit::{self, Edit},
};

pub(super) struct Timeline<'a> {
    sub: &'a Subsong,
    first_order: usize,
    starts: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub start: usize,
    pub end: usize,
    pub pitch: u8,
    off: bool,
}

impl<'a> Timeline<'a> {
    pub fn new(sub: &'a Subsong, order: usize, song: bool) -> Self {
        let orders = if song {
            0..sub.orders.len()
        } else {
            order..order + 1
        };
        let mut starts = vec![0];
        for order in orders.clone() {
            starts.push(starts.last().unwrap() + edit::row_count(sub, order));
        }
        Self {
            sub,
            first_order: orders.start,
            starts,
        }
    }

    pub fn len(&self) -> usize {
        *self.starts.last().unwrap()
    }

    pub fn column(&self, order: usize, row: usize) -> Option<usize> {
        let index = order.checked_sub(self.first_order)?;
        let (&start, &end) = (self.starts.get(index)?, self.starts.get(index + 1)?);
        (row < end - start).then_some(start + row)
    }

    pub fn address(&self, column: usize) -> (usize, usize) {
        let index = self
            .starts
            .partition_point(|&start| start <= column.min(self.len() - 1))
            - 1;
        (self.first_order + index, column - self.starts[index])
    }

    pub fn position(&self, at: Position, column: usize) -> Position {
        let (order, row) = self.address(column);
        Position { order, row, ..at }
    }

    pub fn row(&self, channel: usize, column: usize) -> Option<&'a Row> {
        let (order, row) = self.address(column);
        edit::pattern(self.sub, order, channel).get(row)
    }

    fn events(
        &self,
        channel: usize,
        columns: Range<usize>,
    ) -> impl DoubleEndedIterator<Item = (usize, Note)> + '_ {
        let (first, _) = self.address(columns.start);
        let (last, _) = self.address(columns.end.saturating_sub(1));
        (first..=last).flat_map(move |order| {
            let start = self.starts[order - self.first_order];
            let pattern = edit::pattern(self.sub, order, channel);
            let from = columns.start.saturating_sub(start).min(pattern.len());
            let to = columns.end.saturating_sub(start).min(pattern.len());
            pattern[from..to]
                .iter()
                .enumerate()
                .filter_map(move |(offset, row)| {
                    (row.note != Note::Empty).then_some((start + from + offset, row.note))
                })
        })
    }

    pub fn spans(&self, channel: usize, visible: Range<usize>) -> impl Iterator<Item = Span> + '_ {
        let mut at = self.events(channel, 0..visible.start).next_back();
        let mut events = self.events(channel, visible.start..self.len());
        std::iter::from_fn(move || {
            loop {
                let (start, note) = at.take().or_else(|| events.next())?;
                if start >= visible.end {
                    return None;
                }
                at = events.next();
                let (end, terminator) = at.unwrap_or((self.len(), Note::Empty));
                if let Note::Pitch(pitch) = note
                    && end > visible.start
                {
                    return Some(Span {
                        start,
                        end,
                        pitch,
                        off: terminator == Note::Off,
                    });
                }
            }
        })
    }

    pub fn patches(
        &self,
        channel: usize,
        clone: bool,
        rows: BTreeMap<usize, Row>,
    ) -> Result<Vec<(usize, usize, usize, Row)>, &'static str> {
        let mut aliases = BTreeMap::new();
        let mut patches = Vec::new();
        for (column, value) in rows {
            let (order, row) = self.address(column);
            if !clone {
                let key = (self.sub.orders[order][channel], row);
                if let Some(old) = aliases.insert(key, value.clone())
                    && old != value
                {
                    return Err(
                        "Linked orders need different values in the same row. Use Clone on edit.",
                    );
                }
            }
            patches.push((order, row, channel, value));
        }
        Ok(patches)
    }
}

pub(super) enum EditNotes {
    Add {
        column: usize,
        pitch: u8,
        instrument: Id,
    },
    Clear(Vec<Span>),
    Move {
        notes: Vec<Span>,
        columns: isize,
        semitones: i8,
        copy: bool,
    },
    Resize {
        span: Span,
        end: usize,
    },
    Velocity {
        column: usize,
        value: u8,
    },
}

impl EditNotes {
    pub fn rows(
        self,
        timeline: &Timeline<'_>,
        channel: usize,
    ) -> Result<BTreeMap<usize, Row>, &'static str> {
        let mut rows = BTreeMap::new();
        let row = |column| timeline.row(channel, column).cloned().unwrap_or_default();
        match self {
            Self::Add {
                column,
                pitch,
                instrument,
            } => {
                let dest = row(column);
                if dest.note != Note::Empty {
                    return Err("The note field is occupied");
                }
                rows.insert(
                    column,
                    Edit::Note(Note::Pitch(pitch), Some(instrument)).row(dest),
                );
            }
            Self::Velocity { column, value } => {
                rows.insert(column, Edit::Volume(Some(value)).row(row(column)));
            }
            Self::Clear(notes) => {
                for span in notes {
                    clear(&mut rows, row, span);
                }
            }
            Self::Resize { span, end } => {
                let end = end.clamp(span.start + 1, timeline.len());
                if end != span.end {
                    if span.off {
                        rows.insert(span.end, Edit::Note(Note::Empty, None).row(row(span.end)));
                    }
                    terminate(timeline, channel, &mut rows, span.start, end)?;
                }
            }
            Self::Move {
                notes,
                columns,
                semitones,
                copy,
            } => {
                let destinations = notes
                    .iter()
                    .map(|span| {
                        let start = span
                            .start
                            .checked_add_signed(columns)
                            .ok_or("The note would start outside the view")?;
                        let end = start + (span.end - span.start);
                        let pitch = span
                            .pitch
                            .checked_add_signed(semitones)
                            .filter(|&pitch| pitch < 120)
                            .ok_or("The pitch would be outside C-0–B-9")?;
                        if end > timeline.len() {
                            return Err("The note would end outside the view");
                        }
                        if copy
                            && notes
                                .iter()
                                .any(|source| start < source.end && source.start < end)
                        {
                            return Err("The duplicate would overlap a selected note");
                        }
                        Ok((start, end, pitch))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                for (&span, &(start, _, pitch)) in notes.iter().zip(&destinations) {
                    if start == span.start && !copy {
                        rows.insert(start, Edit::Note(Note::Pitch(pitch), None).row(row(start)));
                    } else if !copy {
                        clear(&mut rows, row, span);
                    }
                }
                if columns != 0 || copy {
                    for (&span, &(start, _, pitch)) in notes.iter().zip(&destinations) {
                        let source = row(span.start);
                        let dest = rows.entry(start).or_insert_with(|| row(start));
                        move_start(&source, dest, pitch)?;
                    }
                    for (start, end, _) in destinations {
                        terminate(timeline, channel, &mut rows, start, end)?;
                    }
                }
            }
        }
        Ok(rows)
    }
}

fn delay(effect: Option<Effect>) -> bool {
    effect.is_some_and(|effect| effect.command == 0xED)
}

fn clear(rows: &mut BTreeMap<usize, Row>, row: impl Fn(usize) -> Row, span: Span) {
    let mut start = row(span.start);
    start.note = Note::Empty;
    start.instrument = None;
    start.volume = None;
    for effect in &mut start.effects {
        if delay(*effect) {
            *effect = None;
        }
    }
    rows.insert(span.start, start);
    if span.off {
        rows.insert(span.end, Edit::Note(Note::Empty, None).row(row(span.end)));
    }
}

fn move_start(source: &Row, dest: &mut Row, pitch: u8) -> Result<(), &'static str> {
    if dest.note != Note::Empty || dest.instrument.is_some() || dest.volume.is_some() {
        return Err("The destination note, instrument or volume field is occupied");
    }
    if dest.effects.iter().copied().any(delay) {
        return Err("The destination already has note delay");
    }
    for (slot, &effect) in source
        .effects
        .iter()
        .enumerate()
        .filter(|(_, effect)| delay(**effect))
    {
        if dest.effects.get(slot).is_some_and(Option::is_some) {
            return Err("The note-delay effect column is occupied");
        }
        if dest.effects.len() <= slot {
            dest.effects.resize(slot + 1, None);
        }
        dest.effects[slot] = effect;
    }
    dest.note = Note::Pitch(pitch);
    dest.instrument = source.instrument;
    dest.volume = source.volume;
    Ok(())
}

fn terminate(
    timeline: &Timeline<'_>,
    channel: usize,
    rows: &mut BTreeMap<usize, Row>,
    start: usize,
    end: usize,
) -> Result<(), &'static str> {
    let get = |column| rows.get(&column).or_else(|| timeline.row(channel, column));
    if (start + 1..end).any(|column| get(column).is_some_and(|row| row.note != Note::Empty)) {
        return Err("The note would cross another note or note-off");
    }
    if end < timeline.len() {
        let mut row = get(end).cloned().unwrap_or_default();
        if row.note == Note::Empty {
            if row.effects.iter().copied().any(delay) {
                return Err("The note-off would inherit an existing note delay");
            }
            row.note = Note::Off;
            rows.insert(end, row);
        }
    }
    Ok(())
}

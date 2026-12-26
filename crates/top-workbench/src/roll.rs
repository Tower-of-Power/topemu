// SPDX-License-Identifier: MPL-2.0
//! The input roll: a movie seen as one row per turn, for editing.
//!
//! It is a view of a [`BenchMovie`] and changes nothing in the container. What
//! it edits is the log, the markers and the greenzone:
//!
//! - **Rows** are the turns from the movie's start to its end. For one seat a
//!   turn is a field. On a bench of several seats a row is a turn of the bench,
//!   and a sample written in a turn that another seat takes reaches its seat at
//!   that seat's next field.
//! - **Columns** are the pads: one per seat and port that has a pad sample
//!   anywhere in the log, or that an edit names. A cell is the whole state of
//!   the pad when the row ends, in the bits of
//!   [`top_host_api::HostEventKind::Pad`]. A pad keeps its state until its next
//!   sample, so a row without one shows what an earlier row set.
//! - **An edit stays in its row.** Before a cell changes, the row after it gets
//!   a sample of its own with the value it showed. The same holds for the row
//!   that follows inserted or deleted rows.
//! - Setting a cell to what it already shows changes nothing, and a range
//!   filled or pasted is one edit.
//! - Every record that is not a pad sample is kept where it is and moves with
//!   its row. Rows that hold one are not deleted unless the caller insists.
//! - **Markers** are metadata pairs with the key `marker` and the value
//!   `<turn> <label>`, the turn in decimal. They move with their rows.
//! - The **greenzone** is the movie's keyframes: bench files at positions,
//!   each with an anchor that a player compares after loading it
//!   (ADR-0042 §2.7). A seek loads the nearest one at or before the row and
//!   replays from there.
//!
//! An edit of a row makes every state after that row's boundary unknown. The
//! anchors and keyframes behind it are dropped, the lag counts are forgotten
//! and the rerecord count goes up by one. [`InputRoll::take_stale`] tells the
//! host from which row its machines no longer follow the movie.
//!
//! A sample inside a field (an event with a time) is shown by the cell and
//! replaced by one sample at the boundary when the cell is edited.

use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::ops::Range;

use HostEventKind::{Device, Gun, Keys, Mouse, Paddle, Ps2Byte, SaturnKey, ScKeyboard, XbandKey};
use top_host_api::{HostEvent, HostEventKind};

use crate::{
    Anchor, BenchFile, BenchMovie, Keyframe, Mark, MovieDefect, Position, Record, SeatIndex,
};

/// The metadata key of a marker.
const MARKER: &str = "marker";

/// One pad of one seat.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PadColumn {
    pub seat: SeatIndex,
    pub port: u32,
}

/// One pad in one row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PadCell {
    /// The pad's state when the row ends.
    pub buttons: u16,
    /// Whether a sample of this row sets it. Otherwise an earlier row did, or
    /// nothing did and the pad is released.
    pub explicit: bool,
}

/// One turn of the movie.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RollRow {
    pub turn: u64,
    /// One cell per column, in the order of [`InputRoll::columns`].
    pub pads: Vec<PadCell>,
    /// The records of this turn that are not pad samples.
    pub others: usize,
}

/// What the pads show in some rows, to write elsewhere.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Clip {
    columns: Vec<PadColumn>,
    /// One entry per row, with one state per column.
    rows: Vec<Vec<u16>>,
}

impl Clip {
    /// The rows it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The pads it holds a state for.
    #[must_use]
    pub fn columns(&self) -> &[PadColumn] {
        &self.columns
    }
}

/// A named row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Marker {
    pub turn: u64,
    pub label: String,
}

/// What new rows hold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fill {
    /// Every pad is released.
    Blank,
    /// Every pad keeps what the row before shows.
    Hold,
}

/// What a seek loads before it replays.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SeekFrom {
    /// Nothing: the machines already stand between the best keyframe and the
    /// row.
    Here,
    /// The keyframe with this index in [`BenchMovie::keyframes`].
    Keyframe(usize),
    /// The start of the movie.
    Start,
}

/// How to bring the machines to the boundary before a row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SeekPlan {
    pub load: SeekFrom,
    /// Where the machines stand after that load.
    pub from: Position,
    /// Where the replay stops: before the first record of the row.
    pub to: Position,
}

impl SeekPlan {
    /// The turns to replay.
    #[must_use]
    pub const fn turns(&self) -> u64 {
        self.to.turns - self.from.turns
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RollError {
    /// The movie has no such row.
    Turn,
    /// A row to delete holds a record that is not a pad sample.
    OtherRecords {
        turn: u64,
    },
    /// The turn counter would overflow.
    TooLong,
    Movie(MovieDefect),
}

/// A movie open for editing by rows.
pub struct InputRoll {
    movie: BenchMovie,
    /// Sorted, without repeats.
    columns: Vec<PadColumn>,
    /// The first row that changed since the host last asked.
    stale: Option<u64>,
}

impl InputRoll {
    /// Open a movie that can be written.
    ///
    /// # Errors
    /// Refuses a movie that [`BenchMovie::check`] refuses. A version 1 movie
    /// needs a manifest first.
    pub fn new(movie: BenchMovie) -> Result<Self, MovieDefect> {
        movie.check()?;
        let mut roll = Self {
            movie,
            columns: Vec::new(),
            stale: None,
        };
        roll.find_columns();
        Ok(roll)
    }

    #[must_use]
    pub const fn movie(&self) -> &BenchMovie {
        &self.movie
    }

    /// For [`crate::Player::new`], [`crate::Recorder::resume`] or
    /// [`BenchMovie::encode`].
    #[must_use]
    pub fn into_movie(self) -> BenchMovie {
        self.movie
    }

    /// The rows: every turn from the start to the end of the movie.
    #[must_use]
    pub const fn rows(&self) -> Range<u64> {
        self.movie.start.turns()..self.movie.end
    }

    #[must_use]
    pub fn columns(&self) -> &[PadColumn] {
        &self.columns
    }

    /// Show a pad that has no sample yet.
    pub fn add_column(&mut self, column: PadColumn) {
        if let Err(index) = self.columns.binary_search(&column) {
            self.columns.insert(index, column);
        }
    }

    /// The boundary before the first record of a row. The turn after the last
    /// row counts: it is where the movie ends, before the records that follow
    /// the last turn.
    #[must_use]
    pub fn row_position(&self, turn: u64) -> Option<Position> {
        let rows = self.rows();
        (rows.start..=rows.end)
            .contains(&turn)
            .then(|| self.boundary(turn))
    }

    /// One pad in one row, or `None` outside the movie.
    #[must_use]
    pub fn cell(&self, turn: u64, column: PadColumn) -> Option<PadCell> {
        if !self.rows().contains(&turn) {
            return None;
        }
        let records = self.movie.log.records();
        let span = self.span(turn);
        let own = records[span.clone()]
            .iter()
            .rev()
            .filter_map(pad)
            .find(|sample| sample.column == column);
        Some(match own {
            Some(sample) => PadCell {
                buttons: sample.buttons,
                explicit: true,
            },
            None => PadCell {
                buttons: held(&records[..span.start], column),
                explicit: false,
            },
        })
    }

    /// The rows of a range of turns, cut to the movie.
    #[must_use]
    pub fn page(&self, turns: Range<u64>) -> Vec<RollRow> {
        let (Range { start, end }, rows) = (turns, self.rows());
        let turns = start.max(rows.start)..end.min(rows.end);
        let records = self.movie.log.records();
        let mut next = self.span(turns.start).start;
        let mut buttons: Vec<u16> = self
            .columns
            .iter()
            .map(|&column| held(&records[..next], column))
            .collect();
        let mut page = Vec::new();
        for turn in turns {
            let mut explicit = vec![false; self.columns.len()];
            let mut others = 0;
            while let Some(record) = records.get(next).filter(|record| record.turn() == turn) {
                if let Some(sample) = pad(record) {
                    if let Ok(index) = self.columns.binary_search(&sample.column) {
                        buttons[index] = sample.buttons;
                        explicit[index] = true;
                    }
                } else {
                    others += 1;
                }
                next += 1;
            }
            let pads = buttons
                .iter()
                .zip(&explicit)
                .map(|(&buttons, &explicit)| PadCell { buttons, explicit })
                .collect();
            page.push(RollRow { turn, pads, others });
        }
        page
    }

    /// Set the whole state of one pad for one row. Returns whether the movie
    /// changed.
    ///
    /// # Errors
    /// Refuses a turn outside the rows.
    pub fn set_pad(
        &mut self,
        turn: u64,
        column: PadColumn,
        buttons: u16,
    ) -> Result<bool, RollError> {
        if !self.rows().contains(&turn) {
            return Err(RollError::Turn);
        }
        let changed = self.write(turn, column, buttons);
        if changed {
            self.changed(turn);
        }
        Ok(changed)
    }

    /// Set one pad to `buttons` in every row of a range, as one edit. Returns
    /// whether the movie changed.
    ///
    /// # Errors
    /// Refuses turns outside the rows.
    pub fn fill(
        &mut self,
        turns: Range<u64>,
        column: PadColumn,
        buttons: u16,
    ) -> Result<bool, RollError> {
        let (Range { start, end }, rows) = (turns, self.rows());
        if start < rows.start || end > rows.end || start > end {
            return Err(RollError::Turn);
        }
        let mut first = None;
        for turn in start..end {
            if self.write(turn, column, buttons) {
                first = first.or(Some(turn));
            }
        }
        if let Some(turn) = first {
            self.changed(turn);
        }
        Ok(first.is_some())
    }

    /// What the pads show in a range of rows, cut to the movie.
    #[must_use]
    pub fn copy(&self, turns: Range<u64>) -> Clip {
        let states =
            |row: RollRow| -> Vec<u16> { row.pads.iter().map(|cell| cell.buttons).collect() };
        Clip {
            columns: self.columns.clone(),
            rows: self.page(turns).into_iter().map(states).collect(),
        }
    }

    /// Write a clip over the rows from `at` on, as one edit: its first row
    /// goes to `at`. Rows of the clip that would lie behind the end are left
    /// out; insert rows first to keep them. Returns the rows written.
    ///
    /// # Errors
    /// Refuses a turn that is neither a row nor the end.
    pub fn paste(&mut self, at: u64, clip: &Clip) -> Result<u64, RollError> {
        let rows = self.rows();
        if !(rows.start..=rows.end).contains(&at) {
            return Err(RollError::Turn);
        }
        let mut first = None;
        for (turn, states) in (at..rows.end).zip(&clip.rows) {
            for (&column, &buttons) in clip.columns.iter().zip(states) {
                if self.write(turn, column, buttons) {
                    first = first.or(Some(turn));
                }
            }
        }
        if let Some(turn) = first {
            self.changed(turn);
        }
        Ok((rows.end - at).min(clip.rows.len() as u64))
    }

    /// Paint only the named bits, preserving the other buttons of each row.
    /// A drag in either direction is a single rerecord.
    ///
    /// # Errors
    /// Refuses an empty range or one outside the movie.
    pub fn paint(
        &mut self,
        turns: Range<u64>,
        column: PadColumn,
        mask: u16,
        pressed: bool,
    ) -> Result<(), RollError> {
        let rows = self.rows();
        if turns.is_empty() || turns.start < rows.start || turns.end > rows.end {
            return Err(RollError::Turn);
        }
        let mut first = None;
        for turn in turns {
            let shown = self.cell(turn, column).ok_or(RollError::Turn)?.buttons;
            let value = if pressed { shown | mask } else { shown & !mask };
            if shown != value && self.write(turn, column, value) {
                first.get_or_insert(turn);
            }
        }
        if let Some(turn) = first {
            self.changed(turn);
        }
        Ok(())
    }

    /// Edit one sample in place, preserving its timestamp, seat, order and
    /// device address. A row can contain several events from the same device.
    ///
    /// # Errors
    /// Refuses a missing record, a different row or a change of device.
    pub fn replace_sample(
        &mut self,
        turn: u64,
        index: usize,
        kind: HostEventKind,
    ) -> Result<(), RollError> {
        if !self.rows().contains(&turn) || !self.span(turn).contains(&index) {
            return Err(RollError::Turn);
        }
        let Record::Input { event, .. } = &mut self.movie.log.records_mut()[index] else {
            return Err(RollError::OtherRecords { turn });
        };
        let same = match (&event.kind, &kind) {
            (Mouse { port: a, .. }, Mouse { port: b, .. })
            | (Paddle { port: a, .. }, Paddle { port: b, .. })
            | (Ps2Byte { port: a, .. }, Ps2Byte { port: b, .. })
            | (SaturnKey { port: a, .. }, SaturnKey { port: b, .. })
            | (XbandKey { port: a, .. }, XbandKey { port: b, .. }) => a == b,
            (
                Gun {
                    port: a,
                    secondary: x,
                    ..
                },
                Gun {
                    port: b,
                    secondary: y,
                    ..
                },
            ) => a == b && x == y,
            (Keys { path: a, .. }, Keys { path: b, .. })
            | (Device { path: a, .. }, Device { path: b, .. }) => a == b,
            (ScKeyboard { .. }, ScKeyboard { .. }) => true,
            _ => false,
        };
        if !same {
            return Err(RollError::OtherRecords { turn });
        }
        if event.kind != kind {
            event.kind = kind;
            self.changed(turn);
        }
        Ok(())
    }

    /// Press or release the buttons of `mask` in one row.
    ///
    /// # Errors
    /// Refuses a turn outside the rows.
    pub fn toggle(&mut self, turn: u64, column: PadColumn, mask: u16) -> Result<bool, RollError> {
        let cell = self.cell(turn, column).ok_or(RollError::Turn)?;
        self.set_pad(turn, column, cell.buttons ^ mask)
    }

    /// Put `count` new rows in front of the row `at`, or behind the last row
    /// when `at` is the end.
    ///
    /// # Errors
    /// Refuses a turn that is neither a row nor the end, and a movie that
    /// would be too long.
    pub fn insert_fields(&mut self, at: u64, count: u64, fill: Fill) -> Result<(), RollError> {
        let rows = self.rows();
        if !(rows.start..=rows.end).contains(&at) {
            return Err(RollError::Turn);
        }
        let end = rows.end.checked_add(count).ok_or(RollError::TooLong)?;
        if count == 0 {
            return Ok(());
        }
        if fill == Fill::Blank && at < rows.end {
            for column in self.columns.clone() {
                self.pin(at, column);
            }
        }
        let from = self.span(at).start;
        let records = self.movie.log.records_mut();
        for record in &mut records[from..] {
            *turn_mut(record) += count;
        }
        if fill == Fill::Blank {
            // One release per pad lasts through the new rows.
            let blank: Vec<Record> = self
                .columns
                .iter()
                .map(|&column| sample_record(at, column, 0))
                .collect();
            drop(records.splice(from..from, blank));
        }
        self.movie.end = end;
        self.move_markers(|turn| {
            if turn >= at {
                turn.checked_add(count)
            } else {
                Some(turn)
            }
        });
        self.changed(at);
        Ok(())
    }

    /// Take rows out. The rows behind them move up. Markers on the deleted
    /// rows go with them.
    ///
    /// # Errors
    /// Refuses turns outside the rows. Unless `force` is set, refuses a range
    /// with a record that is not a pad sample and names its turn.
    pub fn delete_fields(&mut self, turns: Range<u64>, force: bool) -> Result<(), RollError> {
        let (Range { start, end }, rows) = (turns, self.rows());
        if start < rows.start || end > rows.end || start > end {
            return Err(RollError::Turn);
        }
        if start == end {
            return Ok(());
        }
        let (from, to) = (self.span(start).start, self.span(end).start);
        let other = self.movie.log.records()[from..to]
            .iter()
            .find(|record| pad(record).is_none());
        if let Some(record) = other.filter(|_| !force) {
            return Err(RollError::OtherRecords {
                turn: record.turn(),
            });
        }
        if end < rows.end {
            // Their records go in front of that row, behind the deleted ones.
            for column in self.columns.clone() {
                self.pin(end, column);
            }
        }
        let count = end - start;
        let records = self.movie.log.records_mut();
        records.drain(from..to);
        for record in &mut records[from..] {
            *turn_mut(record) -= count;
        }
        self.movie.end -= count;
        self.move_markers(|turn| {
            if turn < start {
                Some(turn)
            } else if turn < end {
                None
            } else {
                Some(turn - count)
            }
        });
        self.changed(start);
        Ok(())
    }

    /// The markers in order of their turns.
    #[must_use]
    pub fn markers(&self) -> Vec<Marker> {
        let mut markers: Vec<Marker> = self
            .movie
            .metadata
            .iter()
            .filter_map(|(key, value)| marker(key, value))
            .collect();
        markers.sort_by_key(|marker| marker.turn);
        markers
    }

    /// Name a row, or the end of the movie. A row has one marker.
    ///
    /// # Errors
    /// Refuses a turn that is neither a row nor the end.
    pub fn set_marker(&mut self, turn: u64, label: &str) -> Result<(), RollError> {
        if self.row_position(turn).is_none() {
            return Err(RollError::Turn);
        }
        self.remove_marker(turn);
        self.movie
            .metadata
            .push((MARKER.to_string(), format!("{turn} {label}")));
        Ok(())
    }

    /// Returns whether the row had a marker.
    pub fn remove_marker(&mut self, turn: u64) -> bool {
        let before = self.movie.metadata.len();
        self.movie
            .metadata
            .retain(|(key, value)| marker(key, value).is_none_or(|marker| marker.turn != turn));
        self.movie.metadata.len() != before
    }

    /// Keep a bench file for seeking. The host saved it while its machines
    /// followed this movie and stood at `at`, and hashed the seats there:
    /// `marks` has one entry per seat of the bench, `None` for a removed one.
    /// A keyframe already at `at` is replaced.
    ///
    /// # Errors
    /// Refuses an unbound movie, a file of another bench or another turn, a
    /// position the movie does not have and another number of seats.
    pub fn capture(
        &mut self,
        at: Position,
        file: &BenchFile,
        marks: Vec<Option<Mark>>,
    ) -> Result<(), RollError> {
        self.movie.capture(at, file, marks)
    }

    /// Forget a keyframe, such as one whose hashes did not match after a load.
    pub fn discard_keyframe(&mut self, index: usize) {
        if index < self.movie.keyframes.len() {
            self.movie.keyframes.remove(index);
        }
    }

    /// How to reach the boundary before a row: from the nearest keyframe at or
    /// before it, from the start, or from where the machines stand. `live` is
    /// that place, if they follow this movie. `None` outside the movie.
    #[must_use]
    pub fn seek_plan(&self, turn: u64, live: Option<Position>) -> Option<SeekPlan> {
        let to = self.row_position(turn)?;
        let keyframes = &self.movie.keyframes;
        let usable = keyframes.partition_point(|keyframe| keyframe.at <= to);
        let (mut load, mut from) = match usable.checked_sub(1) {
            Some(index) => (SeekFrom::Keyframe(index), keyframes[index].at),
            None => (
                SeekFrom::Start,
                Position {
                    turns: self.movie.start.turns(),
                    records: 0,
                },
            ),
        };
        if let Some(live) = live.filter(|&live| from <= live && live <= to) {
            (load, from) = (SeekFrom::Here, live);
        }
        Some(SeekPlan { load, from, to })
    }

    /// Drop keyframes until those that stay take at most `max_bytes`. The one
    /// whose neighbours are closest together goes first, so the longest
    /// replay of a seek grows as little as possible.
    pub fn thin(&mut self, max_bytes: usize) {
        self.movie.thin(max_bytes);
    }

    /// The first row that changed since the last call. The machines of a host
    /// that stood behind its boundary no longer follow the movie.
    pub fn take_stale(&mut self) -> Option<u64> {
        self.stale.take()
    }

    /// Set a cell of a row and leave the bookkeeping of [`Self::changed`] to
    /// the caller. Returns whether the log changed. A row with one sample of
    /// the pad is rewritten in place, which moves no other record.
    fn write(&mut self, turn: u64, column: PadColumn, buttons: u16) -> bool {
        let span = self.span(turn);
        let records = self.movie.log.records();
        let own: Vec<(usize, Sample)> = (span.start..)
            .zip(&records[span.clone()])
            .filter_map(|(index, record)| Some((index, pad(record)?)))
            .filter(|(_, sample)| sample.column == column)
            .collect();
        let shown = own.last().map_or_else(
            || held(&records[..span.start], column),
            |(_, sample)| sample.buttons,
        );
        if shown == buttons && own.iter().all(|(_, sample)| !sample.timed) {
            return false;
        }
        if turn + 1 < self.movie.end {
            // Its record goes in front of that row, behind this one.
            self.pin(turn + 1, column);
        }
        let records = self.movie.log.records_mut();
        let sample = sample_record(turn, column, buttons);
        if let [(index, _)] = own.as_slice() {
            records[*index] = sample;
        } else {
            // From the back, so that the indices in front stay right.
            for (index, _) in own.iter().rev() {
                records.remove(*index);
            }
            let slot = own.first().map_or(span.end, |(index, _)| *index);
            records.insert(slot, sample);
        }
        self.add_column(column);
        true
    }

    /// The records of one turn.
    fn span(&self, turn: u64) -> Range<usize> {
        let records = self.movie.log.records();
        records.partition_point(|record| record.turn() < turn)
            ..records.partition_point(|record| record.turn() <= turn)
    }

    fn boundary(&self, turn: u64) -> Position {
        Position {
            turns: turn,
            records: self.span(turn).start as u64,
        }
    }

    /// Give the row a sample at its boundary with the value the pad holds
    /// there, unless it has one. A change in front of the row then ends at it.
    /// The record goes in front of the row's other records.
    fn pin(&mut self, turn: u64, column: PadColumn) {
        let span = self.span(turn);
        let records = self.movie.log.records();
        let pinned = records[span.clone()]
            .iter()
            .filter_map(pad)
            .any(|sample| sample.column == column && !sample.timed);
        if pinned {
            return;
        }
        let buttons = held(&records[..span.start], column);
        self.movie
            .log
            .records_mut()
            .insert(span.start, sample_record(turn, column, buttons));
    }

    /// The records of `turn` or of a later turn changed.
    fn changed(&mut self, turn: u64) {
        let at = self.boundary(turn);
        let movie = &mut self.movie;
        movie.anchors.retain(|anchor| anchor.at <= at);
        movie.keyframes.retain(|keyframe| keyframe.at <= at);
        let seats = movie.manifest.identity().map_or(0, |id| id.seats.len());
        let counters = movie.counters.get_or_insert_default();
        // The lag was counted over what is gone now.
        counters.lag = vec![None; seats];
        counters.rerecords = counters.rerecords.saturating_add(1);
        self.stale = Some(self.stale.map_or(turn, |stale| stale.min(turn)));
        self.find_columns();
    }

    /// Every pad with a sample, and every column that was there before.
    fn find_columns(&mut self) {
        let mut columns = core::mem::take(&mut self.columns);
        columns.extend(
            self.movie
                .log
                .records()
                .iter()
                .filter_map(pad)
                .map(|sample| sample.column),
        );
        columns.sort_unstable();
        columns.dedup();
        self.columns = columns;
    }

    /// Give every marker its new turn, or drop it.
    fn move_markers(&mut self, to: impl Fn(u64) -> Option<u64>) {
        let pairs = core::mem::take(&mut self.movie.metadata);
        self.movie.metadata = pairs
            .into_iter()
            .filter_map(|(key, value)| match marker(&key, &value) {
                Some(marker) => {
                    to(marker.turn).map(|turn| (key, format!("{turn} {}", marker.label)))
                }
                None => Some((key, value)),
            })
            .collect();
    }
}

impl BenchMovie {
    pub(crate) fn capture(
        &mut self,
        at: Position,
        file: &BenchFile,
        marks: Vec<Option<Mark>>,
    ) -> Result<(), RollError> {
        let identity = self
            .manifest
            .identity()
            .ok_or(RollError::Movie(MovieDefect::Unbound))?;
        if file.identity != *identity || file.turns != at.turns || !self.holds(at) {
            return Err(RollError::Movie(MovieDefect::Position));
        }
        if identity.seats.len() != marks.len() {
            return Err(RollError::Movie(MovieDefect::PerSeat));
        }
        let keyframe = Keyframe {
            at,
            file: file.encode(),
        };
        let index = self.keyframes.partition_point(|keyframe| keyframe.at < at);
        if self.keyframes.get(index).is_some_and(|old| old.at == at) {
            self.keyframes[index] = keyframe;
        } else {
            self.keyframes.insert(index, keyframe);
        }
        // A player compares the hashes after it loads the keyframe.
        let index = self.anchors.partition_point(|anchor| anchor.at < at);
        if self.anchors.get(index).is_none_or(|old| old.at != at) {
            self.anchors.insert(
                index,
                Anchor {
                    at,
                    saved: None,
                    seats: marks,
                },
            );
        }
        Ok(())
    }

    pub(crate) fn thin(&mut self, max_bytes: usize) {
        let (first, end) = (self.start.turns(), self.end);
        let keyframes = &mut self.keyframes;
        let mut total: usize = keyframes.iter().map(|keyframe| keyframe.file.len()).sum();
        while total > max_bytes {
            let Some(index) = least_missed(keyframes, first, end) else {
                break;
            };
            total -= keyframes.remove(index).file.len();
        }
    }
}

/// One pad sample of the log.
#[derive(Clone, Copy)]
struct Sample {
    column: PadColumn,
    buttons: u16,
    /// It carries a time inside the field.
    timed: bool,
}

fn pad(record: &Record) -> Option<Sample> {
    let Record::Input { seat, event, .. } = record else {
        return None;
    };
    let HostEventKind::Pad { port, buttons } = &event.kind else {
        return None;
    };
    Some(Sample {
        column: PadColumn {
            seat: *seat,
            port: *port,
        },
        buttons: *buttons,
        timed: event.at.is_some(),
    })
}

fn sample_record(turn: u64, column: PadColumn, buttons: u16) -> Record {
    Record::Input {
        turn,
        seat: column.seat,
        event: HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: column.port,
                buttons,
            },
        },
    }
}

/// What the pad holds behind these records. A pad without a sample is
/// released.
fn held(records: &[Record], column: PadColumn) -> u16 {
    records
        .iter()
        .rev()
        .filter_map(pad)
        .find(|sample| sample.column == column)
        .map_or(0, |sample| sample.buttons)
}

fn turn_mut(record: &mut Record) -> &mut u64 {
    match record {
        Record::Input { turn, .. } | Record::Bench { turn, .. } | Record::Taint { turn, .. } => {
            turn
        }
    }
}

fn marker(key: &str, value: &str) -> Option<Marker> {
    if key != MARKER {
        return None;
    }
    let (turn, label) = value.split_once(' ').unwrap_or((value, ""));
    Some(Marker {
        turn: turn.parse().ok()?,
        label: label.to_string(),
    })
}

/// The keyframe between the two neighbours that are closest together, the
/// start and the end of the movie counting as neighbours.
fn least_missed(keyframes: &[Keyframe], first: u64, end: u64) -> Option<usize> {
    let turns = |index: Option<usize>, otherwise: u64| {
        index
            .and_then(|index| keyframes.get(index))
            .map_or(otherwise, |keyframe| keyframe.at.turns)
    };
    (0..keyframes.len()).min_by_key(|&index| {
        turns(Some(index + 1), end).saturating_sub(turns(index.checked_sub(1), first))
    })
}

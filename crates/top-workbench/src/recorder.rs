// SPDX-License-Identifier: MPL-2.0
//! Making a movie (ADR-0042 §2.6, §2.7, §2.10).
//!
//! A [`crate::Bench`] never logs a taint and the recorder does, so positions
//! are counted by the recorder and not by the log of the bench.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_host_api::HostEvent;
use top_time::Time;

use crate::{
    Anchor, BenchEvent, BenchFile, BenchMovie, Counters, Keyframe, Manifest, Mark, MovieDefect,
    MovieStart, Position, Record, SeatIndex, TaintReason,
};

/// Turns between two anchors: ten seconds at 60 fields per second.
pub const ANCHOR_INTERVAL: NonZeroU64 = NonZeroU64::new(600).unwrap();

/// Appends what the door of the machines accepted. It drives nothing: the
/// host reports each record at the boundary where it was admitted and each
/// completed turn.
///
/// At every boundary the host asks [`Self::anchor_due`] before it admits
/// anything.
pub struct Recorder {
    /// Always a whole movie that ends at the present position.
    movie: BenchMovie,
    interval: NonZeroU64,
    /// Nothing was recorded since the last way back, which was counted.
    went_back: bool,
}

impl Recorder {
    /// Begin at `start`. A converter records an unbound movie the same way.
    ///
    /// # Errors
    /// Refuses a manifest that no movie can have and a start that does not
    /// belong to it.
    pub fn new(
        manifest: Manifest,
        start: MovieStart,
        interval: NonZeroU64,
    ) -> Result<Self, MovieDefect> {
        let mut movie = BenchMovie::new(manifest, start);
        movie.counters = Some(Counters {
            rerecords: 0,
            lag: no_lag(&movie),
        });
        movie.check()?;
        Ok(Self {
            movie,
            interval,
            went_back: false,
        })
    }

    /// Go on from a position of an existing movie, which counts as one
    /// rerecord. What came after it is dropped.
    ///
    /// A version 1 movie needs a manifest first: the caller puts that of the
    /// live seats into [`BenchMovie::manifest`].
    ///
    /// # Errors
    /// Refuses a movie that cannot be written and a position it does not have.
    pub fn resume(
        movie: BenchMovie,
        at: Position,
        interval: NonZeroU64,
    ) -> Result<Self, MovieDefect> {
        movie.check()?;
        if !movie.holds(at) {
            return Err(MovieDefect::Position);
        }
        let mut recorder = Self {
            movie,
            interval,
            went_back: false,
        };
        recorder.cut(at);
        Ok(recorder)
    }

    #[must_use]
    pub fn position(&self) -> Position {
        self.movie.end_position()
    }

    /// Cache this boundary before the next record, under the roll's budget.
    ///
    /// # Errors
    /// As [`crate::InputRoll::capture`].
    pub fn capture(
        &mut self,
        file: &crate::BenchFile,
        marks: Vec<Option<Mark>>,
        budget: usize,
    ) -> Result<(), crate::RollError> {
        self.movie.capture(self.position(), file, marks)?;
        self.movie.thin(budget);
        Ok(())
    }

    /// The movie as far as it is recorded.
    #[must_use]
    pub const fn movie(&self) -> &BenchMovie {
        &self.movie
    }

    /// A seat accepted a host event while it stood at `cut`. An event stamped
    /// at that very cut is written without a time, which means the same.
    pub fn input(&mut self, seat: SeatIndex, cut: Time, mut event: HostEvent) {
        if event.at == Some(cut) {
            event.at = None;
        }
        self.push(Record::Input {
            turn: self.movie.end,
            seat,
            event,
        });
    }

    /// The bench accepted a change of itself.
    pub fn bench(&mut self, event: BenchEvent) {
        self.push(Record::Bench {
            turn: self.movie.end,
            event,
        });
    }

    /// The seat's state changed by a route the log does not hold.
    pub fn taint(&mut self, seat: SeatIndex, reason: TaintReason) {
        self.push(Record::Taint {
            turn: self.movie.end,
            seat,
            reason,
        });
    }

    /// A turn is complete.
    pub const fn end_turn(&mut self) {
        self.went_back = false;
        self.movie.end += 1;
    }

    /// Whether the periodic anchor belongs here: at the start and at every
    /// interval from it, before any record of the turn.
    #[must_use]
    pub fn anchor_due(&self) -> bool {
        let at = self.position();
        let turns = at.turns - self.movie.start.turns();
        !matches!(self.movie.manifest, Manifest::Unbound)
            && turns % self.interval == 0
            && self
                .movie
                .log
                .records()
                .last()
                .is_none_or(|record| record.turn() < at.turns)
            && !self.anchored()
    }

    /// Write an anchor here. `seats` has one entry per seat of the bench and
    /// `saved` is the XXH64 of the state file that was just saved, if one was.
    ///
    /// # Errors
    /// Refuses another number of seats, and any anchor of an unbound movie.
    pub fn anchor(
        &mut self,
        seats: Vec<Option<Mark>>,
        saved: Option<u64>,
    ) -> Result<(), MovieDefect> {
        let identity = self.movie.manifest.identity().ok_or(MovieDefect::Unbound)?;
        if identity.seats.len() != seats.len() {
            return Err(MovieDefect::PerSeat);
        }
        self.movie.anchors.push(Anchor {
            at: self.position(),
            saved,
            seats,
        });
        Ok(())
    }

    /// Keep a bench file that was saved here, for seeking.
    ///
    /// # Errors
    /// Refuses a file of another bench or of another turn.
    pub fn keyframe(&mut self, file: &BenchFile) -> Result<(), MovieDefect> {
        let at = self.position();
        if self.movie.manifest.identity() != Some(&file.identity) || file.turns != at.turns {
            return Err(MovieDefect::Position);
        }
        self.movie.keyframes.push(Keyframe {
            at,
            file: file.encode(),
        });
        Ok(())
    }

    /// The anchor of a state file that was saved on this timeline, found by
    /// the XXH64 of its bytes. A host asks before it loads anything.
    #[must_use]
    pub fn saved(&self, file: u64) -> Option<&Anchor> {
        self.movie
            .anchors
            .iter()
            .rev()
            .find(|anchor| anchor.saved == Some(file))
    }

    /// The machines went back to an earlier position. What was recorded after
    /// it is dropped. Several steps back with nothing recorded between them,
    /// as in a held rewind, are one rerecord.
    ///
    /// # Errors
    /// Refuses a position that is not on this timeline.
    pub fn go_back(&mut self, at: Position) -> Result<(), MovieDefect> {
        if !self.movie.holds(at) {
            return Err(MovieDefect::Position);
        }
        if at != self.position() {
            self.cut(at);
        }
        Ok(())
    }

    /// Stop, with an anchor of the present state, or without one if a seat
    /// cannot be hashed here.
    ///
    /// # Errors
    /// As [`Self::anchor`].
    pub fn finish(mut self, seats: Option<Vec<Option<Mark>>>) -> Result<BenchMovie, MovieDefect> {
        if let Some(seats) = seats.filter(|_| !self.anchored()) {
            self.anchor(seats, None)?;
        }
        Ok(self.movie)
    }

    fn anchored(&self) -> bool {
        let last = self.movie.anchors.last();
        last.is_some_and(|anchor| anchor.at == self.position())
    }

    fn push(&mut self, record: Record) {
        self.went_back = false;
        self.movie.log.push(record);
    }

    /// The caller has checked that the movie holds `at`.
    fn cut(&mut self, at: Position) {
        let movie = &mut self.movie;
        movie.end = at.turns;
        movie
            .log
            .truncate(usize::try_from(at.records).unwrap_or(usize::MAX));
        movie.anchors.retain(|anchor| anchor.at <= at);
        movie.keyframes.retain(|keyframe| keyframe.at <= at);
        // The lag was counted over what is gone now.
        let lag = no_lag(movie);
        let counters = movie.counters.get_or_insert_default();
        counters.lag = lag;
        if !self.went_back {
            counters.rerecords = counters.rerecords.saturating_add(1);
        }
        self.went_back = true;
    }
}

/// No seat can tell yet.
fn no_lag(movie: &BenchMovie) -> Vec<Option<u64>> {
    let seats = movie.manifest.identity().map_or(0, |id| id.seats.len());
    vec![None; seats]
}

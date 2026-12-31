// SPDX-License-Identifier: MPL-2.0
//! Playing a movie and checking it against its anchors (ADR-0042 §2.10,
//! §2.11).

use alloc::{boxed::Box, vec::Vec};

use crate::{BenchMovie, Manifest, Mark, MovieDefect, Position, Record, SeatIndex};

/// What the host does next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cue<'a> {
    /// Hash the seats where they stand and give the result to
    /// [`Player::check`].
    Check,
    /// Admit this record. A taint record has nothing to admit.
    Feed(&'a Record),
    /// Run one turn.
    Turn,
    /// The movie is over.
    End,
}

/// The first anchor that the replay did not reproduce.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Divergence {
    pub at: Position,
    pub seat: SeatIndex,
    /// `None` if the movie has no such seat there.
    pub expected: Option<Mark>,
    /// `None` if the bench has no such seat there.
    pub actual: Option<Mark>,
    /// The last anchor that matched.
    pub last_match: Option<Position>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Every anchor matched, the one at the end included, and the log holds
    /// everything that happened.
    Reproduced,
    /// The first difference was at the anchor of this turn.
    Diverged { turn: u64 },
    /// Nothing contradicts the movie and not enough confirms it.
    Unchecked,
}

/// A cursor over a movie. It drives nothing: the host asks for the next
/// [`Cue`] and carries it out before it asks again.
///
/// The host compares the live seats with the manifest and puts the machines
/// at the start before the first cue.
pub struct Player {
    movie: BenchMovie,
    /// Where the machines stand once the last cue is carried out.
    at: Position,
    /// The next anchor to reach.
    next_anchor: usize,
    /// The anchor the host was asked to check.
    asked: Option<usize>,
    /// How many anchors matched, counted from the first without a gap.
    matched: usize,
    last_match: Option<Position>,
    /// Where a seek jumped ahead of what was played.
    gap: Option<Position>,
    /// The seats with a taint record, by the index of the record.
    taints: Vec<(u64, SeatIndex)>,
    comparing: bool,
    diverged: Option<u64>,
    ended: bool,
}

impl Player {
    /// A cursor at the start. A version 1 movie plays, and stays unchecked.
    ///
    /// # Errors
    /// Refuses an unbound movie and one whose parts do not fit together.
    pub fn new(movie: BenchMovie) -> Result<Self, MovieDefect> {
        movie.consistent()?;
        if matches!(movie.manifest, Manifest::Unbound) {
            return Err(MovieDefect::Unbound);
        }
        let taints = (0..)
            .zip(movie.log.records())
            .filter_map(|(index, record)| match record {
                Record::Taint { seat, .. } => Some((index, *seat)),
                Record::Input { .. } | Record::Bench { .. } => None,
            })
            .collect();
        Ok(Self {
            at: Position {
                turns: movie.start.turns(),
                records: 0,
            },
            movie,
            next_anchor: 0,
            asked: None,
            matched: 0,
            last_match: None,
            gap: None,
            taints,
            comparing: true,
            diverged: None,
            ended: false,
        })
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
        // A replay cannot supply its own evidence for the end of the movie.
        if self.at.turns >= self.movie.end || !self.comparing {
            return Ok(());
        }
        self.movie.capture(self.position(), file, marks)?;
        self.movie.thin(budget);
        Ok(())
    }

    #[must_use]
    pub const fn movie(&self) -> &BenchMovie {
        &self.movie
    }

    /// For [`crate::Recorder::resume`] at [`Self::position`].
    #[must_use]
    pub fn into_movie(self) -> BenchMovie {
        self.movie
    }

    #[must_use]
    pub const fn position(&self) -> Position {
        self.at
    }

    /// The last anchor that matched.
    #[must_use]
    pub const fn last_match(&self) -> Option<Position> {
        self.last_match
    }

    /// Play on without comparing, as on another execution profile. The outcome
    /// can no longer be [`Outcome::Reproduced`].
    pub const fn stop_comparing(&mut self) {
        self.comparing = false;
    }

    /// The next thing to do.
    pub fn next_cue(&mut self) -> Cue<'_> {
        self.asked = None;
        while let Some(anchor) = self.movie.anchors.get(self.next_anchor) {
            if anchor.at != self.at {
                break;
            }
            self.next_anchor += 1;
            if self.comparing {
                self.asked = Some(self.next_anchor - 1);
                return Cue::Check;
            }
        }
        let next = usize::try_from(self.at.records)
            .ok()
            .and_then(|index| self.movie.log.records().get(index));
        if let Some(record) = next.filter(|record| record.turn() == self.at.turns) {
            self.at.records += 1;
            return Cue::Feed(record);
        }
        if self.at.turns < self.movie.end {
            self.at.turns += 1;
            return Cue::Turn;
        }
        self.ended = true;
        Cue::End
    }

    /// Compare the seats with the anchor of the last [`Cue::Check`]. `live`
    /// has one entry per seat of the bench, `None` for a removed one. A seat
    /// with a taint record behind it is not compared.
    ///
    /// After a difference the host stops at this cut. If it goes on, it does so
    /// unchecked.
    ///
    /// # Errors
    /// Reports the first seat that differs.
    pub fn check(&mut self, live: &[Option<Mark>]) -> Result<(), Box<Divergence>> {
        let Some(index) = self.asked.take() else {
            return Ok(());
        };
        let anchor = &self.movie.anchors[index];
        for (seat, &expected) in (0..=u8::MAX).map(SeatIndex).zip(&anchor.seats) {
            let tainted = |&(record, tainted): &(u64, SeatIndex)| {
                tainted == seat && record < anchor.at.records
            };
            if self.taints.iter().any(tainted) {
                continue;
            }
            let actual = live.get(usize::from(seat.0)).copied().flatten();
            let same = match (&expected, &actual) {
                (Some(expected), Some(actual)) => expected.matches(actual),
                (None, None) => true,
                _ => false,
            };
            if !same {
                self.comparing = false;
                self.diverged = Some(anchor.at.turns);
                return Err(Box::new(Divergence {
                    at: anchor.at,
                    seat,
                    expected,
                    actual,
                    last_match: self.last_match,
                }));
            }
        }
        self.last_match = Some(anchor.at);
        if self.gap.is_none() && self.matched == index {
            self.matched += 1;
        }
        Ok(())
    }

    /// The host moved the machines to `at`, back to a capture or ahead to a
    /// keyframe. The anchors at `at` are checked again.
    ///
    /// A replay that jumped ahead is not a whole one, until it goes back
    /// behind the jump.
    ///
    /// # Errors
    /// Refuses a position that the movie does not have.
    pub fn seek(&mut self, at: Position) -> Result<(), MovieDefect> {
        if !self.movie.holds(at) {
            return Err(MovieDefect::Position);
        }
        self.gap = match self.gap {
            None => (at > self.at).then_some(self.at),
            Some(gap) => (at > gap).then_some(gap),
        };
        self.at = at;
        self.next_anchor = self.movie.anchors.partition_point(|anchor| anchor.at < at);
        self.asked = None;
        self.matched = self.matched.min(self.next_anchor);
        self.last_match = self.last_match.filter(|&last| last < at);
        self.ended = false;
        Ok(())
    }

    /// The result of the playback: known at its end, or from the first
    /// difference on.
    #[must_use]
    pub fn outcome(&self) -> Option<Outcome> {
        if let Some(turn) = self.diverged {
            return Some(Outcome::Diverged { turn });
        }
        if !self.ended {
            return None;
        }
        let anchors = &self.movie.anchors;
        let whole = self.comparing
            && self.gap.is_none()
            && self.matched == anchors.len()
            && self.taints.is_empty()
            && anchors
                .last()
                .is_some_and(|anchor| anchor.at == self.movie.end_position());
        Some(if whole {
            Outcome::Reproduced
        } else {
            Outcome::Unchecked
        })
    }
}

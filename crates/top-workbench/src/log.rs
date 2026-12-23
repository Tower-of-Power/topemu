// SPDX-License-Identifier: MPL-2.0
//! The bench log and its replay (ADR-0040 §2.10, I5).

use alloc::vec::Vec;

use top_host_api::{HostEvent, ResetKind};

use crate::{
    Bench, BenchError, BenchHost, Refusal, Route, Seat, SeatImage, SeatIndex, StepError, TurnReport,
};

/// A change of the bench itself, applied at a bench cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BenchEvent {
    /// Replace one player's route. Ports that lose their source are released.
    Route {
        player: u8,
        route: Route,
    },
    Reset {
        seat: SeatIndex,
        kind: ResetKind,
    },
    /// Take the seat off the bench. Its index is not reused.
    Remove {
        seat: SeatIndex,
    },
    /// Let a component wait while the others run. The list names every seat
    /// of the component in order; an unlinked seat is a component of one.
    Hold {
        seats: Vec<SeatIndex>,
    },
    /// End a hold. The component goes on at the first own edge at or after
    /// the instant the others have reached. Nobody else moves.
    Release {
        seats: Vec<SeatIndex>,
    },
    /// Load an ordinary single-machine state into an unlinked seat. The seat
    /// keeps its place on the bench.
    Import {
        seat: SeatIndex,
        image: SeatImage,
    },
    /// A value that something outside the bench drives on its end of a cable
    /// (§2.7, C9), at the instant of the cut. A replay feeds the record and
    /// never the outside.
    Outside {
        cable: u8,
        end: u8,
        value: u64,
    },
}

/// Why the log does not hold a change of a seat. It is for a label only, so a
/// value without a name here is kept and shown as a number.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaintReason(pub u8);

impl TaintReason {
    /// A write by the debugger.
    pub const DEBUGGER: Self = Self(1);
    /// A write by a tool or a script.
    pub const TOOL: Self = Self(2);
    pub const OTHER: Self = Self(3);
}

/// Where a log stands: `turns` turns are complete and its first `records`
/// records are applied (ADR-0042 §2.1).
///
/// Records are admitted at a boundary before its turn runs, so a turn alone
/// does not say it. Positions of one log are ordered in time.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Position {
    pub turns: u64,
    pub records: u64,
}

/// One accepted record. `turn` is the number of turns completed before it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Record {
    Input {
        turn: u64,
        seat: SeatIndex,
        event: HostEvent,
    },
    Bench {
        turn: u64,
        event: BenchEvent,
    },
    /// The seat's state changed here by a route the log does not hold
    /// (ADR-0042 §2.6, L6). Only a [`crate::Recorder`] writes it.
    Taint {
        turn: u64,
        seat: SeatIndex,
        reason: TaintReason,
    },
}

impl Record {
    #[must_use]
    pub const fn turn(&self) -> u64 {
        match self {
            Self::Input { turn, .. } | Self::Bench { turn, .. } | Self::Taint { turn, .. } => *turn,
        }
    }
}

/// Records in acceptance order. The turn numbers never decrease.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BenchLog {
    records: Vec<Record>,
}

impl BenchLog {
    #[must_use]
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// Whether the log can stand at `at`: every record before it was admitted
    /// by then and none after it was admitted earlier.
    #[must_use]
    pub fn holds(&self, at: Position) -> bool {
        let Some((before, after)) = usize::try_from(at.records)
            .ok()
            .and_then(|records| self.records.split_at_checked(records))
        else {
            return false;
        };
        before.last().is_none_or(|record| record.turn() <= at.turns)
            && after.first().is_none_or(|record| record.turn() >= at.turns)
    }

    /// The caller has checked that turn numbers never decrease.
    pub(crate) const fn from_ordered(records: Vec<Record>) -> Self {
        Self { records }
    }

    pub(crate) fn push(&mut self, record: Record) {
        self.records.push(record);
    }

    /// For an editor of this crate. It keeps the turn numbers in order.
    pub(crate) fn records_mut(&mut self) -> &mut Vec<Record> {
        &mut self.records
    }

    /// Keep the first `count` records and drop the rest.
    pub fn truncate(&mut self, count: usize) {
        self.records.truncate(count);
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReplayError {
    /// The next record belongs to a turn the bench has already completed, or
    /// the log ends later than the bench does.
    WrongTurn {
        bench: u64,
        record: u64,
    },
    /// The bench refused a record it had accepted when it was made.
    Bench(BenchError),
    Seat(Refusal),
    Step(StepError),
}

/// Feeds a log to a bench that stands at the cut where the log begins. The
/// host is never sampled.
pub struct Replay<'a> {
    records: &'a [Record],
}

impl<'a> Replay<'a> {
    #[must_use]
    pub fn new(log: &'a BenchLog) -> Self {
        Self {
            records: log.records(),
        }
    }

    /// The records not yet fed.
    #[must_use]
    pub const fn remaining(&self) -> &'a [Record] {
        self.records
    }

    /// Apply the records of the current turn, then take that turn.
    ///
    /// # Errors
    /// Refuses a log that does not fit the bench, and reports what stopped
    /// the turn from starting.
    pub fn step<S: Seat>(
        &mut self,
        bench: &mut Bench<S>,
        host: &mut dyn BenchHost,
    ) -> Result<TurnReport, ReplayError> {
        self.feed(bench)?;
        bench.take_turn(host).map_err(ReplayError::Step)
    }

    /// Apply the records made after the last completed turn. The bench then
    /// stands where the recording ended.
    ///
    /// # Errors
    /// Refuses a log that continues beyond the bench's turn.
    pub fn finish<S: Seat>(mut self, bench: &mut Bench<S>) -> Result<(), ReplayError> {
        self.feed(bench)?;
        match self.records.first() {
            None => Ok(()),
            Some(record) => Err(ReplayError::WrongTurn {
                bench: bench.turns(),
                record: record.turn(),
            }),
        }
    }

    fn feed<S: Seat>(&mut self, bench: &mut Bench<S>) -> Result<(), ReplayError> {
        while let Some((record, rest)) = self.records.split_first() {
            if record.turn() > bench.turns() {
                break;
            }
            if record.turn() < bench.turns() {
                return Err(ReplayError::WrongTurn {
                    bench: bench.turns(),
                    record: record.turn(),
                });
            }
            match record {
                Record::Input { seat, event, .. } => bench
                    .admit(*seat, event.clone())
                    .map_err(ReplayError::Bench)?
                    .map_err(ReplayError::Seat)?,
                Record::Bench { event, .. } => {
                    // Ports the seat refuses to release were refused when the
                    // record was made, too.
                    bench.apply(event.clone()).map_err(ReplayError::Bench)?;
                }
                // Nothing to apply: the change itself is what the log lacks.
                // The bench does not log it either.
                Record::Taint { .. } => {}
            }
            self.records = rest;
        }
        Ok(())
    }
}

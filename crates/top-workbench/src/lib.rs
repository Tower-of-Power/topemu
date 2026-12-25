// SPDX-License-Identifier: MPL-2.0
//! The law of a bench of several running machines (ADR-0040).
//!
//! A bench owns N *seats*. A seat is one machine with its own media, options,
//! picture and sound. The bench decides whose turn it is and nothing else. It
//! never learns what a seat emulates, starts no thread and reads no clock.
//!
//! ## Laws
//!
//! 1. **Time is exact** (ADR-0040 §2.3). An edge of a seat stands for a
//!    rational number of seconds since bench power-on. Two instants compare by
//!    cross-multiplication in 192 bits, with no rounding and no shared tick
//!    ([`Instant`]).
//! 2. **Foreign edges round up** (T2). What is due at an instant reaches a
//!    seat at the first edge of that seat at or after it
//!    ([`SeatClock::first_edge_at_or_after`]).
//! 3. **The least advanced seat goes next** (§2.5, S1), and a tie goes to the
//!    lowest index. A turn is one field (S2). The order is a function of the
//!    rates, the phases and the field lengths, never of the host (S4).
//! 4. **One sample per instant** (S3). Seats that begin a turn at the same
//!    instant see the same host controls.
//! 5. **A stop freezes the bench** (§2.9). The interrupted turn is finished
//!    before the rule picks again. A turn that fails is over and counts.
//! 6. **Everything from outside is logged** (§2.10, I5) with the number of
//!    turns completed before it, in the order the seats accepted it. Replaying
//!    the log from the same bench cut gives the same states.
//! 7. **A save is the whole bench** (I1, I2, I4) at one bench cut. It loads
//!    only on an equal identity, all seats or none. The identity is what a
//!    file cannot restore: law, seats, rates, phases and cables. Routes,
//!    anchors and holds are state.
//!
//! The canonical coordinate of the timeline is the turn counter. A *bench cut*
//! is the state between two turns. Seats with different field rates are at
//! different instants there, each at its own field boundary.
//!
//! ## Phase and anchor
//!
//! A seat's phase is the number of its own ticks that separate bench power-on
//! from its first edge, so a positive phase makes the seat start later (T3).
//!
//! Where a seat stands is a pair: an edge of its own and the number of its own
//! ticks from bench power-on to it. The pair starts as `(first cut, phase)`.
//!
//! ## Cables
//!
//! Seats joined by [`Cable`]s take one turn together. Two schedules run that
//! turn, with equal results: lockstep is the reference and the definition, the
//! speculative one saves calls. See [`Cable`] for the rules.
//!
//! ## Lining two machines up
//!
//! Rule group H of ADR-0040 lets one side run while the other waits, without
//! leaving the timeline.
//!
//! - A held *component* takes no turns and accepts no host events. A component
//!   is a seat with every seat it is cabled to, so one end of a cable is never
//!   held alone. At least one component always runs. Operations of the bench on
//!   a held machine stay possible: a reset, an import, and the release of the
//!   controls it loses to a change of route, which would stay pressed otherwise.
//! - *Now* is the least instant among the running components. On release the
//!   component goes on at the first edge of its own grid at or after now.
//!   Nobody else moves. A hold with no turn inside changes nothing, even for
//!   the seat that was due, so each held seat remembers the turn counter.
//! - The wait is a whole number of the seat's own ticks. It is exact, needs
//!   one counter per seat, and overflows only where a bench without holds
//!   would.
//! - A machine state loaded into one seat, or a reset, may move that seat's
//!   cut. The new cut is anchored where the seat already stood.
//!
//! All of it is logged, so a replay lines the machines up the same way.
//!
//! ## Movies
//!
//! A [`BenchMovie`] is the one recording format of every family (ADR-0042). A
//! single game is a bench of one seat. [`Recorder`] and [`Player`] need no
//! [`Bench`], so a driver that runs one machine by itself uses the same two.
//! An [`InputRoll`] edits a movie by rows: pad cells, inserted and deleted
//! turns, markers, and the keyframes a seek replays from.
//!
//! ## Not here
//!
//! Cables are fitted at power-on only (§2.7, C7), and a value that a cable
//! puts on an end outside the bench goes nowhere (C9). Threads, pacing, audio
//! and save slots belong to `top-runtime` (§2.11, §2.12).
#![no_std]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod bench;
mod cable;
mod evidence;
mod file;
mod identity;
mod instant;
mod log;
mod manifest;
mod movie;
mod player;
mod recorder;
mod roll;
mod router;
mod seat;
mod wire;

pub use bench::{
    Bench, BenchCut, BenchError, BenchHost, BenchStatus, HostSample, LoadError, PowerOnError,
    Refusal, RefusalReason, SaveError, StepError, TurnEnd, TurnReport,
};
pub use cable::{Cable, CableError, Fitting, Levels, Schedule};
pub use evidence::{Anchor, Counters, Keyframe, Mark, OutputDigests};
pub use file::{
    Arrival, BENCH_FILE_LAYOUT, BENCH_FILE_MAGIC, BENCH_FILE_VERSION, BenchFile, CableState,
    SeatState,
};
pub use identity::{
    BenchIdentity, CableEnd, CableIdentity, ConnectorName, IdentityMismatch, LAW_REVISION,
    PlacedSeat,
};
pub use instant::{ClockError, Instant, SeatClock};
pub use log::{BenchEvent, BenchLog, Position, Record, Replay, ReplayError, TaintReason};
pub use manifest::{
    Console, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw, SeatManifest,
};
pub use movie::{
    BENCH_MOVIE_LAYOUT, BENCH_MOVIE_MAGIC, BENCH_MOVIE_V2, BENCH_MOVIE_V2_LAYOUT,
    BENCH_MOVIE_VERSION, BenchMovie, MAX_MOVIE_FILE_BYTES, MAX_MOVIE_TURNS, MovieDefect,
    MovieStart, PlayError,
};
pub use player::{Cue, Divergence, Outcome, Player};
pub use recorder::{ANCHOR_INTERVAL, Recorder};
pub use roll::{
    Clip, Fill, InputRoll, Marker, PadCell, PadColumn, RollError, RollRow, SeekFrom, SeekPlan,
};
pub use router::{InputRouter, PadMap, Route, RouteError};
pub use seat::{
    LinkEnd, Seat, SeatFault, SeatIdentity, SeatImage, SeatIndex, SeatOutputs, SeatSink, TurnBound,
    TurnOutcome,
};
pub use wire::FileError;

#[cfg(test)]
mod tests;

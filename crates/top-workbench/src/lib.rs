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
//!
//! The canonical coordinate of the timeline is the turn counter. A *bench cut*
//! is the state between two turns. Seats with different field rates are at
//! different instants there, each at its own field boundary.
//!
//! ## Phase
//!
//! A seat's phase is the number of its own ticks that separate bench power-on
//! from its first edge, so a positive phase makes the seat start later (T3).
//!
//! ## Not here
//!
//! Cables and link ends (§2.7), the bench file and the movie (§2.10) arrive in
//! later steps of ADR-0040 §4. Threads, pacing, audio and saves belong to
//! `top-runtime` (§2.11, §2.12).
#![no_std]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod bench;
mod instant;
mod log;
mod router;
mod seat;

pub use bench::{
    Bench, BenchError, BenchHost, BenchStatus, HostSample, PowerOnError, Refusal, RefusalReason,
    StepError, TurnEnd, TurnReport,
};
pub use instant::{ClockError, Instant, SeatClock};
pub use log::{BenchEvent, BenchLog, Record, Replay, ReplayError};
pub use router::{InputRouter, PadMap, Route, RouteError};
pub use seat::{
    Seat, SeatFault, SeatIdentity, SeatImage, SeatIndex, SeatOutputs, SeatSink, TurnBound,
    TurnOutcome,
};

#[cfg(test)]
mod tests;

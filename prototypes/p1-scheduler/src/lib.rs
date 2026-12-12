// SPDX-License-Identifier: MPL-2.0
//! Throwaway prototype of the ADR-0002 scheduling contract.
//!
//! No CPU is emulated. Masters replay synthetic streams. Timings in
//! [`tables`] are placeholders so the ordering rule can be tested; they are
//! not hardware measurements. See `REPORT.md`.

#![forbid(unsafe_code)]

pub mod arbiter;
pub mod device;
pub mod ids;
pub mod program;
pub mod tables;
pub mod time;
pub mod world;

pub use ids::{BusId, Composition, Domain, MasterId, ResourceId, N_BUS, N_MASTER};
pub use program::{Action, Kind, Program};
pub use time::{AstraClock, Clock, FableClock, TimePoint, Timebase, TimebaseKind};
pub use world::{
    first_mismatch, hash_events, Config, Error, Event, Mismatch, Mode, Perturb, RunStats, Snap,
    Step, TieBreak, World,
};

#[cfg(test)]
mod tests;

// SPDX-License-Identifier: MPL-2.0
//! The cable contract (ADR-0040 §2.7).
//!
//! A cable joins connectors of several seats. It is a unit of its own, supplied
//! by a family crate, with a state that a bench file can hold. The bench moves
//! values between the connectors and the cable and never interprets them.
//!
//! ## The cable's clock
//!
//! Seats joined by cables form a *component*. They have equal rates and stand
//! at the same instant at every bench cut (T4, T5), so one integer clock serves
//! them all: the ticks they have run since power-on. A hold does not advance
//! it, so a cable never learns that its seats waited. All times in this module
//! are on that clock.
//!
//! ## Rules
//!
//! - A value a seat drives at tick `t` reaches the cable with everything else
//!   that is driven at `t`, in one call. What the cable then puts on an end
//!   arrives there at `t + L` (C4).
//! - No seat runs beyond the least advanced seat of its component plus `L`
//!   until everything before that is settled (C5). A cable may return a value
//!   to the end that drove it.
//! - A cable that acts by itself, such as a hub with its own clock, announces
//!   the tick with [`Cable::deadline`].

use alloc::{boxed::Box, vec::Vec};
use core::num::NonZeroU64;

use top_host_api::StateError;

use crate::{CableEnd, SeatClock};

/// Values by the index of the end that drives or receives them, at most one
/// per end and in order of the ends.
pub type Levels = Vec<(u8, u64)>;

/// One cable, hub or medium between consoles.
///
/// Its behaviour is a function of the calls it receives. Kind, revision,
/// latency and slice are constant and belong to the bench identity: a change
/// of behaviour or of the slice raises the revision.
pub trait Cable: Send {
    fn kind(&self) -> [u8; 8];
    fn revision(&self) -> u32;
    /// `L`: the delay from a drive to its arrival.
    fn latency(&self) -> NonZeroU64;
    /// The grid from power-on on which a turn of the component ends (§2.5,
    /// S5). No longer than one nominal field of the seats, because it is also
    /// how often their controls are sampled. With several cables the nearest
    /// bound counts.
    fn slice(&self) -> NonZeroU64;
    /// Whether the cable works between seats with these clocks, in order of
    /// its ends that are plugged into seats. The bench has already checked
    /// that the clocks are aligned.
    fn accepts(&self, clocks: &[SeatClock]) -> bool;
    /// The next tick at which the cable acts by itself. Never at or before
    /// the tick it was last settled at.
    fn deadline(&self) -> Option<u64>;
    /// Everything that happens in the cable at `at`: `driven` holds the ends
    /// that changed, and is empty if only the deadline is due. Append the
    /// ends whose input changes to `out`.
    fn settle(&mut self, at: u64, driven: &[(u8, u64)], out: &mut Levels);
    /// The complete state, in a canonical form.
    fn save(&self) -> Vec<u8>;
    /// After an error the state is unspecified and the bench restores a saved
    /// one.
    ///
    /// # Errors
    /// Returns an error for a record this cable cannot load.
    fn restore(&mut self, state: &[u8]) -> Result<(), StateError>;
}

/// A cable and where its ends are plugged at power-on.
pub struct Fitting {
    pub cable: Box<dyn Cable>,
    pub ends: Vec<CableEnd>,
}

/// Why a cable cannot be fitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CableError {
    /// More than 256 cables, or a cable with more than 256 ends.
    TooMany,
    /// No end is plugged into a seat.
    Loose,
    /// The seat is absent, or has no such connector.
    NoSuchConnector,
    /// Another end is already plugged in there.
    Taken,
    /// The seats differ in rate or phase. A declared limit of the law (T5).
    UnequalClocks,
    /// The cable does not work with these clocks.
    Refused,
}

/// How the bench runs a component. The results are the same, so the choice is
/// neither state nor identity and may change at any time.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Schedule {
    /// The reference (C5): the least advanced seat runs, at most `L` ticks
    /// beyond the others.
    #[default]
    Lockstep,
    /// Run each seat ahead from a checkpoint until one drives a connector,
    /// and take back whoever ran too far (C6). A turn that meets a stop, a
    /// fault or a seat that cannot encode there goes on in lockstep.
    Speculative,
}

// SPDX-License-Identifier: MPL-2.0
//! Sega Saturn machine: the assembly of ADR-0056.
//!
//! # Overview
//!
//! This crate wires the two SH7604 processors to the board and the chips and
//! steps them on one clock. So far it holds the clock: [`processor`] is the
//! only place where time of a processor and time of the board meet, and
//! [`state`] has the layout that saves their relation. The chips carry their
//! own specifications, and `top-saturn` has the board's.
//!
//! # Register / port map
//!
//! See `top_saturn::map`.
//!
//! # Behaviour and quirks
//!
//! See the header of [`processor`].
//!
//! # Known unknowns
//!
//! - U-4800: the exact system clocks.
//! - U-4851: what the processors see while the clock settles after a change.
//! - U-4852: how long the SMPC holds the NMI line low.
//!
//! # References
//!
//! 1. ADR-0056, `docs/adr/0056-saturn-family.md`: time (§2), identity (§3) and
//!    the order inside a step (§4).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate alloc;

pub mod processor;
pub mod state;

#[cfg(test)]
mod processor_tests;

// SPDX-License-Identifier: MPL-2.0
//! Arcade board assemblies (ADR-0075).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
pub use top_arcade::*;

pub mod debug;
pub mod drivers;
mod run;
mod state;
pub use drivers::{
    ArcadeMachine, MACHINE_TAG, REGISTRY, Sink, atarisy2, frogger, irem_m52, test_board,
};
pub use run::{Arcade, ArcadeExt, KeptMemory};
pub use state::{Parameters, Scalars};

#[cfg(test)]
mod debug_tests;
#[cfg(test)]
mod tests;

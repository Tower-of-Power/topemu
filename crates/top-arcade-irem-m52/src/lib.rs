// SPDX-License-Identifier: MPL-2.0
//! # Irem M52 and related arcade boards
//!
//! The games around the M52 (Moon Patrol, 10-Yard Fight, Traverse USA and
//! others) have different video boards and one sound board design. The sound
//! board comes first, in [`sound`]. The research note and the plan are in
//! `docs/research/irem-m52/`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate alloc;

pub mod sound;

#[cfg(test)]
mod tests;

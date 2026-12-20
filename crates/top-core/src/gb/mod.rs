// SPDX-License-Identifier: MPL-2.0
//! Game Boy / Game Boy Color family — board composition.
//!
//! Placeholder for M-GB (epic #742). The research cuts write the system
//! specifications into the submodules below. The family identity (domain id,
//! family enum) belongs to the family ADR and the plumbing cut, not here.

pub mod board;
pub mod boot;
pub mod cart;
pub mod joypad;
pub mod pair;
pub mod serial;
pub mod sgb;
pub mod timer;

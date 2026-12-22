// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD family hardware modules (ADR-0016).
//!
//! [`firmware`] owns the board profiles and normalized ROMs. [`irq`] holds the LC8953/LC98000 interrupt latches, masks, pending flags,
//! priority and vector selection for the 68000. CPU acknowledge timing, board
//! decode, drive and decoder orchestration, `System` and `Composition`
//! integration stay in `top-core::ngcd`, which re-exports these items so
//! existing paths keep working. This crate must not depend on `top-core`,
//! `top-session`, `top-runtime`, `top-content` or sibling family crates.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// `irq.rs` moved here unchanged from `top-core`, where its items were
// crate-private. Annotating them would stop the move being mechanical.
#![allow(clippy::must_use_candidate, clippy::missing_panics_doc)]

extern crate alloc;

pub mod firmware;
pub mod irq;

#[cfg(test)]
mod irq_tests;

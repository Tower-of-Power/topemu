// SPDX-License-Identifier: MPL-2.0
//! Super Nintendo Entertainment System / Super Famicom (`snes`) — board composition.
//!
//! Native family root for M-SNES (epic #651, binding decision D2). Stage 1
//! hardware specifications live in module headers rather than standalone
//! Markdown files:
//!
//! - [`sys`] — board rows, regions, CIC profile, controller ports, peripherals,
//!   expansion port, and reset versus power-cycle semantics (#865).
//! - Sibling Stage 1 specifications in this epic cover S-CPU/5A22 (`#778`),
//!   S-PPU1/S-PPU2 (`#808`), S-SMP/S-DSP (`#852`), and cartridges/MSU-1
//!   (`#859`), followed by the family ADR (`#869`).

pub mod sys;

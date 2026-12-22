// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 hardware units that need no kernel (ADR-0036).
//!
//! [`controller`] holds the jacks, their devices, the keypad matrix and the
//! drive on the pot lines. [`board`] names the board variants, the cold-entry
//! options, the monitor sockets and the address decode. [`open_bios`] is the
//! bundled monitor image. Cartridges live in `top_cart::a5200`. The hardware
//! contract, its numbered quirks and the references are in the header of
//! `top_core::a5200`, which also holds the assembly, scheduler and state.

#![no_std]
#![forbid(unsafe_code)]

pub mod board;
pub mod controller;
pub mod open_bios;

/// Board ticks per GTIA colour clock.
pub const COLOUR_TICKS: u64 = 45;
/// Board ticks per CPU slot, two colour clocks.
pub const SLOT_TICKS: u64 = 2 * COLOUR_TICKS;

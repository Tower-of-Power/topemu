// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 family hardware modules (ADR-0020).
//!
//! [`eeprom`] is the right-jack 24LC256 behind `SaveKey` and `AtariVox`
//! (R-IO §11). [`cart`] holds the cartridge bus, every mapper scheme and the
//! Supercharger tape. [`io`] models the controller jacks and their devices, and
//! [`gun`] the XG-1 light gun, which the 7800 board uses too.
//! The composition, scheduler, state adapters and debugger live in
//! `top-core::a2600`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// `eeprom.rs` and `cart/` moved here unchanged from `top-core`, where their
// items were crate-private. Annotating them would stop the move being mechanical.
#![allow(clippy::must_use_candidate, clippy::missing_panics_doc)]

extern crate alloc;

/// The cartridge ROM image, in the numbering of
/// [`CycleBacking::space`](top_bus::CycleBacking::space).
pub const BACKING_ROM: u8 = 0;
/// The cartridge RAM.
pub const BACKING_CART_RAM: u8 = 1;
/// The 128 bytes of RIOT RAM.
pub const BACKING_RIOT_RAM: u8 = 2;

pub mod cart;
pub mod eeprom;
pub mod gun;
pub mod io;

/// Scheduler ticks per TIA colour clock.
pub const COLOUR_TICKS: u64 = top_tia::PERIOD as u64;
/// Scheduler ticks per normal TIA scanline.
pub const LINE_TICKS: u64 = top_tia::LINE_TICKS as u64;

#[cfg(test)]
mod eeprom_tests;

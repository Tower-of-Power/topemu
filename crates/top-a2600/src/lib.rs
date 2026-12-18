// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 family hardware modules (ADR-0020).
//!
//! [`eeprom`] is the right-jack 24LC256 behind `SaveKey` and `AtariVox`
//! (R-IO §11). [`cart`] holds the cartridge bus, every mapper scheme and the
//! Supercharger tape. The composition, the scheduler, the state adapters and
//! the debugger stay in `top-core::a2600`.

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

#[cfg(test)]
mod eeprom_tests;

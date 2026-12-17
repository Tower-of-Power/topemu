// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 family hardware modules (ADR-0020).
//!
//! [`eeprom`] is the right-jack 24LC256 behind `SaveKey` and `AtariVox`
//! (R-IO §11). The composition, the scheduler, the cartridge mappers, the
//! state adapters and the debugger stay in `top-core::a2600`. Independent
//! cartridge logic moves here in a later cut.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// `eeprom.rs` moved here unchanged from `top-core`, where its items were
// crate-private. Annotating them would stop the move being mechanical.
#![allow(clippy::must_use_candidate, clippy::missing_panics_doc)]

extern crate alloc;

pub mod eeprom;

#[cfg(test)]
mod eeprom_tests;

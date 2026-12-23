// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 hardware that needs no kernel: the board bus with its address
//! decode, `INPTCTRL` and boot ROM, the cartridge slot with its sound chips and
//! pass-through expansions, the two controller jacks, frame receipts and the
//! PCM mixer.
//!
//! The console physically contains Atari 2600 hardware, which comes from
//! `top-a2600`. Cartridge mappers are in `top_cart::a7800::mapper`. The
//! composition and the unit inventory are in `top-core/src/a7800/mod.rs`.

#![no_std]
#![forbid(unsafe_code)]
// The units moved here from `top-core`, where their items were crate-private.
// Annotating them would stop the move being mechanical.
#![allow(
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::must_use_candidate
)]

extern crate alloc;

pub mod audio;
pub mod bios;
pub mod board;
pub mod bupchip;
pub mod cart;
pub mod decode;
pub mod eeprom;
pub mod expansion;
pub mod guest;
pub mod gun;
pub mod io;
pub mod launch;
pub mod ports;
pub mod sound;
pub mod video;

// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 hardware that needs no kernel: address decode and `INPTCTRL`,
//! the boot ROM, frame receipts, the PCM mixer, the sound chips and expansion
//! modules of the cartridge slot, and the light gun.
//!
//! The board specification, the composition and the unit inventory are in
//! `top-core/src/a7800`. Cartridge mappers are in `top_cart::a7800::mapper`.
//! Every register and pin level is documented in the module that owns it.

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
pub mod decode;
pub mod expansion;
pub mod gun;
pub mod launch;
pub mod sound;
pub mod video;

// SPDX-License-Identifier: MPL-2.0
//! Super Nintendo / Super Famicom hardware modules (ADR-0028).
//!
//! Each module is one physical unit of the console, a peripheral or a
//! cartridge board. Media identification and board selection are in
//! `top_cart::snes`. The machine that joins the units, its run loop and its
//! state wiring are in `top_core::snes`, whose header has the unit inventory
//! and which re-exports the public items of this crate.
//!
//! # Where the cartridge boards live
//!
//! SNES cartridge boards live here, in [`cart`] and [`chips`], and not in
//! `top-cart/src/snes/`. Most of them are more than a mapper: they carry a
//! processor (SA-1, Super FX, NEC DSP, ST018, Cx4) or run on the console clocks
//! ([`Board`]: the RTCs, MSU-1, the Satellaview receiver), and they reach ROM
//! and SRAM through [`cart::Cartridge`]. `top-cart` is a chip-layer crate and
//! cannot name any of these. It supplies the descriptions this crate builds
//! boards from: mapper identity, firmware identity and media packs. Add a new
//! SNES board to `chips`, next to the others.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// Moving family-internal items across a crate boundary makes them public.
#![allow(
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::must_use_candidate,
    clippy::new_without_default
)]

extern crate alloc;

pub mod audio;
pub mod board;
pub mod cart;
pub mod chips;
pub mod decode;
pub mod io;
pub mod ipl;
pub mod math;
pub mod peripheral;
pub mod ppu;
pub mod sys;
pub mod witness;

pub use peripheral::{SnesGunInput, SnesMouseInput, SnesPeripheral};
pub use sys::Board;

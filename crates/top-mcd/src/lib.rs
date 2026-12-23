// SPDX-License-Identifier: MPL-2.0
//! Mega CD / Sega CD hardware modules: the add-on unit that plugs into the
//! Mega Drive expansion port.
//!
//! [`gate`] is the gate array (registers, interrupts, PRG-RAM banking and
//! protection), [`word`] the 256 KiB Word RAM mapping, [`graphics`] the stamp
//! engine, [`cdd`] the drive mailbox, position and fader, [`cdc`] the LC8951
//! decoder and its transfer circuit, [`bram`] the internal backup RAM, [`bios`] the boot ROM image and
//! [`cartridge`] the check for cartridge boards that collide with the unit's
//! Mode 1 aperture.
//!
//! The Sub CPU loop, the Main-side crossing, `System`
//! and `Composition` integration stay in `top-core::mcd`, which re-exports
//! these items so existing paths keep working. This crate must not depend on
//! `top-core`, `top-session`, `top-runtime`, `top-content` or a sibling family
//! crate.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// Moving family-internal items across a crate boundary makes them public.
#![allow(
    clippy::missing_errors_doc,
    clippy::missing_panics_doc,
    clippy::must_use_candidate
)]

extern crate alloc;

pub mod bios;
pub mod bram;
pub mod cartridge;
pub mod cdc;
pub mod cdd;
pub mod gate;
pub mod graphics;
pub mod word;

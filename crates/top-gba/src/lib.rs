// SPDX-License-Identifier: MPL-2.0
//! Kernel-independent Game Boy Advance console hardware (ADR-0034).
//!
//! The Game Pak and its devices are in `top_cart::gba`. The board that
//! arbitrates the bus between these units is `top_core::gba`, whose header has
//! the inventory of physical units.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// Moving family-internal items across a crate boundary makes them public.
#![allow(clippy::missing_panics_doc, clippy::must_use_candidate)]

extern crate alloc;

pub mod bus;
pub mod dma;
pub mod firmware;
pub mod identity;
pub mod irq;
pub mod link_cable;
pub mod log_ports;
mod openbios;
pub mod ports;
pub mod power;
pub mod prefetch;
pub mod sio;
pub mod sound;
pub mod timers;

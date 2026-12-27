// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS motherboard units, connectors and peripherals.
//!
//! ADR-0039 assigns these units to this crate and machine execution to
//! `top-machine-a8`.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod board;
pub mod console;
pub mod controller;
pub mod controller_peripherals;
pub mod keyboard;
pub mod mmu;
pub mod open_os;
pub mod pia_wiring;
pub mod profile;
pub mod timing;
pub mod xegs;

/// The family machine tag for chunked state files (ADR-0039 §6).
pub const MACHINE_TAG: [u8; 4] = *b"A8PC";

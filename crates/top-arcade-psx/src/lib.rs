// SPDX-License-Identifier: MPL-2.0
//! Boards that arcade cabinets add to `PlayStation` hardware.
//!
//! # Used in
//! - Capcom games on the Sony ZN-1 and ZN-2 motherboards.
//!
//! # Overview
//! A Sony ZN motherboard is a `PlayStation` without a disc drive, with cabinet
//! connectors and a large game board on the expansion bus. This crate holds
//! the parts that a console does not have. The processor, the graphics and
//! the sound chip of the console belong to the `top-psx` family, and the
//! arcade machine joins both. Nothing here knows the scheduler.
//!
//! # Modules
//! - [`capcom`]: ROM sockets, program bank and ports of the Capcom game
//!   board.
//! - [`motherboard`]: cabinet ports and the wiring of the serial devices.
//! - [`controller`]: input controller on serial interface 0.
//! - [`security`]: CAT702 security chip.
//! - [`sound`]: Z80 and DL-1425 of the Capcom game board.
//!
//! # Known unknowns
//! U-6000 to U-6006 cover the ZN boards.
//!
//! # References
//! - `docs/research/psx-arcade/README.md` §5 and its source keys.
//! - `docs/research/psx-arcade/plan.md` §1 for the limits of this crate.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod capcom;
pub mod controller;
pub mod motherboard;
pub mod security;
pub mod sound;

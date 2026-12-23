// SPDX-License-Identifier: MPL-2.0
//! Game Boy and Game Boy Color board components and peripherals (ADR-0025).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod board;
pub mod boot;
pub mod dmg07;
pub mod joypad;
pub mod link;
pub mod ppu_shell;
pub mod printer;
pub mod serial;
pub mod timer;

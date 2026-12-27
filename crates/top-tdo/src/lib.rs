// SPDX-License-Identifier: MPL-2.0
//! Kernel-independent 3DO family hardware (ADR-0026).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod audio;
mod audio_coeffs;
pub mod config;
pub mod fmv;
pub mod open_rom;
pub mod pbus_chain;

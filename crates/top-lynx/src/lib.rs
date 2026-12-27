// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx I and II family devices.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod audio;
pub mod hle;

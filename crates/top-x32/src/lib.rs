// SPDX-License-Identifier: MPL-2.0
//! Sega 32X hardware that needs no kernel item.
//!
//! The composition contract, register map, unit inventory and assembly are in
//! `crates/top-core/src/x32/mod.rs`. Kernel-free parts of the Mega
//! `EverDrive` PRO cartridge are in `crates/top-cart/src/x32/`; only its live
//! M92 window is here, because it drives a chip crate.
//!
//! | Unit | Module |
//! |---|---|
//! | System ASIC: DREQ0 FIFO, 68000 to SH-2 | [`dreq`] |
//! | Mega `EverDrive` PRO: live Irem M92 window | [`m92`] |

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod dreq;
pub mod m92;

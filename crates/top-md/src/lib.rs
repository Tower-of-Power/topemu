// SPDX-License-Identifier: MPL-2.0
//! Mega Drive / Genesis family hardware modules (`ADR-0004`).
//!
//! Units that need no scheduler or kernel type:
//!
//! - [`decode`]: target mapping, lane helpers, frozen `Pod` wire tags for
//!   [`decode::Target`] and Power Base Converter compatibility-mode decode;
//! - [`board`]: console straps, refresh profiles, the VDP and I/O controller
//!   settings they select, and the open TMSS boot firmware;
//! - [`pbc`]: the Power Base Converter that plugs into the cartridge slot.
//!
//! Native cartridges are in `top-cart`; controllers and peripherals are in
//! `top-io`. Scheduler grants, routing effects, the slot aggregate,
//! `MdIsland`, `BoardState` and `System<Md>` stay in `top-core::md`, which
//! re-exports the items here. This crate must not depend on `top-core`,
//! `top-session`, `top-runtime`, `top-content` or any other family crate
//! except `top-sms`, whose hardware this console physically contains.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod board;
pub mod decode;
pub mod pbc;

#[cfg(test)]
mod decode_tests;

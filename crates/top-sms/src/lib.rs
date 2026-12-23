// SPDX-License-Identifier: MPL-2.0
//! Master System, Game Gear, SG-1000 and SC-3000 family hardware (ADR-0015).
//!
//! The board profiles and boot presets live in [`board`]. [`bios`] owns the
//! firmware overlay, [`decode`] the address and port decode, and [`io`] the port
//! and peripheral state. [`audio`] integrates the PSG, FM and optional Enhanced
//! PSG, and [`output`] captures the native video samples and PCM.
//!
//! [`link`] owns the connected Game Gear EXT cable, crossed-pin wiring,
//! 8N1 UART TX/RX framing, `/NMI` latches, and link option types (SMS system
//! §5.3). `System<Sms>`, `System<GgPair>`, pair scheduling, two-machine state,
//! SIO routing, and debugger integration stay in `top-core::sms`, which
//! re-exports the public link items so existing paths keep working. This crate
//! must not depend on `top-core`, `top-session`, `top-runtime`, or
//! `top-content`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod audio;
pub mod bios;
pub mod board;
pub mod decode;
pub mod enhanced_psg;
mod enhanced_psg_sine;
pub mod io;
pub mod link;
pub mod output;

/// NTSC Master System and Game Gear reference ticks per second (ADR-0015):
/// three ticks per 53,693,175 Hz master clock, sourced from
/// [`top_time::md_ticks_per_second`].
pub const TICK_RATE: u64 = top_time::md_ticks_per_second(false);

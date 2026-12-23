// SPDX-License-Identifier: MPL-2.0
//! Nintendo Virtual Boy (VUE-001) board units: address decode, work RAM,
//! the hardware timer, the game pad port, the link port, wait control,
//! interrupt levels and the game pak.
//!
//! **Skeleton.** Structures, constants, register access and the documented
//! state machines. Nothing here has been compiled or run. The plan is
//! `docs/research/vb/plan.md`; the machine assembly belongs to
//! `top-machine-vb`.
//!
//! # Overview
//!
//! One NVC processor (a V810 variant) at 20 MHz with a 16-bit data bus and
//! a 27-bit address bus, a VIP video chip, a VSU sound chip, 64 KiB of work
//! RAM, and a block of eleven one-byte registers for the link port, the
//! game pad, the timer and wait control. The console has no firmware: the
//! processor starts at `0xFFFF_FFF0`, inside the game pak ROM \[1].
//!
//! Project time is 20,000,000 ticks per second, one tick per processor
//! clock (plan D5). Every clock on the board is an integer number of ticks.
//!
//! # Modules
//!
//! - [`map`]: address decode and interrupt levels.
//! - [`timer`]: the 16-bit timer.
//! - [`pad`]: the game pad port.
//! - [`link`]: the link port, modelled with nothing connected (plan D11).
//! - [`pak`]: the game pak, its header and its memory.
//! - [`board`]: the units above with the work RAM behind one register
//!   interface.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*,
//!    <https://www.virtual-boy.com/documents/virtual-boy-sacred-tech-scroll/>.
//!    Read on 2026-12-23. Labels in the modules: `doc-verified` was read in
//!    that session, `doc-recalled` was written from knowledge of the
//!    document and must be re-read by the ticket of the unit.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod board;
pub mod link;
pub mod map;
pub mod pad;
pub mod pak;
pub mod timer;

/// The family machine tag for chunked state files (plan D13).
pub const MACHINE_TAG: [u8; 4] = *b"VBOY";

/// Processor clock in hertz, and project ticks per second.
pub const CPU_HZ: u32 = 20_000_000;

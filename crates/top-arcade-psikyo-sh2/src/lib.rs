// SPDX-License-Identifier: MPL-2.0
//! Psikyo SH-2 boards: PS3-V1, PS5, PS5V2 and PS4.
//!
//! # Used in
//! Single-screen JAMMA cabinets and the two-screen PS4 cabinets. The machine
//! supplies assembled regions, the profile of the set and the contacts.
//!
//! # Overview
//! One SH7604 and one YMF278B run at half the 57.2727 MHz crystal. A Psikyo
//! video chip (PS6406B, or PS6807 on PS4) owns the raster. The CPU owns its
//! cache, timers and DMAC. No second processor and no decryptor is known.
//! Single-source \[1].
//!
//! # Modules
//! `board` is a board and its event loop. `bus` connects the devices and
//! owns accesses in progress, `map` has their addresses on each board, `bsc`
//! gives the length of an access, `input` the contacts and `panel` the
//! Mahjong keys. `display` picks the video chip: `video` is the memory of the
//! PS6406B and `picture` draws its lines, `paired` is the PS6807, and `lines`
//! sorts the objects of both. `sound` connects the YMF278B and makes the
//! output.
//! `profile` says which video chip, raster and wiring can go together.
//! `clock` holds the tick grid, its conversions and the beam. `event` holds
//! the order of events that share a tick, the owners of the interrupt pins
//! and the trace. `state` holds the saved layouts.
//!
//! # Behaviour and quirks
//! 1. A cut at tick t leaves everything at t pending. At one tick, granted
//!    bus beats finish first, then serial, sound and display events, then
//!    the pins are computed again, then DMA and CPU start. This is a model
//!    convention until U-6501 to U-6504 are measured \[2].
//! 2. Yamaha interrupts enter at level 12 and vertical blank at level 4.
//!    Each source stays pending on its own. Single-source \[1].
//! 3. The raster starts at the entry to vertical blank, so that the first
//!    complete field ends one field after power-on. The real phase after
//!    reset is unknown (U-6500).
//!
//! # Fast path
//! `Board::set_balanced` turns on the Proved paths of the SH-2: instructions
//! decoded per cache line, register work drained between two pins, and a
//! cached interrupt horizon. They replace the decode of each fetched word and
//! the stage machine at every clock. A loop that waits for the next field is
//! advanced many passes at once. The bus vouches for the memory that it reads
//! and for its counter (`holds_until` in `bus`). The guards are in the core.
//! Accesses, interrupts and state are the same with the switch on or off,
//! but `Counters` leaves out the accesses of passes that were not run, and a
//! board that records its events runs all of them. The switch is off at
//! power-on and is no state.
//!
//! # Known unknowns
//! U-6500 to U-6506 cover the board, U-6510 to U-6514 the video chips,
//! U-6520 to U-6523 the sound and U-6530 to U-6533 settings and panels.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §§1, 2 and its source keys.
//! - \[2] `docs/research/psikyo-sh2/plan.md` §3.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod board;
mod bsc;
mod bus;
mod clock;
mod display;
mod event;
mod input;
mod lines;
mod map;
mod paired;
pub mod panel;
mod picture;
#[cfg(test)]
mod picture_tests;
mod profile;
mod sound;
mod state;
#[cfg(test)]
mod tests;
mod video;

pub use board::{Board, BoardError};
pub use bus::{Counters, Media};
pub use clock::{Beam, Clock, FM_CLOCKS, SAMPLE_CLOCKS};
pub use event::{Event, Irq, Owner, Pending};
pub use input::{Contacts, Region};
pub use picture::VideoCounters;
pub use profile::{BoardKind, Harness, Profile, ProfileError, Raster, VideoChip};
pub use state::{Config, Scalars};

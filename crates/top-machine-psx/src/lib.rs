// SPDX-License-Identifier: MPL-2.0
//! PlayStation machine: the assembly of ADR-0053.
//!
//! # Overview
//!
//! This crate wires the processor, the geometry engine and the motion
//! decoder to the graphics chip, the sound chip, the CD controller and the
//! board units, and steps them on one clock. The order inside a step is
//! ADR-0053 §4. The chips carry their own specifications; the notes below
//! cover what only the assembly decides.
//!
//! The machine counts system clocks from power on. A tick of
//! [`top_time::PsxTimebase`] is a fraction of one, fine enough that every
//! video clock is a whole number of ticks.
//!
//! # Register / port map
//!
//! See `top_psx::map` for the regions. [`board`] routes each access.
//!
//! # Behaviour and quirks
//!
//! 1. **Position of an access.** Devices run up to the clocks charged so far
//!    in the instruction, then the access takes effect. RAM, the scratchpad
//!    and the firmware hold nothing a device changes inside an instruction,
//!    so an access to them does not run the devices.
//! 2. **Waits** (`single-source (Mednafen)` \[1], U-4501). A load from RAM
//!    takes five clocks more, one from a device inside the processor package
//!    three, and one from the scratchpad none. The first word an instruction
//!    fetches from RAM takes four and each further word of a cache refill
//!    one. Regions outside the package use the delay registers. A store
//!    takes none: the write queue is not modelled.
//! 3. **Narrow accesses.** A device register is 32 bits wide, or 16 in the
//!    sound chip and 8 in the CD controller. A narrow store shifts the whole
//!    register of the processor to its byte lane (`single-source (Mednafen)`
//!    \[2]). An access wider than the CD controller's bus repeats one address,
//!    or steps through them if its delay register says so.
//! 4. **Line** (`single-source (Mednafen)` \[3]). The last 200 video clocks
//!    of a line are the horizontal blank that the timers see. The next line
//!    begins when it ends. The dot counter restarts with each line and counts
//!    whole dots.
//! 5. **Vertical blank** (`single-source (Mednafen)` \[3]). It begins at the
//!    line the display range ends at and ends at the line the range starts
//!    at. Both are tested at the start of a line only.
//! 6. **Lines per field.** 263 or 314; interlaced, 263 and 262 or 313 and 312
//!    in turn. The mode is read at line zero.
//! 7. **Edges between two system clocks** take effect at the later one
//!    (`choice`).
//! 8. **DMA.** One uninterrupted part is served after each instruction: a
//!    burst, a window of a chopped burst, a block, or a list node. While the
//!    processor window of a chopped burst is open no channel runs
//!    (`choice`).
//! 9. **Drawing takes no time** (U-4521).
//! 10. **Unused addresses** of the I/O page read zero and ignore stores
//!     (`single-source (Mednafen)` \[2], U-4582).
//!
//! # What is not written yet
//!
//! - State (plan ticket A2) and the picture and sound outputs of the session
//!   (A5). [`Machine::take_audio`] hands out the samples.
//! - Commands of the CD controller: a written command stays pending.
//! - Everything that plugs in. The controller port answers `0xff`, and the
//!   parallel port is empty.
//!
//! # Known unknowns
//!
//! - U-4501: access times. U-4521: drawing time. U-4582: unused addresses.
//! - U-4587: how far the processor runs during a transfer.
//!
//! # References
//!
//! 1. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/cpu.c:1220-1255,1395-1500`.
//! 2. The same, `libretro.c:1960-2420`.
//! 3. The same, `mednafen/psx/gpu.c:1227-1350`.
//!
//! All three were read for behaviour.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "bus lanes and register fields are explicit fixed-width bit patterns"
)]
#![allow(clippy::doc_markdown, reason = "product and signal names in prose")]

extern crate alloc;

mod beam;
pub mod board;
mod machine;
mod transfer;

#[cfg(test)]
mod tests;

pub use beam::Beam;
pub use board::Board;
pub use machine::{BuildError, Horizon, Machine};

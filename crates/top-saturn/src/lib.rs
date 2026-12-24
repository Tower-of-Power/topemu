// SPDX-License-Identifier: MPL-2.0
//! # Sega Saturn board
//!
//! ## Overview
//!
//! Two SH7604 processors (master and slave) share one CPU bus with the boot
//! ROM, the SMPC, the internal backup RAM and the two work RAMs. The SCU
//! bridges that bus to the A-bus (cartridge slot, CD block) and the B-bus
//! (VDP1, VDP2, SCSP), runs DMA on all three and collects the interrupts for
//! the master. The audio subsystem (SCSP, a 68EC000 and 512 KiB of sound
//! RAM) and the CD block have their own clocks. Official \[1].
//!
//! This crate holds what belongs to the board and to no single chip: the
//! address decode ([`map`]), the clock tree and raster constants
//! ([`timing`]), the console profiles ([`profile`]), the peripheral report
//! formats ([`controller`]) and the identification block of a disc
//! ([`system_area`]). Machine execution
//! belongs to `top-machine-saturn` (plan, crate map).
//!
//! ## Address decode
//!
//! See the table in [`map`]. The upper three bits of a 32-bit SH-2 address
//! select the cache mode inside the processor and never reach the board.
//!
//! ## Behaviour and quirks
//!
//! 1. **One bus, three owners.** The master SH-2, the slave SH-2 and the SCU
//!    DMA take the CPU bus in turn. The cost of a hand-over is U-4803.
//! 2. **Inter-processor signals.** A write of any size to the MINIT window
//!    pulses the slave's free-running timer input capture pin; a write to
//!    the SINIT window pulses the master's. Official \[2].
//! 3. **Interrupt wiring.** The master receives the SCU's level and vector.
//!    The slave receives V-blank-in and H-blank-in on its level pins.
//!    Reading of \[2]; the levels and vectors on the slave side are
//!    confirmed in research ticket R-03.
//! 4. **Clock change.** The system clock has two rates per video standard
//!    and is switched by the SMPC at run time ([`timing::SystemClock`]).
//!    Every device on the system clock changes speed together; the audio and
//!    CD clocks do not. Official \[1]\[3]. The exact rationals are U-4800.
//! 5. **Unmapped addresses.** What a read of an unmapped or write-only
//!    address returns, and the extent of each mirror, is U-4801. The decode
//!    reports such addresses as [`map::Region::Unmapped`] and decides
//!    nothing.
//!
//! ## Known unknowns
//!
//! - U-4800: exact rationals of the four system clocks.
//! - U-4801: unmapped reads, write-only reads and mirror extents.
//! - U-4803: cost of a CPU bus hand-over.
//!
//! ## References
//!
//! 1. Sega, *Saturn Overview Manual*: block diagram, memory map, clocks.
//!    Page numbers are owed (research ticket R-01 in
//!    `docs/research/saturn/plan.md`).
//! 2. Sega, *Dual CPU User's Guide*: master and slave start, MINIT and SINIT.
//! 3. Sega, *SMPC User's Manual*: clock change commands, area codes.
//! 4. Tower of Power, `docs/research/saturn/README.md` §§2, 3 and 12.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod controller;
pub mod map;
pub mod profile;
pub mod system_area;
pub mod timing;

/// The family machine tag for chunked state files. Provisional: the tag is
/// assigned at integration (plan decision D16).
pub const MACHINE_TAG: [u8; 4] = *b"SATN";

#[cfg(test)]
mod tests;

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
//! RAM) and the CD block have their own clocks. Official \[1] pp. 6 to 13 and
//! \[6] p. 2.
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
//! 2. **Inter-processor signals.** A write to the MINIT window pulses the
//!    slave's free-running timer input capture pin; a write to the SINIT
//!    window pulses the master's. Official \[2] p. 1. A byte write does not.
//!    Reading of \[5]; \[2] says to write 16 bits.
//! 3. **Interrupt wiring.** The master receives the SCU's level and vector.
//!    The slave receives V-blank-in and H-blank-in on its level pins.
//!    Levels and vectors are in [`wiring`].
//! 4. **Clock change.** The system clock has two rates per video standard
//!    and is switched by the SMPC at run time ([`timing::SystemClock`]).
//!    Every device on the system clock changes speed together; the audio and
//!    CD clocks do not. Official \[1] p. 6 and
//!    \[3] pp. 3 and 30. The exact rationals are U-4800.
//! 5. **Unmapped addresses.** What a read of an unmapped or write-only
//!    address returns, and the extent of each mirror, is U-4801. The one
//!    rule used here is [`bus::undriven`].
//! 6. **Access costs.** See [`bus`].
//! 7. **Boot ROM.** The SMPC area and video standard come from the console.
//!    Sega boards with Japan or Asia NTSC jumpers take the Japanese ROM,
//!    the rest take the overseas ROM (single source \[7]). Victor and Hitachi
//!    have Japanese timing and their own ROMs (consensus \[8]\[9]). Samsung's
//!    Korean revision is separate (\[9]). See [`profile`] for image selection.
//!
//! ## Known unknowns
//!
//! - U-4800: exact rationals of the four system clocks.
//! - U-4801: unmapped reads, write-only reads and mirror extents.
//! - U-4803: cost of a CPU bus hand-over.
//!
//! ## References
//!
//! 1. Sega, *Saturn Overview Manual*: block diagram, clocks.
//!    Document ST-103-R1-040194.
//! 2. Sega, *Dual CPU User's Guide*, document ST-202-R1-120994: master and
//!    slave start, MINIT and SINIT.
//! 3. Sega, *SMPC User's Manual*, document ST-169-R1-072694: clock change
//!    commands, area codes.
//! 4. Tower of Power, `docs/research/saturn/README.md` §§2, 3 and 12.
//! 5. Mednafen, Saturn module, `src/ss/ss.cpp`, `src/ss/scu.inc` and
//!    `src/ss/sh7095.inc`: read for behaviour that the documents leave open.
//!    CS2 read strobes at `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`,
//!    `src/ss/scu.inc:1106–1120,1170–1179,1287`.
//! 6. Sega, *SCU User's Manual*, document ST-097-R5-072694: the buses and the
//!    memory map.
//! 7. Mednafen 1.32.1, `src/ss/ss.cpp:1431-1461,1476-1479`, console firmware
//!    and area checks. The measured hashes are in
//!    `docs/research/saturn/README.md` §11.
//! 8. MAME at `043dda967f580d5d926124c2f866b9e5ce46f663`,
//!    `src/mame/sega/sat_console.cpp:988-1045`, revisions and boards.
//! 9. Ymir at `e12c8689a1fb8d85d679315abc815a6add9fd310`,
//!    `libs/ymir-core/src/ymir/db/ipl_db.cpp:9-18`, licensee revisions.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod backup;
pub mod bus;
pub mod controller;
pub mod map;
pub mod profile;
pub mod system_area;
pub mod timing;
pub mod wiring;

/// The family machine tag for chunked state files (ADR-0056 §3).
pub const MACHINE_TAG: [u8; 4] = *b"SATN";

#[cfg(test)]
mod bus_tests;
#[cfg(test)]
mod tests;

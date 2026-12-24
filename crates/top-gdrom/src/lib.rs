// SPDX-License-Identifier: MPL-2.0
//! # Sega GD-ROM drive
//!
//! Skeleton of the Dreamcast plan (`docs/research/dc/plan.md`, ticket
//! GD-01). Never compiled when it was written: the crate is not a
//! workspace member yet, and it does not use the disc crate yet.
//!
//! ## Overview
//!
//! The drive is an ATA packet device on the G1 bus of the system chip. The
//! host writes an ATA command to the task file; for the packet command it
//! then writes a 12-byte packet through the data register, and data moves
//! through the data register (PIO) or by G1 DMA into main memory. The
//! packets are Sega's own set, not the MMC set of a PC drive. The drive
//! signals completion on the external interrupt of the system chip.
//! Official \[1] §4.1.1, §8.4.4.
//!
//! A GD-ROM disc has a single-density area that any CD drive reads and a
//! high-density area that starts at frame address 45 150 (logical block
//! 45 000 plus the 150-frame offset). Each area has its own table of
//! contents; the host selects the area in the get-TOC packet. The two
//! areas are consensus \[3]\[4]; the start address is recalled from \[3]
//! and is not given by \[4].
//!
//! ## Register map
//!
//! Offsets from the drive block of the board (`005F_7000`). Registers are
//! 8 bits wide except the data register. Official \[1] §8.4.4.
//!
//! | Offset | Read | Write |
//! |---|---|---|
//! | `18` | Alternate status | Device control |
//! | `80` | Data (16 bits) | Data (16 bits) |
//! | `84` | Error | Features |
//! | `88` | Interrupt reason | Sector count |
//! | `8C` | Sector number: drive status and disc format | - |
//! | `90` | Byte count low | Byte count low |
//! | `94` | Byte count high | Byte count high |
//! | `98` | Drive select | Drive select |
//! | `9C` | Status | Command |
//!
//! ## Quirks
//!
//! 1. Reading the status register acknowledges the drive's interrupt;
//!    reading the alternate status does not. Official \[1] §8.4.4.
//! 2. The sector number register does not hold a sector number: its low
//!    four bits are the drive status and its high four bits the disc
//!    format. Official \[1] §8.4.4.
//! 3. Bit 0 of the features register, written before the packet command,
//!    selects DMA for the data phase of that packet. Official \[1] §8.4.4.
//! 4. After a reset the task file holds the packet-device signature (byte
//!    count `EB14`). Recalled from \[2] and \[5]; not confirmed against
//!    either in this run.
//! 5. The table of contents reply always has 102 four-byte entries: 99
//!    tracks, then the first-track, last-track and lead-out descriptors;
//!    unused track entries are all ones. Official \[2], recalled.
//!
//! ## Known unknowns
//!
//! - U-5260: the two packets the boot ROM uses for its disc check, and
//!   what the drive answers.
//! - U-5261: spin-up, seek and read timing, and the status phases a
//!   program can observe between command and completion.
//! - U-5262: replies of the status, mode and error packets beyond the
//!   fields the specification names (defaults, reserved bytes).
//!
//! ## References
//!
//! 1. Sega, *Dreamcast / Dev.Box System Architecture*, §4.1 (G1 bus,
//!    GD-ROM), §8.4.1.3 (G1 DMA), §8.4.4 (task file and ATA commands).
//! 2. Sega, *GD-ROM Drive Protocol (SPI) Specification*, developer
//!    documentation: task file, ATA commands, packet commands and replies.
//! 3. Sega, *GD-ROM Format Basic Specifications*, developer documentation.
//! 4. Marcus Comstedt, "Dreamcast Programming: GD-ROM",
//!    <https://mc.pp.se/dc/gdrom.html> (disc areas and their sizes only;
//!    it documents no register or command).
//! 5. KOS homebrew system library documentation, drive notes.
//!
//! Claims marked "recalled" were written from memory of the cited document
//! in the run that created this crate and must be re-read against it
//! (plan ticket R-05) before behaviour depends on them.

#![no_std]
#![forbid(unsafe_code)]

pub mod packet;
pub mod regs;

pub use packet::{PACKET_LEN, PacketCommand};
pub use regs::{AtaCommand, DiscFormat, DriveStatus, GdRomState, Register};

/// Frame address at which the high-density area starts.
pub const HIGH_DENSITY_START_FAD: u32 = 45_150;
/// Offset between a logical block number and its frame address.
pub const FAD_OFFSET: u32 = 150;
/// Length in bytes of a table of contents reply (quirk 5).
pub const TOC_REPLY_LEN: usize = 408;

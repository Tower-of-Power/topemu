// SPDX-License-Identifier: MPL-2.0
//! Nintendo 64 joybus: the serial protocol between the PIF and the devices on
//! the four controller ports and on the cartridge.
//!
//! # Used in
//!
//! - Nintendo 64: controllers and their paks on channels 0 to 3; cartridge
//!   EEPROM and cartridge clock on channel 4.
//!
//! # Overview
//!
//! The main processor fills the 64 bytes of PIF RAM with a frame: for each
//! channel a transmit length, a receive length, the bytes to send, and room
//! for the answer. The PIF runs the frame over one-wire serial links and
//! writes the answers back. The first transmitted byte is the command \[1].
//!
//! This crate is a skeleton: the command table with its lengths, the device
//! identifiers, the frame parser, the two checks of the pak commands and the
//! controller state. Device behaviour (paks, EEPROM, clock) is plan group JOY
//! (`docs/research/n64/plan.md`).
//!
//! Evidence labels: `doc-verified` means read in \[1] on 2026-12-23;
//! `doc-recalled` means stated from knowledge of \[1] and \[2] and re-read by
//! ticket R-SPEC-JOY. Nothing here was taken from an emulator.
//!
//! # Register / port map
//!
//! ```text
//! Command  Name              Sent  Received  Device
//! 0x00     info              1     3         any
//! 0x01     controller state  1     4         controller
//! 0x02     read pak          3     33        controller with a pak
//! 0x03     write pak         35    1         controller with a pak
//! 0x04     read EEPROM       2     8         cartridge
//! 0x05     write EEPROM      10    1         cartridge
//! 0x06     clock info        1     3         cartridge
//! 0x07     read clock block  2     9         cartridge
//! 0x08     write clock block 10    1         cartridge
//! 0xFF     reset and info    1     3         any
//! ```
//!
//! All rows are `doc-verified` \[1].
//!
//! # Behaviour and quirks
//!
//! 1. A pak address is sent as 16 bits: the upper 11 select a 32-byte block,
//!    the lower 5 are a check computed by XOR from a fixed table, one entry
//!    per set address bit (`doc-verified` \[1], "Address Checksum"). See
//!    [`address_check`].
//! 2. Pak data is followed by a CRC-8 with polynomial `0x85` and seed 0
//!    (`doc-verified` \[1], "Data CRC"). The bit order used here, most
//!    significant bit first with no reflection and no final XOR, is the
//!    plain reading of that sentence and is checked against the page's
//!    worked example by ticket JOY-03. See [`data_crc`].
//! 3. In a frame, a transmit length of `0x00` skips the channel, `0xFD`
//!    resets it, `0xFE` ends the frame and `0xFF` is padding. The upper two
//!    bits of the receive length are error flags written by the PIF: `0x80`
//!    for no device, `0x40` for a length error (`doc-recalled` \[2]).
//! 4. What the PIF does with a frame whose lengths run past the end of the
//!    RAM is U-5168. [`parse`] stops at the first transfer that does not fit.
//! 5. Commands `0x09` to `0x0D` belong to the voice unit and are not
//!    documented (U-5181).
//!
//! # Known unknowns
//!
//! - U-5166: duration of a frame and of each transfer.
//! - U-5168: frames whose lengths overrun PIF RAM.
//! - U-5181: voice unit commands.
//!
//! # References
//!
//! 1. N64brew wiki, *Joybus Protocol*,
//!    <https://n64brew.dev/wiki/Joybus_Protocol>.
//! 2. N64brew wiki, *PIF-NUS*, <https://n64brew.dev/wiki/PIF-NUS>, section
//!    "RAM-based communication protocol".

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "frame offsets are below 64 and checks are explicit 5- and 8-bit patterns"
)]

mod check;
mod command;
mod controller;
mod frame;

pub use check::{address_check, address_valid, address_word, data_crc};
pub use command::{Command, identifier};
pub use controller::{Controller, button};
pub use frame::{CHANNELS, FRAME_BYTES, Frame, PIF_RAM_BYTES, Transfer, marker, parse};

/// Bytes in one pak block.
pub const PAK_BLOCK_BYTES: usize = 32;

/// Bytes in a Controller Pak (`doc-recalled` \[1]).
pub const CONTROLLER_PAK_BYTES: usize = 32 * 1024;

/// Bytes in one EEPROM block.
pub const EEPROM_BLOCK_BYTES: usize = 8;

/// Bytes in a 4 kbit EEPROM.
pub const EEPROM_4K_BYTES: usize = 512;

/// Bytes in a 16 kbit EEPROM.
pub const EEPROM_16K_BYTES: usize = 2048;

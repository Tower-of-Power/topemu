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
//! This crate holds the command table with its lengths, the device
//! identifiers, the frame parser and runner, the two checks of the pak
//! commands, and the standard controller, the mouse, the Controller Pak, the
//! Rumble Pak, the Transfer Pak, the cartridge EEPROM and the cartridge clock
//! as devices. The other devices are plan group JOY
//! (`docs/research/n64/plan.md`).
//!
//! Evidence labels: `doc-verified` means read in the cited page on
//! 2026-12-24.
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
//! 0x13     read keyboard     2     7         keyboard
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
//!    (`doc-verified` \[1], "Data CRC"). The page has no worked example. The
//!    bit order, most significant bit first with no reflection and no final
//!    XOR, is that of \[3].
//!    See [`data_crc`].
//! 3. In a frame, a transmit length of `0x00` skips the channel, `0xFD`
//!    resets it, `0xFE` ends the frame and `0xFF` is padding; the four are
//!    tested before a length is read. The upper two bits of a transmit
//!    length skip or reset the channel when the frame runs. Those of a
//!    receive length are error flags the PIF writes: `0x80` for no device,
//!    `0x40` for a timeout (`doc-verified` \[2]). See [`marker`].
//! 4. A transfer that does not fit in the RAM is dropped, and parsing ends
//!    there (`doc-verified` \[2]). The command byte at the end is no room for
//!    a transfer, and a transmit length with only a flag in it is no marker:
//!    it skips or resets the channel as quirk 3 says (`doc-verified` \[4],
//!    `joybusCommandParse`).
//! 5. Commands `0x09` to `0x0D` belong to the voice unit and are not
//!    documented (U-5181).
//! 6. The PIF parses a frame when the command byte asks for it, and runs it
//!    at each block read of the RAM, so one frame can run many times. It
//!    runs the channels from 4 down to 0 (`doc-verified` \[2]).
//! 7. A bit lasts 4 microseconds, the stop bit after the console's bytes 3
//!    and the one after a device's bytes 4. About 7 microseconds pass before
//!    the PIF listens for the answer (`doc-verified` \[1]\[2]).
//! 8. An EEPROM of 4 kbit ignores the upper two bits of the block number,
//!    and the cartridge clock the upper six (`doc-verified` \[1]).
//! 9. L, R and Start held together make the present stick position the
//!    centre. The answer then has the reset bit set, Start released and the
//!    stick at zero (`doc-verified` \[1]). The reset command recentres too.
//! 10. A pak that was just inserted does not answer until an info command
//!     has announced it. A controller answers for a missing pak, and for a
//!     wrong address check, with zeroes and a complemented CRC
//!     (`doc-verified` \[1]).
//!
//! # Known unknowns
//!
//! - U-5166: duration of a frame and of each transfer.
//! - U-5181: voice unit commands.
//! - U-5182: multi-bank Controller Pak edge cases.
//! - U-5198: Transfer Pak edge cases.
//! - U-5199: cartridge clock edge cases.
//!
//! # References
//!
//! 1. N64brew wiki, *Joybus Protocol*,
//!    <https://n64brew.dev/wiki/Joybus_Protocol>.
//! 2. N64brew wiki, *PIF-NUS*, <https://n64brew.dev/wiki/PIF-NUS>, section
//!    "RAM-based communication protocol".
//! 3. libdragon, a development kit whose programs run on consoles,
//!    <https://github.com/DragonMinded/libdragon>, commit
//!    `e356bf3f56f7afbf7e5246329562f145965cfdfc`:
//!    `src/joybus/joybus_accessory.c:38-57` (pak check),
//!    `include/joypad.h:160-230` (button bits).
//! 4. A disassembly of the PIF firmware with a C model,
//!    <https://github.com/GenericHeroGuy/pif-sm5-rom>, commit
//!    `69dfe40baeb806271e55a3bb69733ce08b1390c3`: `cmodel.c`, linked by
//!    \[2]. Read for behaviour; no code was taken.
//! 5. N64brew wiki, *Controller Pak*,
//!    <https://n64brew.dev/wiki/Controller_Pak>. Read 2026-12-24.
//! 6. N64brew wiki, *Rumble Pak*, <https://n64brew.dev/wiki/Rumble_Pak>. Read
//!    2026-12-24.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
#![allow(
    clippy::cast_possible_truncation,
    reason = "frame offsets are below 64, the rest are explicit bit patterns"
)]

mod check;
mod clock;
mod command;
mod controller;
mod eeprom;
mod frame;
mod mouse;
mod pak;
mod transfer_pak;

pub use check::{NO_PAK_CRC, address_check, address_valid, address_word, data_crc};
pub use clock::{CLOCK_BLOCK_BYTES, CLOCK_BLOCKS, Clock};
pub use command::{Command, EEPROM_BUSY, clock_status, controller_status, identifier};
pub use controller::{Controller, Pak, button};
pub use eeprom::Eeprom;
pub use frame::{
    Answer, CHANNELS, FRAME_BYTES, Frame, NO_TRANSFER, PIF_RAM_BYTES, Reply, Request, marker,
    parse, run,
};
pub use mouse::Mouse;
pub use pak::{Connector, ControllerPak, RumblePak};
pub use transfer_pak::{CartridgeSlot, POWER_OFF, POWER_ON, TransferPak, transfer_status};

/// Bytes in one pak block.
pub const PAK_BLOCK_BYTES: usize = 32;

/// Bytes in one Controller Pak bank (`doc-verified` \[5]).
pub const CONTROLLER_PAK_BYTES: usize = 32 * 1024;

/// Maximum number of 32 KiB banks in a multi-bank Controller Pak
/// (`doc-verified` \[5], supported by the official SDK).
pub const MAX_CONTROLLER_PAK_BANKS: usize = 62;

/// Maximum byte size of a multi-bank Controller Pak.
pub const MAX_CONTROLLER_PAK_BYTES: usize = MAX_CONTROLLER_PAK_BANKS * CONTROLLER_PAK_BYTES;

/// Bytes in one EEPROM block.
pub const EEPROM_BLOCK_BYTES: usize = 8;

/// Bytes in a 4 kbit EEPROM.
pub const EEPROM_4K_BYTES: usize = 512;

/// Bytes in a 16 kbit EEPROM.
pub const EEPROM_16K_BYTES: usize = 2048;

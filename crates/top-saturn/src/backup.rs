// SPDX-License-Identifier: MPL-2.0
//! The internal backup RAM: 32 KiB with a battery, on the lower data lanes.
//!
//! Each byte sits at an odd address; the even addresses drive no data and
//! read as `FFh`, and a write to them does nothing. The window mirrors every
//! 64 KiB. Official for the window, \[6] p. 4, and for the size, \[3]
//! p. 29 of the crate header; the lanes, the value at even addresses and the
//! mirror are a reading of \[5] there.
//!
//! The save file is the plain 32 KiB, byte 0 being the one at `18_0001h`. It
//! is the format that other programs for this console use as well.

use crate::map::BACKUP_RAM_BYTES;

/// Size as an array length.
pub const BYTES: usize = BACKUP_RAM_BYTES as usize;

/// What the boot ROM writes at the start of a formatted memory, four times.
/// Reading of \[5] of the crate header, which fills a new memory with it.
pub const SIGNATURE: [u8; 16] = *b"BackUpRam Format";

/// The byte of the memory at `address`. Even addresses have none.
#[must_use]
pub const fn cell(address: u32) -> Option<usize> {
    if address & 1 == 0 {
        None
    } else {
        Some((address >> 1) as usize % BYTES)
    }
}

/// A view of the memory for the bus. The bytes belong to the machine, which
/// saves them.
#[derive(Debug)]
pub struct BackupRam<'a> {
    bytes: &'a mut [u8; BYTES],
}

impl<'a> BackupRam<'a> {
    #[must_use]
    pub const fn new(bytes: &'a mut [u8; BYTES]) -> Self {
        Self { bytes }
    }

    /// The byte at `address`.
    #[must_use]
    pub const fn read_byte(&self, address: u32) -> u8 {
        match cell(address) {
            Some(index) => self.bytes[index],
            None => 0xFF,
        }
    }

    /// The word at an even `address`.
    #[must_use]
    pub const fn read_word(&self, address: u32) -> u16 {
        u16::from_be_bytes([self.read_byte(address & !1), self.read_byte(address | 1)])
    }

    /// Store a byte. Returns whether the memory has changed, so that the host
    /// knows when to write the save file.
    pub const fn write_byte(&mut self, address: u32, value: u8) -> bool {
        let Some(index) = cell(address) else {
            return false;
        };
        let changed = self.bytes[index] != value;
        self.bytes[index] = value;
        changed
    }

    /// Store the lower half of a word at an even `address`.
    pub const fn write_word(&mut self, address: u32, value: u16) -> bool {
        self.write_byte(address | 1, value.to_be_bytes()[1])
    }
}

/// The contents that a save file gives, or `None` if it has another size.
#[must_use]
pub fn load(file: &[u8]) -> Option<&[u8; BYTES]> {
    file.try_into().ok()
}

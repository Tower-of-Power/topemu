// SPDX-License-Identifier: MPL-2.0
//! Port wiring and the decode of external data accesses. Note numbers
//! refer to the crate header.

/// Port 1 bits (all outputs).
pub mod p1 {
    /// Cartridge bank select, low bit.
    pub const BANK0: u8 = 0x01;
    /// Cartridge bank select, high bit.
    pub const BANK1: u8 = 0x02;
    /// Mask of both bank select bits.
    pub const BANK_MASK: u8 = 0x03;
    /// Keyboard scan enable, active low.
    pub const KEYBOARD_N: u8 = 0x04;
    /// Video chip enable, active low.
    pub const VIDEO_N: u8 = 0x08;
    /// External RAM enable, active low. Also on cartridge pin 11.
    pub const RAM_N: u8 = 0x10;
    /// Not connected on the base console; selects the second video chip
    /// on the Videopac+ G7400, active low.
    pub const PLUS_VIDEO_N: u8 = 0x20;
    /// Copy mode (note 4).
    pub const COPY: u8 = 0x40;
    /// Luminance (note 7).
    pub const LUMINANCE: u8 = 0x80;
}

/// Port 2 bits.
pub mod p2 {
    /// Keyboard row select (outputs).
    pub const ROW_MASK: u8 = 0x07;
    /// Input: 0 = a key of the selected row is down.
    pub const KEY_N: u8 = 0x10;
    /// Input: 7 minus the column number of the key.
    pub const COLUMN_MASK: u8 = 0xe0;
    pub const COLUMN_SHIFT: u8 = 5;
}

/// What an external data read reaches (note 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadTarget {
    /// The video chip.
    Video,
    /// External RAM (also in copy mode).
    Ram,
    /// RAM and the video chip both answer; the bus carries the AND of
    /// their bytes (U-4192).
    Both,
    /// Nothing drives the bus.
    None,
}

/// What an external data write reaches (note 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteTarget {
    /// The video chip (also in copy mode).
    Video,
    /// External RAM and, at `$80–$FF`, add-ons and cartridge latches.
    Ram,
    /// RAM and the video chip are both selected and both take the write.
    Both,
    /// Nothing is selected.
    None,
}

/// Decodes the target of an external data read from the port 1 latch.
#[must_use]
pub const fn read_target(port1: u8) -> ReadTarget {
    let video = port1 & p1::VIDEO_N == 0;
    let ram = port1 & p1::RAM_N == 0;
    let copy = port1 & p1::COPY != 0;
    match (video, ram, copy) {
        // Copy mode disables video chip reads.
        (_, true, true) | (false, true, false) => ReadTarget::Ram,
        (true, false, true) | (false, false, _) => ReadTarget::None,
        (true, true, false) => ReadTarget::Both,
        (true, false, false) => ReadTarget::Video,
    }
}

/// Decodes the target of an external data write from the port 1 latch.
#[must_use]
pub const fn write_target(port1: u8) -> WriteTarget {
    let video = port1 & p1::VIDEO_N == 0;
    let ram = port1 & p1::RAM_N == 0;
    let copy = port1 & p1::COPY != 0;
    match (video, ram, copy) {
        // Copy mode disables RAM writes.
        (true, _, true) | (true, false, false) => WriteTarget::Video,
        (false, _, true) | (false, false, false) => WriteTarget::None,
        (true, true, false) => WriteTarget::Both,
        (false, true, false) => WriteTarget::Ram,
    }
}

/// Whether the keyboard scanner and the joystick buffers are enabled.
#[must_use]
pub const fn scan_enabled(port1: u8) -> bool {
    port1 & p1::KEYBOARD_N == 0
}

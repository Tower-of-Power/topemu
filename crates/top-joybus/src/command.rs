// SPDX-License-Identifier: MPL-2.0
//! Command bytes and device identifiers (`doc-verified` \[1]).

/// Device identifiers of the info command, as the page prints them. The
/// order of the two bytes on the wire is re-read by ticket JOY-01.
pub mod identifier {
    pub const CONTROLLER: u16 = 0x0500;
    pub const VOICE_UNIT: u16 = 0x0001;
    pub const MOUSE: u16 = 0x0200;
    pub const KEYBOARD: u16 = 0x0002;
    pub const EEPROM_4K: u16 = 0x0080;
    pub const EEPROM_16K: u16 = 0x00c0;
    pub const CLOCK: u16 = 0x0010;
}

/// First transmitted byte of a transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Command {
    Info = 0x00,
    ControllerState = 0x01,
    ReadPak = 0x02,
    WritePak = 0x03,
    ReadEeprom = 0x04,
    WriteEeprom = 0x05,
    ClockInfo = 0x06,
    ReadClock = 0x07,
    WriteClock = 0x08,
    Reset = 0xff,
}

impl Command {
    /// The command a byte names, when it is a documented one.
    #[must_use]
    pub const fn decode(byte: u8) -> Option<Self> {
        match byte {
            0x00 => Some(Self::Info),
            0x01 => Some(Self::ControllerState),
            0x02 => Some(Self::ReadPak),
            0x03 => Some(Self::WritePak),
            0x04 => Some(Self::ReadEeprom),
            0x05 => Some(Self::WriteEeprom),
            0x06 => Some(Self::ClockInfo),
            0x07 => Some(Self::ReadClock),
            0x08 => Some(Self::WriteClock),
            0xff => Some(Self::Reset),
            _ => None,
        }
    }

    /// Bytes sent, the command byte included.
    #[must_use]
    pub const fn sent(self) -> usize {
        match self {
            Self::Info | Self::ControllerState | Self::ClockInfo | Self::Reset => 1,
            Self::ReadEeprom | Self::ReadClock => 2,
            Self::ReadPak => 3,
            Self::WriteEeprom | Self::WriteClock => 10,
            Self::WritePak => 35,
        }
    }

    /// Bytes received.
    #[must_use]
    pub const fn received(self) -> usize {
        match self {
            Self::WritePak | Self::WriteEeprom | Self::WriteClock => 1,
            Self::Info | Self::ClockInfo | Self::Reset => 3,
            Self::ControllerState => 4,
            Self::ReadEeprom => 8,
            Self::ReadClock => 9,
            Self::ReadPak => 33,
        }
    }
}

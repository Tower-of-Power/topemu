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

/// Third byte of the info answer of a controller (`doc-verified` \[1]).
pub mod controller_status {
    /// A pak is present and has been announced.
    pub const PAK: u8 = 1;
    /// No pak is present.
    pub const NO_PAK: u8 = 2;
    /// A pak was inserted since the last info command. The answer after it
    /// is [`PAK`], and only then do pak reads and writes work.
    pub const PAK_INSERTED: u8 = 3;
    /// The last pak command had a wrong address check.
    pub const CHECK_ERROR: u8 = 4;
}

/// Status byte of an EEPROM: a write is still being stored, which takes up
/// to 6 milliseconds (`doc-verified` \[1]).
pub const EEPROM_BUSY: u8 = 0x80;

/// Status byte of the cartridge clock (`doc-verified` \[1]).
pub mod clock_status {
    pub const STOPPED: u8 = 0x80;
    pub const CRYSTAL_FAILURE: u8 = 0x02;
    pub const BATTERY_FAILURE: u8 = 0x01;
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
    /// Keyboard state.
    ReadKeyboard = 0x13,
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
            0x13 => Some(Self::ReadKeyboard),
            0xff => Some(Self::Reset),
            _ => None,
        }
    }

    /// Bytes sent, the command byte included.
    #[must_use]
    pub const fn sent(self) -> usize {
        match self {
            Self::Info | Self::ControllerState | Self::ClockInfo | Self::Reset => 1,
            Self::ReadEeprom | Self::ReadClock | Self::ReadKeyboard => 2,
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
            Self::ReadKeyboard => 7,
            Self::ReadEeprom => 8,
            Self::ReadClock => 9,
            Self::ReadPak => 33,
        }
    }
}

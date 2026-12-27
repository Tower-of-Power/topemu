// SPDX-License-Identifier: MPL-2.0
//! Maple frame header, addresses, commands and the DMA command table entry.
//!
//! ## Command table entry
//!
//! The table the program builds in main memory is a list of entries. Each
//! entry is an instruction word, a receive-buffer address word, and the
//! frame to send. Official \[1] §5.1.1.
//!
//! | Bits of the instruction word | Field |
//! |---|---|
//! | 31 | End of table after this entry |
//! | 17..16 | Port (0 to 3) |
//! | 10..8 | Pattern: 0 normal frame, 2 light-gun mode, 3 reset, 4 light-gun return, 7 no operation |
//! | 7..0 | Number of additional words of the frame to send |
//!
//! Entries with a pattern other than 0 have no address word and no frame.
//! Consensus \[3]; \[1] says only that the length has no meaning in them. The
//! light-gun entry must also carry the end bit. Official \[1] §5.1.1.
//! References are those of the crate header.

/// Largest count of additional words a frame can announce.
pub const MAX_PAYLOAD_WORDS: usize = 255;

/// The word the transport stores when no device answers.
pub const NO_RESPONSE_WORD: u32 = 0xFFFF_FFFF;

/// A Maple bus address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Address(pub u8);

impl Address {
    /// Main-device bit.
    pub const MAIN: u8 = 0x20;
    /// Mask of the five expansion-socket bits.
    pub const SOCKETS: u8 = 0x1F;

    /// The host's address on `port` (0 to 3).
    #[must_use]
    pub const fn host(port: u8) -> Self {
        Self((port & 3) << 6)
    }

    /// The main device on `port` (0 to 3).
    #[must_use]
    pub const fn main(port: u8) -> Self {
        Self(((port & 3) << 6) | Self::MAIN)
    }

    /// The sub-device in `socket` (0 to 4) of the main device on `port`.
    #[must_use]
    pub const fn socket(port: u8, socket: u8) -> Self {
        Self(((port & 3) << 6) | (1 << (socket % 5)))
    }

    /// Port number, 0 to 3.
    #[must_use]
    pub const fn port(self) -> u8 {
        self.0 >> 6
    }

    /// Whether the main-device bit is set.
    #[must_use]
    pub const fn is_main(self) -> bool {
        self.0 & Self::MAIN != 0
    }

    /// The expansion-socket bits.
    #[must_use]
    pub const fn sockets(self) -> u8 {
        self.0 & Self::SOCKETS
    }

    /// The index of the single socket addressed, if exactly one bit is set
    /// and the main-device bit is clear.
    #[must_use]
    pub const fn socket_index(self) -> Option<u8> {
        let bits = self.sockets();
        if self.is_main() || bits.count_ones() != 1 {
            None
        } else {
            // A `u8` has at most 8 trailing zeros, so the value fits.
            Some(bits.trailing_zeros().to_le_bytes()[0])
        }
    }
}

/// Maple commands and replies. The byte is signed in the specification;
/// error replies are negative. Codes 15 (microphone control) and 17 (camera
/// control) also exist; they belong to devices that are not modelled yet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Command {
    /// Host: ask for the device status.
    DeviceRequest = 1,
    /// Host: ask for the extended device status.
    AllStatusRequest = 2,
    /// Host: reset the device.
    DeviceReset = 3,
    /// Host: shut the device down.
    DeviceKill = 4,
    /// Device: device status.
    DeviceStatus = 5,
    /// Device: extended device status.
    DeviceAllStatus = 6,
    /// Device: acknowledge, no data.
    DeviceReply = 7,
    /// Device: data transfer.
    DataTransfer = 8,
    /// Host: read the condition of a function.
    GetCondition = 9,
    /// Host: read the media information of a storage function.
    GetMediaInfo = 10,
    /// Host: read a block.
    BlockRead = 11,
    /// Host: write a block (or a phase of one).
    BlockWrite = 12,
    /// Host: complete a block write and report its result.
    GetLastError = 13,
    /// Host: set the condition of a function.
    SetCondition = 14,
    /// Device: LCD write error (`-6`, US VMU firmware).
    LcdError = 0xFA,
    /// Device: file error (`-5`).
    FileError = 0xFB,
    /// Device: send the request again (`-4`).
    RequestResend = 0xFC,
    /// Device: command not known (`-3`).
    UnknownCommand = 0xFD,
    /// Device: function not supported (`-2`).
    FunctionNotSupported = 0xFE,
    /// Transport: nothing answered (`-1`).
    NoResponse = 0xFF,
}

impl Command {
    /// Decodes a command byte. Codes outside the table give `None`; a device
    /// answers them with [`Command::UnknownCommand`].
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            1 => Self::DeviceRequest,
            2 => Self::AllStatusRequest,
            3 => Self::DeviceReset,
            4 => Self::DeviceKill,
            5 => Self::DeviceStatus,
            6 => Self::DeviceAllStatus,
            7 => Self::DeviceReply,
            8 => Self::DataTransfer,
            9 => Self::GetCondition,
            10 => Self::GetMediaInfo,
            11 => Self::BlockRead,
            12 => Self::BlockWrite,
            13 => Self::GetLastError,
            14 => Self::SetCondition,
            0xFA => Self::LcdError,
            0xFB => Self::FileError,
            0xFC => Self::RequestResend,
            0xFD => Self::UnknownCommand,
            0xFE => Self::FunctionNotSupported,
            0xFF => Self::NoResponse,
            _ => return None,
        })
    }

    /// The command byte.
    #[must_use]
    pub const fn to_byte(self) -> u8 {
        self as u8
    }
}

/// The first word of a frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    /// Raw command byte (kept raw so an unknown code survives a round trip).
    pub command: u8,
    /// Recipient address.
    pub recipient: Address,
    /// Sender address.
    pub sender: Address,
    /// Number of additional words.
    pub words: u8,
}

impl Header {
    /// Decodes a header from the little-endian word in memory.
    #[must_use]
    pub const fn from_word(word: u32) -> Self {
        let [command, recipient, sender, words] = word.to_le_bytes();
        Self {
            command,
            recipient: Address(recipient),
            sender: Address(sender),
            words,
        }
    }

    /// Encodes the header as the little-endian word in memory.
    #[must_use]
    pub const fn to_word(self) -> u32 {
        u32::from_le_bytes([self.command, self.recipient.0, self.sender.0, self.words])
    }

    /// The header of a reply to this request: addresses exchanged.
    #[must_use]
    pub const fn reply(self, command: Command, words: u8) -> Self {
        Self {
            command: command.to_byte(),
            recipient: self.sender,
            sender: self.recipient,
            words,
        }
    }
}

/// Pattern field of a command table entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TablePattern {
    /// Send the frame that follows and store the reply.
    Normal,
    /// Put the port into light-gun mode.
    LightGun,
    /// Reset the port.
    Reset,
    /// Leave light-gun mode.
    LightGunReturn,
    /// No operation.
    Nop,
    /// A pattern the documentation does not define (1, 5 or 6). What the
    /// transport does with it is not known (U-5271).
    Undefined(u8),
}

/// The instruction word of a command table entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TableEntry(pub u32);

impl TableEntry {
    /// Whether the table ends after this entry.
    #[must_use]
    pub const fn is_last(self) -> bool {
        self.0 & 0x8000_0000 != 0
    }

    /// Port number, 0 to 3.
    #[must_use]
    pub const fn port(self) -> u8 {
        self.0.to_le_bytes()[2] & 3
    }

    /// Pattern field.
    #[must_use]
    pub const fn pattern(self) -> TablePattern {
        match self.0.to_le_bytes()[1] & 7 {
            0 => TablePattern::Normal,
            2 => TablePattern::LightGun,
            3 => TablePattern::Reset,
            4 => TablePattern::LightGunReturn,
            7 => TablePattern::Nop,
            other => TablePattern::Undefined(other),
        }
    }

    /// Number of additional words of the frame to send.
    #[must_use]
    pub const fn words(self) -> u8 {
        self.0.to_le_bytes()[0]
    }
}

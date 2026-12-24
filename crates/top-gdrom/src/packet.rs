// SPDX-License-Identifier: MPL-2.0
//! The packet command set.
//!
//! A packet is 12 bytes; byte 0 is the command code. Official \[2] of the
//! crate header, recalled.
//!
//! | Code | Name | Data phase |
//! |---|---|---|
//! | `00` | Test unit | none |
//! | `10` | Request status | to host: up to 10 bytes from a start offset |
//! | `11` | Request mode | to host: up to 32 bytes from a start offset |
//! | `12` | Set mode | from host |
//! | `13` | Request error | to host: 10 bytes (sense key, code, qualifier) |
//! | `14` | Get TOC | to host: 408 bytes; byte 1 bit 0 selects the area |
//! | `15` | Request session | to host: 6 bytes |
//! | `16` | Open tray | none |
//! | `20` | Play CD-DA | none |
//! | `21` | Seek | none |
//! | `22` | Scan | none |
//! | `30` | Read | to host: sectors |
//! | `31` | Read with pre-seek | to host: sectors |
//! | `40` | Get subcode | to host |
//! | `70`, `71` | Disc check pair used by the boot ROM | U-5260 |
//!
//! Common fields: multi-byte values are most significant byte first.
//! Request status, request mode and set mode carry the start offset in
//! byte 2 and the length in byte 4. Get TOC and get subcode carry the
//! allocation length in bytes 3..4. Read carries the start position in
//! bytes 2..4 (a frame address, or minutes / seconds / frames when byte 1
//! bit 0 is set) and the sector count in bytes 8..10; byte 1 also selects
//! the expected sector type (bits 3..1) and which parts of the sector are
//! returned (bits 7..4: header, subheader, data, other). Recalled; plan
//! ticket R-05 re-reads every field before the packet layer is written.

/// Length of a packet in bytes.
pub const PACKET_LEN: usize = 12;

/// A packet command code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PacketCommand {
    /// Test unit ready.
    TestUnit,
    /// Request status.
    RequestStatus,
    /// Request mode.
    RequestMode,
    /// Set mode.
    SetMode,
    /// Request error.
    RequestError,
    /// Get the table of contents of one area.
    GetToc,
    /// Request session information.
    RequestSession,
    /// Open the tray.
    OpenTray,
    /// Play CD-DA.
    Play,
    /// Seek.
    Seek,
    /// Scan.
    Scan,
    /// Read sectors.
    Read,
    /// Read sectors with a pre-seek position.
    Read2,
    /// Get subcode.
    GetSubcode,
    /// One of the two disc check packets (U-5260).
    DiscCheck(u8),
}

impl PacketCommand {
    /// Decodes byte 0 of a packet. Other codes are rejected by the drive
    /// with an illegal-request sense key.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            0x00 => Self::TestUnit,
            0x10 => Self::RequestStatus,
            0x11 => Self::RequestMode,
            0x12 => Self::SetMode,
            0x13 => Self::RequestError,
            0x14 => Self::GetToc,
            0x15 => Self::RequestSession,
            0x16 => Self::OpenTray,
            0x20 => Self::Play,
            0x21 => Self::Seek,
            0x22 => Self::Scan,
            0x30 => Self::Read,
            0x31 => Self::Read2,
            0x40 => Self::GetSubcode,
            0x70 | 0x71 => Self::DiscCheck(byte),
            _ => return None,
        })
    }
}

/// Whether a get-TOC packet asks for the high-density area.
#[must_use]
pub const fn toc_selects_high_density(packet: &[u8; PACKET_LEN]) -> bool {
    packet[1] & 1 != 0
}

/// The 24-bit value in bytes `at..at + 3` of a packet, most significant
/// byte first. `at` must be at most 9.
#[must_use]
pub const fn field24(packet: &[u8; PACKET_LEN], at: usize) -> u32 {
    u32::from_be_bytes([0, packet[at], packet[at + 1], packet[at + 2]])
}

/// The 16-bit value in bytes `at..at + 2` of a packet, most significant
/// byte first. `at` must be at most 10.
#[must_use]
pub const fn field16(packet: &[u8; PACKET_LEN], at: usize) -> u16 {
    u16::from_be_bytes([packet[at], packet[at + 1]])
}

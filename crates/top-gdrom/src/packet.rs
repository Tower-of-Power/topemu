// SPDX-License-Identifier: MPL-2.0
//! The packet command set.
//!
//! A packet is 12 bytes; byte 0 is the command code. Official \[2] §8 of
//! the crate header, pp. 39–75 and appendix I, except the disc check
//! pair (quirk 17). Opcodes are hexadecimal. Sizes include reply headers
//! and are maxima before clipping to the packet allocation length.
//! Emulator comparisons below are `single-source` for each named model.
//!
//! | Code | Name | Data phase |
//! |---|---|---|
//! | `00` | Test unit | none |
//! | `10` | Request status | to host: up to 10 bytes from a start offset |
//! | `11` | Request mode | to host: up to 32 bytes from a start offset |
//! | `12` | Set mode | from host, byte 4 gives the transfer length |
//! | `13` | Request error | to host: 10 bytes (sense key, code, qualifier) |
//! | `14` | Get TOC | to host: 408 bytes; byte 1 bit 0 selects the area |
//! | `15` | Request session | to host: 6 bytes for session in byte 2 |
//! | `16` | Open tray | none |
//! | `20` | Play CD-DA | none |
//! | `21` | Seek | none |
//! | `22` | Scan | none |
//! | `30` | Read | to host: sectors |
//! | `31` | Read with pre-seek | to host: sectors |
//! | `40` | Get subcode | to host: format in byte 1, 100, 14 or 24 bytes |
//! | `70` | First half of the disc check of the boot ROM | none (U-5260) |
//! | `71` | Second half | to host: 1012 bytes (U-5260) |
//!
//! Common fields: multi-byte values are most significant byte first.
//! Request status, request mode and set mode carry the start offset, always
//! even, in byte 2 and the length in byte 4; request error and request
//! session have the length in byte 4 too. Get TOC and get subcode carry the
//! allocation length in bytes 3..4. The start position of a read is in
//! bytes 2..4, as a frame address, or as minutes / seconds / frames when
//! byte 1 bit 0 is set. The read packet has its sector count in bytes
//! 8..10; the other one has it in bytes 6..7 and the pre-read position in
//! bytes 8..10. Play and seek have a parameter type in byte 1 bits 2..0:
//! 1 frame address, 2 minutes / seconds / frames, and for play 7, go on;
//! for seek 3, stop, and 4, pause.
//!
//! ## Replies and side effects
//!
//! An allocation is a ceiling. Stop at the end of valid data even if the
//! host offers more. Zero allocation or transfer length means no payload.
//! The TOC diagram gives bytes 3–4 despite the text naming only byte 4.
//! Both Flycast and MAME read both bytes (\[4]\[6], also \[2] p. 53).
//!
//! - **Test unit** reports readiness by status. A drive still becoming
//!   ready can report NOT READY. **Open tray** invalidates the TOC and
//!   session information (pp. 41, 59, quirk 7).
//! - **Status** (pp. 42–45) gives mechanism state in byte 0, format and
//!   remaining repeats in the two nibbles of byte 1, then Q control/ADR,
//!   binary track and index, and the 24-bit FAD in bytes 5–7. Byte 8 is
//!   the retry count, cleared on read. Byte 9 is zero. This differs from
//!   the configured retry limit in [`crate::modes`]. Flycast fixes index
//!   at 1 and retries at zero (\[4]). The FAD is undefined while busy.
//! - **Request/set mode** use the same 32-byte layout (pp. 46–50).
//!   Only bytes 2, 4–6 and 9 contain writable settings. Flycast always
//!   reports maximum speed on readback (\[4]). Actual support for optional
//!   speeds depends on the drive (U-5261).
//! - **Error** (pp. 51–52) starts with `F0`, zero, sense key in the low
//!   nibble, zero. Bytes 4–7 give command information, by default the
//!   failing FAD. Bytes 8–9 give ASC and ASCQ. For example, no medium
//!   gives key/ASC/ASCQ `2/3A/00`, a bad address `5/21/00` and a failed
//!   TOC read `2/57/00` (appendix I). Flycast zeros the information
//!   field (\[4]). For TOC and session layouts see quirks 10 and 19.
//! - **Play** takes start and end at bytes 2–4 and 8–10. Zero end runs
//!   to lead-out. Byte 6's low nibble counts extra plays, `F` indefinitely.
//!   **Seek** uses bytes 2–4 for a position. **Scan** uses byte 2 bit 0
//!   for reverse and byte 3 to select 2×, 5×, 9× or 16× at thresholds
//!   0, 3, 6 and 10 (pp. 60–65).
//! - **Read** returns the contiguous fields selected by byte 1 (see
//!   [`crate::sector`], pp. 66–71). For `31`, validate both addresses.
//!   A read failure at a valid pre-read position belongs to the later
//!   read of that position. The pre-read contributes no payload now.
//! - **Subcode** (pp. 72–75) begins with a reserved byte, audio status
//!   and a two-byte total length. Format 0 adds 96 raw bytes. Format 1
//!   for ADR 1 adds control/ADR, track, index, relative frame count
//!   (three bytes), zero and absolute FAD (three bytes). Audio results
//!   `13` and `14` are reported once, then `15`. Formats 2 and 3 give
//!   catalogue number and recording code respectively. Byte 4 echoes
//!   the format and byte 8 bit 7 indicates validity. Absence clears
//!   that bit. Ignore invalid text (U-5262).

/// Length of a packet in bytes.
pub const PACKET_LEN: usize = 12;

/// Audio status of the subcode reply: playing.
pub const AUDIO_PLAYING: u8 = 0x11;
/// Audio status: paused.
pub const AUDIO_PAUSED: u8 = 0x12;
/// Audio status: the range was played to its end. Reported once.
pub const AUDIO_ENDED: u8 = 0x13;
/// Audio status: playing stopped with an error. Reported once.
pub const AUDIO_FAILED: u8 = 0x14;
/// Audio status: nothing to report.
pub const AUDIO_NONE: u8 = 0x15;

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
    /// The packet that opens the disc check (U-5260).
    CheckStart,
    /// The packet that ends the disc check (U-5260).
    CheckResult,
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
            0x70 => Self::CheckStart,
            0x71 => Self::CheckResult,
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

/// The frame address in bytes `at..at + 3` of a packet, written as a frame
/// address or as binary minutes, seconds and frames. `at` must be at most 9.
/// `None` for seconds past 59 or frames past 74.
#[must_use]
pub const fn address(packet: &[u8; PACKET_LEN], at: usize, msf: bool) -> Option<u32> {
    if !msf {
        return Some(field24(packet, at));
    }
    let (seconds, frames) = (packet[at + 1], packet[at + 2]);
    if seconds > 59 || frames > 74 {
        return None;
    }
    Some((packet[at] as u32 * 60 + seconds as u32) * 75 + frames as u32)
}

// SPDX-License-Identifier: MPL-2.0
//! Task file registers, their bit fields and the register state.
//!
//! ## ATA commands
//!
//! Official \[2] §§3.3–5, pp. 10–25 and the continuation of table 3.5
//! on p. 26. The packet command has its own completion protocol (see
//! the crate header). Opcodes and register values below are hexadecimal.
//!
//! | Command | Result |
//! |---|---|
//! | `00` NOP | Terminate the current command, see quirk 5 |
//! | `08` Soft reset | Wait for BSY to clear, see quirks 4–5 |
//! | `90` Diagnostic | Interrupt with result in Error, `01` for success |
//! | `A0` Packet | Request six words through Data |
//! | `A1` Identify | PIO input, 80 bytes, last word ends the command |
//! | `EF` Set features | Select a transfer mode with Features `83` and Sector Count |
//!
//! For `EF`, Sector Count bits 7–3 select default PIO (0), flow-controlled
//! PIO (1), single-word DMA (2) or multiword DMA (4). Bits 2–0 carry the
//! mode number. The PIO and DMA settings are independent. For packet
//! reads `30` and `31` the host chooses between them with Features bit 0.
//!
//! In `A1`, bytes 0–2 identify manufacturer, model and version. Three
//! 16-byte ASCII fields at decimal offsets 16, 32 and 48 name the maker,
//! model and firmware. The other bytes are reserved. These are separate
//! from the shorter mode strings. Flycast also transfers 80 bytes \[4].
//! MAME begins the maker, model and firmware strings at words 8, 16
//! and 24 respectively. Its version `6.42` occupies bytes 48–51
//! (`single-source` \[6]). Real drive values remain unknown (U-5262).
//!
//! ## Status register
//!
//! | Bit | Name | Meaning |
//! |---|---|---|
//! | 7 | BSY | The drive owns the task file |
//! | 6 | DRDY | Ready for an ATA command |
//! | 5 | DF | Drive fault |
//! | 4 | DSC | Seek complete |
//! | 3 | DRQ | Data request: the data register is ready |
//! | 2 | CORR | Correctable error occurred |
//! | 0 | CHECK | Error: read the error register |
//!
//! ## Interrupt reason register
//!
//! | Bit | Name | Meaning |
//! |---|---|---|
//! | 1 | IO | Direction of the transfer: 1 to the host |
//! | 0 | `CoD` | 1 command or message, 0 data |
//!
//! ## Error register
//!
//! Bits 7..4 sense key, bit 3 media change requested, bit 2 command
//! aborted, bit 1 end of media, bit 0 illegal length.
//!
//! ## Device control register
//!
//! Bit 2 software reset, bit 1 interrupt disable.
//!
//! Register bits are official \[1] §8.4.4 and \[2] §3.4 of the crate header. The
//! software reset bit is documented as not used; programs send the ATA
//! command instead.

use top_state::{pod_enum, pod_struct};

use crate::packet::PACKET_LEN;

/// Status: the drive owns the task file.
pub const STATUS_BSY: u8 = 0x80;
/// Status: ready for an ATA command.
pub const STATUS_DRDY: u8 = 0x40;
/// Status: drive fault.
pub const STATUS_DF: u8 = 0x20;
/// Status: seek complete.
pub const STATUS_DSC: u8 = 0x10;
/// Status: data request.
pub const STATUS_DRQ: u8 = 0x08;
/// Status: correctable error occurred.
pub const STATUS_CORR: u8 = 0x04;
/// Status: error.
pub const STATUS_CHECK: u8 = 0x01;

/// Interrupt reason: transfer towards the host.
pub const REASON_IO: u8 = 0x02;
/// Interrupt reason: command or message phase.
pub const REASON_COD: u8 = 0x01;

/// Error: media change requested.
pub const ERROR_MCR: u8 = 0x08;
/// Error: command aborted.
pub const ERROR_ABRT: u8 = 0x04;
/// Error: end of media.
pub const ERROR_EOMF: u8 = 0x02;
/// Error: illegal length.
pub const ERROR_ILI: u8 = 0x01;

/// Device control: software reset.
pub const CONTROL_SRST: u8 = 0x04;
/// Device control: interrupt disable.
pub const CONTROL_NIEN: u8 = 0x02;

/// Features: use DMA for the data phase of the next packet.
pub const FEATURES_DMA: u8 = 0x01;

/// A task file register, decoded from an offset inside the drive block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    /// Alternate status (read) / device control (write), offset `18`.
    AlternateStatus,
    /// Data, offset `80`.
    Data,
    /// Error (read) / features (write), offset `84`.
    ErrorFeatures,
    /// Interrupt reason (read) / sector count (write), offset `88`.
    ReasonCount,
    /// Sector number: drive status and disc format, offset `8C`.
    SectorNumber,
    /// Byte count low, offset `90`.
    ByteCountLow,
    /// Byte count high, offset `94`.
    ByteCountHigh,
    /// Drive select, offset `98`.
    DriveSelect,
    /// Status (read) / command (write), offset `9C`.
    StatusCommand,
}

impl Register {
    /// Decodes an offset from the start of the drive block. Offsets that
    /// select no register give `None`.
    #[must_use]
    pub const fn from_offset(offset: u32) -> Option<Self> {
        Some(match offset & !3 {
            0x18 => Self::AlternateStatus,
            0x80 => Self::Data,
            0x84 => Self::ErrorFeatures,
            0x88 => Self::ReasonCount,
            0x8C => Self::SectorNumber,
            0x90 => Self::ByteCountLow,
            0x94 => Self::ByteCountHigh,
            0x98 => Self::DriveSelect,
            0x9C => Self::StatusCommand,
            _ => return None,
        })
    }
}

/// ATA commands the drive accepts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AtaCommand {
    /// No operation: aborts the command in progress.
    Nop,
    /// Software reset.
    SoftReset,
    /// Execute drive diagnostic.
    ExecuteDiagnostic,
    /// Packet command: a 12-byte packet follows through the data register.
    Packet,
    /// Identify device: 80 bytes of identification through the data
    /// register.
    IdentifyDevice,
    /// Set features: transfer mode from the sector count register.
    SetFeatures,
}

impl AtaCommand {
    /// Decodes a command byte. Other codes are aborted by the drive.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            0x00 => Self::Nop,
            0x08 => Self::SoftReset,
            0x90 => Self::ExecuteDiagnostic,
            0xA0 => Self::Packet,
            0xA1 => Self::IdentifyDevice,
            0xEF => Self::SetFeatures,
            _ => return None,
        })
    }
}

/// Drive status, the low four bits of the sector number register.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum DriveStatus {
    /// Busy: changing state.
    Busy = 0,
    /// Paused.
    Pause = 1,
    /// Standby: the disc is not spinning.
    Standby = 2,
    /// Playing CD-DA.
    Play = 3,
    /// Seeking.
    Seek = 4,
    /// Scanning.
    Scan = 5,
    /// The lid is open.
    Open = 6,
    /// No disc.
    #[default]
    NoDisc = 7,
    /// Read retry.
    Retry = 8,
    /// The table of contents could not be read.
    Error = 9,
}

pod_enum!(DriveStatus: u8 {
    Busy = 0, Pause = 1, Standby = 2, Play = 3, Seek = 4, Scan = 5, Open = 6, NoDisc = 7,
    Retry = 8, Error = 9,
});

/// Disc format, the high four bits of the sector number register.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum DiscFormat {
    /// CD-DA.
    #[default]
    CdDa = 0x0,
    /// CD-ROM.
    CdRom = 0x1,
    /// CD-ROM XA (the format of a MIL-CD).
    CdRomXa = 0x2,
    /// CD-i.
    CdI = 0x3,
    /// GD-ROM.
    GdRom = 0x8,
}

pod_enum!(DiscFormat: u8 { CdDa = 0, CdRom = 1, CdRomXa = 2, CdI = 3, GdRom = 8 });

/// The sector number register value for a drive status and a disc format.
#[must_use]
pub const fn sector_number(status: DriveStatus, format: DiscFormat) -> u8 {
    ((format as u8) << 4) | status as u8
}

/// The task file and the packet being received.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GdRomState {
    /// Status register.
    pub status: u8,
    /// Error register.
    pub error: u8,
    /// Features register.
    pub features: u8,
    /// Interrupt reason register.
    pub reason: u8,
    /// Sector count register as last written.
    pub sector_count: u8,
    /// Byte count, low and high registers.
    pub byte_count: u16,
    /// Drive select register.
    pub drive_select: u8,
    /// Device control register.
    pub control: u8,
    /// Level of the drive's interrupt line before the device control mask.
    pub interrupt: bool,
    /// Packet bytes received so far.
    pub packet: [u8; PACKET_LEN],
    /// How many packet bytes were received.
    pub packet_fill: u8,
}

pod_struct!(GdRomState {
    1 => status: u8,
    2 => error: u8,
    3 => features: u8,
    4 => reason: u8,
    5 => sector_count: u8,
    6 => byte_count: u16,
    7 => drive_select: u8,
    8 => control: u8,
    9 => interrupt: bool,
    10 => packet: [u8; PACKET_LEN],
    11 => packet_fill: u8 => 0..13,
});

impl GdRomState {
    /// The task file after a reset (quirk 4 of the crate header).
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            status: 0,
            error: 0x01,
            features: 0,
            reason: 0x01,
            sector_count: 0x01,
            byte_count: 0xEB14,
            drive_select: 0,
            control: 0,
            interrupt: false,
            packet: [0; PACKET_LEN],
            packet_fill: 0,
        }
    }

    /// Whether the interrupt reaches the system chip: the line is asserted
    /// and the device control register does not disable it.
    #[must_use]
    pub const fn interrupt_out(&self) -> bool {
        self.interrupt && self.control & CONTROL_NIEN == 0
    }
}

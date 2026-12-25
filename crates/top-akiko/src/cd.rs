// SPDX-License-Identifier: MPL-2.0
//! Names of the CD host interface and the packet rules of the drive.
//!
//! The behaviour behind them is in the crate header: the register map,
//! the buffers in Chip RAM and the drive protocol. The interface itself is
//! tickets K-4 to K-8 of the plan.

/// Register offsets from [`crate::BASE`].
pub mod offset {
    /// Interrupt requests, long, read only.
    pub const INTERRUPT_REQUEST: u8 = 0x04;
    /// Interrupt enables, long.
    pub const INTERRUPT_ENABLE: u8 = 0x08;
    /// Base address of the sixteen sector slots, long, write only.
    pub const SECTOR_BASE: u8 = 0x10;
    /// Base address of the command page, long, write only.
    pub const PAGE_BASE: u8 = 0x14;
    /// Subcode position when read; a write clears the subcode request.
    pub const SUBCODE_POSITION: u8 = 0x18;
    /// Position in the command ring, byte, read only.
    pub const COMMAND_POSITION: u8 = 0x19;
    /// Position in the reply ring, byte, read only.
    pub const REPLY_POSITION: u8 = 0x1A;
    /// End of the command ring, byte, write only.
    pub const COMMAND_END: u8 = 0x1D;
    /// End of the reply ring, byte, write only.
    pub const REPLY_END: u8 = 0x1F;
    /// Free sector slots, word.
    pub const SECTOR_SLOTS: u8 = 0x20;
    /// Control flags, long.
    pub const CONTROL: u8 = 0x24;
    /// Command and reply bytes without DMA, byte.
    pub const DATA_PORT: u8 = 0x28;
    /// I²C levels, byte.
    pub const I2C_LEVELS: u8 = 0x30;
    /// I²C directions, byte.
    pub const I2C_DIRECTIONS: u8 = 0x32;
}

/// Bits of the interrupt request and enable registers.
pub mod interrupt {
    /// A subcode buffer was filled.
    pub const SUBCODE: u32 = 1 << 31;
    /// The drive can take a command byte at the data port.
    pub const DATA_PORT_WRITE: u32 = 1 << 30;
    /// The drive has a reply byte for the data port.
    pub const DATA_PORT_READ: u32 = 1 << 29;
    /// The reply ring reached its end position.
    pub const REPLY_DONE: u32 = 1 << 28;
    /// The command ring reached its end position.
    pub const COMMAND_DONE: u32 = 1 << 27;
    /// A sector slot was filled.
    pub const SECTOR: u32 = 1 << 26;
    /// Sector data was lost.
    pub const OVERFLOW: u32 = 1 << 25;
    /// Bits of the enable register that exist (`WinUAE`, Minimig; MAME keeps
    /// all 32).
    pub const ENABLE_MASK: u32 = 0xFF00_0000;
}

/// Bits of the control register.
pub mod control {
    /// Subcode is written to Chip RAM.
    pub const SUBCODE_DMA: u32 = 1 << 31;
    /// Commands are read from the command ring.
    pub const COMMAND_DMA: u32 = 1 << 30;
    /// Replies are written to the reply ring.
    pub const REPLY_DMA: u32 = 1 << 29;
    /// Set by software while it reads sectors; effect not known.
    pub const ACCESS_MODE: u32 = 1 << 28;
    /// Sector slots can be filled.
    pub const SECTOR_DMA: u32 = 1 << 27;
    /// The sector data path runs.
    pub const ENABLE: u32 = 1 << 26;
    /// Data mode; effect not known.
    pub const RAW: u32 = 1 << 25;
    /// Data mode; effect not known.
    pub const BYTE_ORDER: u32 = 1 << 24;
    /// The vertical count of the interface adapter runs at 60 Hz.
    pub const COUNT_60_HZ: u32 = 1 << 23;
    /// Bits that exist.
    pub const MASK: u32 = 0xFF80_0000;
}

/// Bits of a sector base address that exist.
pub const SECTOR_BASE_MASK: u32 = 0x00FF_F000;
/// Bits of a command page address that exist.
pub const PAGE_BASE_MASK: u32 = 0x00FF_FC00;
/// The reply ring in the command page.
pub const REPLY_RING: u32 = 0x000;
/// The two subcode buffers in the command page.
pub const SUBCODE_BUFFERS: u32 = 0x100;
/// The command ring in the command page.
pub const COMMAND_RING: u32 = 0x200;
/// Bytes from one sector slot to the next.
pub const SECTOR_SLOT_BYTES: u32 = 0x1000;

/// Bytes of a command without its checksum, from the low four bits of the
/// first byte. `None` is a code the drive answers with an error.
#[must_use]
pub const fn command_length(first: u8) -> Option<u8> {
    Some(match first & 0x0F {
        0x0 | 0x2 | 0x3 | 0x6 | 0x7 | 0x9 => 1,
        0x1 | 0x5 | 0xA => 2,
        0x4 => 12,
        0x8 => 4,
        _ => return None,
    })
}

/// The byte that follows a command or a reply. The packet and its checksum
/// add up to `$FF` modulo 256.
#[must_use]
pub fn checksum(packet: &[u8]) -> u8 {
    !packet
        .iter()
        .fold(0, |sum: u8, &byte| sum.wrapping_add(byte))
}

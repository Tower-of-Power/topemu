// SPDX-License-Identifier: MPL-2.0
//! Address decode of the Mono-I board.
//!
//! The map, its evidence and the unknowns are in the crate header. This
//! module turns a 24-bit external address into the device that answers.

use top_mcd212::regs::{Channel, REGISTER_BASE};

/// A processor interrupt input that a board device drives (crate header,
/// quirk 3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InterruptInput {
    /// Latched on an edge; its level is programmed in the processor.
    Int1,
    /// Level 2.
    In2,
    /// Level 4.
    In4,
}

pub const VIDEO_INTERRUPT: InterruptInput = InterruptInput::Int1;
pub const SLAVE_INTERRUPT: InterruptInput = InterruptInput::In2;
pub const CDIC_INTERRUPT: InterruptInput = InterruptInput::In4;

/// Bytes of one DRAM bank on a 1 MB player.
pub const DRAM_BANK_BYTES: u32 = 0x0008_0000;
/// CDIC window (write-up, single source).
pub const CDIC_BASE: u32 = 0x0030_0000;
pub const CDIC_BYTES: u32 = 0x4000;
/// First CDIC register inside its window; the buffers come before it.
pub const CDIC_REGISTERS: u32 = 0x3c00;
/// SLAVE window (write-up, single source): channels A to D at offsets 1, 3,
/// 5 and 7.
pub const SLAVE_BASE: u32 = 0x0031_0000;
pub const SLAVE_BYTES: u32 = 8;
/// Battery RAM window (reference model, single source): one byte per word,
/// on the even addresses.
pub const BATTERY_BASE: u32 = 0x0032_0000;
/// ROM select range of the MCD212.
pub const ROM_BASE: u32 = 0x0040_0000;
pub const ROM_LAST: u32 = 0x004f_fbff;
/// System I/O range that the MCD212 does not acknowledge.
pub const SYSTEM_IO_BASE: u32 = 0x004f_fc00;
/// External address bits.
pub const ADDRESS_MASK: u32 = 0x00ff_ffff;

/// The device selected by an external address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Device {
    /// DRAM bank of `channel`, byte `offset` inside the bank.
    Dram { channel: Channel, offset: u32 },
    /// CDIC byte `offset` (buffers below [`CDIC_REGISTERS`], registers from
    /// it).
    Cdic { offset: u32 },
    /// SLAVE channel 0–3 (A–D). `None` for the even addresses, whose
    /// behaviour is not documented.
    Slave { channel: Option<u8> },
    /// Battery RAM and clock cell `offset`. `None` for the odd addresses,
    /// which the 8-bit part is not connected to.
    Battery { offset: Option<u16> },
    /// System ROM byte `offset` from `0x400000`; the populated size is per
    /// model.
    Rom { offset: u32 },
    /// The range the MCD212 leaves to other devices; nothing is known to
    /// decode there on this board.
    SystemIo { offset: u32 },
    /// MCD212 register block of `channel`, byte `offset` 0–15.
    VideoRegisters { channel: Channel, offset: u32 },
    /// No device: no acknowledge.
    Undriven,
}

/// Decodes an external address. While the MCD212 boot overlay is active the
/// caller must send word reads to the ROM instead; this function does not
/// apply it.
#[must_use]
pub const fn decode(address: u32) -> Device {
    let address = address & ADDRESS_MASK;
    match address {
        0x0000_0000..=0x0007_ffff => Device::Dram {
            channel: Channel::One,
            offset: address,
        },
        0x0020_0000..=0x0027_ffff => Device::Dram {
            channel: Channel::Two,
            offset: address - 0x0020_0000,
        },
        0x0030_0000..=0x0030_3fff => Device::Cdic {
            offset: address - CDIC_BASE,
        },
        0x0031_0000..=0x0031_0007 => Device::Slave {
            channel: if address & 1 == 0 {
                None
            } else {
                Some(((address >> 1) & 3) as u8)
            },
        },
        0x0032_0000..=0x0032_3fff => Device::Battery {
            offset: if address & 1 == 0 {
                Some(((address >> 1) & 0x1fff) as u16)
            } else {
                None
            },
        },
        0x0040_0000..=0x004f_fbff => Device::Rom {
            offset: address - ROM_BASE,
        },
        0x004f_fc00..=0x004f_ffdf => Device::SystemIo {
            offset: address - SYSTEM_IO_BASE,
        },
        0x004f_ffe0..=0x004f_ffff => match Channel::of_address(address) {
            Some(channel) => Device::VideoRegisters {
                channel,
                offset: address & 0xf,
            },
            None => Device::Undriven,
        },
        _ => Device::Undriven,
    }
}

/// First address of the MCD212 register file, re-exported for the bus
/// decode.
pub const VIDEO_REGISTERS: u32 = REGISTER_BASE;

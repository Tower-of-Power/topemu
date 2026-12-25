// SPDX-License-Identifier: MPL-2.0
//! Physical address decode, interrupt sources and DMA channels (crate
//! header, "Memory map", "Interrupts" and "DMA channels").

/// First address of RAM.
pub const RAM_BASE: u32 = 0;
/// Each of the four RAM banks answers inside its own window of this size.
pub const BANK_WINDOW: u32 = 0x0100_0000;
/// Number of RAM banks: two on the board, two in the expansion slot.
pub const BANKS: usize = 4;
/// First address of the frame buffer.
pub const FRAME_BUFFER_BASE: u32 = 0xF000_0000;
/// Size of the frame buffer in bytes.
pub const FRAME_BUFFER_BYTES: usize = 1024 * 1024;
/// First address of the ROM.
pub const ROM_BASE: u32 = 0xFFC0_0000;
/// Size of the ROM image in bytes.
pub const ROM_BYTES: usize = 4 * 1024 * 1024;

/// A device block with registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    /// Registers of the video controller.
    Video,
    /// Colour table, four bytes for each entry.
    ColourTable,
    /// Input and output space of the expansion bus.
    PciIo,
    /// Address of a configuration cycle.
    PciConfigAddress,
    /// Data of a configuration cycle.
    PciConfigData,
    /// Special cycle (write) and interrupt acknowledge (read).
    PciSpecial,
    /// Registers of the I/O controller itself: interrupts and DMA.
    IoController,
    /// First SCSI controller, a 53C94 where one is fitted.
    Scsi,
    /// Ethernet controller; the console has none.
    Ethernet,
    /// Serial controller, compact addressing.
    SerialCompact,
    /// Serial controller.
    Serial,
    /// Audio codec.
    Audio,
    /// Floppy controller.
    Floppy,
    /// VIA of the Cuda microcontroller, one register every 512 bytes.
    Via,
    /// Second SCSI controller, "MESH".
    ScsiFast,
    /// Ethernet address ROM.
    EthernetRom,
    /// One of the six chip selects of the I/O controller, from 1.
    ChipSelect(u8),
    /// Registers of the memory controller.
    MemoryController,
    /// Flash storage, one byte in the top lane of each word.
    Flash,
}

/// What a physical address selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Region {
    /// RAM, with the byte offset inside the installed RAM: the banks one
    /// after the other.
    Ram(u32),
    /// The window of a bank, where neither the bank nor an alias answers.
    BankHole,
    /// Frame buffer, with the byte offset inside it.
    FrameBuffer(u32),
    /// A device, with the byte offset inside its block.
    Device(Unit, u32),
    /// ROM, with the byte offset inside it.
    Rom(u32),
    /// No unit is known to answer (U-5025).
    Unknown,
}

/// Device blocks outside the I/O controller: first address, size, unit.
const BLOCKS: [(u32, u32, Unit); 8] = [
    (0x4000_0000, 0x8_0000, Unit::Flash),
    (0xF080_0000, 0x800, Unit::Video),
    (0xF100_0000, 0x400, Unit::ColourTable),
    (0xF200_0000, 0x0080_0000, Unit::PciIo),
    (0xF280_0000, 0x0040_0000, Unit::PciConfigAddress),
    (0xF2C0_0000, 0x0020_0000, Unit::PciConfigData),
    (0xF2E0_0000, 0x0020_0000, Unit::PciSpecial),
    (0xF800_0000, 0x800, Unit::MemoryController),
];

/// Address where the ROM puts the I/O controller, a device of the expansion
/// bus (`bridge`).
pub const IO_BASE: u32 = 0xF300_0000;
/// Size of its block.
pub const IO_BYTES: u32 = 0x2_0000;

const fn io_controller(offset: u32) -> Region {
    if offset < 0x1_0000 {
        return Region::Device(Unit::IoController, offset);
    }
    let block = (offset >> 12) & 0xF;
    let unit = match block {
        0x0 => Unit::Scsi,
        0x1 => Unit::Ethernet,
        0x2 => Unit::SerialCompact,
        0x3 => Unit::Serial,
        0x4 => Unit::Audio,
        0x5 => Unit::Floppy,
        // The VIA fills two blocks.
        0x6 | 0x7 => return Region::Device(Unit::Via, offset & 0x1FFF),
        0x8 => Unit::ScsiFast,
        0x9 => Unit::EthernetRom,
        _ => Unit::ChipSelect(block as u8 - 9),
    };
    Region::Device(unit, offset & 0xFFF)
}

/// Size of each alias of a bank inside its window.
const ALIAS_BYTES: u32 = 0x1000;

/// Offset inside a bank of `bytes` that an alias at `offset` of its window
/// selects. Only the pages with which the ROM sizes memory are known
/// (U-5022).
const fn bank_alias(offset: u32, bytes: u32) -> Option<u32> {
    // Each page is an alias in the banks smaller than a limit.
    let limit = match offset & !(ALIAS_BYTES - 1) {
        0xC0_1000 => u32::MAX,
        0xC0_0000 => 0x100_0000,
        0x40_0000 => 0x80_0000,
        _ => 0,
    };
    if bytes == 0 || bytes >= limit {
        return None;
    }
    // The address bits that the smaller banks do not have drop out.
    let start = match bytes >> 20 {
        1 => 0,
        4 => 0x200,
        _ => 0x600,
    };
    Some(start + offset % ALIAS_BYTES)
}

/// Decode a physical address for a machine whose banks hold `banks` bytes
/// and whose I/O controller, if it answers, is at `io_base`.
#[must_use]
pub fn decode(address: u32, banks: &[u32; BANKS], io_base: Option<u32>) -> Region {
    let bank = (address / BANK_WINDOW) as usize;
    if let Some(&bytes) = banks.get(bank) {
        let offset = address % BANK_WINDOW;
        let inside = match bank_alias(offset, bytes) {
            None if offset < bytes => Some(offset),
            alias => alias,
        };
        return inside.map_or(Region::BankHole, |inside| {
            Region::Ram(banks[..bank].iter().sum::<u32>() + inside)
        });
    }
    if address >= ROM_BASE {
        return Region::Rom(address - ROM_BASE);
    }
    if let Some(base) = io_base.filter(|base| address.wrapping_sub(*base) < IO_BYTES) {
        return io_controller(address - base);
    }
    let offset = address.wrapping_sub(FRAME_BUFFER_BASE);
    if (offset as usize) < FRAME_BUFFER_BYTES {
        return Region::FrameBuffer(offset);
    }
    BLOCKS
        .iter()
        .find(|(first, bytes, _)| address.wrapping_sub(*first) < *bytes)
        .map_or(Region::Unknown, |&(first, _, unit)| {
            Region::Device(unit, address - first)
        })
}

/// Interrupt sources of the I/O controller. The value is the bit in its
/// event, mask, clear and level registers, bit 0 least significant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Interrupt {
    DmaScsi = 0x00,
    DmaFloppy = 0x01,
    DmaEthernetTransmit = 0x02,
    DmaEthernetReceive = 0x03,
    DmaSerialATransmit = 0x04,
    DmaSerialAReceive = 0x05,
    DmaSerialBTransmit = 0x06,
    DmaSerialBReceive = 0x07,
    DmaAudioOut = 0x08,
    DmaAudioIn = 0x09,
    DmaScsiFast = 0x0A,
    Scsi = 0x0C,
    ScsiFast = 0x0D,
    Ethernet = 0x0E,
    SerialA = 0x0F,
    SerialB = 0x10,
    Audio = 0x11,
    Via = 0x12,
    Floppy = 0x13,
    /// First of the external inputs; the others follow in order.
    External0 = 0x14,
    /// Video controller (U-5023).
    Video = 0x1C,
    /// Expansion bus device 15.
    ExpansionF = 0x1D,
    /// Expansion bus device 14.
    ExpansionE = 0x1E,
}

/// The SCSI controller that has the CD-ROM drive (U-5055).
pub const DISC_SCSI: Unit = Unit::ScsiFast;

/// The input that the video controller drives (U-5023).
pub const VIDEO_INTERRUPT: Interrupt = Interrupt::Video;

impl Interrupt {
    /// The source as a bit of the registers.
    #[must_use]
    pub const fn mask(self) -> u32 {
        1 << self as u8
    }
}

/// DMA channels of the I/O controller. The value is the channel number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DmaChannel {
    Scsi = 0,
    Floppy = 1,
    EthernetTransmit = 2,
    EthernetReceive = 3,
    SerialATransmit = 4,
    SerialAReceive = 5,
    SerialBTransmit = 6,
    SerialBReceive = 7,
    AudioOut = 8,
    AudioIn = 9,
    ScsiFast = 10,
}

impl DmaChannel {
    /// Offset of the channel registers in the I/O controller block.
    #[must_use]
    pub const fn registers(self) -> u32 {
        0x8000 + 0x100 * self as u32
    }
}

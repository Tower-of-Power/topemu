// SPDX-License-Identifier: MPL-2.0
//! Physical memory map and its decode (crate header, register map).

/// Bytes of RDRAM fitted on the board.
pub const RDRAM_BYTES: usize = 4 * 1024 * 1024;

/// Bytes of RDRAM with the Expansion Pak.
pub const RDRAM_EXPANDED_BYTES: usize = 8 * 1024 * 1024;

/// Bytes of the boot ROM held in the PIF (`doc-verified` \[6]).
pub const PIF_ROM_BYTES: usize = 1984;

/// Bytes of PIF RAM (`doc-verified` \[6]).
pub const PIF_RAM_BYTES: usize = 64;

/// First address of the PIF boot ROM.
pub const PIF_ROM_BASE: u32 = 0x1fc0_0000;

/// First address of PIF RAM.
pub const PIF_RAM_BASE: u32 = 0x1fc0_07c0;

/// First address of the cartridge ROM.
pub const CARTRIDGE_ROM_BASE: u32 = 0x1000_0000;

/// Device selected by a physical address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Region {
    Rdram,
    RdramRegisters,
    SpMemory,
    SpRegisters,
    SpProgramCounter,
    DpCommand,
    DpSpan,
    Mi,
    Vi,
    Ai,
    Pi,
    Ri,
    Si,
    DiskDrive,
    DiskRom,
    CartridgeSave,
    CartridgeRom,
    PifRom,
    PifRam,
    /// The rest of the serial interface's range. What a read gives is not
    /// known.
    PifReserved,
    /// The upper cartridge-bus range, domain 1.
    CartridgeBus,
    /// A gap between the devices of the companion chip.
    Unmapped,
    /// Left to a second device on the processor's bus, which the console does
    /// not have.
    External,
}

/// A request of the processor, by how the companion chip treats it. The
/// discriminant is a saved value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Request {
    /// 1, 2 or 4 bytes.
    Read = 1,
    /// 8 bytes, which take two words on the bus.
    WideRead = 2,
    /// 1 to 8 bytes.
    Write = 3,
    LineRead = 4,
    LineWrite = 5,
}

impl Request {
    /// The request of a saved value.
    #[must_use]
    pub const fn from_saved(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::Read),
            2 => Some(Self::WideRead),
            3 => Some(Self::Write),
            4 => Some(Self::LineRead),
            5 => Some(Self::LineWrite),
            _ => None,
        }
    }

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// Requests of a device that ignores the size of an access.
const WORDS: u8 = Request::Read.bit() | Request::Write.bit();
/// Requests of a device that also sends the second word of a 64-bit read.
const DOUBLE: u8 = WORDS | Request::WideRead.bit();
/// Requests of main memory.
const ALL: u8 = DOUBLE | Request::LineRead.bit() | Request::LineWrite.bit();

/// The requests that each region answers, in the order of [`Region`]. Any
/// other one stops the processor for good.
///
/// All rows are `doc-verified` \[1], *Memory map*, from these statements:
///
/// - only main memory does cached requests, "all the other address ranges"
///   stop the processor;
/// - in the ranges of the companion chip, the serial bus and the cartridge
///   bus a 64-bit read stops it, and a 64-bit write stores its upper half;
/// - in the ranges marked *Unmapped* any access stops it.
///
/// \[7] agrees for a 64-bit read of signal processor memory
/// (`sp_memory/mod.rs`) and for a 64-bit and a cached read of the cartridge
/// (`cart_memory/mod.rs`). An address without a device on the cartridge bus
/// does not stop the processor, see [`crate::pi::open_bus`].
pub const ANSWERS: [(Region, u8); 23] = [
    (Region::Rdram, ALL),
    // The page compares it with main memory and names no limit but caching.
    (Region::RdramRegisters, DOUBLE),
    (Region::SpMemory, WORDS),
    (Region::SpRegisters, WORDS),
    (Region::SpProgramCounter, WORDS),
    (Region::DpCommand, WORDS),
    (Region::DpSpan, WORDS),
    (Region::Mi, WORDS),
    (Region::Vi, WORDS),
    (Region::Ai, WORDS),
    (Region::Pi, WORDS),
    (Region::Ri, WORDS),
    (Region::Si, WORDS),
    (Region::DiskDrive, WORDS),
    (Region::DiskRom, WORDS),
    (Region::CartridgeSave, WORDS),
    (Region::CartridgeRom, WORDS),
    (Region::PifRom, WORDS),
    (Region::PifRam, WORDS),
    // Forwarded like the rest of the serial bus; the word read is not known.
    (Region::PifReserved, WORDS),
    (Region::CartridgeBus, WORDS),
    (Region::Unmapped, 0),
    // The page says two things about writes here: U-5161.
    (Region::External, 0),
];

impl Region {
    /// Whether the processor gets an answer to a request, see [`ANSWERS`].
    #[must_use]
    pub const fn answers(self, request: Request) -> bool {
        ANSWERS[self as usize].1 & request.bit() != 0
    }
}

/// Offset in the 8 KiB of signal processor memory: data memory first. The
/// 8 KiB repeat through the range (`doc-verified` \[1], *Memory map*).
#[must_use]
pub const fn sp_memory_offset(address: u32) -> u32 {
    address & 0x1fff
}

/// The device a physical address selects.
#[must_use]
pub const fn decode(address: u32) -> Region {
    match address {
        0x0000_0000..=0x03ef_ffff => Region::Rdram,
        0x03f0_0000..=0x03ff_ffff => Region::RdramRegisters,
        0x0400_0000..=0x0403_ffff => Region::SpMemory,
        0x0404_0000..=0x0407_ffff => Region::SpRegisters,
        0x0408_0000..=0x040b_ffff => Region::SpProgramCounter,
        0x0410_0000..=0x041f_ffff => Region::DpCommand,
        0x0420_0000..=0x042f_ffff => Region::DpSpan,
        0x0430_0000..=0x043f_ffff => Region::Mi,
        0x0440_0000..=0x044f_ffff => Region::Vi,
        0x0450_0000..=0x045f_ffff => Region::Ai,
        0x0460_0000..=0x046f_ffff => Region::Pi,
        0x0470_0000..=0x047f_ffff => Region::Ri,
        0x0480_0000..=0x048f_ffff => Region::Si,
        0x0500_0000..=0x05ff_ffff => Region::DiskDrive,
        0x0600_0000..=0x07ff_ffff => Region::DiskRom,
        0x0800_0000..=0x0fff_ffff => Region::CartridgeSave,
        0x1000_0000..=0x1fbf_ffff => Region::CartridgeRom,
        0x1fc0_0000..=0x1fc0_07bf => Region::PifRom,
        0x1fc0_07c0..=0x1fc0_07ff => Region::PifRam,
        0x1fc0_0800..=0x1fcf_ffff => Region::PifReserved,
        0x1fd0_0000..=0x7fff_ffff => Region::CartridgeBus,
        0x8000_0000..=0xffff_ffff => Region::External,
        _ => Region::Unmapped,
    }
}

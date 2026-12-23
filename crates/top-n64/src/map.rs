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
    /// The upper cartridge-bus range, domain 1.
    CartridgeBus,
    Unmapped,
}

/// The device a physical address selects.
#[must_use]
pub const fn decode(address: u32) -> Region {
    match address {
        0x0000_0000..=0x03ef_ffff => Region::Rdram,
        0x03f0_0000..=0x03ff_ffff => Region::RdramRegisters,
        0x0400_0000..=0x0403_ffff => Region::SpMemory,
        0x0404_0000..=0x0407_ffff => Region::SpRegisters,
        0x0408_0000..=0x040f_ffff => Region::SpProgramCounter,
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
        0x1fd0_0000..=0x7fff_ffff => Region::CartridgeBus,
        _ => Region::Unmapped,
    }
}

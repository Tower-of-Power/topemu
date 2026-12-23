// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy game pak: ROM, optional battery RAM and the header.
//!
//! # Overview
//!
//! A pak carries a ROM and, in some titles, a battery-backed RAM. Both
//! sizes are powers of two and each repeats through its 16 MiB region.
//! There is no mapper and no protection. The expansion area and the pak
//! interrupt (level 2) exist on the connector and no retail pak uses them
//! \[1].
//!
//! # Register / port map
//!
//! The header is the 32 bytes at `0x07FF_FDE0`, which is `0x220` bytes
//! before the end of the ROM (`doc-verified` \[1]):
//!
//! | Offset in the header | Bytes | Content |
//! |---|---:|---|
//! | `0x00` | 20 | title, Shift JIS |
//! | `0x14` | 5 | reserved |
//! | `0x19` | 2 | maker code, ASCII |
//! | `0x1B` | 4 | game code, ASCII |
//! | `0x1F` | 1 | version (minor; the major is always 1) |
//!
//! # Behaviour and quirks
//!
//! 1. The ROM bus is 16 bits wide; this type serves bytes and the board
//!    composes wider accesses.
//! 2. An access to pak RAM without RAM fitted reads zero here; the value
//!    on hardware is open bus and is not documented in \[1].
//! 3. The RAM size is not in the header. It comes from identification of
//!    the content (plan D10).
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, section "Game Pak".

use alloc::boxed::Box;
use alloc::vec;
use core::fmt;

/// Distance of the header from the end of the ROM.
pub const HEADER_FROM_END: usize = 0x220;
/// Bytes of the header.
pub const HEADER_BYTES: usize = 32;
/// The largest ROM or RAM the region can address.
pub const REGION_BYTES: usize = 0x0100_0000;

/// The identification block of a ROM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    /// Title bytes, Shift JIS, as stored.
    pub title: [u8; 20],
    pub maker: [u8; 2],
    pub game: [u8; 4],
    /// Minor version.
    pub version: u8,
}

impl Header {
    /// Read the header of a ROM image, or `None` when the image is too
    /// short to hold one.
    #[must_use]
    pub fn parse(rom: &[u8]) -> Option<Self> {
        let start = rom.len().checked_sub(HEADER_FROM_END)?;
        let bytes = rom.get(start..start + HEADER_BYTES)?;
        let mut header = Self {
            title: [0; 20],
            maker: [0; 2],
            game: [0; 4],
            version: bytes[31],
        };
        header.title.copy_from_slice(&bytes[..20]);
        header.maker.copy_from_slice(&bytes[25..27]);
        header.game.copy_from_slice(&bytes[27..31]);
        Some(header)
    }
}

/// Why a pak cannot be built from the given images.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PakError {
    /// The ROM size is not a power of two between the header size and
    /// 16 MiB.
    RomSize(usize),
    /// The RAM size is neither zero nor a power of two up to 16 MiB.
    RamSize(usize),
}

impl fmt::Display for PakError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RomSize(bytes) => write!(out, "unsupported game pak ROM size: {bytes} bytes"),
            Self::RamSize(bytes) => write!(out, "unsupported game pak RAM size: {bytes} bytes"),
        }
    }
}

impl core::error::Error for PakError {}

/// One game pak.
#[derive(Clone, Debug)]
pub struct Pak {
    rom: Box<[u8]>,
    ram: Box<[u8]>,
}

impl Pak {
    /// Build a pak from a ROM image and a RAM size in bytes.
    ///
    /// # Errors
    ///
    /// Rejects sizes the address decode cannot repeat (see [`PakError`]).
    pub fn new(rom: Box<[u8]>, ram_bytes: usize) -> Result<Self, PakError> {
        let rom_bytes = rom.len();
        if !rom_bytes.is_power_of_two() || !(HEADER_FROM_END..=REGION_BYTES).contains(&rom_bytes) {
            return Err(PakError::RomSize(rom_bytes));
        }
        if ram_bytes != 0 && (!ram_bytes.is_power_of_two() || ram_bytes > REGION_BYTES) {
            return Err(PakError::RamSize(ram_bytes));
        }
        Ok(Self {
            rom,
            ram: vec![0; ram_bytes].into_boxed_slice(),
        })
    }

    /// The header of the ROM.
    #[must_use]
    pub fn header(&self) -> Option<Header> {
        Header::parse(&self.rom)
    }

    /// The ROM image.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
    }

    /// The battery RAM, empty when none is fitted.
    #[must_use]
    pub fn ram(&self) -> &[u8] {
        &self.ram
    }

    /// The same, writable, for save files and snapshots.
    #[must_use]
    pub fn ram_mut(&mut self) -> &mut [u8] {
        &mut self.ram
    }

    /// The ROM byte at an offset inside the ROM region.
    #[must_use]
    pub fn read_rom(&self, offset: u32) -> u8 {
        self.rom[offset as usize & (self.rom.len() - 1)]
    }

    /// The RAM byte at an offset inside the RAM region (behaviour 2).
    #[must_use]
    pub fn read_ram(&self, offset: u32) -> u8 {
        if self.ram.is_empty() {
            return 0;
        }
        self.ram[offset as usize & (self.ram.len() - 1)]
    }

    /// Write a RAM byte at an offset inside the RAM region.
    pub fn write_ram(&mut self, offset: u32, value: u8) {
        if self.ram.is_empty() {
            return;
        }
        let at = offset as usize & (self.ram.len() - 1);
        self.ram[at] = value;
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy game pak: ROM, optional battery RAM and the header.
//!
//! # Used in
//!
//! Nintendo Virtual Boy (`top-machine-vb`).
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
//!    the content; an image nobody identified gets [`DEFAULT_RAM_BYTES`]
//!    (`docs/research/vb/plan.md`, D10). The size changes what software
//!    sees only through the mirrors.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, section "Game Pak".

use alloc::boxed::Box;
use core::fmt;

use top_state::{MemBlock, MemClass, MemId};

/// Distance of the header from the end of the ROM.
pub const HEADER_FROM_END: usize = 0x220;
/// Bytes of the header.
pub const HEADER_BYTES: usize = 32;
/// The largest ROM or RAM the region can address.
pub const REGION_BYTES: usize = 0x0100_0000;

/// Battery RAM given to an image that is not identified (behaviour 3). A
/// project choice.
pub const DEFAULT_RAM_BYTES: usize = 0x2000;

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
    /// The save file is not as long as the battery RAM.
    SaveSize(usize),
}

impl fmt::Display for PakError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RomSize(bytes) => write!(out, "unsupported game pak ROM size: {bytes} bytes"),
            Self::RamSize(bytes) => write!(out, "unsupported game pak RAM size: {bytes} bytes"),
            Self::SaveSize(bytes) => write!(
                out,
                "a save file of {bytes} bytes does not fit the game pak RAM"
            ),
        }
    }
}

impl core::error::Error for PakError {}

/// One game pak.
pub struct Pak {
    rom: Box<[u8]>,
    ram: Option<MemBlock>,
}

impl Pak {
    /// Build a pak from a ROM image and its battery RAM size in bytes: zero
    /// for a pak known to have none, `None` when the image is not
    /// identified (behaviour 3). The RAM is saved under `ram_id`.
    ///
    /// # Errors
    ///
    /// Rejects sizes the address decode cannot repeat (see [`PakError`]).
    pub fn new(rom: Box<[u8]>, ram_bytes: Option<usize>, ram_id: MemId) -> Result<Self, PakError> {
        let ram_bytes = ram_bytes.unwrap_or(DEFAULT_RAM_BYTES);
        let rom_len = rom.len();
        if !rom_len.is_power_of_two() || !(HEADER_FROM_END..=REGION_BYTES).contains(&rom_len) {
            return Err(PakError::RomSize(rom_len));
        }
        if ram_bytes != 0 && (!ram_bytes.is_power_of_two() || ram_bytes > REGION_BYTES) {
            return Err(PakError::RamSize(ram_bytes));
        }
        Ok(Self {
            rom,
            ram: (ram_bytes != 0).then(|| MemBlock::new(ram_id, MemClass::Durable, ram_bytes)),
        })
    }

    /// Fill the battery RAM from a save file.
    ///
    /// # Errors
    ///
    /// Rejects a file that is not exactly as long as the RAM.
    pub fn load_ram(&mut self, saved: &[u8]) -> Result<(), PakError> {
        let fits = |ram: &&mut MemBlock| ram.len() == saved.len();
        let ram = self.ram.as_mut().filter(fits);
        let stored = ram.is_some_and(|ram| ram.write(0, saved));
        stored.then_some(()).ok_or(PakError::SaveSize(saved.len()))
    }

    /// The same pak in a console that was just switched on. The battery
    /// keeps the RAM.
    #[must_use]
    pub fn replugged(&self) -> Self {
        Self {
            rom: self.rom.clone(),
            ram: self.ram.as_ref().map(|ram| {
                let mut kept = MemBlock::new(ram.id(), ram.class(), ram.len());
                let stored = kept.write(0, ram.bytes());
                debug_assert!(stored);
                kept
            }),
        }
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

    /// The battery RAM, if one is fitted.
    #[must_use]
    pub const fn ram(&self) -> Option<&MemBlock> {
        self.ram.as_ref()
    }

    /// The same, writable, for save files and snapshots.
    #[must_use]
    pub const fn ram_mut(&mut self) -> Option<&mut MemBlock> {
        self.ram.as_mut()
    }

    /// The ROM byte at an offset inside the ROM region.
    #[must_use]
    pub fn read_rom(&self, offset: u32) -> u8 {
        self.rom[offset as usize & (self.rom.len() - 1)]
    }

    /// The RAM byte at an offset inside the RAM region (behaviour 2).
    #[must_use]
    pub fn read_ram(&self, offset: u32) -> u8 {
        self.ram
            .as_ref()
            .map_or(0, |ram| ram.bytes()[offset as usize & (ram.len() - 1)])
    }

    /// Write a RAM byte at an offset inside the RAM region.
    pub fn write_ram(&mut self, offset: u32, value: u8) {
        if let Some(ram) = &mut self.ram {
            let stored = ram.set(offset as usize & (ram.len() - 1), value);
            debug_assert!(stored);
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn build(rom: Box<[u8]>, ram_bytes: Option<usize>) -> Result<Pak, PakError> {
        let ram = MemId {
            path: [4, 0, 0, 0],
            key: 1,
        };
        Pak::new(rom, ram_bytes, ram)
    }

    /// A synthetic image with a header and a mark in its last bytes.
    fn image(bytes: usize) -> Box<[u8]> {
        let mut rom = vec![0_u8; bytes].into_boxed_slice();
        let header = bytes - HEADER_FROM_END;
        rom[header..header + 4].copy_from_slice(b"TEST");
        rom[header + 25..header + HEADER_BYTES].copy_from_slice(b"ZZVABC\x07");
        rom[bytes - 0x10] = 0x42;
        rom
    }

    #[test]
    fn the_header_is_0x220_bytes_before_the_end() {
        for bytes in [0x400, 0x800, 0x10_0000] {
            let pak = build(image(bytes), Some(0)).expect("a power of two");
            let header = pak.header().expect("the image holds a header");
            assert_eq!(&header.title[..5], b"TEST\0");
            assert_eq!((&header.maker, &header.game), (b"ZZ", b"VABC"));
            assert_eq!(header.version, 7);
        }
        assert_eq!(Header::parse(&[0; HEADER_FROM_END - 1]), None);
    }

    #[test]
    fn the_rom_repeats_through_its_region() {
        let pak = build(image(0x800), Some(0)).expect("a power of two");
        for offset in [0x7f0, 0xff0, 0x7f_fff0, 0xff_fff0] {
            assert_eq!(pak.read_rom(offset), 0x42, "{offset:#x}");
        }
        assert_eq!(pak.read_rom(0xff_ffef), 0);
    }

    #[test]
    fn the_ram_repeats_and_is_absent_when_size_is_zero() {
        let mut pak = build(image(0x800), Some(0x100)).expect("powers of two");
        pak.write_ram(0x305, 9);
        assert_eq!((pak.read_ram(5), pak.read_ram(0xff_ff05)), (9, 9));
        let ram = pak.ram_mut().expect("fitted");
        assert_eq!((ram.len(), ram.bytes()[5]), (0x100, 9));
        assert!(ram.set(6, 7));
        assert_eq!(pak.read_ram(0x106), 7);

        let mut bare = build(image(0x800), Some(0)).expect("no RAM");
        bare.write_ram(5, 9);
        assert!(bare.read_ram(5) == 0 && bare.ram().is_none());
    }

    #[test]
    fn a_save_file_fills_the_ram_and_stays_through_a_power_cycle() {
        let mut pak = build(image(0x800), Some(0x100)).expect("powers of two");
        pak.load_ram(&[7; 0x100]).expect("the size of the RAM");
        pak.write_ram(3, 9);
        let again = pak.replugged();
        assert_eq!((again.read_ram(2), again.read_ram(3)), (7, 9));
        assert_eq!(again.rom(), pak.rom());
        for bytes in [0, 0xff, 0x200] {
            let saved = vec![0; bytes];
            assert_eq!(pak.load_ram(&saved), Err(PakError::SaveSize(bytes)));
        }
        assert_eq!(pak.read_ram(3), 9);
        let mut bare = build(image(0x800), Some(0)).expect("no RAM");
        assert_eq!(bare.load_ram(&[]), Err(PakError::SaveSize(0)));
    }

    #[test]
    fn an_unidentified_image_gets_the_default_ram() {
        let pak = build(image(0x800), None).expect("a power of two");
        assert_eq!(pak.ram().map(MemBlock::len), Some(DEFAULT_RAM_BYTES));
    }

    #[test]
    fn sizes_the_decode_cannot_repeat_are_rejected() {
        for bytes in [0, 0x200, 0x801, 0xc00, 2 * REGION_BYTES] {
            let rom = vec![0; bytes].into_boxed_slice();
            assert_eq!(build(rom, None).err(), Some(PakError::RomSize(bytes)));
        }
        for bytes in [3, 0x1800, 2 * REGION_BYTES] {
            let error = build(image(0x800), Some(bytes)).err();
            assert_eq!(error, Some(PakError::RamSize(bytes)));
        }
    }
}

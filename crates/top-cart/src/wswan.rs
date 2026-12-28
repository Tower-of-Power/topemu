// SPDX-License-Identifier: MPL-2.0
//! `WonderSwan` cartridge description (ADR-0051 §1).
//!
//! The last 16 bytes hold the reset jump, boot flags, publisher and program
//! identifiers, ROM size, save device, bus flags, mapper and checksum \[1].
//! Mapper ports and the EEPROM sequencer live in the system chip.
//!
//! 1. The 2001 and KARNAK share a code. The footer alone cannot identify
//!    Pocket Challenge V2, so `.pc2` and `.pcv2` images are distinguished
//!    externally \[1]\[3]. `single-source (WSdev)`
//! 2. RAM code 1 uses the observed 32 KiB size (U-4368) \[2]. Whether the
//!    firmware checks the sum is unknown (U-4370).
//!
//! ## References
//!
//! 1. `WSdev`, <https://ws.nesdev.org/wiki/ROM_header> and
//!    <https://ws.nesdev.org/wiki/Mapper> (`single-source`).
//! 2. `ref: Mesen2@b9fa69dd:Core/WS/WsConsole.cpp:57-71` (`single-source`).
//! 3. `ref: ares@99a40a48:mia/medium/pocket-challenge-v2.cpp:1-9` (`single-source`).

use top_state::Pod;

/// EEPROM part. All are used in 16-bit word organisation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Part {
    /// 1 kbit: internal on ASWAN, and on cartridges.
    #[default]
    C46 = 0,
    /// 2 kbit: not on any production board.
    C56 = 1,
    /// 4 kbit: not on any production board.
    C66 = 2,
    /// 8 kbit: on cartridges.
    C76 = 3,
    /// 16 kbit: internal on the colour chips, and on cartridges.
    C86 = 4,
}

impl Part {
    /// 16-bit words in the part.
    #[must_use]
    pub const fn words(self) -> u16 {
        match self {
            Self::C46 => 64,
            Self::C56 => 128,
            Self::C66 => 256,
            Self::C76 => 512,
            Self::C86 => 1024,
        }
    }

    /// Bytes in the part.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        self.words() as u32 * 2
    }

    /// Address bits in the command word: 6, 8 or 10. The start bit sits two
    /// bits above them, after the 2-bit opcode.
    #[must_use]
    pub const fn address_bits(self) -> u8 {
        match self {
            Self::C46 => 6,
            Self::C56 | Self::C66 => 8,
            Self::C76 | Self::C86 => 10,
        }
    }
}

/// Bytes of the footer at the end of the ROM.
pub const FOOTER_BYTES: usize = 16;

/// File extensions conventionally used for Benesse Pocket Challenge V2 ROM
/// images (`.pc2` per \[1], `.pcv2` per \[3]).
pub const POCKET_CHALLENGE_V2_EXTENSIONS: &[&str] = &["pc2", "pcv2"];

/// Whether `extension` (without leading dot) names a Pocket Challenge V2 ROM
/// image, case-insensitively.
#[must_use]
pub fn is_pocket_challenge_v2_extension(extension: &str) -> bool {
    POCKET_CHALLENGE_V2_EXTENSIONS
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
}

/// Mapper chip on the board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Mapper {
    /// Four 8-bit bank registers and an optional EEPROM; ROM up to 16 MiB.
    #[default]
    Bandai2001 = 0,
    /// Adds 16-bit bank registers (ROM up to 64 MiB), the clock port, four
    /// output pins and the flash enable.
    Bandai2003 = 1,
    /// Pocket Challenge V2 boards: a timer and an ADPCM decoder. The footer
    /// cannot tell it from the 2001.
    Karnak = 2,
}

/// Save hardware named by footer byte 11.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveType {
    None,
    /// Battery-backed RAM. Code `0x01` is 32 KiB by the boards seen and 8 KiB
    /// by older documents (U-4368). Codes `0x01` and `0x02` give 32 KiB,
    /// `single-source (Mesen2)`:
    /// `ref: Mesen2@b9fa69dd:Core/WS/WsConsole.cpp:57-71`.
    Ram {
        bytes: u32,
    },
    Eeprom(Part),
    /// A code the page does not list.
    Unknown(u8),
}

impl SaveType {
    /// Decodes footer byte 11.
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        match code {
            0x00 => Self::None,
            0x01 | 0x02 => Self::Ram { bytes: 0x8000 },
            0x03 => Self::Ram { bytes: 0x2_0000 },
            0x04 => Self::Ram { bytes: 0x4_0000 },
            0x05 => Self::Ram { bytes: 0x8_0000 },
            0x10 => Self::Eeprom(Part::C46),
            0x20 => Self::Eeprom(Part::C86),
            0x50 => Self::Eeprom(Part::C76),
            other => Self::Unknown(other),
        }
    }
}

/// ROM size in bytes for footer byte 10, or `None` for a code the page does
/// not list.
#[must_use]
pub const fn rom_bytes(code: u8) -> Option<u32> {
    Some(match code {
        0x00 => 0x2_0000,
        0x01 => 0x4_0000,
        0x02 => 0x8_0000,
        0x03 => 0x10_0000,
        0x04 => 0x20_0000,
        0x05 => 0x30_0000,
        0x06 => 0x40_0000,
        0x07 => 0x60_0000,
        0x08 => 0x80_0000,
        0x09 => 0x100_0000,
        0x0A => 0x200_0000,
        0x0B => 0x400_0000,
        _ => return None,
    })
}

/// The 16 bytes at the end of the ROM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Footer(pub [u8; FOOTER_BYTES]);

impl Footer {
    /// Takes the footer from a ROM image, or `None` when the image is
    /// shorter than a footer.
    #[must_use]
    pub fn from_rom(rom: &[u8]) -> Option<Self> {
        let start = rom.len().checked_sub(FOOTER_BYTES)?;
        let mut bytes = [0; FOOTER_BYTES];
        bytes.copy_from_slice(&rom[start..]);
        Some(Self(bytes))
    }

    /// Byte 0 is the far jump opcode `0xEA`.
    #[must_use]
    pub const fn has_entry_jump(&self) -> bool {
        self.0[0] == 0xEA
    }
    /// Entry point as `(segment, offset)`, bytes 1..4.
    #[must_use]
    pub const fn entry(&self) -> (u16, u16) {
        (
            u16::from_le_bytes([self.0[3], self.0[4]]),
            u16::from_le_bytes([self.0[1], self.0[2]]),
        )
    }
    /// Byte 5 bit 7: skip the custom splash of a colour console.
    #[must_use]
    pub const fn skips_custom_splash(&self) -> bool {
        self.0[5] & 0x80 != 0
    }
    /// Byte 5 bits 3..0 and byte 13 bits 7..4 must be zero or the console
    /// refuses to start the cartridge.
    #[must_use]
    pub const fn passes_boot_check(&self) -> bool {
        self.0[5].trailing_zeros() >= 4 && self.0[13] & 0xF0 == 0
    }
    /// Byte 6.
    #[must_use]
    pub const fn publisher(&self) -> u8 {
        self.0[6]
    }
    /// Byte 7 bit 0: the program supports the colour consoles.
    #[must_use]
    pub const fn colour(&self) -> bool {
        self.0[7] & 0x01 != 0
    }
    /// Byte 8.
    #[must_use]
    pub const fn game_number(&self) -> u8 {
        self.0[8]
    }
    /// Byte 9 bits 6..0.
    #[must_use]
    pub const fn version(&self) -> u8 {
        self.0[9] & 0x7F
    }
    /// Byte 9 bit 7: the internal EEPROM write protection is left off.
    #[must_use]
    pub const fn leaves_eeprom_unprotected(&self) -> bool {
        self.0[9] & 0x80 != 0
    }
    /// Byte 10 decoded.
    #[must_use]
    pub const fn rom_bytes(&self) -> Option<u32> {
        rom_bytes(self.0[10])
    }
    /// Byte 11 decoded.
    #[must_use]
    pub const fn save_type(&self) -> SaveType {
        SaveType::from_code(self.0[11])
    }
    /// Byte 12 bit 0: the program starts with the console held vertically.
    #[must_use]
    pub const fn vertical(&self) -> bool {
        self.0[12] & 0x01 != 0
    }
    /// Byte 12 bit 2: 16-bit ROM bus (copied to port `0xA0` bit 2).
    #[must_use]
    pub const fn rom_bus_16(&self) -> bool {
        self.0[12] & 0x04 != 0
    }
    /// Byte 12 bit 3: one wait state on ROM (copied to port `0xA0` bit 3).
    #[must_use]
    pub const fn rom_wait(&self) -> bool {
        self.0[12] & 0x08 != 0
    }
    /// Byte 13 bits 3..0: 0 is the 2001 (or KARNAK), 1 the 2003.
    #[must_use]
    pub const fn mapper(&self) -> Option<Mapper> {
        match self.0[13] & 0x0F {
            0 => Some(Mapper::Bandai2001),
            1 => Some(Mapper::Bandai2003),
            _ => None,
        }
    }
    /// Byte 13 bits 3..0 interpreted for a Benesse Pocket Challenge V2 image:
    /// code `0` selects [`Mapper::Karnak`] instead of [`Mapper::Bandai2001`]
    /// \[1]\[3].
    #[must_use]
    pub const fn mapper_for_pocket_challenge_v2(&self) -> Option<Mapper> {
        match self.0[13] & 0x0F {
            0 => Some(Mapper::Karnak),
            1 => Some(Mapper::Bandai2003),
            _ => None,
        }
    }
    /// Bytes 14 and 15, read low byte first (`inferred`: the page does not
    /// name the order).
    #[must_use]
    pub const fn checksum(&self) -> u16 {
        u16::from_le_bytes([self.0[14], self.0[15]])
    }
}

/// Sum of all ROM bytes except the two checksum bytes, modulo 65536. Whether
/// the boot ROM compares it is U-4370.
#[must_use]
pub fn checksum(rom: &[u8]) -> u16 {
    let body = &rom[..rom.len().saturating_sub(2)];
    body.iter()
        .fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte)))
}

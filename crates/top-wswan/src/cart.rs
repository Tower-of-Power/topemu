// SPDX-License-Identifier: MPL-2.0
//! Cartridge: footer, mapper chips, banking, clock commands (crate header
//! \[18], `single-source (WSdev)`). Staged here until integration, when it
//! moves to a `wswan` module of `top-cart` (plan decision D7).

use top_state::Pod;

use crate::eeprom::Part;

/// Bytes of the footer at the end of the ROM.
pub const FOOTER_BYTES: usize = 16;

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

/// Bank registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Banks {
    /// Port `0xC0` (mirror `0xCF`): 1 MiB bank of the linear window.
    #[id(1)]
    pub linear: u8,
    /// Ports `0xC1` / `0xD0`: 64 KiB save RAM bank.
    #[id(2)]
    pub ram: u16,
    /// Ports `0xC2` / `0xD2`: 64 KiB ROM bank at `0x20000`.
    #[id(3)]
    pub rom0: u16,
    /// Ports `0xC3` / `0xD4`: 64 KiB ROM bank at `0x30000`.
    #[id(4)]
    pub rom1: u16,
}

impl Default for Banks {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Banks {
    /// Every register starts at `0xFF`: the pages give it for the ROM banks,
    /// the others are `single-source (Mesen2)`:
    /// `ref: Mesen2@b9fa69dd:Core/WS/Carts/WsCart.cpp:17-23`.
    pub const POWER_ON: Self = Self {
        linear: 0xFF,
        ram: 0xFF,
        rom0: 0xFF,
        rom1: 0xFF,
    };

    /// Offset into the ROM image for a physical address in `0x20000` to
    /// `0xFFFFF`, or `None` below that range or in the padding in front of
    /// an image whose size is not a power of two.
    ///
    /// Bank numbers address a space the ROM is aligned to the end of, so the
    /// highest bank is the end of the image and smaller images repeat
    /// (`inferred`: no page states the rule; it follows from the boot values
    /// `0xFF`, the reset vector and the front padding of odd-sized images).
    #[must_use]
    pub fn rom_offset(&self, rom_len: usize, address: u32) -> Option<usize> {
        let address = address & 0xF_FFFF;
        let space = match address >> 16 {
            0 | 1 => return None,
            2 => (usize::from(self.rom0) << 16) | (address & 0xFFFF) as usize,
            3 => (usize::from(self.rom1) << 16) | (address & 0xFFFF) as usize,
            _ => (usize::from(self.linear & 0x3F) << 20) | address as usize,
        };
        Self::rom_space(rom_len, space)
    }

    /// Offset into the ROM image for a physical address in `0x10000` to
    /// `0x1FFFF` while port `0xCE` of the 2003 maps the ROM there.
    #[must_use]
    pub fn rom_offset_in_save_window(&self, rom_len: usize, address: u32) -> Option<usize> {
        let space = (usize::from(self.ram) << 16) | (address & 0xFFFF) as usize;
        Self::rom_space(rom_len, space)
    }

    fn rom_space(rom_len: usize, space: usize) -> Option<usize> {
        if rom_len == 0 {
            return None;
        }
        let padded = rom_len.next_power_of_two();
        let offset = space & (padded - 1);
        offset.checked_sub(padded - rom_len)
    }

    /// Offset into the save RAM for a physical address in `0x10000` to
    /// `0x1FFFF`. Banks beyond the RAM size repeat (`inferred`).
    #[must_use]
    pub fn ram_offset(&self, ram_len: usize, address: u32) -> Option<usize> {
        if ram_len == 0 {
            return None;
        }
        Some(((usize::from(self.ram) << 16) | (address & 0xFFFF) as usize) % ram_len)
    }

    /// Write to one of the 8-bit bank ports `0xC0-0xC3` (and `0xCF`). On the
    /// 2003 they are the low bytes of the 16-bit registers.
    pub fn write_low(&mut self, port: u8, value: u8) {
        match port {
            0xC0 | 0xCF => self.linear = value,
            0xC1 => self.ram = (self.ram & 0xFF00) | u16::from(value),
            0xC2 => self.rom0 = (self.rom0 & 0xFF00) | u16::from(value),
            0xC3 => self.rom1 = (self.rom1 & 0xFF00) | u16::from(value),
            _ => {}
        }
    }

    /// Write to the high byte of a 16-bit bank register of the 2003 (ports
    /// `0xD1`, `0xD3`, `0xD5`); two bits exist.
    pub fn write_high(&mut self, port: u8, value: u8) {
        let high = u16::from(value & 0x03) << 8;
        match port {
            0xD1 => self.ram = (self.ram & 0x00FF) | high,
            0xD3 => self.rom0 = (self.rom0 & 0x00FF) | high,
            0xD5 => self.rom1 = (self.rom1 & 0x00FF) | high,
            _ => {}
        }
    }
}

/// Clock commands of the 2003, written to port `0xCA` as `0x10 + n`. The
/// first payload byte is written to port `0xCB` before the command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RtcCommand {
    Reset,
    WriteConfiguration,
    ReadConfiguration,
    WriteDateTime,
    ReadDateTime,
    WriteTime,
    ReadTime,
    WriteAlarm,
    /// Commands 9, 10 and 11. The mapper reads two `0xFF` bytes in 9 and 11
    /// and sends two bytes the chip ignores in 10. The chip takes 9 for a
    /// write of `0xFFFF` to the alarm register.
    Nonsense(u8),
}

impl RtcCommand {
    /// Decodes a write to port `0xCA`. Bit 4 must be set; otherwise the
    /// transaction ends.
    #[must_use]
    pub const fn from_port(value: u8) -> Option<Self> {
        if value & 0x10 == 0 {
            return None;
        }
        Some(match value & 0x0F {
            0 | 1 => Self::Reset,
            2 => Self::WriteConfiguration,
            3 => Self::ReadConfiguration,
            4 => Self::WriteDateTime,
            5 => Self::ReadDateTime,
            6 => Self::WriteTime,
            7 => Self::ReadTime,
            8 => Self::WriteAlarm,
            n @ 9..=11 => Self::Nonsense(n),
            _ => return None,
        })
    }

    /// Payload bytes that follow the command.
    #[must_use]
    pub const fn payload_bytes(self) -> u8 {
        match self {
            Self::Reset => 0,
            Self::WriteConfiguration | Self::ReadConfiguration => 1,
            Self::WriteDateTime | Self::ReadDateTime => 7,
            Self::WriteTime | Self::ReadTime => 3,
            Self::WriteAlarm | Self::Nonsense(_) => 2,
        }
    }

    /// The payload flows from the clock to the console.
    #[must_use]
    pub const fn is_read(self) -> bool {
        matches!(
            self,
            Self::ReadConfiguration | Self::ReadDateTime | Self::ReadTime | Self::Nonsense(9 | 11)
        )
    }
}

/// Byte positions in the 7-byte date and time payload. All BCD except the
/// weekday (0..6). The hour carries the PM flag in bit 7.
pub mod rtc_field {
    pub const YEAR: usize = 0;
    pub const MONTH: usize = 1;
    pub const DAY: usize = 2;
    pub const WEEKDAY: usize = 3;
    pub const HOUR: usize = 4;
    pub const MINUTE: usize = 5;
    pub const SECOND: usize = 6;
}

/// Clock configuration at power-on.
pub const RTC_POWER_ON_CONFIGURATION: u8 = 0x82;
/// Clock alarm register at power-on.
pub const RTC_POWER_ON_ALARM: u16 = 0x8000;
/// Configuration bit 7: power was lost. Cleared by a reset, or at the next
/// mid-second voltage sample after reading the configuration (U-4384).
pub const RTC_POWER_LOST: u8 = 0x80;
/// Configuration bit 6: 24-hour mode.
pub const RTC_24_HOURS: u8 = 0x40;

/// Period of the KARNAK timer in cartridge clocks (384 000 Hz) for a write
/// to port `0xD6`, or `None` when bit 7 leaves it off. Each period raises
/// the cartridge interrupt.
#[must_use]
pub const fn karnak_timer_period(control: u8) -> Option<u32> {
    if control & 0x80 == 0 {
        None
    } else {
        Some(((control & 0x7F) as u32 + 1) * 2)
    }
}

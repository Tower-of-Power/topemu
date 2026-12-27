// SPDX-License-Identifier: MPL-2.0
//! Physical memory map, 24 bits \[1, section 4].

use top_state::Pod;

/// On-board memory, irrespective of the card.
pub const MAIN_RAM_SIZE: u32 = 0x20_0000;

/// Total main memory fitted at power-on (quirk 97).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RamSize {
    /// The 2 MiB on the board alone.
    #[default]
    Standard,
    /// Another 2 MiB on the card.
    Expanded,
}

impl RamSize {
    /// Size in bytes, also the first open address above main memory.
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Standard => MAIN_RAM_SIZE,
            Self::Expanded => 2 * MAIN_RAM_SIZE,
        }
    }
}

/// Video memory.
pub const VRAM_SIZE: u32 = 0x8_0000;
/// Sprite memory. The text windows at `C8000h` show its start.
pub const SPRITE_RAM_SIZE: u32 = 0x2_0000;
/// Battery-backed settings memory, also at ports `3000h`-`3FFEh`.
pub const SETTINGS_RAM_SIZE: u32 = 0x2000;
/// Second battery-backed memory, on the console only.
pub const BACKUP_RAM_SIZE: u32 = 0x6000;
/// PCM wave memory.
pub const WAVE_RAM_SIZE: u32 = 0x1_0000;

/// What answers at an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Main memory.
    MainRam,
    /// FM-R planar view of video memory.
    VramPlanes,
    /// FM-R text, kanji and font windows, from `C8000h`.
    Text,
    /// FM-R video registers, from `CFF80h`.
    TextRegisters,
    /// Dictionary ROM, through the bank or at its full window.
    DictionaryRom,
    /// Battery-backed settings memory.
    SettingsRam,
    /// Second battery-backed memory.
    BackupRam,
    /// System ROM, at the top of memory or through the window at `F8000h`.
    SystemRom,
    /// Operating system ROM.
    OsRom,
    /// Extension ROM, four parts of 512 KiB.
    ExtensionRom,
    /// Video memory, two-layer view.
    VramTwoLayers,
    /// Video memory, one-layer view.
    VramOneLayer,
    /// Sprite memory.
    SpriteRam,
    /// IC card window; the bank and attribute latches are the card slot's.
    IcCard,
    /// Font ROM.
    FontRom,
    /// 4 KiB window to PCM wave memory; the bank is in the PCM chip.
    WaveRam,
    /// Nothing answers. Reads give ones.
    Open,
}

impl Region {
    /// Whether a write can change something. ROM and open bus ignore it.
    #[must_use]
    pub const fn accepts_writes(self) -> bool {
        !matches!(
            self,
            Self::DictionaryRom
                | Self::SystemRom
                | Self::OsRom
                | Self::ExtensionRom
                | Self::FontRom
                | Self::Open
        )
    }
}

/// A decoded address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    /// What answers.
    pub region: Region,
    /// Byte offset inside it. For [`Region::IcCard`] and [`Region::WaveRam`]
    /// it is the offset inside the window, before their own bank.
    pub offset: u32,
}

/// Latches that change the map. All zero after reset, `single-source
/// (Geartowns)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Switches {
    /// Port `0404h` bit 7: main memory at `C0000h`-`EFFFFh` instead of the
    /// FM-R windows.
    #[id(1)]
    pub main_ram: bool,
    /// Port `0480h` bit 1: main memory at `F8000h`-`FFFFFh` instead of the
    /// system ROM.
    #[id(2)]
    pub boot_ram: bool,
    /// Port `0480h` bit 0: dictionary and settings windows at `D0000h`.
    #[id(3)]
    pub dictionary: bool,
    /// Port `0484h`: 32 KiB dictionary bank, four bits.
    #[id(4)]
    pub dictionary_bank: u8,
    /// Port `0486h` bits 3-1: write protection of the three 8 KiB blocks of
    /// the backup memory.
    #[id(5)]
    pub backup_protect: u8,
}

impl Switches {
    /// At power-on, and after a processor reset except for the protection.
    pub const POWER_ON: Self = Self {
        main_ram: false,
        boot_ram: false,
        dictionary: false,
        dictionary_bank: 0,
        backup_protect: 0,
    };

    /// Write one of the mapping ports. Returns false for any other port.
    pub const fn write(&mut self, port: u16, value: u8) -> bool {
        match port {
            0x0404 => self.main_ram = value & 0x80 != 0,
            0x0480 => {
                self.boot_ram = value & 2 != 0;
                self.dictionary = value & 1 != 0;
            }
            0x0484 => self.dictionary_bank = value & 0x0f,
            0x0486 => self.backup_protect = value & 0x0e,
            _ => return false,
        }
        true
    }

    /// Read one of the mapping ports.
    #[must_use]
    pub const fn read(&self, port: u16) -> Option<u8> {
        match port {
            0x0404 => Some((self.main_ram as u8) << 7),
            0x0480 => Some((self.boot_ram as u8) << 1 | self.dictionary as u8),
            0x0484 => Some(self.dictionary_bank),
            0x0486 => Some(self.backup_protect),
            _ => None,
        }
    }

    /// Whether the backup memory takes a write at this offset.
    #[must_use]
    pub const fn backup_writable(&self, offset: u32) -> bool {
        self.backup_protect & (2 << ((offset >> 13) & 3)) == 0
    }
}

const fn at(region: Region, offset: u32) -> Location {
    Location { region, offset }
}

/// Decode a physical address on the standard board.
#[must_use]
pub const fn decode(address: u32, switches: Switches) -> Location {
    decode_with_ram(address, switches, RamSize::Standard)
}

/// Bits above 23 do not exist on this processor.
pub(crate) const fn decode_with_ram(address: u32, switches: Switches, ram: RamSize) -> Location {
    let address = address & 0x00ff_ffff;
    match address {
        0x0c_0000..=0x0e_ffff if !switches.main_ram => low_windows(address, switches),
        0x0f_8000..=0x0f_ffff if !switches.boot_ram => {
            at(Region::SystemRom, 0x3_8000 + (address - 0x0f_8000))
        }
        _ if address < ram.bytes() => at(Region::MainRam, address),
        0x60_0000..=0x67_ffff => at(Region::OsRom, address - 0x60_0000),
        0x68_0000..=0x87_ffff => at(Region::ExtensionRom, address - 0x68_0000),
        // Each view repeats inside its own 1 MiB block (U-4712).
        0xa0_0000..=0xaf_ffff => at(Region::VramTwoLayers, address & (VRAM_SIZE - 1)),
        0xb0_0000..=0xbf_ffff => at(Region::VramOneLayer, address & (VRAM_SIZE - 1)),
        0xc0_0000..=0xc1_ffff => at(Region::SpriteRam, address - 0xc0_0000),
        0xd0_0000..=0xdf_ffff => at(Region::IcCard, address - 0xd0_0000),
        0xe8_0000..=0xef_ffff => at(Region::DictionaryRom, address - 0xe8_0000),
        0xf0_0000..=0xf3_ffff => at(Region::FontRom, address - 0xf0_0000),
        0xf4_0000..=0xf4_1fff => at(Region::SettingsRam, address - 0xf4_0000),
        0xf4_2000..=0xf4_7fff => at(Region::BackupRam, address - 0xf4_2000),
        0xf8_0000..=0xf8_0fff => at(Region::WaveRam, address - 0xf8_0000),
        0xfc_0000..=0xff_ffff => at(Region::SystemRom, address - 0xfc_0000),
        _ => at(Region::Open, address),
    }
}

/// The FM-R view of `C0000h`-`EFFFFh`.
const fn low_windows(address: u32, switches: Switches) -> Location {
    match address {
        0x0c_0000..=0x0c_7fff => at(Region::VramPlanes, address - 0x0c_0000),
        0x0c_ff80..=0x0c_ffff => at(Region::TextRegisters, address - 0x0c_ff80),
        0x0c_8000..=0x0c_ff7f => at(Region::Text, address - 0x0c_8000),
        0x0d_0000..=0x0d_7fff if switches.dictionary => at(
            Region::DictionaryRom,
            (switches.dictionary_bank as u32) << 15 | (address - 0x0d_0000),
        ),
        0x0d_8000..=0x0d_9fff if switches.dictionary => {
            at(Region::SettingsRam, address - 0x0d_8000)
        }
        _ => at(Region::Open, address),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_vector_is_in_the_system_rom() {
        let s = Switches::POWER_ON;
        assert_eq!(decode(0xff_fff0, s), at(Region::SystemRom, 0x3_fff0));
        assert_eq!(decode(0x0f_fff0, s), at(Region::SystemRom, 0x3_fff0));
        assert_eq!(decode(0x100_0000, s), at(Region::MainRam, 0));
    }

    #[test]
    fn switches_uncover_main_memory() {
        let mut s = Switches::POWER_ON;
        assert_eq!(decode(0x0c_0000, s).region, Region::VramPlanes);
        assert_eq!(decode(0x0d_0000, s).region, Region::Open);
        assert!(s.write(0x0480, 1) && s.write(0x0484, 0x12));
        assert_eq!(decode(0x0d_0004, s), at(Region::DictionaryRom, 0x1_0004));
        assert_eq!(decode(0x0d_8000, s), decode(0xf4_0000, s));
        assert!(s.write(0x0404, 0x80));
        assert_eq!(decode(0x0d_0004, s), at(Region::MainRam, 0x0d_0004));
        assert_eq!(decode(0x0f_8000, s).region, Region::SystemRom);
        assert!(s.write(0x0480, 2));
        assert_eq!(decode(0x0f_8000, s).region, Region::MainRam);
        assert_eq!((s.read(0x0404), s.read(0x0480)), (Some(0x80), Some(2)));
    }

    /// Check the first and last byte of each range. The ranges touch, so every
    /// boundary is seen from both sides.
    fn check(switches: Switches, start: u32, ranges: &[(u32, Region, u32)]) {
        let mut first = start;
        for &(last, region, offset) in ranges {
            assert_eq!(decode(first, switches), at(region, offset), "{first:06x}");
            let end = at(region, offset + (last - first));
            assert_eq!(decode(last, switches), end, "{last:06x}");
            first = last + 1;
        }
    }

    #[test]
    fn low_boundaries() {
        use Region::{
            DictionaryRom, MainRam, Open, SettingsRam, SystemRom, Text, TextRegisters, VramPlanes,
        };
        let mut s = Switches::POWER_ON;
        check(
            s,
            0,
            &[
                (0x0b_ffff, MainRam, 0),
                (0x0c_7fff, VramPlanes, 0),
                (0x0c_ff7f, Text, 0),
                (0x0c_ffff, TextRegisters, 0),
                (0x0e_ffff, Open, 0x0d_0000),
                (0x0f_7fff, MainRam, 0x0f_0000),
                (0x0f_ffff, SystemRom, 0x3_8000),
                (0x1f_ffff, MainRam, 0x10_0000),
                (0x5f_ffff, Open, 0x20_0000),
            ],
        );
        s.dictionary = true;
        check(
            s,
            0x0c_ff80,
            &[
                (0x0c_ffff, TextRegisters, 0),
                (0x0d_7fff, DictionaryRom, 0),
                (0x0d_9fff, SettingsRam, 0),
                (0x0e_ffff, Open, 0x0d_a000),
                (0x0f_7fff, MainRam, 0x0f_0000),
            ],
        );
        s.main_ram = true;
        check(
            s,
            0,
            &[(0x0f_7fff, MainRam, 0), (0x0f_ffff, SystemRom, 0x3_8000)],
        );
        s.boot_ram = true;
        check(
            s,
            0,
            &[(0x1f_ffff, MainRam, 0), (0x5f_ffff, Open, 0x20_0000)],
        );
    }

    #[test]
    fn high_boundaries() {
        use Region::{
            BackupRam, DictionaryRom, ExtensionRom, FontRom, IcCard, Open, OsRom, SettingsRam,
            SpriteRam, SystemRom, VramOneLayer, VramTwoLayers, WaveRam,
        };
        check(
            Switches::POWER_ON,
            0x20_0000,
            &[
                (0x5f_ffff, Open, 0x20_0000),
                (0x67_ffff, OsRom, 0),
                (0x87_ffff, ExtensionRom, 0),
                (0x9f_ffff, Open, 0x88_0000),
                (0xa7_ffff, VramTwoLayers, 0),
                (0xaf_ffff, VramTwoLayers, 0),
                (0xb7_ffff, VramOneLayer, 0),
                (0xbf_ffff, VramOneLayer, 0),
                (0xc1_ffff, SpriteRam, 0),
                (0xcf_ffff, Open, 0xc2_0000),
                (0xdf_ffff, IcCard, 0),
                (0xe7_ffff, Open, 0xe0_0000),
                (0xef_ffff, DictionaryRom, 0),
                (0xf3_ffff, FontRom, 0),
                (0xf4_1fff, SettingsRam, 0),
                (0xf4_7fff, BackupRam, 0),
                (0xf7_ffff, Open, 0xf4_8000),
                (0xf8_0fff, WaveRam, 0),
                (0xfb_ffff, Open, 0xf8_1000),
                (0xff_ffff, SystemRom, 0),
            ],
        );
    }

    #[test]
    fn backup_blocks_are_protected_one_by_one() {
        let mut s = Switches::POWER_ON;
        assert!(s.write(0x0486, 0x04));
        assert!(s.backup_writable(0x1fff) && !s.backup_writable(0x2000));
        assert!(!s.backup_writable(0x3fff) && s.backup_writable(0x4000));
    }

    #[test]
    fn offsets_stay_inside_their_memory() {
        let s = Switches {
            dictionary: true,
            dictionary_bank: 15,
            ..Switches::POWER_ON
        };
        for address in (0..0x100_0000).step_by(0x80) {
            for address in [address, address + 0x7f] {
                let location = decode(address, s);
                let size = match location.region {
                    Region::MainRam | Region::ExtensionRom => 0x20_0000,
                    Region::VramTwoLayers | Region::VramOneLayer => VRAM_SIZE,
                    Region::DictionaryRom | Region::OsRom => 0x8_0000,
                    Region::SystemRom | Region::FontRom => 0x4_0000,
                    Region::VramPlanes | Region::Text => 0x8000,
                    Region::TextRegisters => 0x80,
                    Region::SettingsRam => SETTINGS_RAM_SIZE,
                    Region::BackupRam => BACKUP_RAM_SIZE,
                    Region::SpriteRam => SPRITE_RAM_SIZE,
                    Region::IcCard => 0x10_0000,
                    Region::WaveRam => 0x1000,
                    Region::Open => u32::MAX,
                };
                assert!(location.offset < size, "{address:06x} {location:?}");
            }
        }
    }
}

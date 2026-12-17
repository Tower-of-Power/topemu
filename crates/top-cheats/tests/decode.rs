// SPDX-License-Identifier: MPL-2.0
//! Known-answer decoding vectors and engine application on synthetic
//! memory. No commercial code or ROM data is used: every vector below is
//! either the worked example from the public format documents or was
//! computed by hand from the published formulas.

use top_cheats::{DecodeError, Kind, Memory, Patch, Patches, System, apply_ram, decode, validate};

#[test]
fn mega_drive_game_genie_published_example() {
    // B. Westley, lamp.c header (1993) and cheatarcade.com both state
    // SCRA-BJX0 is address 0x0000_9C76, value 0x5478.
    assert_eq!(
        decode(System::MegaDrive, Kind::GameGenie, "SCRA-BJX0"),
        Ok(Patch::RomWord {
            address: 0x0000_9C76,
            value: 0x5478,
        })
    );
    // The all-zero code decodes to address 0, value 0, per the same
    // permutation (every bit is the zero symbol A).
    assert_eq!(
        decode(System::MegaDrive, Kind::GameGenie, "aaaa-aaaa"),
        Ok(Patch::RomWord {
            address: 0,
            value: 0,
        })
    );
}

#[test]
fn mega_drive_game_genie_rejects_bad_codes() {
    assert_eq!(
        decode(System::MegaDrive, Kind::GameGenie, "SCRA-BJX"),
        Err(DecodeError::WrongLength)
    );
    assert_eq!(
        decode(System::MegaDrive, Kind::GameGenie, "SCRA-BJX0X"),
        Err(DecodeError::WrongLength)
    );
    assert_eq!(
        decode(System::MegaDrive, Kind::GameGenie, "SCRA-BJXI"),
        Err(DecodeError::BadCharacter('I'))
    );
    assert_eq!(
        decode(System::MegaDrive, Kind::GameGenie, "  "),
        Err(DecodeError::Empty)
    );
}

#[test]
fn master_system_game_genie_hand_computed() {
    // Hand-computed from the SMS Power layout: value AB, address low
    // bits 234, high nibble 1 stored XOR F as E gives AB2-34E with no
    // compare. For a compare of 0x3C: 0x3C ^ 0xBA = 0x86, rotated left
    // by two is 0x1A, so digits G=1 and I=A (H is the check digit).
    assert_eq!(
        decode(System::MasterSystem, Kind::GameGenie, "AB2-34E"),
        Ok(Patch::RomByte {
            address: 0x1234,
            value: 0xAB,
            compare: None,
        })
    );
    assert_eq!(
        decode(System::MasterSystem, Kind::GameGenie, "AB2-34E-10A"),
        Ok(Patch::RomByte {
            address: 0x1234,
            value: 0xAB,
            compare: Some(0x3C),
        })
    );
    assert_eq!(
        decode(System::MasterSystem, Kind::GameGenie, "AB2-34"),
        Err(DecodeError::WrongLength)
    );
    assert_eq!(
        decode(System::MasterSystem, Kind::GameGenie, "AB2-34G"),
        Err(DecodeError::BadHexDigit('G'))
    );
}

#[test]
fn strict_widths_and_ranges() {
    // A 3-digit value is neither a byte nor a word.
    assert_eq!(
        decode(System::MegaDrive, Kind::Ram, "FF0000:ABC"),
        Err(DecodeError::ValueTooWide)
    );
    // An 8-digit address, and an uppercase prefix handled cleanly.
    assert_eq!(
        decode(System::MegaDrive, Kind::Ram, "FF000000:00"),
        Err(DecodeError::AddressTooWide)
    );
    assert!(decode(System::MegaDrive, Kind::Ram, "0XFF0000:00").is_ok());
    // A Master System raw address is exactly four digits.
    assert_eq!(
        decode(System::MasterSystem, Kind::Ram, "1C000:AB"),
        Err(DecodeError::AddressTooWide)
    );
    // A Mega Drive Game Genie code for an odd address is refused
    // rather than silently never matching. AAAT-AAAB encodes
    // address 0x000101, value 0, by the published permutation.
    assert_eq!(
        decode(System::MegaDrive, Kind::GameGenie, "AAAT-AAAB"),
        Err(DecodeError::OddAddress)
    );
    // Range validation per system.
    assert!(
        validate(
            System::MegaDrive,
            Patch::RamByte {
                address: 0x00FF_0000,
                value: 0
            }
        )
        .is_ok()
    );
    assert!(matches!(
        validate(
            System::MegaDrive,
            Patch::RamByte {
                address: 0x0000_1000,
                value: 0
            }
        ),
        Err(DecodeError::OutOfRange(_))
    ));
    // A word at a region's last byte would half-apply: refused.
    assert!(matches!(
        validate(
            System::MegaDrive,
            Patch::RamWord {
                address: 0x00FF_FFFF,
                value: 0
            }
        ),
        Err(DecodeError::OutOfRange(_))
    ));
    assert!(matches!(
        validate(
            System::MasterSystem,
            Patch::RamWord {
                address: 0xFFFF,
                value: 0
            }
        ),
        Err(DecodeError::OutOfRange(_))
    ));
    assert!(
        validate(
            System::MasterSystem,
            Patch::RamWord {
                address: 0xFFFE,
                value: 0
            }
        )
        .is_ok()
    );
    // A value overflow is a value error, not an address error.
    assert_eq!(
        decode(System::MegaDrive, Kind::Ram, "FF0000:0000000000"),
        Err(DecodeError::ValueTooWide)
    );
}

#[test]
fn master_system_par_layout() {
    // SMS Power: 00AAAAVV, first byte ignored, AAAA a Z80 RAM address.
    assert_eq!(
        decode(System::MasterSystem, Kind::Par, "00C1237F"),
        Ok(Patch::RamByte {
            address: 0xC123,
            value: 0x7F,
        })
    );
    // Pin the "first byte ignored" behaviour: any first byte decodes
    // to the same patch.
    assert_eq!(
        decode(System::MasterSystem, Kind::Par, "FFC1237F"),
        decode(System::MasterSystem, Kind::Par, "00C1237F")
    );
    assert_eq!(
        decode(System::MasterSystem, Kind::Par, "00C1237"),
        Err(DecodeError::WrongLength)
    );
}

#[test]
fn raw_address_value_forms() {
    assert_eq!(
        decode(System::MegaDrive, Kind::Ram, "FF0000:00FF"),
        Ok(Patch::RamWord {
            address: 0x00FF_0000,
            value: 0x00FF,
        })
    );
    assert_eq!(
        decode(System::MegaDrive, Kind::Par, "ff0010=7f"),
        Ok(Patch::RamByte {
            address: 0x00FF_0010,
            value: 0x7F,
        })
    );
    assert_eq!(
        decode(System::MasterSystem, Kind::Ram, "C000:00"),
        Ok(Patch::RamByte {
            address: 0xC000,
            value: 0
        })
    );
    assert_eq!(
        decode(System::MegaDrive, Kind::Ram, "FF0000"),
        Err(DecodeError::MissingSeparator)
    );
    assert_eq!(
        decode(System::MegaDrive, Kind::Ram, "FF0000:00000"),
        Err(DecodeError::ValueTooWide)
    );
}

/// A flat synthetic guest memory for engine tests.
struct Flat {
    rom: Vec<u8>,
    ram: Vec<u8>,
    ram_base: u32,
}

impl Memory for Flat {
    fn write_byte(&mut self, address: u32, value: u8) {
        if let Some(offset) = address.checked_sub(self.ram_base)
            && let Some(byte) = self.ram.get_mut(offset as usize)
        {
            *byte = value;
        }
    }
}

impl Flat {
    fn rom_word(&self, patches: &Patches, address: u32) -> u16 {
        if !patches.rom_is_empty()
            && let Some(value) = patches.rom_word(address)
        {
            return value;
        }
        let at = address as usize;
        u16::from_be_bytes([self.rom[at], self.rom[at + 1]])
    }
}

#[test]
fn engine_patches_synthetic_rom_and_ram() {
    let mut guest = Flat {
        rom: vec![0x11; 0x10000],
        ram: vec![0; 0x10000],
        ram_base: 0x00FF_0000,
    };
    guest.rom[0x9C76] = 0x12;
    guest.rom[0x9C77] = 0x34;
    let patches = Patches::from_patches([
        decode(System::MegaDrive, Kind::GameGenie, "SCRA-BJX0").unwrap(),
        decode(System::MegaDrive, Kind::Ram, "FF0010:ABCD").unwrap(),
        decode(System::MegaDrive, Kind::Par, "FF0020:01").unwrap(),
    ]);
    assert!(!patches.is_empty());
    assert_eq!(guest.rom_word(&patches, 0x9C76), 0x5478);
    assert_eq!(guest.rom_word(&patches, 0x0100), 0x1111);
    apply_ram(System::MegaDrive, &patches, &mut guest);
    assert_eq!(&guest.ram[0x10..0x12], &[0xAB, 0xCD]); // big-endian word
    assert_eq!(guest.ram[0x20], 0x01);
}

#[test]
fn engine_compare_byte_gates_the_patch() {
    let patches = Patches::from_patches([Patch::RomByte {
        address: 0x1234,
        value: 0xAB,
        compare: Some(0x3C),
    }]);
    assert_eq!(patches.rom_byte(0x1234, 0x3C), Some(0xAB));
    assert_eq!(patches.rom_byte(0x1234, 0x3D), None);
    assert_eq!(patches.rom_byte(0x1235, 0x3C), None);
}

/// A bounded region that writes a word whole or not at all, as the
/// core appliers do.
struct Bounded {
    bytes: Vec<u8>,
    base: u32,
}

impl Memory for Bounded {
    fn write_byte(&mut self, address: u32, value: u8) {
        if let Some(offset) = address.checked_sub(self.base)
            && let Some(byte) = self.bytes.get_mut(offset as usize)
        {
            *byte = value;
        }
    }

    fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
        if let Some(offset) = address.checked_sub(self.base).map(|o| o as usize)
            && let Some(slot) = self.bytes.get_mut(offset..offset + 2)
        {
            slot.copy_from_slice(&bytes);
        }
    }
}

#[test]
fn word_at_region_end_is_skipped_whole() {
    let patches = Patches::from_patches([Patch::RamWord {
        address: 0x00FF_FFFF,
        value: 0xABCD,
    }]);
    let mut guest = Bounded {
        bytes: vec![0; 0x10000],
        base: 0x00FF_0000,
    };
    apply_ram(System::MegaDrive, &patches, &mut guest);
    assert!(guest.bytes.iter().all(|byte| *byte == 0));
    // One byte earlier the whole word lands.
    let patches = Patches::from_patches([Patch::RamWord {
        address: 0x00FF_FFFE,
        value: 0xABCD,
    }]);
    apply_ram(System::MegaDrive, &patches, &mut guest);
    assert_eq!(&guest.bytes[0xFFFE..], &[0xAB, 0xCD]);
}

#[test]
fn empty_engine_changes_nothing() {
    let patches = Patches::new();
    assert!(patches.is_empty() && patches.rom_is_empty());
    assert_eq!(patches.rom_word(0x9C76), None);
    let mut guest = Flat {
        rom: vec![0; 0x200],
        ram: vec![0xEE; 0x200],
        ram_base: 0x00FF_0000,
    };
    apply_ram(System::MegaDrive, &patches, &mut guest);
    assert!(guest.ram.iter().all(|byte| *byte == 0xEE));
}

#[test]
fn atari_2600_ram_codes_are_raw_bytes_in_riot_ram() {
    let patch = decode(System::Atari2600, Kind::Ram, "00A3:09").unwrap();
    assert_eq!(
        patch,
        Patch::RamByte {
            address: 0xa3,
            value: 9
        }
    );
    assert_eq!(validate(System::Atari2600, patch), Ok(()));
    // A word, a missing separator and addresses outside $80..=$FF are refused.
    assert!(decode(System::Atari2600, Kind::Ram, "80:1234").is_err());
    assert_eq!(
        decode(System::Atari2600, Kind::Ram, "80"),
        Err(DecodeError::MissingSeparator)
    );
    assert_eq!(
        decode(System::Atari2600, Kind::Ram, "12345:00"),
        Err(DecodeError::AddressTooWide)
    );
    for address in [0x7f, 0x100] {
        let patch = Patch::RamByte { address, value: 0 };
        assert!(validate(System::Atari2600, patch).is_err());
    }
    assert!(
        validate(
            System::Atari2600,
            Patch::RamWord {
                address: 0x80,
                value: 0
            }
        )
        .is_err()
    );
}

#[test]
fn atari_2600_rom_codes_address_the_image() {
    // Bank 3 of a 4 KiB-banked image, offset $123.
    let patch = decode(System::Atari2600, Kind::Rom, "3123:EA").unwrap();
    assert_eq!(
        patch,
        Patch::RomByte {
            address: 0x3123,
            value: 0xea,
            compare: None
        }
    );
    assert_eq!(validate(System::Atari2600, patch), Ok(()));
    assert!(
        validate(
            System::Atari2600,
            Patch::RomByte {
                address: 0x20_0000,
                value: 0,
                compare: None
            }
        )
        .is_err()
    );
    assert!(decode(System::Atari2600, Kind::Rom, "10:1234").is_err());
    assert!(decode(System::Atari2600, Kind::Rom, "1234567:00").is_err());
    // No code device exists for the console, and "rom" is the console's only
    // ROM form.
    for kind in [Kind::GameGenie, Kind::Par] {
        assert!(decode(System::Atari2600, kind, "0080:00").is_err());
    }
    assert!(decode(System::MegaDrive, Kind::Rom, "0:0").is_err());
    assert_eq!(Kind::from_key("rom"), Some(Kind::Rom));
    assert_eq!(Kind::Rom.key(), "rom");
}

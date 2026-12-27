// SPDX-License-Identifier: MPL-2.0
//! Known-answer decoding vectors and engine application on synthetic
//! memory. No commercial code or ROM data is used: every vector below is
//! either the worked example from the public format documents or was
//! computed by hand from the published formulas.

use top_cheats::{
    AdmitError, DecodeError, IndexEntry, Kind, Memory, Patch, Patches, System, admit_index_entry,
    apply_ram, decode, pce_wram_offset, validate,
};

#[test]
fn intv_raw_codes_use_word_addresses_and_respect_eight_bit_scratch_ram() {
    #[derive(Default)]
    struct Writes(Vec<(u32, Option<u8>, Option<[u8; 2]>)>);
    impl Memory for Writes {
        fn write_byte(&mut self, address: u32, value: u8) {
            self.0.push((address, Some(value), None));
        }

        fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
            self.0.push((address, None, Some(bytes)));
        }
    }

    let system = System::Intv;
    assert_eq!(system.key(), "intv");
    assert_eq!(System::from_key("intv"), Some(system));
    for code in [
        "0100:42",
        "01ef:ff",
        "0200:05",
        "0200:1234",
        "0x035f = abcd",
        "0400:12",
        "2000:3456",
        "4000:78",
        "8040:9abc",
        "ffff:01",
        "ffff:def0",
    ] {
        let patch = decode(system, Kind::Ram, code).unwrap();
        assert_eq!(validate(system, patch), Ok(()), "{code}");
        assert_eq!(patch.to_string().parse::<Patch>(), Ok(patch));
    }

    // 8-bit scratch RAM refuses 16-bit word writes.
    for address in [0x0100, 0x01ef] {
        assert_eq!(
            validate(system, Patch::RamWord { address, value: 1 }),
            Err(DecodeError::OutOfRange("the 8-bit scratch RAM"))
        );
    }

    // STIC registers, Intellivoice/ECS I/O, PSG, unused holes, Executive ROM,
    // GROM/GRAM and addresses past $FFFF are refused for both bytes and words.
    for address in [
        0x0000,
        0x003f,
        0x007f,
        0x0080,
        0x00ff,
        0x01f0,
        0x01ff,
        0x0360,
        0x03ff,
        0x1000,
        0x1fff,
        0x3000,
        0x37ff,
        0x3800,
        0x3fff,
        0x1_0000,
        u32::MAX,
    ] {
        assert!(
            validate(system, Patch::RamByte { address, value: 1 }).is_err(),
            "{address:#x}"
        );
        assert!(
            validate(system, Patch::RamWord { address, value: 1 }).is_err(),
            "{address:#x}"
        );
    }
    for kind in [Kind::GameGenie, Kind::Par, Kind::Rom] {
        assert!(decode(system, kind, "0200:12").is_err());
    }
    assert_eq!(
        decode(system, Kind::Ram, "10000:12"),
        Err(DecodeError::AddressTooWide)
    );
    assert!(
        validate(
            system,
            Patch::RomWord {
                address: 0x5000,
                value: 1,
            }
        )
        .is_err()
    );

    let patches = Patches::from_patches(
        ["0100:aa", "0200:05", "035f:1234", "8040:beef"]
            .map(|code| decode(system, Kind::Ram, code).unwrap()),
    );
    assert_eq!(patches.validate_for(system), Ok(()));
    let mut writes = Writes::default();
    apply_ram(system, &patches, &mut writes);
    assert_eq!(
        writes.0,
        [
            (0x0100, Some(0xaa), None),
            (0x0200, Some(0x05), None),
            (0x035f, None, Some([0x12, 0x34])),
            (0x8040, None, Some([0xbe, 0xef])),
        ]
    );
}

#[test]
fn psx_raw_codes_accept_only_whole_physical_ram_and_scratchpad_writes() {
    #[derive(Default)]
    struct Writes(Vec<(u32, u8)>);
    impl Memory for Writes {
        fn write_byte(&mut self, address: u32, value: u8) {
            self.0.push((address, value));
        }
    }

    let system = System::Psx;
    assert_eq!(system.key(), "psx");
    assert_eq!(System::from_key("psx"), Some(system));
    for code in [
        "0:12",
        "001ffffe:1234",
        "001fffff:ff",
        "0x1f800000 = 5678",
        "1f8003fe:abcd",
        "1f8003ff:80",
    ] {
        let patch = decode(system, Kind::Ram, code).unwrap();
        assert_eq!(validate(system, patch), Ok(()));
        assert_eq!(patch.to_string().parse::<Patch>(), Ok(patch));
    }
    // Both physical mirrors and cached/uncached segment aliases are excluded.
    for address in [
        0x0020_0000,
        0x007f_ffff,
        0x8000_0000,
        0xa000_0000,
        0x1f7f_ffff,
        0x1f80_0400,
        0x1f80_1810,
        0x1fc0_0000,
        0x9f80_0000,
        0xbf80_0000,
        u32::MAX,
    ] {
        assert!(validate(system, Patch::RamByte { address, value: 1 }).is_err());
    }
    for address in [0x001f_ffff, 0x1f7f_ffff, 0x1f80_03ff, u32::MAX] {
        assert!(validate(system, Patch::RamWord { address, value: 1 }).is_err());
    }
    for kind in [Kind::GameGenie, Kind::Par, Kind::Rom] {
        assert!(decode(system, kind, "00000000:12").is_err());
    }
    assert_eq!(
        decode(system, Kind::Ram, "000000000:12"),
        Err(DecodeError::AddressTooWide)
    );

    let patches = Patches::from_patches(
        [
            "0:0a",
            "00000001:1234",
            "001ffffe:5678",
            "1f8003fe:abcd",
            "1f8003ff:ff",
        ]
        .map(|code| decode(system, Kind::Ram, code).unwrap()),
    );
    assert_eq!(patches.validate_for(system), Ok(()));
    let mut writes = Writes::default();
    apply_ram(system, &patches, &mut writes);
    assert_eq!(
        writes.0,
        [
            (0, 0x0a),
            (1, 0x34),
            (2, 0x12),
            (0x001f_fffe, 0x78),
            (0x001f_ffff, 0x56),
            (0x1f80_03fe, 0xcd),
            (0x1f80_03ff, 0xab),
            (0x1f80_03ff, 0xff),
        ]
    );
}

#[test]
fn tdo_ram_codes_use_canonical_addresses_and_big_endian_halfwords() {
    #[derive(Default)]
    struct Writes(Vec<(u32, u8)>);
    impl Memory for Writes {
        fn write_byte(&mut self, address: u32, value: u8) {
            self.0.push((address, value));
        }
    }

    let system = System::Tdo;
    assert_eq!(system.key(), "tdo");
    assert_eq!(System::from_key("tdo"), Some(system));
    let patches = Patches::from_patches(
        ["0:A", "0x001ffffe = 1234", "00200000:5678", "002fffff:ff"]
            .map(|code| decode(system, Kind::Ram, code).unwrap()),
    );
    assert_eq!(patches.validate_for(system), Ok(()));
    let mut writes = Writes::default();
    apply_ram(system, &patches, &mut writes);
    assert_eq!(
        writes.0,
        [
            (0, 0x0a),
            (0x001f_fffe, 0x12),
            (0x001f_ffff, 0x34),
            (0x0020_0000, 0x56),
            (0x0020_0001, 0x78),
            (0x002f_ffff, 0xff),
        ]
    );
}

#[test]
fn tdo_ram_rejects_misaligned_crossing_and_non_ram_patches() {
    let system = System::Tdo;
    for address in [1, 0x001f_ffff, 0x0020_0001, 0x002f_ffff] {
        assert_eq!(
            validate(system, Patch::RamWord { address, value: 0 }),
            Err(DecodeError::OddAddress),
        );
    }
    for address in [0x0030_0000, 0x0300_0000, 0x0314_0000, 0x0320_0000, u32::MAX] {
        assert_eq!(
            validate(system, Patch::RamByte { address, value: 0 }),
            Err(DecodeError::OutOfRange("RAM")),
        );
    }
    for kind in [Kind::GameGenie, Kind::Par, Kind::Rom] {
        assert!(decode(system, kind, "00000000:00").is_err());
    }
    for patch in [
        Patch::RomByte {
            address: 0,
            value: 0,
            compare: None,
        },
        Patch::RomWord {
            address: 0,
            value: 0,
        },
        Patch::RamWord {
            address: 0x0030_0000,
            value: 0,
        },
    ] {
        assert!(validate(system, patch).is_err());
    }
    assert_eq!(
        decode(system, Kind::Ram, "000000000:12"),
        Err(DecodeError::AddressTooWide),
    );
    assert_eq!(
        decode(system, Kind::Ram, "00000000:12345678"),
        Err(DecodeError::ValueTooWide),
    );
}

#[test]
fn lynx_ram_and_physical_rom_codes() {
    struct Ram(Vec<u8>);
    impl Memory for Ram {
        fn write_byte(&mut self, address: u32, value: u8) {
            self.0[address as usize] = value;
        }
    }

    let system = System::Lynx;
    let word = decode(system, Kind::Ram, "FFFE:1234").unwrap();
    let byte = decode(system, Kind::Ram, "0000:A").unwrap();
    let invalid = decode(system, Kind::Ram, "FFFF:1234").unwrap();
    assert!(validate(system, invalid).is_err());
    let rom = decode(system, Kind::Rom, "3:FE:7FF:42").unwrap();
    let patches = Patches::from_patches([word, byte, rom]);
    assert_eq!(patches.validate_for(system), Ok(()));
    assert_eq!(
        patches.lynx_rom_writes().collect::<Vec<_>>(),
        [(3, 254, 2047, 0x42)]
    );
    let mut ram = Ram(vec![0; 65536]);
    apply_ram(system, &patches, &mut ram);
    assert_eq!(ram.0[0], 10);
    assert_eq!(ram.0[0xfffe..], [0x34, 0x12]);
    for code in ["4:0:0:42", "0:100:0:42", "0:0:800:42", "001000:42"] {
        assert!(decode(system, Kind::Rom, code).is_err());
    }
    for kind in [Kind::GameGenie, Kind::Par] {
        assert!(decode(system, kind, "01234567").is_err());
    }
}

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

/// The two Pocket RAM views as one 16 KiB block starting at `$4000`.
struct PocketRam([u8; 0x4000]);

impl Memory for PocketRam {
    fn write_byte(&mut self, address: u32, value: u8) {
        let offset = (address as usize).checked_sub(0x4000);
        if let Some(cell) = offset.and_then(|offset| self.0.get_mut(offset)) {
            *cell = value;
        }
    }
}

#[test]
fn neo_geo_pocket_ram_codes_are_bytes_and_little_endian_words() {
    let byte = decode(System::NeoGeoPocket, Kind::Ram, "4020:11").unwrap();
    assert_eq!(
        byte,
        Patch::RamByte {
            address: 0x4020,
            value: 0x11
        }
    );
    assert_eq!(validate(System::NeoGeoPocket, byte), Ok(()));
    let word = decode(System::NeoGeoPocket, Kind::Ram, "0x7ffe=3344").unwrap();
    assert_eq!(
        word,
        Patch::RamWord {
            address: 0x7ffe,
            value: 0x3344
        }
    );
    assert_eq!(validate(System::NeoGeoPocket, word), Ok(()));
    // Unaligned words are legal: the CPU has no alignment rule.
    assert_eq!(
        validate(
            System::NeoGeoPocket,
            decode(System::NeoGeoPocket, Kind::Ram, "4021:1234").unwrap()
        ),
        Ok(())
    );
    // A word is written little-endian, the CPU's byte order.
    let mut guest = PocketRam([0; 0x4000]);
    let patches = Patches::from_patches([word, byte]);
    apply_ram(System::NeoGeoPocket, &patches, &mut guest);
    assert_eq!(
        (guest.0[0x20], guest.0[0x3ffe], guest.0[0x3fff]),
        (0x11, 0x44, 0x33)
    );
}

#[test]
fn neo_geo_pocket_refuses_everything_outside_its_two_ram_views() {
    for address in [0x3fff, 0x7, 0x8000, 0x00ff_ffff, 0x20_0000] {
        let patch = Patch::RamByte { address, value: 0 };
        assert!(
            validate(System::NeoGeoPocket, patch).is_err(),
            "{address:#x}"
        );
    }
    // The last byte of work RAM and the first of shared RAM are two views.
    for address in [0x6fff, 0x7fff] {
        let word = Patch::RamWord { address, value: 0 };
        assert!(
            validate(System::NeoGeoPocket, word).is_err(),
            "{address:#x}"
        );
    }
    for address in [0x4000, 0x6fff, 0x7000, 0x7fff] {
        let byte = Patch::RamByte { address, value: 0 };
        assert_eq!(validate(System::NeoGeoPocket, byte), Ok(()), "{address:#x}");
    }
    // Only the raw RAM form exists: the cartridge is flash and there is no
    // code device.
    for kind in [Kind::GameGenie, Kind::Par, Kind::Rom] {
        assert!(decode(System::NeoGeoPocket, kind, "4000:00").is_err());
    }
    assert!(
        validate(
            System::NeoGeoPocket,
            Patch::RomByte {
                address: 0,
                value: 0,
                compare: None
            }
        )
        .is_err()
    );
    assert_eq!(
        decode(System::NeoGeoPocket, Kind::Ram, "4000"),
        Err(DecodeError::MissingSeparator)
    );
    assert_eq!(
        decode(System::NeoGeoPocket, Kind::Ram, "1234567:00"),
        Err(DecodeError::AddressTooWide)
    );
    assert_eq!(
        decode(System::NeoGeoPocket, Kind::Ram, "4000:123"),
        Err(DecodeError::ValueTooWide)
    );
}

#[test]
fn index_entries_apply_only_to_the_rom_they_were_validated_for() {
    let rom = [0x5a; 20];
    let other = [0xa5; 20];
    let codes = ["4020:11", "6ffe:3344"];
    let entry = IndexEntry {
        served_for: rom,
        validated: Some(rom),
        kind: "ram",
        codes: &codes,
    };
    assert_eq!(
        admit_index_entry(System::NeoGeoPocket, &rom, &entry),
        Ok(vec![
            Patch::RamByte {
                address: 0x4020,
                value: 0x11
            },
            Patch::RamWord {
                address: 0x6ffe,
                value: 0x3344
            },
        ])
    );
    // The same entry on a different ROM is refused, from either hash.
    assert_eq!(
        admit_index_entry(System::NeoGeoPocket, &other, &entry),
        Err(AdmitError::HashMismatch)
    );
    let served_elsewhere = IndexEntry {
        served_for: other,
        ..entry
    };
    assert_eq!(
        admit_index_entry(System::NeoGeoPocket, &rom, &served_elsewhere),
        Err(AdmitError::HashMismatch)
    );
    let validated_elsewhere = IndexEntry {
        validated: Some(other),
        ..entry
    };
    assert_eq!(
        admit_index_entry(System::NeoGeoPocket, &rom, &validated_elsewhere),
        Err(AdmitError::HashMismatch)
    );
    // An index that carries no validated hash is still bound by its key.
    let keyed = IndexEntry {
        validated: None,
        ..entry
    };
    assert!(admit_index_entry(System::NeoGeoPocket, &rom, &keyed).is_ok());
    // The schema example's all-zero hash is never a real ROM.
    let zero = IndexEntry {
        served_for: [0; 20],
        validated: Some([0; 20]),
        ..entry
    };
    assert_eq!(
        admit_index_entry(System::NeoGeoPocket, &[0; 20], &zero),
        Err(AdmitError::PlaceholderHash)
    );
    // A placeholder entry is refused on a real ROM too, before the mismatch.
    assert_eq!(
        admit_index_entry(System::NeoGeoPocket, &rom, &zero),
        Err(AdmitError::PlaceholderHash)
    );
}

#[test]
fn index_entries_are_admitted_whole_or_not_at_all() {
    let rom = [7; 20];
    let entry = |kind, codes| IndexEntry {
        served_for: rom,
        validated: Some(rom),
        kind,
        codes,
    };
    // One bad code refuses the whole entry, so a half-valid set never applies.
    let mixed = ["4020:11", "8000:11"];
    assert_eq!(
        admit_index_entry(System::NeoGeoPocket, &rom, &entry("ram", &mixed)),
        Err(AdmitError::Code(DecodeError::OutOfRange("RAM")))
    );
    assert_eq!(
        admit_index_entry(System::NeoGeoPocket, &rom, &entry("ram", &[])),
        Err(AdmitError::NoCodes)
    );
    assert_eq!(
        admit_index_entry(System::NeoGeoPocket, &rom, &entry("cloak", &["4020:11"])),
        Err(AdmitError::UnknownKind)
    );
    assert!(matches!(
        admit_index_entry(System::NeoGeoPocket, &rom, &entry("par", &["4020:11"])),
        Err(AdmitError::Code(_))
    ));
}

struct NeoGeoWorkRam(Box<[u8]>);

impl Memory for NeoGeoWorkRam {
    fn write_byte(&mut self, address: u32, value: u8) {
        if let Some(offset) = address.checked_sub(0x10_0000)
            && let Some(cell) = self.0.get_mut(offset as usize)
        {
            *cell = value;
        }
    }

    fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
        if let Some(offset) = address.checked_sub(0x10_0000)
            && let Some(slice) = self.0.get_mut(offset as usize..offset as usize + 2)
        {
            slice.copy_from_slice(&bytes);
        }
    }
}

#[test]
fn neo_geo_ram_codes_are_bytes_and_big_endian_words() {
    let byte = decode(System::NeoGeo, Kind::Ram, "100020:11").unwrap();
    assert_eq!(
        byte,
        Patch::RamByte {
            address: 0x10_0020,
            value: 0x11
        }
    );
    assert_eq!(validate(System::NeoGeo, byte), Ok(()));
    let word = decode(System::NeoGeo, Kind::Ram, "0x10fffe=3344").unwrap();
    assert_eq!(
        word,
        Patch::RamWord {
            address: 0x10_fffe,
            value: 0x3344
        }
    );
    assert_eq!(validate(System::NeoGeo, word), Ok(()));
    // Words are written big-endian, the 68000's byte order.
    let mut guest = NeoGeoWorkRam(vec![0; 0x1_0000].into_boxed_slice());
    let patches = Patches::from_patches([word, byte]);
    apply_ram(System::NeoGeo, &patches, &mut guest);
    assert_eq!(
        (guest.0[0x0020], guest.0[0xfffe], guest.0[0xffff]),
        (0x11, 0x33, 0x44)
    );
}

#[test]
fn neo_geo_refuses_everything_outside_canonical_work_ram() {
    for address in [
        0x00_0000, 0x00_0100, 0x0f_ffff, 0x11_0000, 0x1f_ffff, 0x00_f800, 0xd0_0000, 0xff_ffff,
    ] {
        let patch = Patch::RamByte { address, value: 0 };
        assert!(validate(System::NeoGeo, patch).is_err(), "{address:#x}");
    }
    // Word straddling the end of canonical work RAM is refused whole.
    assert!(
        validate(
            System::NeoGeo,
            Patch::RamWord {
                address: 0x10_ffff,
                value: 0
            }
        )
        .is_err()
    );
    for address in [0x10_0000, 0x10_ffff] {
        assert_eq!(
            validate(System::NeoGeo, Patch::RamByte { address, value: 0 }),
            Ok(()),
            "{address:#x}"
        );
    }
    // Only raw RAM codes exist; ROM hacks use IPS/BPS/UPS region patches.
    for kind in [Kind::GameGenie, Kind::Par, Kind::Rom] {
        assert!(decode(System::NeoGeo, kind, "100000:00").is_err());
    }
    assert!(
        validate(
            System::NeoGeo,
            Patch::RomByte {
                address: 0,
                value: 0,
                compare: None
            }
        )
        .is_err()
    );
    assert_eq!(
        decode(System::NeoGeo, Kind::Ram, "100000"),
        Err(DecodeError::MissingSeparator)
    );
    assert_eq!(
        decode(System::NeoGeo, Kind::Ram, "1234567:00"),
        Err(DecodeError::AddressTooWide)
    );
    assert_eq!(
        decode(System::NeoGeo, Kind::Ram, "100000:123"),
        Err(DecodeError::ValueTooWide)
    );
}

#[test]
fn neo_geo_index_entries_admit_matching_hash_and_refuse_mismatch_or_bad_code() {
    let rom = [0x42; 20];
    let other = [0x24; 20];
    let codes = ["100020:5a", "100030:1234"];
    let entry = IndexEntry {
        served_for: rom,
        validated: Some(rom),
        kind: "ram",
        codes: &codes,
    };
    assert_eq!(
        admit_index_entry(System::NeoGeo, &rom, &entry),
        Ok(vec![
            Patch::RamByte {
                address: 0x10_0020,
                value: 0x5a
            },
            Patch::RamWord {
                address: 0x10_0030,
                value: 0x1234
            },
        ])
    );
    assert_eq!(
        admit_index_entry(System::NeoGeo, &other, &entry),
        Err(AdmitError::HashMismatch)
    );
    let mirror = ["100020:5a", "110000:01"];
    let bad_entry = IndexEntry {
        codes: &mirror,
        ..entry
    };
    assert_eq!(
        admit_index_entry(System::NeoGeo, &rom, &bad_entry),
        Err(AdmitError::Code(DecodeError::OutOfRange("RAM")))
    );
}

#[test]
fn snes_game_genie_decodes_known_example_and_round_trips_all_24_address_bits() {
    // Classic worked example: C222-D4DD -> $00:D0D8 = $AD.
    assert_eq!(
        decode(System::Snes, Kind::GameGenie, "C222-D4DD"),
        Ok(Patch::RomByte {
            address: 0x00_D0D8,
            value: 0xAD,
            compare: None,
        })
    );
    assert_eq!(
        top_cheats::snes_encode_game_genie(0x00_D0D8, 0xAD),
        Some(*b"C222-D4DD")
    );
    // Lowercase and whitespace tolerance.
    assert_eq!(
        decode(System::Snes, Kind::GameGenie, " c222 d4dd "),
        decode(System::Snes, Kind::GameGenie, "C222-D4DD")
    );
    // Exhaustive single-bit round-trip across all 24 address bits and byte values.
    for bit in 0..24u32 {
        let addr = 1u32 << bit;
        let val = u8::try_from((bit * 11 + 3) & 0xFF).unwrap();
        let encoded = top_cheats::snes_encode_game_genie(addr, val).unwrap();
        let text = core::str::from_utf8(&encoded).unwrap();
        assert_eq!(
            decode(System::Snes, Kind::GameGenie, text),
            Ok(Patch::RomByte {
                address: addr,
                value: val,
                compare: None,
            }),
            "bit {bit} ({text})"
        );
    }
    assert_eq!(top_cheats::snes_encode_game_genie(0x0100_0000, 0x00), None);
    assert_eq!(
        decode(System::Snes, Kind::GameGenie, "C222-D4D"),
        Err(DecodeError::WrongLength)
    );
    assert_eq!(
        decode(System::Snes, Kind::GameGenie, "C222-D4DZ"),
        Err(DecodeError::BadCharacter('Z'))
    );
    // ROM validation accepts canonical and mirror cartridge banks, rejects WRAM & I/O.
    for valid_rom in [0x00_8000, 0x80_8000, 0xC0_0000, 0x40_8000] {
        assert_eq!(
            validate(
                System::Snes,
                Patch::RomByte {
                    address: valid_rom,
                    value: 0xEA,
                    compare: None,
                }
            ),
            Ok(()),
            "{valid_rom:#x}"
        );
    }
    for non_rom in [
        0x7E_0000, 0x7F_FFFF, 0x00_0100, 0x80_1FFF, 0x00_2100, 0x00_4200,
    ] {
        assert!(
            validate(
                System::Snes,
                Patch::RomByte {
                    address: non_rom,
                    value: 0xEA,
                    compare: None,
                }
            )
            .is_err(),
            "{non_rom:#x}"
        );
    }
}

#[test]
fn snes_par_and_raw_ram_decode_validate_and_write_little_endian() {
    struct SnesWram([u8; 0x200]);
    impl Memory for SnesWram {
        fn write_byte(&mut self, address: u32, value: u8) {
            if let Some(off) = address.checked_sub(0x7E_0000)
                && let Ok(idx) = usize::try_from(off)
                && let Some(cell) = self.0.get_mut(idx)
            {
                *cell = value;
            }
        }
    }

    assert_eq!(
        decode(System::Snes, Kind::Par, "7E0DBE09"),
        Ok(Patch::RamByte {
            address: 0x7E_0DBE,
            value: 0x09,
        })
    );
    assert_eq!(
        decode(System::Snes, Kind::Par, "7e0dbe-09"),
        Ok(Patch::RamByte {
            address: 0x7E_0DBE,
            value: 0x09,
        })
    );
    assert_eq!(
        decode(System::Snes, Kind::Par, "7E0DBE0"),
        Err(DecodeError::WrongLength)
    );
    assert_eq!(
        decode(System::Snes, Kind::Par, "7E0DBE0G"),
        Err(DecodeError::BadHexDigit('G'))
    );
    // Valid WRAM, low-bank WRAM mirrors, and candidate SRAM apertures.
    for addr in [
        0x7E_0000, 0x7F_FFFF, 0x00_0000, 0x00_1FFF, 0x80_0123, 0x70_0005, 0x20_6005,
    ] {
        assert_eq!(
            validate(
                System::Snes,
                Patch::RamByte {
                    address: addr,
                    value: 0x55
                }
            ),
            Ok(()),
            "{addr:#x}"
        );
    }
    // ROM and I/O ports are refused for PAR/RAM writes.
    for bad in [0x00_2100, 0x00_4200, 0x00_8000, 0x80_8000, 0xC0_0000] {
        assert!(
            validate(
                System::Snes,
                Patch::RamByte {
                    address: bad,
                    value: 0x55
                }
            )
            .is_err(),
            "{bad:#x}"
        );
    }
    // Raw little-endian word write and boundary straddle rejection.
    let word = decode(System::Snes, Kind::Ram, "7E0100:1234").unwrap();
    assert_eq!(
        word,
        Patch::RamWord {
            address: 0x7E_0100,
            value: 0x1234,
        }
    );
    assert_eq!(validate(System::Snes, word), Ok(()));
    assert!(
        validate(
            System::Snes,
            Patch::RamWord {
                address: 0x00_1FFF,
                value: 0x1234,
            }
        )
        .is_err()
    );
    assert!(
        validate(
            System::Snes,
            Patch::RamWord {
                address: 0x7F_FFFF,
                value: 0x1234,
            }
        )
        .is_err()
    );
    let mut mem = SnesWram([0; 0x200]);
    let patches = Patches::from_patches([word]);
    apply_ram(System::Snes, &patches, &mut mem);
    assert_eq!((mem.0[0x100], mem.0[0x101]), (0x34, 0x12));
}

#[test]
fn nes_game_genie_decodes_known_codes_and_round_trips_all_bits() {
    assert_eq!(System::Nes.key(), "nes");
    assert_eq!(System::from_key("nes"), Some(System::Nes));

    // Classic 6-letter worked examples: SXIOPO ($91D9 = $AD), AATOZE ($906A = $08),
    // and GOSSIP ($D1DD = $14, where n[2] bit 3 is set and ignored on 6-letter decode).
    assert_eq!(
        decode(System::Nes, Kind::GameGenie, "SXIOPO"),
        Ok(Patch::RomByte {
            address: 0x91D9,
            value: 0xAD,
            compare: None,
        })
    );
    assert_eq!(
        top_cheats::nes_encode_game_genie_6(0x91D9, 0xAD),
        Some(*b"SXIOPO")
    );
    assert_eq!(
        decode(System::Nes, Kind::GameGenie, "AATOZE"),
        Ok(Patch::RomByte {
            address: 0x906A,
            value: 0x08,
            compare: None,
        })
    );
    assert_eq!(
        decode(System::Nes, Kind::GameGenie, "GOSSIP"),
        Ok(Patch::RomByte {
            address: 0xD1DD,
            value: 0x14,
            compare: None,
        })
    );

    // Classic 8-letter worked examples: SLXPLOVS ($9123 = $BD, compare $DE)
    // and GZLAAZEI ($8230 = $24, compare $D0).
    assert_eq!(
        decode(System::Nes, Kind::GameGenie, "SLXPLOVS"),
        Ok(Patch::RomByte {
            address: 0x9123,
            value: 0xBD,
            compare: Some(0xDE),
        })
    );
    assert_eq!(
        top_cheats::nes_encode_game_genie_8(0x9123, 0xBD, 0xDE),
        Some(*b"SLXPLOVS")
    );
    assert_eq!(
        decode(System::Nes, Kind::GameGenie, "GZLAAZEI"),
        Ok(Patch::RomByte {
            address: 0x8230,
            value: 0x24,
            compare: Some(0xD0),
        })
    );
    // Lowercase, hyphen, and whitespace tolerance.
    assert_eq!(
        decode(System::Nes, Kind::GameGenie, " slxp-lovs "),
        decode(System::Nes, Kind::GameGenie, "SLXPLOVS")
    );
}

#[test]
fn nes_game_genie_round_trips_every_bit_and_rejects_malformed_codes() {
    // Every single address, value, and compare bit round-trips cleanly.
    for bit in 0..15u32 {
        let addr = 0x8000 | (1u32 << bit);
        let short_bytes = top_cheats::nes_encode_game_genie_6(addr, 0).unwrap();
        let short_str = core::str::from_utf8(&short_bytes).unwrap();
        assert_eq!(
            decode(System::Nes, Kind::GameGenie, short_str),
            Ok(Patch::RomByte {
                address: addr,
                value: 0,
                compare: None,
            }),
            "6-letter addr bit {bit} ({short_str})"
        );
        let long_bytes = top_cheats::nes_encode_game_genie_8(addr, 0, 0).unwrap();
        let long_str = core::str::from_utf8(&long_bytes).unwrap();
        assert_eq!(
            decode(System::Nes, Kind::GameGenie, long_str),
            Ok(Patch::RomByte {
                address: addr,
                value: 0,
                compare: Some(0),
            }),
            "8-letter addr bit {bit} ({long_str})"
        );
    }
    for bit in 0..8u8 {
        let val = 1u8 << bit;
        let short_bytes = top_cheats::nes_encode_game_genie_6(0x8000, val).unwrap();
        let short_str = core::str::from_utf8(&short_bytes).unwrap();
        assert_eq!(
            decode(System::Nes, Kind::GameGenie, short_str),
            Ok(Patch::RomByte {
                address: 0x8000,
                value: val,
                compare: None,
            }),
            "6-letter val bit {bit} ({short_str})"
        );
        let long_bytes = top_cheats::nes_encode_game_genie_8(0x8000, val, 0).unwrap();
        let long_str = core::str::from_utf8(&long_bytes).unwrap();
        assert_eq!(
            decode(System::Nes, Kind::GameGenie, long_str),
            Ok(Patch::RomByte {
                address: 0x8000,
                value: val,
                compare: Some(0),
            }),
            "8-letter val bit {bit} ({long_str})"
        );
        let cmp_bytes = top_cheats::nes_encode_game_genie_8(0x8000, 0, val).unwrap();
        let cmp_str = core::str::from_utf8(&cmp_bytes).unwrap();
        assert_eq!(
            decode(System::Nes, Kind::GameGenie, cmp_str),
            Ok(Patch::RomByte {
                address: 0x8000,
                value: 0,
                compare: Some(val),
            }),
            "8-letter cmp bit {bit} ({cmp_str})"
        );
    }

    // Out-of-range ROM addresses and malformed codes.
    assert_eq!(top_cheats::nes_encode_game_genie_6(0x7FFF, 0x00), None);
    assert_eq!(top_cheats::nes_encode_game_genie_8(0x1_0000, 0, 0), None);
}

#[test]
fn nes_game_genie_validates_rom_window_and_refuses_bad_input() {
    assert_eq!(
        decode(System::Nes, Kind::GameGenie, "SXIOP"),
        Err(DecodeError::WrongLength)
    );
    assert_eq!(
        decode(System::Nes, Kind::GameGenie, "SXIOPOA"),
        Err(DecodeError::WrongLength)
    );
    assert_eq!(
        decode(System::Nes, Kind::GameGenie, "SLXPLOVSA"),
        Err(DecodeError::WrongLength)
    );
    assert_eq!(
        decode(System::Nes, Kind::GameGenie, "SXIOPB"),
        Err(DecodeError::BadCharacter('B'))
    );
    assert!(
        validate(
            System::Nes,
            Patch::RomByte {
                address: 0x7FFF,
                value: 0xEA,
                compare: None,
            }
        )
        .is_err()
    );
    assert!(
        validate(
            System::Nes,
            Patch::RomByte {
                address: 0x1_0000,
                value: 0xEA,
                compare: None,
            }
        )
        .is_err()
    );
    assert_eq!(
        validate(
            System::Nes,
            Patch::RomByte {
                address: 0x8000,
                value: 0xEA,
                compare: None,
            }
        ),
        Ok(())
    );
    assert_eq!(
        validate(
            System::Nes,
            Patch::RomByte {
                address: 0xFFFF,
                value: 0xEA,
                compare: Some(0x00),
            }
        ),
        Ok(())
    );
    // Raw ROM kind is refused (NES uses Game Genie for ROM overrides).
    assert!(decode(System::Nes, Kind::Rom, "8000:EA").is_err());
}

#[test]
fn nes_par_decodes_and_validates_address_window() {
    // PAR: 8-hex-digit 00AAAAVV.
    assert_eq!(
        decode(System::Nes, Kind::Par, "00075A09"),
        Ok(Patch::RamByte {
            address: 0x075A,
            value: 0x09,
        })
    );
    assert_eq!(
        decode(System::Nes, Kind::Par, "006000-42"),
        Ok(Patch::RamByte {
            address: 0x6000,
            value: 0x42,
        })
    );
    assert_eq!(
        decode(System::Nes, Kind::Par, "00075A0"),
        Err(DecodeError::WrongLength)
    );
    assert_eq!(
        decode(System::Nes, Kind::Par, "00075A0G"),
        Err(DecodeError::BadHexDigit('G'))
    );
    // Non-zero high byte fails validation rather than silently aliasing into 16-bit space.
    let bad_prefix = decode(System::Nes, Kind::Par, "01075A09").unwrap();
    assert!(validate(System::Nes, bad_prefix).is_err());

    // Canonical WRAM ($0000..=$07FF), WRAM mirrors ($0800..=$1FFF), and PRG-RAM ($6000..=$7FFF).
    for addr in [0x0000, 0x07FF, 0x0800, 0x1FFF, 0x6000, 0x7FFF] {
        assert_eq!(
            validate(
                System::Nes,
                Patch::RamByte {
                    address: addr,
                    value: 0x55,
                }
            ),
            Ok(()),
            "{addr:#x}"
        );
    }
    assert_eq!(top_cheats::nes_canonical_wram(0x1810), Some(0x0010));
    assert_eq!(top_cheats::nes_canonical_wram(0x2000), None);
    // PPU/APU/I/O ($2000..=$5FFF) and ROM ($8000..=$FFFF) are refused for PAR/RAM.
    for rejected in [0x2000, 0x2007, 0x4014, 0x4016, 0x5FFF, 0x8000, 0xFFFF] {
        assert!(
            validate(
                System::Nes,
                Patch::RamByte {
                    address: rejected,
                    value: 0x55,
                }
            )
            .is_err(),
            "{rejected:#x}"
        );
    }
}

#[test]
fn nes_raw_ram_validates_mirrors_words_and_little_endian_writes() {
    struct NesWram([u8; 0x800]);
    impl Memory for NesWram {
        fn write_byte(&mut self, address: u32, value: u8) {
            if let Some(off) = top_cheats::nes_canonical_wram(address)
                && let Ok(idx) = usize::try_from(off)
            {
                self.0[idx] = value;
            }
        }
    }

    // Raw RAM byte and little-endian word, plus 2 KiB mirror boundary refusal.
    let word = decode(System::Nes, Kind::Ram, "0010:1234").unwrap();
    assert_eq!(
        word,
        Patch::RamWord {
            address: 0x0010,
            value: 0x1234,
        }
    );
    assert_eq!(validate(System::Nes, word), Ok(()));
    assert_eq!(
        decode(System::Nes, Kind::Ram, "10000:00"),
        Err(DecodeError::AddressTooWide)
    );
    for boundary in [0x07FF, 0x0FFF, 0x17FF, 0x1FFF, 0x7FFF] {
        assert!(
            validate(
                System::Nes,
                Patch::RamWord {
                    address: boundary,
                    value: 0x1234,
                }
            )
            .is_err(),
            "boundary {boundary:#x}"
        );
    }
    let mut mem = NesWram([0; 0x800]);
    let patches = Patches::from_patches([word]);
    apply_ram(System::Nes, &patches, &mut mem);
    assert_eq!((mem.0[0x10], mem.0[0x11]), (0x34, 0x12));
}

#[test]
fn nes_index_entries_validate_per_rom_hash() {
    // Per-ROM hash validation via games index (`admit_index_entry`).
    let rom = [0xAB; 20];
    let other = [0xCD; 20];
    let gg_codes = ["SXIOPO", "SLXPLOVS"];
    let gg_entry = IndexEntry {
        served_for: rom,
        validated: Some(rom),
        kind: "game-genie",
        codes: &gg_codes,
    };
    assert_eq!(
        admit_index_entry(System::Nes, &rom, &gg_entry),
        Ok(vec![
            Patch::RomByte {
                address: 0x91D9,
                value: 0xAD,
                compare: None,
            },
            Patch::RomByte {
                address: 0x9123,
                value: 0xBD,
                compare: Some(0xDE),
            },
        ])
    );
    assert_eq!(
        admit_index_entry(System::Nes, &other, &gg_entry),
        Err(AdmitError::HashMismatch)
    );
    assert_eq!(
        admit_index_entry(System::Nes, &[0u8; 20], &gg_entry),
        Err(AdmitError::PlaceholderHash)
    );
    let par_codes = ["00075A09", "002000FF"];
    let bad_par = IndexEntry {
        served_for: rom,
        validated: Some(rom),
        kind: "par",
        codes: &par_codes,
    };
    assert_eq!(
        admit_index_entry(System::Nes, &rom, &bad_par),
        Err(AdmitError::Code(DecodeError::OutOfRange("RAM")))
    );
}

#[test]
fn pc_engine_ram_codes_reach_work_ram_in_either_address_form() {
    #[derive(Default)]
    struct Writes(Vec<(u32, u8)>);
    impl Memory for Writes {
        fn write_byte(&mut self, address: u32, value: u8) {
            if let Some(offset) = pce_wram_offset(address) {
                self.0.push((offset, value));
            }
        }
    }

    let system = System::PcEngine;
    assert_eq!(system.key(), "pce");
    assert_eq!(System::from_key("pce"), Some(system));
    let patches = Patches::from_patches(
        ["2000:63", "1F0010:05", "2002:1234"].map(|code| decode(system, Kind::Ram, code).unwrap()),
    );
    assert_eq!(patches.validate_for(system), Ok(()));
    let mut writes = Writes::default();
    apply_ram(system, &patches, &mut writes);
    writes.0.sort_unstable();
    assert_eq!(writes.0, [(0, 0x63), (2, 0x34), (3, 0x12), (0x10, 0x05)]);
    for outside in ["1FFF:01", "4000:01", "1F2000:01", "3FFF:1234"] {
        let admitted = decode(system, Kind::Ram, outside).and_then(|patch| validate(system, patch));
        assert!(admitted.is_err(), "{outside}");
    }
    for kind in [Kind::GameGenie, Kind::Par, Kind::Rom] {
        assert!(decode(system, kind, "2000:63").is_err(), "{kind:?}");
    }
}

#[test]
fn xegs_uses_byte_wide_ram_and_physical_cartridge_offsets() {
    let system = System::AtariXegs;
    assert_eq!(system.key(), "a8");
    assert_eq!(System::from_key("a8"), Some(system));
    let ram = decode(system, Kind::Ram, "FFFF:a5").unwrap();
    assert_eq!(
        ram,
        Patch::RamByte {
            address: 0xffff,
            value: 0xa5
        }
    );
    assert_eq!(validate(system, ram), Ok(()));
    assert_eq!(
        decode(system, Kind::Ram, "FFFF:1234"),
        Err(DecodeError::ValueTooWide)
    );

    let rom = decode(system, Kind::Rom, "1FFFFF:7f").unwrap();
    assert_eq!(
        rom,
        Patch::RomByte {
            address: 0x1f_ffff,
            value: 0x7f,
            compare: None
        }
    );
    assert_eq!(validate(system, rom), Ok(()));
    assert!(matches!(
        validate(system, decode(system, Kind::Rom, "200000:7f").unwrap()),
        Err(DecodeError::OutOfRange(_))
    ));
}

#[test]
fn odyssey2_codes_use_the_flat_ram_map_and_image_offsets() {
    let system = System::Odyssey2;
    assert_eq!(System::from_key(system.key()), Some(system));
    let admitted =
        |kind, code| decode(system, kind, code).and_then(|patch| validate(system, patch));
    for (kind, code) in [
        (Kind::Ram, "0:5"),
        (Kind::Ram, "BF:a5"),
        (Kind::Rom, "0:12"),
        (Kind::Rom, "3FFF:7f"),
    ] {
        assert_eq!(admitted(kind, code), Ok(()), "{code}");
    }
    for (kind, code) in [
        (Kind::Ram, "C0:05"),
        (Kind::Ram, "10:1234"),
        (Kind::Rom, "4000:05"),
        (Kind::GameGenie, "0010:05"),
        (Kind::Par, "0010:05"),
    ] {
        assert!(admitted(kind, code).is_err(), "{code}");
    }
}

#[test]
fn virtual_boy_codes_target_work_and_cartridge_ram_little_endian() {
    struct Log<'a>(&'a mut Vec<(u32, u8)>);
    impl top_cheats::Memory for Log<'_> {
        fn write_byte(&mut self, address: u32, value: u8) {
            self.0.push((address, value));
        }
    }

    let system = System::VirtualBoy;
    assert_eq!(system.key(), "vb");
    assert_eq!(System::from_key("vb"), Some(system));
    let admitted =
        |kind, code| decode(system, kind, code).and_then(|patch| validate(system, patch));
    for code in [
        "05000000:5",
        "0500FFFF:a5",
        "0500FFFE:1234",
        "06000000:ff",
        "0600FFFE:abcd",
    ] {
        assert_eq!(admitted(Kind::Ram, code), Ok(()), "{code}");
    }
    for (kind, code) in [
        (Kind::Ram, "04FFFFFF:01"),
        (Kind::Ram, "0500FFFF:1234"),
        (Kind::Ram, "05010000:01"),
        (Kind::Ram, "0600FFFF:1234"),
        (Kind::Ram, "07000000:01"),
        (Kind::Rom, "000000:01"),
        (Kind::GameGenie, "05000000:01"),
        (Kind::Par, "05000000:01"),
    ] {
        assert!(admitted(kind, code).is_err(), "{code}");
    }
    let patch = decode(system, Kind::Ram, "05000010:1234").unwrap();
    let patches = Patches::from_patches([patch]);
    let mut writes = Vec::new();
    top_cheats::apply_ram(system, &patches, &mut Log(&mut writes));
    assert_eq!(writes, vec![(0x0500_0010, 0x34), (0x0500_0011, 0x12)]);
}

#[test]
fn a_set_goes_through_its_patches_and_each_has_its_own_text() {
    let list = [
        (
            Patch::RamByte {
                address: 0xff_0010,
                value: 5,
            },
            "ram:FF0010:05",
        ),
        (
            Patch::RomByte {
                address: 0x10,
                value: 5,
                compare: Some(0xa0),
            },
            "rom:000010:A0?05",
        ),
        (
            Patch::RomByte {
                address: 0x10,
                value: 5,
                compare: None,
            },
            "rom:000010:05",
        ),
        (
            Patch::RomWord {
                address: 0x10,
                value: 5,
            },
            "rom:000010:0005",
        ),
        (
            Patch::RamWord {
                address: 0xff_0010,
                value: 5,
            },
            "ram:FF0010:0005",
        ),
    ];
    for (patch, text) in list {
        assert_eq!(patch.to_string(), text);
    }
    let set = Patches::from_patches(list.map(|(patch, _)| patch));
    assert_eq!(set.patches().count(), list.len());
    assert_eq!(Patches::from_patches(set.patches()), set);
}

#[test]
fn the_notation_of_a_patch_reads_back() {
    use top_cheats::Patch;

    for (patch, text) in [
        (
            Patch::RomWord {
                address: 0x12_3456,
                value: 0x4e71,
            },
            "rom:123456:4E71",
        ),
        (
            Patch::RomByte {
                address: 0x1234,
                value: 5,
                compare: None,
            },
            "rom:001234:05",
        ),
        (
            Patch::RomByte {
                address: 0x1234,
                value: 5,
                compare: Some(0xab),
            },
            "rom:001234:AB?05",
        ),
        (
            Patch::RamByte {
                address: 0xff_0010,
                value: 5,
            },
            "ram:FF0010:05",
        ),
        (
            Patch::RamWord {
                address: 0xff_0010,
                value: 5,
            },
            "ram:FF0010:0005",
        ),
    ] {
        assert_eq!(patch.to_string(), text);
        assert_eq!(text.parse(), Ok(patch));
    }
    for text in ["", "ram:FF0010", "ram:ff0010:05", "ram:FF0010:5", "gba:00"] {
        assert!(text.parse::<Patch>().is_err(), "{text}");
    }
}

#[test]
fn channel_f_codes_are_bytes_on_the_flat_achievement_map() {
    let system = System::ChannelF;
    assert_eq!(System::from_key(system.key()), Some(system));
    let admit = |kind, code| decode(system, kind, code).and_then(|patch| validate(system, patch));
    for code in ["003f:ff", "3040:12", "10840:01", "10c3f:00"] {
        assert_eq!(admit(Kind::Ram, code), Ok(()));
    }
    for code in [
        "40:01",
        "0840:01",
        "103f:01",
        "10c40:01",
        "10840:02",
        "0010:abcd",
    ] {
        assert!(admit(Kind::Ram, code).is_err());
    }
    for kind in [Kind::Rom, Kind::GameGenie, Kind::Par] {
        assert!(admit(kind, "0010:ff").is_err());
    }
}

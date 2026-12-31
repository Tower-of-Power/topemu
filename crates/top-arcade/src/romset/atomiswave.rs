// SPDX-License-Identifier: MPL-2.0
//! Sammy Atomiswave board metadata, region helpers and synthetic diagnostic
//! ROM set recipe (`docs/research/atomiswave/plan.md` §§3.1–3.2, 4).
//!
//! No copyrighted ROM, BIOS or key material is stored here. Firmware SHA-1
//! digests are media facts cited from `docs/research/atomiswave/README.md` §3
//! (MAME `7713cf7196a5f412c206117ce2c0d01320e5379f`,
//! `src/mame/sega/dc_atomiswave.cpp:841–850`, `single-source`).

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, sha1};
use crate::{
    BoardId, ClockRatio, DipBank, DipSetting, DipSwitch, DriverInfo, GameDef, NvramDecl, NvramKind,
    ScreenOrientation, ScreenSpec, VisibleRect,
};

/// Atomiswave rational scheduler grid on `DomainId::Arcade` (`plan.md` §4).
pub const GRID_HZ: u64 = 529_200_000_000;
/// Nominal 27 MHz video dot clock (`README.md` §§1, 6).
pub const PIXEL_CLOCK_HZ: u64 = 27_000_000;
/// Motherboard `BS62LV1023TC` battery-backed SRAM capacity (`128 KiB`).
pub const BATTERY_SRAM_BYTES: usize = 131_072;
/// Sammy `IC23` Macronix `29L001MC` boot flash capacity (`128 KiB`).
pub const BOOT_FLASH_IC23_BYTES: usize = 131_072;
/// Sega `IC48` `A29L004A` boot flash capacity (`512 KiB`, four 128 KiB slices).
pub const BOOT_FLASH_IC48_BYTES: usize = 524_288;
/// Maximum sparse cartridge capacity (`320 MiB`).
pub const MAX_CART_BYTES: usize = 320 * 1024 * 1024;

/// Distinct Atomiswave region IDs (`plan.md` §3.1).
pub const BOOT_FLASH_IC23: RegionId = RegionId::Other(1);
pub const BOOT_FLASH_IC48: RegionId = RegionId::Other(2);
pub const CART_PROGRAM: RegionId = RegionId::Other(3);
pub const CART_DATA: RegionId = RegionId::Other(4);
pub const COMM_MODULE: RegionId = RegionId::Other(5);

/// Verified `awbios` candidate SHA-1 digests (`README.md` §3, `single-source`).
pub const AWBIOS_IC23_REV1_SHA1: [u8; 20] = sha1(b"b4c1a26bc8906d5275eb28c701dff2b9365bcdfa");
pub const AWBIOS_IC23_REV2_SHA1: [u8; 20] = sha1(b"33024f9d51c04884c2b44ce146f340e7a857b959");
pub const AWBIOS_IC48_SHA1: [u8; 20] = sha1(b"5128fe2ddcced77332bdcab691c09958051fa564");

/// SW-1 (15 kHz / 31 kHz) and SW-2 (normal / test menu) DIP bank (`plan.md` §3.2).
/// Both switches default to off (`0`). Hardware polarity is applied at the board edge.
pub const DIPS: DipBank = DipBank {
    switches: &[
        DipSwitch {
            key: "sw1",
            mask: 1 << 0,
            default: 0,
            settings: &[
                DipSetting {
                    key: "15khz",
                    bits: 0,
                },
                DipSetting {
                    key: "31khz",
                    bits: 1 << 0,
                },
            ],
        },
        DipSwitch {
            key: "sw2",
            mask: 1 << 1,
            default: 0,
            settings: &[
                DipSetting {
                    key: "off",
                    bits: 0,
                },
                DipSetting {
                    key: "on",
                    bits: 1 << 1,
                },
            ],
        },
    ],
};

/// Persistent motherboard storage declarations (`plan.md` §3.2):
/// 131,072-byte battery SRAM plus mutable 128 KiB boot flash.
pub const NVRAM: &[NvramDecl] = &[
    NvramDecl {
        key: "sram",
        kind: NvramKind::BatterySram,
        length: BATTERY_SRAM_BYTES,
        erased: 0x00,
    },
    NvramDecl {
        key: "boot_flash",
        kind: NvramKind::Flash,
        length: BOOT_FLASH_IC23_BYTES,
        erased: 0xFF,
    },
];

/// Static Atomiswave board driver metadata (`plan.md` §§1, 3.2, 4).
pub const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::Atomiswave,
    epoch: 1,
    clock: ClockRatio::new(GRID_HZ, 1),
    screen: ScreenSpec {
        width: 858,
        height: 525,
        visible: VisibleRect {
            x: 0,
            y: 0,
            width: 640,
            height: 480,
        },
        orientation: ScreenOrientation::Rot0,
        refresh: ClockRatio::new(PIXEL_CLOCK_HZ, 858 * 525),
        pixel_clock: ClockRatio::new(PIXEL_CLOCK_HZ, 1),
    },
    dips: &[DIPS],
    nvram: NVRAM,
};

/// Region descriptor for the 128 KiB `IC23` boot flash (`0xFF` erased).
#[must_use]
pub const fn ic23_region() -> RomRegion {
    RomRegion {
        id: BOOT_FLASH_IC23,
        length: BOOT_FLASH_IC23_BYTES,
        erased: 0xFF,
    }
}

/// Region descriptor for the full 512 KiB `IC48` boot flash (`0xFF` erased).
#[must_use]
pub const fn ic48_region() -> RomRegion {
    RomRegion {
        id: BOOT_FLASH_IC48,
        length: BOOT_FLASH_IC48_BYTES,
        erased: 0xFF,
    }
}

/// Region descriptor for a cartridge program flash socket with explicit erase byte.
#[must_use]
pub const fn cart_program_region(length: usize, erased: u8) -> RomRegion {
    RomRegion {
        id: CART_PROGRAM,
        length,
        erased,
    }
}

/// Region descriptor for a sparse cartridge data space (up to 320 MiB) with
/// explicit erase byte (`0x00` for `dolphin`, `0xFF` for `ngbc`; `README.md` §4).
#[must_use]
pub const fn cart_data_region(length: usize, erased: u8) -> RomRegion {
    RomRegion {
        id: CART_DATA,
        length,
        erased,
    }
}

/// Region descriptor for an optional communication / network module image.
#[must_use]
pub const fn comm_module_region(length: usize, erased: u8) -> RomRegion {
    RomRegion {
        id: COMM_MODULE,
        length,
        erased,
    }
}

/// Sammy firmware set, `IC23` first listing (`README.md` §3, `single-source`).
///
/// The dump holds little-endian instruction words in address order, so it
/// loads [`LoadOp::Raw`]. A count in the dump itself shows the order: the SH-4
/// `rts` word is at 30 even offsets in file order and at 0 with the bytes of
/// each word swapped. The second listing differs from this one in six bytes
/// and stays outside the recipe until a revision can be selected.
pub const AWBIOS: RomSetDef = RomSetDef {
    regions: &[ic23_region()],
    entries: &[RomEntry {
        name: "bios0.ic23",
        region: BOOT_FLASH_IC23,
        offset: 0,
        length: BOOT_FLASH_IC23_BYTES,
        sha1: AWBIOS_IC23_REV1_SHA1,
        crc32: 0x719b_2b0b,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }],
    ..RomSetDef::empty("awbios")
};

/// The motherboard with its firmware and an empty cartridge slot.
pub const NO_CARTRIDGE: GameDef = GameDef {
    title: "Atomiswave (no cartridge)",
    driver: &DRIVER,
    set: &AWBIOS,
};

/// Program flash of a Type 1 cartridge at `IC18` (`8 MiB`).
pub const TYPE1_PROGRAM_BYTES: usize = 0x80_0000;
/// One mask ROM of a Type 1 cartridge (`16 MiB`). `IC11` is the first.
pub const TYPE1_DATA_BYTES: usize = 0x100_0000;

/// Dolphin Blue on a Type 1 cartridge: one program flash and five mask ROMs,
/// `IC11` to `IC15` (`README.md` §4, MAME `dc_atomiswave.cpp:1008–1019`,
/// `single-source`).
///
/// The images hold the bytes of the sockets, before the board logic. The
/// data region starts at cartridge address `0x0100_0000`.
pub const DOLPHIN: RomSetDef = RomSetDef {
    bios_sets: &["awbios"],
    regions: &[
        cart_program_region(TYPE1_PROGRAM_BYTES, 0x00),
        cart_data_region(5 * TYPE1_DATA_BYTES, 0x00),
    ],
    entries: &[
        RomEntry {
            name: "ax0401p01.ic18",
            region: CART_PROGRAM,
            offset: 0,
            length: TYPE1_PROGRAM_BYTES,
            sha1: sha1(b"cf3b5699f81235919dd3b1974d2ecb0376cb4552"),
            crc32: 0x195d_6328,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        },
        RomEntry {
            name: "ax0401m01.ic11",
            region: CART_DATA,
            offset: 0,
            length: TYPE1_DATA_BYTES,
            sha1: sha1(b"e0623c84f66cada37d4c9399a7a8fc6866933144"),
            crc32: 0x5e5d_ca57,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        },
        RomEntry {
            name: "ax0402m01.ic12",
            region: CART_DATA,
            offset: TYPE1_DATA_BYTES,
            length: TYPE1_DATA_BYTES,
            sha1: sha1(b"dcd23b8ddc82eab2f325266ffd7ed3fbc1bcdf71"),
            crc32: 0x77dd_4771,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        },
        RomEntry {
            name: "ax0403m01.ic13",
            region: CART_DATA,
            offset: 2 * TYPE1_DATA_BYTES,
            length: TYPE1_DATA_BYTES,
            sha1: sha1(b"eec35badcfbfe412b7104a86c2111f5a1b5fb5cd"),
            crc32: 0x911d_0674,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        },
        RomEntry {
            name: "ax0404m01.ic14",
            region: CART_DATA,
            offset: 3 * TYPE1_DATA_BYTES,
            length: TYPE1_DATA_BYTES,
            sha1: sha1(b"da686d86e176a9f24874d2916b1932f03a99a52d"),
            crc32: 0xf82a_4ca3,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        },
        RomEntry {
            name: "ax0405m01.ic15",
            region: CART_DATA,
            offset: 4 * TYPE1_DATA_BYTES,
            length: TYPE1_DATA_BYTES,
            sha1: sha1(b"490c3ec471018895b7268ee33498dddaccbbfd5a"),
            crc32: 0xb882_98d7,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        },
    ],
    ..RomSetDef::empty("dolphin")
};

/// Dolphin Blue. Its files are checked, and the start is refused until the
/// protection device of the cartridge is emulated.
pub const DOLPHIN_GAME: GameDef = GameDef {
    title: "Dolphin Blue",
    driver: &DRIVER,
    set: &DOLPHIN,
};

/// Project-owned synthetic diagnostic BIOS payload for media-free CI testing.
pub const DIAGNOSTIC_BIOS_BYTES: &[u8] = b"TopEmu Atomiswave diagnostic BIOS\n";
/// Project-owned synthetic diagnostic cartridge payload for media-free CI testing.
pub const DIAGNOSTIC_CART_BYTES: &[u8] = b"TopEmu Atomiswave diagnostic cart\n";

/// Auxiliary synthetic BIOS set used by [`DIAGNOSTIC`] for media-free CI tests.
pub const AWBIOS_DIAGNOSTIC: RomSetDef = RomSetDef {
    regions: &[ic23_region()],
    entries: &[RomEntry {
        name: "awbios_diag.ic23",
        region: BOOT_FLASH_IC23,
        offset: 0,
        length: DIAGNOSTIC_BIOS_BYTES.len(),
        sha1: sha1(b"5f68a7a447d2cccc5d7dd339f0cc1fb65833e73d"),
        crc32: 0x412e_a23b,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }],
    ..RomSetDef::empty("awbios_diag")
};

/// Project-owned synthetic Atomiswave diagnostic set recipe (media-free CI).
pub const DIAGNOSTIC: RomSetDef = RomSetDef {
    bios_sets: &["awbios_diag"],
    regions: &[
        cart_program_region(0x1000, 0xFF),
        cart_data_region(0x2000, 0x00),
    ],
    entries: &[RomEntry {
        name: "aw_diag.prog",
        region: CART_PROGRAM,
        offset: 0,
        length: DIAGNOSTIC_CART_BYTES.len(),
        sha1: sha1(b"e83bb09c20aa7f52c781cc85151106ccbf8d21f9"),
        crc32: 0x2e7f_e7f8,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }],
    ..RomSetDef::empty("aw_diag")
};

/// Unregistered diagnostic `GameDef` metadata for Atomiswave M0 tests.
pub const DIAGNOSTIC_GAME: GameDef = GameDef {
    title: "Atomiswave Diagnostics",
    driver: &DRIVER,
    set: &DIAGNOSTIC,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DriverRegistry, RomError, Signature, assemble_regions};
    use alloc::vec;

    const DIAG_REGISTRY: DriverRegistry = DriverRegistry {
        games: &[DIAGNOSTIC_GAME],
        auxiliary: &[AWBIOS_DIAGNOSTIC],
    };

    #[test]
    fn board_id_driver_dips_and_nvram_contract() {
        assert_eq!(BoardId::Atomiswave as u16, 8);
        assert_eq!(BoardId::Atomiswave.key(), "atomiswave");
        assert_eq!(DRIVER.board_id, BoardId::Atomiswave);
        assert_eq!(DRIVER.clock, ClockRatio::new(GRID_HZ, 1));
        assert_eq!(DRIVER.dips.len(), 1);
        assert_eq!(DIPS.pack(&[]), Some(0));
        assert_eq!(DIPS.pack(&[("sw1", "31khz")]), Some(1));
        assert_eq!(DIPS.pack(&[("sw2", "on")]), Some(2));
        assert_eq!(DIPS.pack(&[("sw1", "31khz"), ("sw2", "on")]), Some(3));
        assert!(DIPS.accepts(0));
        assert!(DIPS.accepts(3));
        assert!(!DIPS.accepts(4));
        assert_eq!(DRIVER.nvram.len(), 2);
        assert_eq!(DRIVER.nvram[0].kind, NvramKind::BatterySram);
        assert_eq!(DRIVER.nvram[0].length, 131_072);
        assert_eq!(DRIVER.nvram[1].kind, NvramKind::Flash);
        assert_eq!(DRIVER.nvram[1].length, 131_072);
    }

    #[test]
    fn region_helpers_assign_distinct_ids_and_erase_values() {
        let regions = [
            ic23_region(),
            ic48_region(),
            cart_program_region(0x80_0000, 0xFF),
            cart_data_region(MAX_CART_BYTES, 0x00),
            comm_module_region(0x1_0000, 0xFF),
        ];
        for (i, a) in regions.iter().enumerate() {
            for b in &regions[i + 1..] {
                assert_ne!(a.id, b.id);
            }
        }
        assert_eq!(regions[0].length, 131_072);
        assert_eq!(regions[1].length, 524_288);
        assert_eq!(regions[3].length, 320 * 1024 * 1024);
        assert_eq!(regions[3].erased, 0x00);
    }

    #[test]
    fn firmware_recipe_fills_ic23_and_names_no_cartridge() {
        const FIRMWARE: DriverRegistry = DriverRegistry {
            games: &[NO_CARTRIDGE],
            auxiliary: &[AWBIOS],
        };
        let layout = FIRMWARE.resolve(&AWBIOS).unwrap();
        assert_eq!(layout.sets.len(), 1);
        assert_eq!(layout.sets[0].set_name, "awbios");
        assert_eq!(AWBIOS.regions[0].id, BOOT_FLASH_IC23);
        assert_eq!(AWBIOS.entries[0].length, BOOT_FLASH_IC23_BYTES);
        // A file with another content does not pass as the firmware.
        let other = vec![0u8; BOOT_FLASH_IC23_BYTES];
        assert_eq!(
            assemble_regions(&layout, &[("bios0.ic23", other.as_slice())][..]).unwrap_err(),
            RomError::WrongHash("bios0.ic23")
        );
    }

    #[test]
    fn dolphin_fills_a_type_1_cartridge_without_gaps() {
        const CARTRIDGE: DriverRegistry = DriverRegistry {
            games: &[DOLPHIN_GAME],
            auxiliary: &[AWBIOS],
        };
        let layout = CARTRIDGE.resolve(&DOLPHIN).unwrap();
        assert_eq!(layout.sets.len(), 2);
        assert_eq!(layout.sets[0].set_name, "awbios");
        assert_eq!(layout.sets[1].set_name, "dolphin");
        for region in DOLPHIN.regions {
            let mut end = 0;
            for entry in DOLPHIN.entries.iter().filter(|e| e.region == region.id) {
                assert_eq!(entry.offset, end, "{}", entry.name);
                end += entry.length;
            }
            assert_eq!(end, region.length);
        }
    }

    #[test]
    fn synthetic_diagnostic_set_resolves_and_assembles_cleanly() {
        assert_eq!(
            Signature::of(DIAGNOSTIC_BIOS_BYTES),
            Signature {
                sha1: AWBIOS_DIAGNOSTIC.entries[0].sha1,
                crc32: AWBIOS_DIAGNOSTIC.entries[0].crc32,
                length: DIAGNOSTIC_BIOS_BYTES.len(),
            }
        );
        assert_eq!(
            Signature::of(DIAGNOSTIC_CART_BYTES),
            Signature {
                sha1: DIAGNOSTIC.entries[0].sha1,
                crc32: DIAGNOSTIC.entries[0].crc32,
                length: DIAGNOSTIC_CART_BYTES.len(),
            }
        );

        let layout = DIAG_REGISTRY.resolve(&DIAGNOSTIC).unwrap();
        assert_eq!(layout.sets.len(), 2);
        assert_eq!(layout.sets[0].set_name, "awbios_diag");
        assert_eq!(layout.sets[1].set_name, "aw_diag");

        assert_eq!(
            assemble_regions(&layout, &[][..]).unwrap_err(),
            RomError::Missing("awbios_diag.ic23")
        );

        let members: &[(&str, &[u8])] = &[
            ("renamed_bios", DIAGNOSTIC_BIOS_BYTES),
            ("renamed_cart", DIAGNOSTIC_CART_BYTES),
        ];
        let loaded = assemble_regions(&layout, members).unwrap();
        assert!(loaded.assembled_from(&layout));

        let bios = loaded.get(BOOT_FLASH_IC23).unwrap();
        assert_eq!(bios.len(), BOOT_FLASH_IC23_BYTES);
        assert_eq!(&bios[..DIAGNOSTIC_BIOS_BYTES.len()], DIAGNOSTIC_BIOS_BYTES);
        assert!(
            bios[DIAGNOSTIC_BIOS_BYTES.len()..]
                .iter()
                .all(|&b| b == 0xFF)
        );

        let prog = loaded.get(CART_PROGRAM).unwrap();
        assert_eq!(prog.len(), 0x1000);
        assert_eq!(&prog[..DIAGNOSTIC_CART_BYTES.len()], DIAGNOSTIC_CART_BYTES);
        assert!(
            prog[DIAGNOSTIC_CART_BYTES.len()..]
                .iter()
                .all(|&b| b == 0xFF)
        );

        let data = loaded.get(CART_DATA).unwrap();
        assert_eq!(data.len(), 0x2000);
        assert!(data.iter().all(|&b| b == 0x00));
    }
}

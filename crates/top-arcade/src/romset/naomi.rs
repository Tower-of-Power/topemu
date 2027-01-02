// SPDX-License-Identifier: MPL-2.0
//! Sega NAOMI / NAOMI 2 board metadata, region helpers, capability-separated
//! inventory descriptors, the firmware set of the motherboard and the synthetic
//! diagnostic ROM set recipe (`docs/research/naomi/README.md` §§1–4,
//! `docs/research/naomi/plan.md` §§1, 3–5).
//!
//! No copyrighted ROM, BIOS or PIC contents are stored here, only names and
//! hashes, and the key of each `315-5881` as a property of its chip
//! ([`cartridges`]). A recipe declares a region for every device of its
//! cartridge that has an image. The driver refuses a set with a device that it
//! cannot connect, so a device that has no usable image must be declared too
//! (`plan.md` §1 D6).

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, sha1};
use crate::{
    BoardId, ClockRatio, DipBank, DipSetting, DipSwitch, DriverInfo, GameDef, NvramDecl, NvramKind,
    ScreenOrientation, ScreenSpec, VisibleRect,
};

pub mod cartridges;
pub mod discs;
mod mie_diag;

pub use mie_diag::DIAGNOSTIC_MIE_BYTES;

/// NAOMI rational scheduler grid on `DomainId::Arcade` (`plan.md` §4).
pub const GRID_HZ: u64 = 529_200_000_000;
/// Nominal 27 MHz video dot clock (`README.md` §2).
pub const PIXEL_CLOCK_HZ: u64 = 27_000_000;
/// Motherboard `IC27` `27C160` read-only boot EPROM capacity (`2 MiB`).
pub const BOOT_EPROM_BYTES: usize = 2 * 1024 * 1024;
/// Motherboard battery-backed SRAM capacity (`32 KiB`).
pub const BATTERY_SRAM_BYTES: usize = 32 * 1024;
/// Capacity of each `93C46` serial EEPROM (`128` bytes: mainboard ×16, MIE ×8).
pub const EEPROM_BYTES: usize = 128;
/// Maximum sparse cartridge capacity (`512 MiB`, up to eight 64 MiB M4 sockets).
pub const MAX_CART_BYTES: usize = 512 * 1024 * 1024;
/// DIMM / `NetDIMM` daughterboard flash capacity (`2 MiB`).
pub const DIMM_FLASH_BYTES: usize = 2 * 1024 * 1024;

/// Distinct NAOMI region IDs (`plan.md` §3).
pub const BOOT_EPROM: RegionId = RegionId::Other(1);
pub const CART_ROM: RegionId = RegionId::Other(2);
pub const MIE_PROGRAM: RegionId = RegionId::Other(3);
pub const IO_MCU_PROGRAM: RegionId = RegionId::Other(4);
pub const SECURITY_PIC: RegionId = RegionId::Other(5);
pub const DIMM_FLASH: RegionId = RegionId::Other(6);
/// ROMs of a `171-7919A` M2 board, in socket order.
pub const CART_M2: RegionId = RegionId::Other(7);
/// Image of the `X76F100` serial memory of an M2 board.
pub const CART_SERIAL: RegionId = RegionId::Other(8);
pub const GD_DISK: RegionId = RegionId::Disk;
/// Key of an M1 board. The key of a `315-5881` is in the recipe ([`cartridges`]).
pub const CART_KEY: RegionId = RegionId::Key;
/// Contents of the motherboard `93C46` as the board leaves the factory.
pub const FACTORY_EEPROM: RegionId = RegionId::NvramDefault;

/// Declared media population for capability separation (`plan.md` §1 D6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NaomiMediaKind {
    PlainCartridge,
    M1Cartridge,
    M2Cartridge,
    M4Cartridge,
    GdRomDimm,
    NetDimm,
}

/// Capability tier separated from archive inventory validity (`plan.md` §1 D6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CapabilityTier {
    /// Recipe and hashes documented for inventory checks only; refused on run.
    InventoryOnly,
    /// Synthetic project-authored diagnostic recipe (media-free CI).
    SyntheticDiagnostic,
}

/// Filter-board SW1 4-switch DIP bank (`README.md` §2).
/// `SW1:1` selects monitor scan rate (`0` = 15 kHz RGB, `1` = 31 kHz VGA).
/// A closed switch pulls its input low, so a switch that is off reads `1`
/// (`single-source`: MAME `163c0f30944484b8689670514e2d4e06ffbf1f40`,
/// `src/mame/sega/naomi.cpp:1596–1608`; U-5865).
pub const DIPS: DipBank = DipBank {
    switches: &[
        DipSwitch {
            key: "sw1_1",
            mask: 1 << 0,
            default: 1 << 0,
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
            key: "sw1_2",
            mask: 1 << 1,
            default: 1 << 1,
            settings: &[
                DipSetting {
                    key: "off",
                    bits: 1 << 1,
                },
                DipSetting { key: "on", bits: 0 },
            ],
        },
        DipSwitch {
            key: "sw1_3",
            mask: 1 << 2,
            default: 1 << 2,
            settings: &[
                DipSetting {
                    key: "off",
                    bits: 1 << 2,
                },
                DipSetting { key: "on", bits: 0 },
            ],
        },
        DipSwitch {
            key: "sw1_4",
            mask: 1 << 3,
            default: 1 << 3,
            settings: &[
                DipSetting {
                    key: "off",
                    bits: 1 << 3,
                },
                DipSetting { key: "on", bits: 0 },
            ],
        },
    ],
};

/// Persistent motherboard storage declarations (`plan.md` §3):
/// 32 KiB direct battery SRAM plus separate mainboard (×16) and MIE (×8)
/// 93C46 serial EEPROMs. Boot `IC27` is a read-only EPROM and not listed here.
pub const NVRAM: &[NvramDecl] = &[
    NvramDecl {
        key: "sram",
        kind: NvramKind::BatterySram,
        length: BATTERY_SRAM_BYTES,
        erased: 0x00,
    },
    NvramDecl {
        key: "eeprom_main",
        kind: NvramKind::Eeprom93c46,
        length: EEPROM_BYTES,
        erased: 0xFF,
    },
    NvramDecl {
        key: "eeprom_mie",
        kind: NvramKind::Eeprom93c46,
        length: EEPROM_BYTES,
        erased: 0xFF,
    },
];

/// Static NAOMI board driver metadata (`plan.md` §§1, 3, 4).
pub const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::Naomi,
    // 2: Test and Service moved to MIE GPIO 5 bits 4 and 5, so the same state
    // answers a panel read with another word.
    // 3: the MIE runs its Z80 program, so Maple replies come from other state
    // and at other times.
    // 4: the SH-4 port no longer reports the monitor switch on bits 9:8, so the
    // same state answers a port read with another word.
    // 5: a write to the cartridge data port advances the PIO address.
    // 7: the MIE has its 32 KiB external RAM.
    // 8: the MIE finishes a reply that a request or a reset pattern meets.
    // 9: an M2 board can have a 315-5881, and a cabinet has a chunk for it.
    // 10: the data port of the 315-5881 ignores address bits 18 to 29.
    // 11: Holly asks the SH-4 for each channel 2 unit once.
    // 12: a read that a cache covers gets the content of the boot memory.
    // 13: a cartridge port that no part drives reads all ones.
    // 14: each byte on the JVS line takes its time, in both directions.
    // 15: the Maple host gets each part of a MIE reply when it arrives.
    // 16: the 315-5881 gives the first byte of its stream in the high half.
    epoch: 16,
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

/// Region descriptor for a `171-7919A` board: the program socket and then the
/// first `data_sockets` mask ROM sockets. An empty socket holds `0xFF`, which
/// is what an empty select reads, so a set may stop at its last mask ROM.
#[must_use]
pub const fn cart_m2_region(data_sockets: usize) -> RomRegion {
    RomRegion {
        id: CART_M2,
        length: cartridges::M2_PROGRAM_BYTES + data_sockets * cartridges::M2_DATA_BYTES,
        erased: 0xFF,
    }
}

/// Region descriptor for the `X76F100` of an M2 board.
#[must_use]
pub const fn cart_serial_region() -> RomRegion {
    RomRegion {
        id: CART_SERIAL,
        length: cartridges::SERIAL_IMAGE_BYTES,
        erased: 0xFF,
    }
}

/// Region descriptor for the read-only 2 MiB `IC27` boot EPROM (`0xFF` erased).
#[must_use]
pub const fn boot_eprom_region() -> RomRegion {
    RomRegion {
        id: BOOT_EPROM,
        length: BOOT_EPROM_BYTES,
        erased: 0xFF,
    }
}

/// Region descriptor for a NAOMI cartridge ROM/flash space with explicit erase byte.
#[must_use]
pub const fn cart_rom_region(length: usize, erased: u8) -> RomRegion {
    RomRegion {
        id: CART_ROM,
        length,
        erased,
    }
}

/// `315-6146` MIE internal program ROM capacity (`2 KiB`).
pub const MIE_PROGRAM_BYTES: usize = 0x800;

/// Region descriptor for `315-6146` MIE internal/external firmware.
#[must_use]
pub const fn mie_program_region(length: usize) -> RomRegion {
    RomRegion {
        id: MIE_PROGRAM,
        length,
        erased: 0xFF,
    }
}

/// Region descriptor for the factory contents of the motherboard `93C46`.
#[must_use]
pub const fn factory_eeprom_region() -> RomRegion {
    RomRegion {
        id: FACTORY_EEPROM,
        length: EEPROM_BYTES,
        erased: 0xFF,
    }
}

/// Region descriptor for cabinet I/O board MCU firmware (e.g. `837-13551` `TMP90PH44`).
#[must_use]
pub const fn io_mcu_region(length: usize) -> RomRegion {
    RomRegion {
        id: IO_MCU_PROGRAM,
        length,
        erased: 0xFF,
    }
}

/// Region descriptor for a local security device image (`PIC16C621A` / `PIC16C622A`).
#[must_use]
pub const fn security_pic_region(length: usize) -> RomRegion {
    RomRegion {
        id: SECURITY_PIC,
        length,
        erased: 0xFF,
    }
}

/// Region descriptor for the 2 MiB DIMM / `NetDIMM` daughterboard flash.
#[must_use]
pub const fn dimm_flash_region() -> RomRegion {
    RomRegion {
        id: DIMM_FLASH,
        length: DIMM_FLASH_BYTES,
        erased: 0xFF,
    }
}

/// The `315-6146` MIE of the filter board: its internal program
/// (`README.md` §6, `single-source`).
pub const MIE: RomSetDef = RomSetDef {
    regions: &[mie_program_region(MIE_PROGRAM_BYTES)],
    entries: &[RomEntry {
        name: "315-6146.bin",
        region: MIE_PROGRAM,
        offset: 0,
        length: MIE_PROGRAM_BYTES,
        sha1: sha1(b"864d14d58732dd4e2ee538ccc71fa8df7013ba06"),
        crc32: 0x9b19_7e35,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }],
    ..RomSetDef::empty("mie")
};

/// The motherboard set: boot EPROM `EPR-21577H` (revision H, USA) and the
/// factory contents of the motherboard `93C46` (MAME `naomi.cpp:3555–3564,
/// 3784–3789`, `single-source`).
///
/// The region of the board is a byte of the boot EPROM, so this entry selects
/// it. Both files load [`LoadOp::Raw`]:
///
/// - The EPROM dump holds little-endian instruction words in address order. A
///   count in the dump itself shows it: the SH-4 `rts` word is at 1752 even
///   offsets in file order and at 15 with the bytes of each word swapped, and
///   `SEGA` occurs 12 times against 0.
/// - The EEPROM dump holds each word high byte first, as the part model does.
///   Its first word is a checksum over the 46 bytes that follow (seed
///   `DEBDEB00`, polynomial `10210000`, high 16 bits). Those bytes are equal in
///   pairs, so the sum is the same in both orders and only the checksum word
///   itself can tell them apart. The image of the cartridge `X76F100` holds the
///   same 48-byte record at offset 20, and that part is a byte device. The two
///   records are equal when each EEPROM word is read high byte first and stored
///   as a little-endian halfword (`observed`). That the firmware stores
///   halfwords is an assumption that only a run of it can prove.
pub const NAOMI: RomSetDef = RomSetDef {
    device_sets: &["mie"],
    regions: &[boot_eprom_region(), factory_eeprom_region()],
    entries: &[
        RomEntry {
            name: "epr-21577h.ic27",
            region: BOOT_EPROM,
            offset: 0,
            length: BOOT_EPROM_BYTES,
            sha1: sha1(b"5f3e4b677f0046ce690a4f096b0481e5dd8bb6e6"),
            crc32: 0xfdf1_7452,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        },
        RomEntry {
            name: "main_eeprom.bin",
            region: FACTORY_EEPROM,
            offset: 0,
            length: EEPROM_BYTES,
            sha1: sha1(b"4099f1747aafa07db34f6e072cd9bfaa83bae10e"),
            crc32: 0xfea2_9cbb,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        },
    ],
    ..RomSetDef::empty("naomi")
};

/// The motherboard with its firmware and an empty cartridge connector.
pub const NO_CARTRIDGE: GameDef = GameDef {
    title: "NAOMI (no cartridge)",
    driver: &DRIVER,
    set: &NAOMI,
};

/// Project-owned synthetic diagnostic BIOS payload for media-free CI testing.
pub const DIAGNOSTIC_BIOS_BYTES: &[u8] = b"TopEmu NAOMI diagnostic BIOS\n";
/// Project-owned synthetic diagnostic plain cartridge payload for media-free CI testing.
pub const DIAGNOSTIC_CART_BYTES: &[u8] = b"TopEmu NAOMI diagnostic cart\n";

/// Auxiliary synthetic NAOMI BIOS set used by [`DIAGNOSTIC`] for media-free CI tests.
pub const NAOMI_BIOS_DIAGNOSTIC: RomSetDef = RomSetDef {
    regions: &[boot_eprom_region(), mie_program_region(MIE_PROGRAM_BYTES)],
    entries: &[
        RomEntry {
            name: "naomi_diag.ic27",
            region: BOOT_EPROM,
            offset: 0,
            length: DIAGNOSTIC_BIOS_BYTES.len(),
            sha1: sha1(b"d81b9e5aa8418237e7ae0efc0d94e9d38fa6f17d"),
            crc32: 0x0393_14bf,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        },
        RomEntry {
            name: "naomi_diag.mie",
            region: MIE_PROGRAM,
            offset: 0,
            length: DIAGNOSTIC_MIE_BYTES.len(),
            sha1: sha1(b"4f3f4f8e37b7a1e2d53cdbe89613f6ba738fc03c"),
            crc32: 0x9f36_70a1,
            op: LoadOp::Raw,
            flags: RomFlags::NONE,
        },
    ],
    ..RomSetDef::empty("naomi_bios_diag")
};

/// Project-owned synthetic NAOMI plain-cartridge diagnostic recipe (media-free CI).
pub const DIAGNOSTIC: RomSetDef = RomSetDef {
    bios_sets: &["naomi_bios_diag"],
    regions: &[cart_rom_region(0x2000, 0xFF)],
    entries: &[RomEntry {
        name: "naomi_diag.cart",
        region: CART_ROM,
        offset: 0,
        length: DIAGNOSTIC_CART_BYTES.len(),
        sha1: sha1(b"480c79e99159873ac0b908c3c4fdbb43440dc903"),
        crc32: 0x6cc2_517c,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }],
    ..RomSetDef::empty("naomi_diag")
};

/// Unregistered diagnostic `GameDef` metadata for NAOMI M1 foundation tests.
pub const DIAGNOSTIC_GAME: GameDef = GameDef {
    title: "NAOMI Diagnostics",
    driver: &DRIVER,
    set: &DIAGNOSTIC,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DriverRegistry, RomError, Signature, assemble_regions};

    const DIAG_REGISTRY: DriverRegistry = DriverRegistry {
        games: &[DIAGNOSTIC_GAME],
        auxiliary: &[NAOMI_BIOS_DIAGNOSTIC],
    };

    #[test]
    fn board_id_driver_dips_and_nvram_contract() {
        assert_eq!(BoardId::Naomi as u16, 9);
        assert_eq!(BoardId::Naomi.key(), "naomi");
        assert_eq!(DRIVER.board_id, BoardId::Naomi);
        assert_eq!(DRIVER.clock, ClockRatio::new(GRID_HZ, 1));
        assert_eq!(DRIVER.dips.len(), 1);
        assert_eq!(DIPS.pack(&[]), Some(15)); // 31 kHz and all switches off
        assert_eq!(DIPS.pack(&[("sw1_1", "15khz")]), Some(14));
        assert_eq!(DIPS.pack(&[("sw1_1", "31khz"), ("sw1_4", "on")]), Some(7));
        assert!(DIPS.accepts(0));
        assert!(DIPS.accepts(0x0F));
        assert!(!DIPS.accepts(0x10));

        assert_eq!(DRIVER.nvram.len(), 3);
        assert_eq!(DRIVER.nvram[0].key, "sram");
        assert_eq!(DRIVER.nvram[0].kind, NvramKind::BatterySram);
        assert_eq!(DRIVER.nvram[0].length, 32_768);
        assert_eq!(DRIVER.nvram[1].key, "eeprom_main");
        assert_eq!(DRIVER.nvram[1].kind, NvramKind::Eeprom93c46);
        assert_eq!(DRIVER.nvram[1].length, 128);
        assert_eq!(DRIVER.nvram[2].key, "eeprom_mie");
        assert_eq!(DRIVER.nvram[2].kind, NvramKind::Eeprom93c46);
        assert_eq!(DRIVER.nvram[2].length, 128);
    }

    #[test]
    fn region_helpers_assign_distinct_ids_and_capacities() {
        let regions = [
            boot_eprom_region(),
            cart_rom_region(MAX_CART_BYTES, 0xFF),
            mie_program_region(MIE_PROGRAM_BYTES),
            io_mcu_region(0x4000),
            security_pic_region(0x1000),
            dimm_flash_region(),
            cart_m2_region(cartridges::M2_DATA_SOCKETS),
            cart_serial_region(),
        ];
        for (i, a) in regions.iter().enumerate() {
            for b in &regions[i + 1..] {
                assert_ne!(a.id, b.id);
            }
            assert_ne!(a.id, GD_DISK);
        }
        assert_eq!(regions[0].length, 2 * 1024 * 1024);
        assert_eq!(regions[1].length, 512 * 1024 * 1024);
        assert_eq!(regions[5].length, 2 * 1024 * 1024);
        assert_eq!(regions[6].length, 172 * 1024 * 1024);
        assert_eq!(regions[7].length, 132);
    }

    #[test]
    fn firmware_set_fills_the_motherboard_and_names_no_cartridge() {
        const REGISTRY: DriverRegistry = DriverRegistry {
            games: &[],
            auxiliary: &[NAOMI, MIE],
        };
        let layout = REGISTRY.resolve(NO_CARTRIDGE.set).unwrap();
        assert_eq!(layout.sets.len(), 2);
        assert!(layout.sets.iter().any(|s| s.set_name == "mie"));
        // Each part is required, and the message names its file.
        assert_eq!(
            assemble_regions(&layout, &[][..]).unwrap_err(),
            RomError::Missing("315-6146.bin")
        );
        for set in [&NAOMI, &MIE] {
            for entry in set.entries {
                let region = set.regions.iter().find(|r| r.id == entry.region).unwrap();
                assert_eq!((entry.offset, entry.length), (0, region.length));
                assert_eq!(entry.flags, RomFlags::NONE);
            }
        }
        let sockets = [
            CART_ROM,
            CART_M2,
            CART_SERIAL,
            CART_KEY,
            SECURITY_PIC,
            DIMM_FLASH,
            GD_DISK,
            IO_MCU_PROGRAM,
        ];
        for set in &layout.sets {
            assert!(set.regions.iter().all(|r| !sockets.contains(&r.id)));
        }
    }

    #[test]
    fn synthetic_diagnostic_set_resolves_and_assembles_cleanly() {
        assert_eq!(
            Signature::of(DIAGNOSTIC_BIOS_BYTES),
            Signature {
                sha1: NAOMI_BIOS_DIAGNOSTIC.entries[0].sha1,
                crc32: NAOMI_BIOS_DIAGNOSTIC.entries[0].crc32,
                length: DIAGNOSTIC_BIOS_BYTES.len(),
            }
        );
        assert_eq!(
            Signature::of(DIAGNOSTIC_MIE_BYTES),
            Signature {
                sha1: NAOMI_BIOS_DIAGNOSTIC.entries[1].sha1,
                crc32: NAOMI_BIOS_DIAGNOSTIC.entries[1].crc32,
                length: DIAGNOSTIC_MIE_BYTES.len(),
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
        assert_eq!(layout.sets[0].set_name, "naomi_bios_diag");
        assert_eq!(layout.sets[1].set_name, "naomi_diag");

        assert_eq!(
            assemble_regions(&layout, &[][..]).unwrap_err(),
            RomError::Missing("naomi_diag.ic27")
        );
        let without_mie: &[(&str, &[u8])] = &[
            ("renamed_bios", DIAGNOSTIC_BIOS_BYTES),
            ("renamed_cart", DIAGNOSTIC_CART_BYTES),
        ];
        assert_eq!(
            assemble_regions(&layout, without_mie).unwrap_err(),
            RomError::Missing("naomi_diag.mie")
        );

        let members: &[(&str, &[u8])] = &[
            ("renamed_bios", DIAGNOSTIC_BIOS_BYTES),
            ("renamed_mie", DIAGNOSTIC_MIE_BYTES),
            ("renamed_cart", DIAGNOSTIC_CART_BYTES),
        ];
        let loaded = assemble_regions(&layout, members).unwrap();
        assert!(loaded.assembled_from(&layout));

        let bios = loaded.get(BOOT_EPROM).unwrap();
        assert_eq!(bios.len(), BOOT_EPROM_BYTES);
        assert_eq!(&bios[..DIAGNOSTIC_BIOS_BYTES.len()], DIAGNOSTIC_BIOS_BYTES);
        assert!(
            bios[DIAGNOSTIC_BIOS_BYTES.len()..]
                .iter()
                .all(|&b| b == 0xFF)
        );

        let mie = loaded.get(MIE_PROGRAM).unwrap();
        assert_eq!(mie.len(), MIE_PROGRAM_BYTES);
        assert_eq!(&mie[..DIAGNOSTIC_MIE_BYTES.len()], DIAGNOSTIC_MIE_BYTES);
        assert!(mie[DIAGNOSTIC_MIE_BYTES.len()..].iter().all(|&b| b == 0xFF));

        let cart = loaded.get(CART_ROM).unwrap();
        assert_eq!(cart.len(), 0x2000);
        assert_eq!(&cart[..DIAGNOSTIC_CART_BYTES.len()], DIAGNOSTIC_CART_BYTES);
        assert!(
            cart[DIAGNOSTIC_CART_BYTES.len()..]
                .iter()
                .all(|&b| b == 0xFF)
        );
    }
}

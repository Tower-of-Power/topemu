// SPDX-License-Identifier: MPL-2.0
//! Atomiswave cartridge recipes: the ROMs of each set, the board they sit on
//! and the key of the board logic.
//!
//! Everything here is a catalogue fact. File names, hashes, socket addresses,
//! boards, erase values and keys come from the two references below, which
//! agree on every value for the sets listed here. The addresses are cartridge
//! byte addresses, and the files hold the bytes of the ROMs, before the board
//! logic. No ROM bytes are stored here.
//!
//! The key is a value of the cartridge CPLD. It belongs to the recipe because
//! the recipe identifies the ROMs by hash (owner's decision, 2026-12-31;
//! `top-arcade-atomiswave/src/protection.rs`, "Rules for keys and tables").
//! The cartridge is checked against it when it is loaded.
//!
//! # Not listed
//!
//! - `mirstad` and `prem11` are in MAME only, so nothing confirms their key.
//!
//! # References
//!
//! - MAME `7713cf7196a5f412c206117ce2c0d01320e5379f`,
//!   `src/mame/sega/dc_atomiswave.cpp:864–1516` (ROM lists and the `key`
//!   parameter), `:1519–1557` (titles and screen rotation).
//! - Flycast `6c97987589022eb883dcdc02c02ed69f1c44d247`,
//!   `core/hw/naomi/naomi_roms.cpp:6289–7060`. It credits MAME, so agreement
//!   is `single-source`. `observed`: the program of each listed set adds up to
//!   its key.

use super::{COMM_MODULE, DRIVER, DRIVER_VERTICAL, cartridge_region, comm_module_region};
use crate::{
    GameDef,
    romset::{LoadOp, RomEntry, RomFlags, RomSetDef, sha1},
};

/// The board that carries the ROMs of a cartridge (`README.md` §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CartridgeKind {
    /// `AM3AGB-04`: one program flash and up to eight 16 MiB mask ROMs.
    Type1,
    /// `AM3ALW-02`: program flash and up to four banks of 32 MiB mask ROMs.
    Type2,
    /// Sega `171-8355A`: up to eight flash parts of 16 MiB, or of 8 MiB in
    /// `anmlbskt`.
    Type3,
    /// `SYSTEMX 3MODE Rev.B`: sixteen 8 MiB flash parts.
    Development,
}

/// One commercial cartridge.
#[derive(Debug)]
pub struct CartridgeSet {
    /// The board that carries the ROMs.
    pub board: CartridgeKind,
    /// The key that the cartridge CPLD gives to the board logic.
    pub key: u8,
    /// The set.
    pub game: GameDef,
}

const MIB: usize = 0x10_0000;

const fn rom(
    name: &'static str,
    mib: usize,
    length: usize,
    crc32: u32,
    digest: &[u8; 40],
) -> RomEntry {
    RomEntry {
        name,
        region: super::CARTRIDGE,
        offset: mib * MIB,
        length,
        sha1: sha1(digest),
        crc32,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }
}

/// A 4 MiB ROM at `mib` MiB.
const fn rom4(name: &'static str, mib: usize, crc32: u32, digest: &[u8; 40]) -> RomEntry {
    rom(name, mib, 4 * MIB, crc32, digest)
}

/// An 8 MiB ROM at `mib` MiB.
const fn rom8(name: &'static str, mib: usize, crc32: u32, digest: &[u8; 40]) -> RomEntry {
    rom(name, mib, 8 * MIB, crc32, digest)
}

/// A 16 MiB ROM at `mib` MiB.
const fn rom16(name: &'static str, mib: usize, crc32: u32, digest: &[u8; 40]) -> RomEntry {
    rom(name, mib, 16 * MIB, crc32, digest)
}

/// A 32 MiB ROM at `mib` MiB.
const fn rom32(name: &'static str, mib: usize, crc32: u32, digest: &[u8; 40]) -> RomEntry {
    rom(name, mib, 32 * MIB, crc32, digest)
}

/// A 16 MiB part of `claychal`, whose dumps hold 256 bytes more.
const fn rom_clay(name: &'static str, mib: usize, crc32: u32, digest: &[u8; 40]) -> RomEntry {
    rom(name, mib, 16 * MIB + 0x100, crc32, digest)
}

/// `entry`, on the communication board of the cabinet.
const fn in_comm_module(entry: RomEntry) -> RomEntry {
    RomEntry {
        region: COMM_MODULE,
        ..entry
    }
}

/// Every cartridge of this catalogue.
pub const CARTRIDGES: &[&CartridgeSet] = &[
    &DOLPHIN, &DEMOFIST, &RUMBLEF, &KOFNW, &KOFNWJ, &KOV7SPRT, &GGISUKA, &MAXSPEED, &VFURLONG,
    &SALMANKT, &FTSPEED, &GGX15, &FOTNS, &RANGRMSN, &SPRTSHOT, &XTRMHUNT, &NGBC, &NGBCJ, &KOFXI,
    &MSLUG6, &SAMSPTK, &RUMBLEF2, &ANMLBSKT, &ANMLBSKTA, &BLOKPONG, &WAIDRIVE, &XTRMHNT2,
    &DIRTYPIG, &CLAYCHAL, &BASSCHALO, &BASSCHAL, &RUMBLEFP, &RUMBLF2P, &SUSHIBAR,
];

/// Dolphin Blue (MAME `dc_atomiswave.cpp:1008`, Flycast `naomi_roms.cpp:6471`).
#[rustfmt::skip]
pub const DOLPHIN: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0x40,
    game: GameDef {
        title: "Dolphin Blue",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0600_0000, 0x00)],
            entries: &[
                rom8("ax0401p01.ic18", 0, 0x195d_6328, b"cf3b5699f81235919dd3b1974d2ecb0376cb4552"),
                rom16("ax0401m01.ic11", 16, 0x5e5d_ca57, b"e0623c84f66cada37d4c9399a7a8fc6866933144"),
                rom16("ax0402m01.ic12", 32, 0x77dd_4771, b"dcd23b8ddc82eab2f325266ffd7ed3fbc1bcdf71"),
                rom16("ax0403m01.ic13", 48, 0x911d_0674, b"eec35badcfbfe412b7104a86c2111f5a1b5fb5cd"),
                rom16("ax0404m01.ic14", 64, 0xf82a_4ca3, b"da686d86e176a9f24874d2916b1932f03a99a52d"),
                rom16("ax0405m01.ic15", 80, 0xb882_98d7, b"490c3ec471018895b7268ee33498dddaccbbfd5a"),
            ],
            ..RomSetDef::empty("dolphin")
        },
    },
};

/// Demolish Fist (MAME `dc_atomiswave.cpp:1022`, Flycast `naomi_roms.cpp:6425`).
#[rustfmt::skip]
pub const DEMOFIST: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0x90,
    game: GameDef {
        title: "Demolish Fist",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom8("ax0601p01.ic18", 0, 0x0efb_38ad, b"9400e37efe3e936474d74400ebdf28ad0869b67b"),
                rom16("ax0601m01.ic11", 16, 0x12fd_a2c7, b"3afbac221ffe249386e4cb50b4edd013d9a40062"),
                rom16("ax0602m01.ic12", 32, 0xaea6_1fdf, b"0a088848bbf7a47df8b44b69bf72ed0d4a1088f8"),
                rom16("ax0603m01.ic13", 48, 0xd587_9d35, b"977cd3b373c6f94eb21ffb24ff564971d3d633e5"),
                rom16("ax0604m01.ic14", 64, 0xa7b0_9048, b"229fa2332b58fec2a712c3ebd672662f35a9485a"),
                rom16("ax0605m01.ic15", 80, 0x18d8_437e, b"fe2e189e40a89141335e754268d29d46e3eb3bb8"),
                rom16("ax0606m01.ic16", 96, 0x42c8_1617, b"1cc686af5e3fc56143836e3dcc0067893f82fcf9"),
                rom16("ax0607m01.ic17", 112, 0x96e5_aa84, b"e9841f550f2ef409d97004542bcadabb6b9e84af"),
            ],
            ..RomSetDef::empty("demofist")
        },
    },
};

/// The Rumble Fish (MAME `dc_atomiswave.cpp:1039`, Flycast `naomi_roms.cpp:6783`).
#[rustfmt::skip]
pub const RUMBLEF: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0xAA,
    game: GameDef {
        title: "The Rumble Fish",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom8("ax1801p01.ic18", 0, 0x2f7f_b163, b"bf819d798d9a3a7bc754e111a3f53b9db6d6042a"),
                rom16("ax1801m01.ic11", 16, 0xc38a_a61c, b"e2f688a0aa8b0119f5fd3d53c8904e035d43a4b1"),
                rom16("ax1802m01.ic12", 32, 0x72e0_ebc8, b"e85300a405ea14c4c9d857eb9685c93faaca1d56"),
                rom16("ax1803m01.ic13", 48, 0xd0f5_9d98, b"b854796087e9f76a13a21da8249f7224e451e129"),
                rom16("ax1804m01.ic14", 64, 0x1559_5cba, b"8dd06d1f986cd21a58d20b662b11ed7ba8a6ff7a"),
                rom16("ax1805m01.ic15", 80, 0x3d3f_8e0d, b"364a0bda890722b9fb72171f96c742b8f3fef23e"),
                rom16("ax1806m01.ic16", 96, 0xac27_51bb, b"5070fa12bf109ab87e8f7ea46ac4ae78a73105da"),
                rom16("ax1807m01.ic17", 112, 0x3b2f_bdb0, b"f9f7e06785d3a07282247aaedd9999aa7c2670b9"),
            ],
            ..RomSetDef::empty("rumblef")
        },
    },
};

/// The King of Fighters Neowave (MAME `dc_atomiswave.cpp:1116`, Flycast `naomi_roms.cpp:6584`).
#[rustfmt::skip]
pub const KOFNW: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0x99,
    game: GameDef {
        title: "The King of Fighters Neowave",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0700_0000, 0x00)],
            entries: &[
                rom8("ax2201en_p01.ic18", 0, 0x27aa_b918, b"41c5ddd8bd4c91481750606ab44aa115b5fe01d0"),
                rom16("ax2201m01.ic11", 16, 0x22ea_665b, b"292c92c9ae43eea2d1c27cedfb89c3956b8dea32"),
                rom16("ax2202m01.ic12", 32, 0x7fad_1bea, b"89f3f88af48973a4685955d86ef97a1487b8e7a8"),
                rom16("ax2203m01.ic13", 48, 0x7898_6ca4, b"5a6c8c12955573f33361d2c6f20f85de35ac7bae"),
                rom16("ax2204m01.ic14", 64, 0x6ffb_eb04, b"975062cf364589dbdd5c5cb5ca945f76d87fc120"),
                rom16("ax2205m01.ic15", 80, 0x2851_b791, b"566ef95ea066b7bf548986085670242be217befc"),
                rom16("ax2206m01.ic16", 96, 0xe53e_b965, b"f50cd53a5859f081d8a278d24a519c9d9b49ab96"),
            ],
            ..RomSetDef::empty("kofnw")
        },
    },
};

/// The King of Fighters Neowave (Japan) (MAME `dc_atomiswave.cpp:1132`, Flycast `naomi_roms.cpp:6606`).
#[rustfmt::skip]
pub const KOFNWJ: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0x99,
    game: GameDef {
        title: "The King of Fighters Neowave (Japan)",
        driver: &DRIVER,
        set: &RomSetDef {
            archive_parent: Some("kofnw"),
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0700_0000, 0x00)],
            entries: &[
                rom8("ax2201jp_p01.ic18", 0, 0xecc4_a5c7, b"97c2ef2be95b39bc978474a8243740df50255a8b"),
                rom16("ax2201m01.ic11", 16, 0x22ea_665b, b"292c92c9ae43eea2d1c27cedfb89c3956b8dea32"),
                rom16("ax2202m01.ic12", 32, 0x7fad_1bea, b"89f3f88af48973a4685955d86ef97a1487b8e7a8"),
                rom16("ax2203m01.ic13", 48, 0x7898_6ca4, b"5a6c8c12955573f33361d2c6f20f85de35ac7bae"),
                rom16("ax2204m01.ic14", 64, 0x6ffb_eb04, b"975062cf364589dbdd5c5cb5ca945f76d87fc120"),
                rom16("ax2205m01.ic15", 80, 0x2851_b791, b"566ef95ea066b7bf548986085670242be217befc"),
                rom16("ax2206m01.ic16", 96, 0xe53e_b965, b"f50cd53a5859f081d8a278d24a519c9d9b49ab96"),
            ],
            ..RomSetDef::empty("kofnwj")
        },
    },
};

/// Knights of Valour - The Seven Spirits (MAME `dc_atomiswave.cpp:1149`, Flycast `naomi_roms.cpp:6652`).
#[rustfmt::skip]
pub const KOV7SPRT: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0x35,
    game: GameDef {
        title: "Knights of Valour - The Seven Spirits",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom8("ax1301p01.ic18", 0, 0x6833_a334, b"646aaa578e09ad23bc9c7f4fbdfb3c1486916fd3"),
                rom16("ax1301m01.ic11", 16, 0x58ae_7ca1, b"e91975697b797ea05488ace649cbb9964b4cd500"),
                rom16("ax1301m02.ic12", 32, 0x871e_a03f, b"6806910832ca271a9240aca8e91279556e5b0cb7"),
                rom16("ax1301m03.ic13", 48, 0xabc3_28bc, b"d9271d4e5abe76d31de0f60a5c106260338d42e9"),
                rom16("ax1301m04.ic14", 64, 0x25a1_76d1, b"6d815bf6acb645fead060733660e24fb0d44282d"),
                rom16("ax1301m05.ic15", 80, 0xe657_3a93, b"0666e52d0088263f28938e4c8aae201e604ec1f2"),
                rom16("ax1301m06.ic16", 96, 0xcb8c_acb4, b"5d008e8a934451b9bfa33fedfd492c86d9226ef5"),
                rom16("ax1301m07.ic17", 112, 0x0ca9_2213, b"115c50fa55e6de3439de23e74621695510c6a7ba"),
            ],
            ..RomSetDef::empty("kov7sprt")
        },
    },
};

/// Guilty Gear Isuka (MAME `dc_atomiswave.cpp:1165`, Flycast `naomi_roms.cpp:6537`).
///
/// `IC10` is a 16 MiB ROM at `0x0080_0000`, and `IC11` follows at
/// `0x0100_0000`: only its first half has addresses of its own (U-5911).
#[rustfmt::skip]
pub const GGISUKA: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0xED,
    game: GameDef {
        title: "Guilty Gear Isuka",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom8("ax1201p01.ic18", 0, 0x0a78_d52c, b"e9006dc43cd11d5ba49a092a1dff31dc10700c28"),
                rom16("ax1201m01.ic10", 8, 0xdf96_ce30, b"25a9f743b1c2b11896d0c7a2dc1c198fc977aaca"),
                rom16("ax1202m01.ic11", 16, 0xdfc6_fd67, b"f9d35b18a03d22f70feda42d314b0f9dd54eea55"),
                rom16("ax1203m01.ic12", 32, 0xbf62_3df9, b"8b9a8e8100ff6d2ce9a982ab8eb1d542f1c7af03"),
                rom16("ax1204m01.ic13", 48, 0xc80c_3930, b"5c39fde36e2ebbfe72967d7d0202eb454a8d3bbe"),
                rom16("ax1205m01.ic14", 64, 0xe99a_269d, b"a52148b82b0338b8bad8b52985302eaf81a4cfde"),
                rom16("ax1206m01.ic15", 80, 0x807a_b795, b"17c86b1a56333c05b68ff84f83e964d013c1819c"),
                rom16("ax1207m01.ic16", 96, 0x6636_d1b8, b"9bd8fc114557f6fbe772f85eeb246f7336d4255e"),
                rom16("ax1208m01.ic17", 112, 0x38bd_a476, b"0234a6f5fbaf5e958b3ba0db311dff157f80addc"),
            ],
            ..RomSetDef::empty("ggisuka")
        },
    },
};

/// Maximum Speed (MAME `dc_atomiswave.cpp:1204`, Flycast `naomi_roms.cpp:6675`).
#[rustfmt::skip]
pub const MAXSPEED: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0x55,
    game: GameDef {
        title: "Maximum Speed",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0600_0000, 0x00)],
            entries: &[
                rom8("ax0501p01.ic18", 0, 0xe165_1867, b"49caf82f4b111da312b14bb0a9c31e3732b4b24e"),
                rom16("ax0501m01.ic11", 16, 0x4a84_7a59, b"7808bcd357b85861082b426dbe34a20ae7016f6a"),
                rom16("ax0502m01.ic12", 32, 0x2580_237f, b"2e92c940f95edae33d6a7e8a071544a9083a0fd6"),
                rom16("ax0503m01.ic13", 48, 0xe5a3_766b, b"1fe6e072adad27ac43c0bff04e3c448678aabc18"),
                rom16("ax0504m01.ic14", 64, 0x7955_b55a, b"927f58d6961e702c2a8afce79bac5e5cff3dfed6"),
                rom16("ax0505m01.ic15", 80, 0xe8cc_c660, b"a5f414f200a0d41e958430d0fc2d4e1fda1cc67c"),
            ],
            ..RomSetDef::empty("maxspeed")
        },
    },
};

/// Net@Select: Horse Racing - Victory Furlong (MAME `dc_atomiswave.cpp:1218`, Flycast `naomi_roms.cpp:6975`).
///
/// MAME also lists `ax2001p01_alt.ic18` at the same address. Flycast does not,
/// and one socket holds one ROM, so the recipe names the first one only.
#[rustfmt::skip]
pub const VFURLONG: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0xDB,
    game: GameDef {
        title: "Net@Select: Horse Racing - Victory Furlong",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom8("ax2001p01.ic18", 0, 0x17ea_9aa9, b"c68500e9b3407a9d4b20f2678718ce475f179f7d"),
                rom16("ax2001m01.ic11", 16, 0x6446_0b24, b"044857d6593897d303622e005a63ca7b3acd7453"),
                rom16("ax2002m01.ic12", 32, 0xd4da_357f, b"c462cddec9a369a1a5595676de76499d56683ea9"),
                rom16("ax2003m01.ic13", 48, 0xaa1e_1246, b"788cc9c070f82aeff1704361e3c72116fd5c4c9d"),
                rom16("ax2004m01.ic14", 64, 0x4d55_5d7c, b"a5eccc920bdb7ad9cf57c0e1ef6a905c6b9eee45"),
                rom16("ax2005m01.ic15", 80, 0x7852_08e2, b"6ba5bd3901c5b1d71abcc8d833a011bd4abae6b6"),
                rom16("ax2006m01.ic16", 96, 0x8134_ec55, b"843e473d4f99237ded641cce9515b7802cfe3742"),
                rom16("ax2007m01.ic17", 112, 0xd055_7e8a, b"df8057597eb690bd18c5d26736f5d4f86e3b1225"),
            ],
            ..RomSetDef::empty("vfurlong")
        },
    },
};

/// Net@Select: Salaryman Kintaro (MAME `dc_atomiswave.cpp:1235`, Flycast `naomi_roms.cpp:6889`).
#[rustfmt::skip]
pub const SALMANKT: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0x77,
    game: GameDef {
        title: "Net@Select: Salaryman Kintaro",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom8("ax1401p01.ic18", 0, 0x28d7_79e0, b"dab785a595de5f474c18c713e672949176a5b1b5"),
                rom16("ax1401m01.ic11", 16, 0xfd7a_f845, b"0c8f5a91662e46d5c187a0758af95082183cdf69"),
                rom16("ax1402m01.ic12", 32, 0xf600_6f85, b"9275603673c663f73b977d0d14ed1d2a7002c627"),
                rom16("ax1403m01.ic13", 48, 0x074f_7c4b, b"4955e4f333d15d5d9cc69bb9658f29a37e912012"),
                rom16("ax1404m01.ic14", 64, 0xaf4e_3829, b"18d9e8a8d8e930ad697b686a98f31ea175f5fd4a"),
                rom16("ax1405m01.ic15", 80, 0xb548_446f, b"8b4661e601e36c067dff2530aff4f7ea76e1c21e"),
                rom16("ax1406m01.ic16", 96, 0x4376_73e6, b"66f7e5f246ebbb1bdbf074da41ec16bf32720a82"),
                rom16("ax1407m01.ic17", 112, 0x6b6a_cc0a, b"a8c692c875271a0806460caa79c67fd756231273"),
            ],
            ..RomSetDef::empty("salmankt")
        },
    },
};

/// Faster Than Speed (MAME `dc_atomiswave.cpp:1251`, Flycast `naomi_roms.cpp:6515`).
#[rustfmt::skip]
pub const FTSPEED: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0x6B,
    game: GameDef {
        title: "Faster Than Speed",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0700_0000, 0x00)],
            entries: &[
                rom8("ax1701p01.ic18", 0, 0x480c_ade7, b"487d4b27d7e5196d8321c5a80175ec7b1b32c1e8"),
                rom16("ax1701m01.ic11", 16, 0x7dcd_c784, b"5eeef9a760a0b090ed5aad8b7bdee2baa69a088b"),
                rom16("ax1702m01.ic12", 32, 0x06c9_bf85, b"636262dca7140397436646754fb204b97aa08ce9"),
                rom16("ax1703m01.ic13", 48, 0x8f8e_0224, b"2a9a17ed726913c00bf1c6a94bdd4fb32e800868"),
                rom16("ax1704m01.ic14", 64, 0xfbb4_bb16, b"b582680a880166c5bbdd2ad77b7903fedf9b01ad"),
                rom16("ax1705m01.ic15", 80, 0x996f_68e1, b"3fa505c641127d9027bfc7ec0ab16905344a4e2c"),
                rom16("ax1706m01.ic16", 96, 0x804b_2eb2, b"fcca02a5a8c09eb16548255115fb105c9c49c4e0"),
            ],
            ..RomSetDef::empty("ftspeed")
        },
    },
};

/// Guilty Gear X ver. 1.5 (MAME `dc_atomiswave.cpp:1332`, Flycast `naomi_roms.cpp:6561`).
#[rustfmt::skip]
pub const GGX15: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0xC9,
    game: GameDef {
        title: "Guilty Gear X ver. 1.5",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom8("ax0801p01.ic18", 0, 0xd920_c6bb, b"ab34bbef3c71396447bc5322d8e8786041fc832a"),
                rom16("ax0801m01.ic11", 16, 0x6187_9b2d, b"9592fbd979cef9d8f465cd92d0f00b9c13ecf7ba"),
                rom16("ax0802m01.ic12", 32, 0xc0ff_124d, b"dd403d10de2f097fbaa6b93bc311e2b9e893828d"),
                rom16("ax0803m01.ic13", 48, 0x4400_c89a, b"4e13536c01103ecfbfc9e3e33746ceae7a91a520"),
                rom16("ax0804m01.ic14", 64, 0x70f5_8ab4, b"cd2def19bbad945c87567f8d28f3a2a179a7f7f6"),
                rom16("ax0805m01.ic15", 80, 0x7274_0e45, b"646eded89f10008c9176cd6772a8ac9d1bf4271a"),
                rom16("ax0806m01.ic16", 96, 0x3bf8_ecba, b"43e7fbf21d8ee60bab72ce558640730fd9c3e3b8"),
                rom16("ax0807m01.ic17", 112, 0xe397_dd79, b"5fec32dc19dd71ef0d451f8058186f998015723b"),
            ],
            ..RomSetDef::empty("ggx15")
        },
    },
};

/// Fist Of The North Star / Hokuto no Ken (MAME `dc_atomiswave.cpp:881`, Flycast `naomi_roms.cpp:6492`).
#[rustfmt::skip]
pub const FOTNS: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0xC2,
    game: GameDef {
        title: "Fist Of The North Star / Hokuto no Ken",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom8("ax1901p01.ic18", 0, 0xa069_98b0, b"d617691db5170f6db176e40fc732966d523fd8cf"),
                rom16("ax1901m01.ic11", 16, 0xff5a_1642, b"49cefcce173f9a811fe9c0c07bee53aeba2bc3a8"),
                rom16("ax1902m01.ic12", 32, 0xd9aa_e8a9, b"bf87034088be0847b6e297b7665e0ea4d8cba631"),
                rom16("ax1903m01.ic13", 48, 0x1711_b23d, b"ab628b2ec678839c75245e245297818ef1592d3b"),
                rom16("ax1904m01.ic14", 64, 0x443b_fb26, b"6f7751afa0ca55dd0679758b27bed92b31c1b050"),
                rom16("ax1905m01.ic15", 80, 0xeb1c_ada0, b"459d21d622c72606f1d3095e8a25b6c4adccf8ab"),
                rom16("ax1906m01.ic16", 96, 0xfe6d_a168, b"d4ab6443383469bb5a4337005de917627a2e21cc"),
                rom16("ax1907m01.ic17", 112, 0x9d3a_0520, b"78583fd171b34439f77a04a97ebe3c9d1bab61cc"),
            ],
            ..RomSetDef::empty("fotns")
        },
    },
};

/// Ranger Mission (MAME `dc_atomiswave.cpp:897`, Flycast `naomi_roms.cpp:6762`).
#[rustfmt::skip]
pub const RANGRMSN: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0x88,
    game: GameDef {
        title: "Ranger Mission",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0600_0000, 0x00)],
            entries: &[
                rom8("ax1601p01.ic18", 0, 0x00a7_4fbb, b"57cc1eedd22d1f553956a825e69a597309ee2bef"),
                rom16("ax1601m01.ic11", 16, 0xf34e_ed33, b"1c171fb8aa95877f81ed78652d4a9ff80f7713ff"),
                rom16("ax1602m01.ic12", 32, 0xa7d5_9efb, b"a40938ce1399babefc8cf02f579a86cf08e211ef"),
                rom16("ax1603m01.ic13", 48, 0x7c0a_a241, b"3e0e5ff3307dcfa52998fb9b4b14bf54bd056a99"),
                rom16("ax1604m01.ic14", 64, 0xd236_9144, b"da1eae9957d27d1682c4191780cf51b32dfe6659"),
                rom16("ax1605m01.ic15", 80, 0x0c11_c1f9, b"0585db60618c5b97f9b7c203baf7e5ac90883ca6"),
            ],
            ..RomSetDef::empty("rangrmsn")
        },
    },
};

/// Sports Shooting USA (MAME `dc_atomiswave.cpp:911`, Flycast `naomi_roms.cpp:6935`).
#[rustfmt::skip]
pub const SPRTSHOT: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0x64,
    game: GameDef {
        title: "Sports Shooting USA",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0500_0000, 0x00)],
            entries: &[
                rom8("ax0101p01.ic18", 0, 0xb364_2b5d, b"85eabd9551aefb825ae8eb6422092fb5a58d60f6"),
                rom16("ax0101m01.ic11", 16, 0x1e39_184d, b"663e0cb9f43a0f89d9841e04b3d009f6c5e88d5e"),
                rom16("ax0102m01.ic12", 32, 0x7007_64d1, b"310f1606f7bbed1012c119f1ef5d89d231d8489e"),
                rom16("ax0103m01.ic13", 48, 0x6144_e7a8, b"4d4341082f008dfd93ef5bf32a44c80869ef02a8"),
                rom16("ax0104m01.ic14", 64, 0xccb7_2150, b"a1032d321c27f9ff43da41f20b8687bf1958ddc9"),
            ],
            ..RomSetDef::empty("sprtshot")
        },
    },
};

/// Extreme Hunting (MAME `dc_atomiswave.cpp:924`, Flycast `naomi_roms.cpp:7013`).
#[rustfmt::skip]
pub const XTRMHUNT: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type1,
    key: 0xE4,
    game: GameDef {
        title: "Extreme Hunting",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0700_0000, 0x00)],
            entries: &[
                rom8("ax2401p01.ic18", 0, 0x8e2a_11f5, b"b5106314fb8d4483254e83ac3982039bb60a78e8"),
                rom16("ax2401m01.ic11", 16, 0x76db_c286, b"8f36ca94b8e67c76e0f90b21debc5ac7890f0da1"),
                rom16("ax2402m01.ic12", 32, 0xcd59_0ea2, b"ee5e38bf68e95da665be478ebba9cc5ffed52bb7"),
                rom16("ax2403m01.ic13", 48, 0x06f6_2eb5, b"f7e8d1dda6bb59ca2bc7cfa1105889b9e8e6d55d"),
                rom16("ax2404m01.ic14", 64, 0x759e_f5cb, b"27ac2d12c6fb358b3d631c017c7b693e5ad95fd7"),
                rom16("ax2405m01.ic15", 80, 0x940d_77f1, b"eefdfcb92873032dc7d9ff9310bf5ed715c8bf4f"),
                rom16("ax2406m01.ic16", 96, 0xcbcf_2c5d, b"61362fabcbb3bfc01c996748a7ca65f8a0e02f2f"),
            ],
            ..RomSetDef::empty("xtrmhunt")
        },
    },
};

/// `NeoGeo` Battle Coliseum (MAME `dc_atomiswave.cpp:1081`, Flycast `naomi_roms.cpp:6716`).
#[rustfmt::skip]
pub const NGBC: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type2,
    key: 0xA0,
    game: GameDef {
        title: "NeoGeo Battle Coliseum",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x1400_0000, 0xFF)],
            entries: &[
                rom8("ax3301en_p01.fmem1", 0, 0xf7e2_4e67, b"8eef26d44b294faa509304b1b04f4d801337bc99"),
                rom32("ax3301m01.mrom1", 32, 0xe601_3de9, b"ccbc7c2e76153348646d75938d5c008dc80df17d"),
                rom32("ax3302m01.mrom2", 64, 0xf7cf_ef6c, b"c9e6231499a9c9c8650d9e61f34ff1fcce8d442c"),
                rom32("ax3303m01.mrom3", 96, 0x0cdf_8647, b"0423f96842bef2c2ff454318dc6960b5052c0551"),
                rom32("ax3304m01.mrom4", 160, 0x2f03_1db0, b"3214735f04fadf160137f0585bfc1a27eeecfac6"),
                rom32("ax3305m01.mrom5", 192, 0xf666_8aaa, b"6a78f8f0c7d7a71854ff87329290d38970cfb476"),
                rom32("ax3306m01.mrom6", 224, 0x5cf3_2fbd, b"b6ae0abe5791b3d6f8db07b8c8ca22219a153801"),
                rom32("ax3307m01.mrom7", 288, 0x26d9_da53, b"0015b4be670005a451274de68279b4302fc42a97"),
            ],
            ..RomSetDef::empty("ngbc")
        },
    },
};

/// `NeoGeo` Battle Coliseum (Japan) (MAME `dc_atomiswave.cpp:1099`, Flycast `naomi_roms.cpp:6739`).
#[rustfmt::skip]
pub const NGBCJ: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type2,
    key: 0xA0,
    game: GameDef {
        title: "NeoGeo Battle Coliseum (Japan)",
        driver: &DRIVER,
        set: &RomSetDef {
            archive_parent: Some("ngbc"),
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x1400_0000, 0xFF)],
            entries: &[
                rom8("ax3301p01.fmem1", 0, 0x6dd7_8275, b"72d4cab58dbcebd666db21aeef190378ef447580"),
                rom32("ax3301m01.mrom1", 32, 0xe601_3de9, b"ccbc7c2e76153348646d75938d5c008dc80df17d"),
                rom32("ax3302m01.mrom2", 64, 0xf7cf_ef6c, b"c9e6231499a9c9c8650d9e61f34ff1fcce8d442c"),
                rom32("ax3303m01.mrom3", 96, 0x0cdf_8647, b"0423f96842bef2c2ff454318dc6960b5052c0551"),
                rom32("ax3304m01.mrom4", 160, 0x2f03_1db0, b"3214735f04fadf160137f0585bfc1a27eeecfac6"),
                rom32("ax3305m01.mrom5", 192, 0xf666_8aaa, b"6a78f8f0c7d7a71854ff87329290d38970cfb476"),
                rom32("ax3306m01.mrom6", 224, 0x5cf3_2fbd, b"b6ae0abe5791b3d6f8db07b8c8ca22219a153801"),
                rom32("ax3307m01.mrom7", 288, 0x26d9_da53, b"0015b4be670005a451274de68279b4302fc42a97"),
            ],
            ..RomSetDef::empty("ngbcj")
        },
    },
};

/// The King of Fighters XI (MAME `dc_atomiswave.cpp:1268`, Flycast `naomi_roms.cpp:6629`).
#[rustfmt::skip]
pub const KOFXI: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type2,
    key: 0xD3,
    game: GameDef {
        title: "The King of Fighters XI",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x1400_0000, 0xFF)],
            entries: &[
                rom8("ax3201p01.fmem1", 0, 0x6dbd_d71b, b"cce3897b104f5d923d8136485fc80eb9717ff4b5"),
                rom32("ax3201m01.mrom1", 32, 0x7f9d_6af9, b"001064ad1b8c3408efe799dc766c2728dc6512a9"),
                rom32("ax3202m01.mrom2", 64, 0x1ae4_0afa, b"9ee7957c86cc3a71e6971ddcd906a82c5b1e16f1"),
                rom32("ax3203m01.mrom3", 96, 0x8c5e_3bfd, b"b5443e2a1b88642cc57c5287a3122376c2d48de9"),
                rom32("ax3204m01.mrom4", 160, 0xba97_f80c, b"36f672fe833e13f0bab036b02c39123066327e20"),
                rom32("ax3205m01.mrom5", 192, 0x3c74_7067, b"54b7ff73d618e2e4e40c125c6cfe99016e69ad1a"),
                rom32("ax3206m01.mrom6", 224, 0xcb81_e5f5, b"07faee02a58ac9c600ab3cdd525d22c16b35222d"),
                rom32("ax3207m01.mrom7", 288, 0x164f_6329, b"a72c8cbe4ac7b98edda3d4434f6c81a370b8c39b"),
            ],
            ..RomSetDef::empty("kofxi")
        },
    },
};

/// Metal Slug 6 (MAME `dc_atomiswave.cpp:1302`, Flycast `naomi_roms.cpp:6696`).
#[rustfmt::skip]
pub const MSLUG6: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type2,
    key: 0x82,
    game: GameDef {
        title: "Metal Slug 6",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0c00_0000, 0xFF)],
            entries: &[
                rom8("ax3001p01.fmem1", 0, 0xaf67_dbce, b"5aba108caf3e4ced6994bc26e752d4e225c231e8"),
                rom32("ax3001m01.mrom1", 32, 0xe564_17ee, b"27692ad5c1093aff0973d2aafd01a5e30c7bfbbe"),
                rom32("ax3002m01.mrom2", 64, 0x1be3_bbc1, b"d75ce5c855c9c4eeacdbf84d440c73a94de060fe"),
                rom32("ax3003m01.mrom3", 96, 0x4fe3_7370, b"85d51db94c3e34265e37b636d6545ed2801ba5a6"),
                rom32("ax3004m01.mrom4", 160, 0x2f4c_4c6f, b"5815c28fdaf0429003986e725c0015fe4c08721f"),
            ],
            ..RomSetDef::empty("mslug6")
        },
    },
};

/// Samurai Spirits Tenkaichi Kenkakuden (MAME `dc_atomiswave.cpp:1316`, Flycast `naomi_roms.cpp:6912`).
#[rustfmt::skip]
pub const SAMSPTK: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type2,
    key: 0x1D,
    game: GameDef {
        title: "Samurai Spirits Tenkaichi Kenkakuden",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x1400_0000, 0xFF)],
            entries: &[
                rom8("ax2901p01.fmem1", 0, 0x58e0_030b, b"ed8a66833beeb56d83770123eff28df0f25221d1"),
                rom32("ax2901m01.mrom1", 32, 0xdbbb_d90d, b"102ee0b249a3e0ca2f659b6c515816c522ad78d0"),
                rom32("ax2902m01.mrom2", 64, 0xa3bd_7890, b"9b8d934d6ebc3ef688cd8a6de47657a0663fea10"),
                rom32("ax2903m01.mrom3", 96, 0x56f5_0fdd, b"8a5a4a99108c0279056998046c7b332e80121dee"),
                rom32("ax2904m01.mrom4", 160, 0x8a3a_e175, b"966f527a92e24c8eb770344697f2edf6140cf971"),
                rom32("ax2905m01.mrom5", 192, 0x4298_77ba, b"88e1f3bc682b18d331e328ef8754065109cf9bda"),
                rom32("ax2906m01.mrom6", 224, 0xcb95_298d, b"5fb5d5a0d6801df61101a1b23de0c14ff29ef654"),
                rom32("ax2907m01.mrom7", 288, 0x4801_5081, b"3c0a0a6dc9ab7bf889579477699e612c3092f9bf"),
            ],
            ..RomSetDef::empty("samsptk")
        },
    },
};

/// The Rumble Fish 2 (MAME `dc_atomiswave.cpp:1349`, Flycast `naomi_roms.cpp:6837`).
#[rustfmt::skip]
pub const RUMBLEF2: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type2,
    key: 0x07,
    game: GameDef {
        title: "The Rumble Fish 2",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0e00_0000, 0x00)],
            entries: &[
                rom8("ax3401p01.fmem1", 0, 0xa336_01cf, b"2dd60a9c3a2517f2257ab69288fa95645de133fa"),
                rom32("ax3401m01.mrom1", 32, 0x6089_4d4c, b"5b21af3c7c82d4d64bfd8498c26283111ada1298"),
                rom32("ax3402m01.mrom2", 64, 0xe422_4cc9, b"dcab06fcf48cda286f93d2b37f03a83abf3230cb"),
                rom32("ax3403m01.mrom3", 96, 0x081c_0edb, b"63a3f1b5f9d7ca4367868c492236406f23996cc3"),
                rom32("ax3404m01.mrom4", 160, 0xa426_b443, b"617aab42e432a80b0663281fb7faa6c14ef4f149"),
                rom32("ax3405m01.mrom5", 192, 0x4766_ce56, b"349b82013a75905ae5520b14a87702c9038a5def"),
            ],
            ..RomSetDef::empty("rumblef2")
        },
    },
};

/// Animal Basket / Hustle Tamaire Kyousou (24 Jan 2005) (MAME `dc_atomiswave.cpp:961`, Flycast `naomi_roms.cpp:6301`).
#[rustfmt::skip]
pub const ANMLBSKT: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type3,
    key: 0x45,
    game: GameDef {
        title: "Animal Basket / Hustle Tamaire Kyousou (24 Jan 2005)",
        driver: &DRIVER_VERTICAL,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0280_0000, 0xFF)],
            entries: &[
                rom8("vm2001f01.u3", 0, 0x4fb3_3380, b"9070990515544e6e9a1d24b1e0597cdea926a4c9"),
                rom8("vm2001f01.u4", 16, 0x7cb2_e7c3, b"8b4e46cf19fbc1d613af75c52faebefb2776280b"),
                rom8("vm2001f01.u2", 24, 0x3860_70a1, b"bf46980ea822b4cfe67c622f0104bf793031f4ad"),
                rom8("vm2001f01.u15", 32, 0x2bb1_be28, b"fda7967d6c0341a608c52087ae3d461554760435"),
            ],
            ..RomSetDef::empty("anmlbskt")
        },
    },
};

/// Animal Basket / Hustle Tamaire Kyousou (19 Jan 2005) (MAME `dc_atomiswave.cpp:979`, Flycast `naomi_roms.cpp:6318`).
#[rustfmt::skip]
pub const ANMLBSKTA: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type3,
    key: 0x45,
    game: GameDef {
        title: "Animal Basket / Hustle Tamaire Kyousou (19 Jan 2005)",
        driver: &DRIVER_VERTICAL,
        set: &RomSetDef {
            archive_parent: Some("anmlbskt"),
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0400_0000, 0xFF)],
            entries: &[
                rom16("u3", 0, 0xcd08_2af3, b"d0bcce79fc9bdce04ebfe57fe8b5f7c59ef5fdf3"),
                rom16("u1", 16, 0x4a2a_01d3, b"20d98b137efec539451c0573b2928c3a92be5743"),
                rom16("u4", 32, 0x646e_9773, b"dd081a9a42edca956f96124545772d4687ca2113"),
                rom16("u2", 48, 0xb916_2d97, b"7f561617fa0538da554ad6f6c4d6a20e739491dc"),
            ],
            ..RomSetDef::empty("anmlbskta")
        },
    },
};

/// Block Pong-Pong (MAME `dc_atomiswave.cpp:995`, Flycast `naomi_roms.cpp:6382`).
#[rustfmt::skip]
pub const BLOKPONG: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type3,
    key: 0x45,
    game: GameDef {
        title: "Block Pong-Pong",
        driver: &DRIVER_VERTICAL,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0300_0000, 0xFF)],
            entries: &[
                rom16("u3", 0, 0xdeba_f8bd, b"8f007e48828697ff7371998f04b2fdd84329fa22"),
                rom16("u1", 16, 0xca09_7a3f, b"280fc0c9c36fc988b2ab57c229bbec760d09d5eb"),
                rom16("u4", 32, 0xd235_dd29, b"bdd2318a7975fd985b4731700e290a4d0d9cde74"),
            ],
            ..RomSetDef::empty("blokpong")
        },
    },
};

/// `WaiWai` Drive (MAME `dc_atomiswave.cpp:1441`, Flycast `naomi_roms.cpp:6998`).
#[rustfmt::skip]
pub const WAIDRIVE: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type3,
    key: 0x45,
    game: GameDef {
        title: "WaiWai Drive",
        driver: &DRIVER_VERTICAL,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0200_0000, 0xFF)],
            entries: &[
                rom16("u3", 0, 0x7acf_b499, b"002a0a84dd7f55e1630e1ec2530d0760b0c12b4e"),
                rom16("u1", 16, 0xb3c1_c3bb, b"bda9b1e214a733cb1716ab130ecd986709ac136e"),
            ],
            ..RomSetDef::empty("waidrive")
        },
    },
};

/// Extreme Hunting 2 (MAME `dc_atomiswave.cpp:939`, Flycast `naomi_roms.cpp:7035`).
///
/// The game needs the network board of its cabinet, which is not emulated. The
/// ROMs of that board are in the `COMM_MODULE` region, and the start is refused.
#[rustfmt::skip]
pub const XTRMHNT2: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type3,
    key: 0x2A,
    game: GameDef {
        title: "Extreme Hunting 2",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00), comm_module_region(0x0140_0000, 0x00)],
            entries: &[
                rom16("610-0752.u3", 0, 0xbab6_182e, b"4d25256c81941316887cbb4524a203922f5b7104"),
                rom16("610-0752.u1", 16, 0x3086_bc47, b"eb7b04db90d296985528f0cfdd4545f184c40b64"),
                rom16("610-0752.u4", 32, 0x9787_f145, b"8445ede0477f70fbdc113810b80356945ce498d2"),
                rom16("610-0752.u2", 48, 0xd3a8_8b31, b"ccf14367e4e7efbc2cc835f3b001fd6d64302a5e"),
                rom16("610-0752.u15", 64, 0x864a_6342, b"fb97532d5dd00f8520fdaf68dfcd1ea627bdf90a"),
                rom16("610-0752.u17", 80, 0xa79f_b1fa, b"f75c5b574fd79677b926c595b369e95605a3c848"),
                rom16("610-0752.u14", 96, 0xce83_bcc7, b"e2d324a5a7eacbec7b0df9a4b9e276521bb9ab80"),
                rom16("610-0752.u16", 112, 0x8ac7_1c76, b"080e41e633bf082fc536781541c6031d1ac81939"),
                in_comm_module(rom4("fpr-24330a.ic2", 0, 0x8d89_877e, b"6caafc49114eb0358e217bc2d1a3ab58a93c8d19")),
                in_comm_module(rom16("flash128.ic4s", 4, 0x866e_d675, b"2c4c06935b7ab1876e640cede51713b841833567")),
            ],
            ..RomSetDef::empty("xtrmhnt2")
        },
    },
};

/// Dirty Pigskin Football (MAME `dc_atomiswave.cpp:1284`, Flycast `naomi_roms.cpp:6448`).
#[rustfmt::skip]
pub const DIRTYPIG: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type3,
    key: 0x2A,
    game: GameDef {
        title: "Dirty Pigskin Football",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom16("695-0014.u3", 0, 0x9fdd_7d07, b"56d580dda116823ea5dc5e1bd5154463a476866a"),
                rom16("695-0014.u1", 16, 0xa91d_2fcb, b"8414386c09ba36ea581c8161f6cf2a13cc5ae516"),
                rom16("695-0014.u4", 32, 0x3342_f237, b"e617b0e1f8d8da9783c58ab98eb91de2363ec36f"),
                rom16("695-0014.u2", 48, 0x4d82_152f, b"a448983d4e81eb6485b62f23a6c99d1112a20c21"),
                rom16("695-0014.u15", 64, 0xd239_a549, b"71f3c1c2ae2a9b6f09f30e7be3bb11ba111276ae"),
                rom16("695-0014.u17", 80, 0x16bb_5992, b"18772587272aba1d50a48d384f472276c3b48d96"),
                rom16("695-0014.u14", 96, 0x5547_0242, b"789036189ae5488a9da565774bdf91b49cd8264e"),
                rom16("695-0014.u16", 112, 0x7301_80a4, b"017b82e2d2744695e3e521d35a8511ecc1c8ab43"),
            ],
            ..RomSetDef::empty("dirtypig")
        },
    },
};

/// Sega Clay Challenge (MAME `dc_atomiswave.cpp:1389`, Flycast `naomi_roms.cpp:6402`).
///
/// The dump of each part ends with 256 extra bytes, which the next socket
/// covers.
#[rustfmt::skip]
pub const CLAYCHAL: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type3,
    key: 0x2A,
    game: GameDef {
        title: "Sega Clay Challenge",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0100, 0x00)],
            entries: &[
                rom_clay("608-2161.u3", 0, 0x5bb6_5194, b"5fa8c38e6aadf5d999e260da24b001c0c7805d48"),
                rom_clay("608-2161.u1", 16, 0x526f_c1af, b"dd8a37fa73a9ef193b6f4fb962345bdfc4854b5d"),
                rom_clay("608-2161.u4", 32, 0x55f4_e762, b"a11f7d69458e647dd2b8d86c98a54f309b1f1bbc"),
                rom_clay("608-2161.u2", 48, 0xc40d_ae68, b"29ec47c76373eeaa686684f10907d551de7d9c59"),
                rom_clay("608-2161.u15", 64, 0xb82d_cb0a, b"36dc89a388ac0c7e0a0e72428c8149cbda12805a"),
                rom_clay("608-2161.u17", 80, 0x2f97_3eb4, b"45409b5517cda119315f198892224889ac3a0f53"),
                rom_clay("608-2161.u14", 96, 0x2e7d_966f, b"3304fd0c5140a13f6fe2ea9aaa74d7885e1505e1"),
                rom_clay("608-2161.u16", 112, 0x14f8_ca87, b"778c048da9434ffda600e35ad5aca29e02cc98c0"),
            ],
            ..RomSetDef::empty("claychal")
        },
    },
};

/// Sega Bass Fishing Challenge (MAME `dc_atomiswave.cpp:1406`, Flycast `naomi_roms.cpp:6359`).
#[rustfmt::skip]
pub const BASSCHALO: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type3,
    key: 0x2A,
    game: GameDef {
        title: "Sega Bass Fishing Challenge",
        driver: &DRIVER,
        set: &RomSetDef {
            archive_parent: Some("basschal"),
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom16("610-0811.u3", 0, 0xef31_abe7, b"bf8a66da4ceead350c200626792af55b7f258db4"),
                rom16("610-0811.u1", 16, 0x44c3_cf90, b"620a55f8f971f86fd65a3e3e9f0784fed5ca891e"),
                rom16("vera.u4", 32, 0xbd1f_13aa, b"1ef9a7e684418baf8a61fef2610839fd72887d4c"),
                rom16("610-0811.u2", 48, 0x1c61_ed69, b"e5a53362ea3e285a05d69d0fb56e1f8625272c18"),
                rom16("610-0811.u15", 64, 0xe8f0_2238, b"f762a0a93e80899f71af6d2e0126a3fe9586815a"),
                rom16("610-0811.u17", 80, 0xdb79_9f5a, b"f85f35388ffb4399382b676773314f9a651e38df"),
                rom16("610-0811.u14", 96, 0xf276_9383, b"c580577df9d140bb6ecce192efafb0284d22c32d"),
                rom16("vera.u16", 112, 0x3590_072d, b"3375a0334c35de1d7d8231d7cc27775451042f91"),
            ],
            ..RomSetDef::empty("basschalo")
        },
    },
};

/// Sega Bass Fishing Challenge Version A (MAME `dc_atomiswave.cpp:1424`, Flycast `naomi_roms.cpp:6336`).
#[rustfmt::skip]
pub const BASSCHAL: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Type3,
    key: 0x2A,
    game: GameDef {
        title: "Sega Bass Fishing Challenge Version A",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0800_0000, 0x00)],
            entries: &[
                rom16("vera.u3", 0, 0x8cbe_c9d7, b"080f5edd817993946b1008ebe8ba489f818d3f99"),
                rom16("vera.u1", 16, 0xcfef_27e5, b"e0e27adc1b3635a310c50c6374d85572db608675"),
                rom16("vera.u4", 32, 0xbd1f_13aa, b"1ef9a7e684418baf8a61fef2610839fd72887d4c"),
                rom16("vera.u2", 48, 0x0a46_3c37, b"630ad98d2f80fd458729bd56e8d665a88263da28"),
                rom16("vera.u15", 64, 0xe588_afd1, b"0ce3aeb2bcea66beaec2410d1df6857c4365aecf"),
                rom16("vera.u17", 80, 0xd783_89a4, b"50babfe3d58929a26a69dd4a4120fd87f507a95e"),
                rom16("vera.u14", 96, 0x35df_044f, b"eeac6c4062f697205558846d6ac262cb5c1b10cf"),
                rom16("vera.u16", 112, 0x3590_072d, b"3375a0334c35de1d7d8231d7cc27775451042f91"),
            ],
            ..RomSetDef::empty("basschal")
        },
    },
};

/// The Rumble Fish (prototype) (MAME `dc_atomiswave.cpp:1056`, Flycast `naomi_roms.cpp:6806`).
#[rustfmt::skip]
pub const RUMBLEFP: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Development,
    key: 0x25,
    game: GameDef {
        title: "The Rumble Fish (prototype)",
        driver: &DRIVER,
        set: &RomSetDef {
            archive_parent: Some("rumblef"),
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0780_0000, 0xFF)],
            entries: &[
                rom8("ic12", 0, 0x7986_6072, b"aa9decd8878ab5a21fe72afb96ee841e94ee07b5"),
                rom8("ic13", 8, 0x5630_bc83, b"46848b58a55c180d9a92df6914a1a8b9af35cc57"),
                rom8("ic14", 16, 0xbcd4_9846, b"d8ab1253a2904ec4f7126880a55c780986cefd66"),
                rom8("ic15", 24, 0x6125_7cfb, b"bbb8cdd265a55a9d4c9b133b68aa0434de9e0f5b"),
                rom8("ic16", 32, 0xc2eb_7c61, b"6284ff0fb670011ca9b6ade5acb33211b60cbe43"),
                rom8("ic17", 40, 0xdcf6_73d3, b"0abb2087bd35221cd5ec5f4d6b2f03a2234b5634"),
                rom8("ic18", 48, 0x72c0_66bb, b"a9d457b17d9dd79f54b71bdab24096ec3fbd00ea"),
                rom8("ic19", 56, 0xb20b_f301, b"3f5754b11f4b621703a21ddbf4762d6ada9f3ca3"),
                rom8("ic20", 64, 0xd27e_7393, b"62b9a880550067829f26ee120fad330257d349ff"),
                rom8("ic21", 72, 0xc2da_1ecf, b"26d14843c256eaf7196e59463adb6581a25e9cca"),
                rom8("ic22", 80, 0x730e_0e1c, b"469a2b34c492408aa70b60c1293481d218b76086"),
                rom8("ic23", 88, 0xd93a_fcac, b"69e2d873e5a384d1e14ef47d6f6a3cbcbe782eec"),
                rom8("ic24", 96, 0x262d_97b9, b"1ae41ebea41035d21e174a03532dbaff9fe1ece2"),
                rom8("ic25", 104, 0xe45c_f169, b"3b080d6306262db36c6857e11b8ec506fa20f0f5"),
                rom8("ic26", 112, 0x6421_720d, b"6eaeb93d462542c3cf3e815d5fb309c337a8673b"),
            ],
            ..RomSetDef::empty("rumblefp")
        },
    },
};

/// The Rumble Fish 2 (prototype) (MAME `dc_atomiswave.cpp:1365`, Flycast `naomi_roms.cpp:6858`).
#[rustfmt::skip]
pub const RUMBLF2P: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Development,
    key: 0x25,
    game: GameDef {
        title: "The Rumble Fish 2 (prototype)",
        driver: &DRIVER,
        set: &RomSetDef {
            archive_parent: Some("rumblef2"),
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0780_0000, 0xFF)],
            entries: &[
                rom8("ic12", 0, 0x1a0e_74ab, b"679787e5fcc0e197f97a00544c1f277d3695df80"),
                rom8("ic13", 8, 0x5630_bc83, b"46848b58a55c180d9a92df6914a1a8b9af35cc57"),
                rom8("ic14", 16, 0x7fcf_c59c, b"ca2b71fe6dd959d89a7e30363090d38032c3697a"),
                rom8("ic15", 24, 0xeee0_0692, b"ee630a77c130e64435be544b13cd885ecc7bfeb4"),
                rom8("ic16", 32, 0xcd02_9db9, b"d5d70dbb3822538afc67efa1e905c520b63cc978"),
                rom8("ic17", 40, 0x223a_5b58, b"ab540c994598f5cbe34ec8a62fa96181cd2be6e2"),
                rom8("ic18", 48, 0x5e2d_2f67, b"fe348e8e342d0d642a21cd24c57387384f20fa0e"),
                rom8("ic19", 56, 0x3cfb_2adc, b"d731674d80e924c250fe3519aef1392d38167aa3"),
                rom8("ic20", 64, 0x2c21_6a05, b"0677146ecf5abe00368e205fd7da19234a997dd2"),
                rom8("ic21", 72, 0x7954_0865, b"8ad7b789f25df5405949fef96d0db35ca8e424c3"),
                rom8("ic22", 80, 0xc91d_95a0, b"a50e4fffa3cf70459d9bb36f0155e768d4281f39"),
                rom8("ic23", 88, 0x5c39_ca18, b"6a29c4b1dd6b8eca5824687a1b501594a6676606"),
                rom8("ic24", 96, 0x858d_2775, b"34ca97f348a810c6f950840ef2390334011c6034"),
                rom8("ic25", 104, 0x975d_35fb, b"a4cf97a05cbeb830090426915067b3dd15224939"),
                rom8("ic26", 112, 0xff9a_2c4c, b"81ac8fb41d7af605da0dcd92104cef0f045777bf"),
            ],
            ..RomSetDef::empty("rumblf2p")
        },
    },
};

/// Sushi Bar / Toretore! Sushi (MAME `dc_atomiswave.cpp:1474`, Flycast `naomi_roms.cpp:6955`).
#[rustfmt::skip]
pub const SUSHIBAR: CartridgeSet = CartridgeSet {
    board: CartridgeKind::Development,
    key: 0x25,
    game: GameDef {
        title: "Sushi Bar / Toretore! Sushi",
        driver: &DRIVER,
        set: &RomSetDef {
            bios_sets: &["awbios"],
            regions: &[cartridge_region(0x0380_0000, 0xFF)],
            entries: &[
                rom8("ic12", 0, 0x06a2_ed58, b"a807fa8c1c83cb8b18595c210479d5f1dd6be4ca"),
                rom8("ic14", 16, 0x4860_f944, b"55c75630c33cba35512a1349650f28fd56757f9f"),
                rom8("ic15", 24, 0x7113_506c, b"0548d67b3a1c0b8f17fcafd4fe5c1e6b0e91b6e7"),
                rom8("ic16", 32, 0x77e8_e39e, b"1286010cdba5c3c0ad5cbe19718fd0f8e5f579db"),
                rom8("ic17", 40, 0x0eba_54ea, b"51842ec326a5ba65bd280e652e7d9b395a2586c6"),
                rom8("ic18", 48, 0xb995_7c76, b"6d72c7ac8e1e0cbed7eb01b66f71bedf46a833e1"),
            ],
            ..RomSetDef::empty("sushibar")
        },
    },
};

// SPDX-License-Identifier: MPL-2.0
//! Midway fighting cabinets. Socket facts only, single-source, MAME
//! 7713cf7196a5f412c206117ce2c0d01320e5379f, src/mame/williams/
//! midyunit.cpp:2918–2948, midtunit.cpp:673–703,770–806,
//! midwunit.cpp:714–753,870–913. See docs/research/midway-mk/README.md §8.
//!
//! The GSP reads little-endian pairs. Y supplies linear two-bit planes,
//! T and Wolf supply four parallel bytes. DCS reads the low byte of
//! each word. The smaller 2K board sockets mirror across address bit 19.
//! U-6480 leaves the original Wolf PIC unauditable.

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, sha1};
use crate::{
    BoardId, ClockRatio, DipBank, DriverInfo, NvramDecl, NvramKind, ScreenOrientation, ScreenSpec,
    VisibleRect, active_low_switches,
};
use RegionId::{AudioCpu, Graphics, MainCpu, Samples};

// Cabinet defaults, single-source at the revision above. DSW low/high
// byte in bus order. Y places coinage on the high byte, T/Wolf on the low.
// midyunit.cpp:896–950, midtunit.cpp:130–183,238–291, midwunit.cpp:167–214.
// Raster and CMOS sizes per docs/research/midway-mk/plan.md:55–65,96–100.
pub const GRID_HZ: u64 = 1_200_000_000;
pub const RASTER_TICKS: u64 = (GRID_HZ / 8_000_000) * 506 * 289;

macro_rules! driver {
    ($id:ident, $epoch:literal, $x:literal, $kb:literal, $lo:literal, $hi:literal) => {
        DriverInfo {
            board_id: BoardId::$id,
            epoch: $epoch,
            clock: ClockRatio::new(GRID_HZ, 1),
            screen: ScreenSpec {
                width: 506,
                height: 289,
                visible: VisibleRect {
                    x: $x,
                    y: 20,
                    width: 400,
                    height: 254,
                },
                orientation: ScreenOrientation::Rot0,
                refresh: ClockRatio::new(GRID_HZ, RASTER_TICKS),
                pixel_clock: ClockRatio::new(8_000_000, 1),
            },
            dips: &[
                DipBank {
                    switches: &active_low_switches($lo),
                },
                DipBank {
                    switches: &active_low_switches($hi),
                },
            ],
            nvram: &[NvramDecl {
                key: "cmos",
                kind: NvramKind::BatterySram,
                length: $kb * 1024,
                erased: 0,
            }],
        }
    };
}

// Behaviour epochs of the DCS boards: 2 raises SPORT requests at the second
// bit, 3 takes the PM waits from system control, 4 uses the five DM wait
// zones of the manual.
pub const Y_UNIT: DriverInfo = driver!(MidwayYUnit, 1, 100, 32, 0xff, 0xdf);
pub const T_ADPCM: DriverInfo = driver!(MidwayTUnit, 1, 100, 16, 0x7d, 0xfe);
pub const T_DCS: DriverInfo = driver!(MidwayTUnit, 4, 100, 16, 0x7d, 0xfc);
pub const WOLF_UNIT: DriverInfo = driver!(MidwayWolfUnit, 4, 101, 48, 0x7d, 0xfd);

pub const PIC: RegionId = RegionId::Other(64);
pub const PIC_LEN: usize = 4105;

const fn region(id: RegionId, length: usize, erased: u8) -> RomRegion {
    RomRegion { id, length, erased }
}

const PROGRAM: RomRegion = region(MainCpu, 0x10_0000, 0);
const WILLIAMS: RomRegion = region(AudioCpu, 0x5_0000, 0);
const OKI: RomRegion = region(Samples, 0x10_0000, 0);
const WOLF: &[RomRegion] = &[
    PROGRAM,
    region(Graphics, 0x200_0000, 0),
    region(AudioCpu, 0x80_0000, 0xff),
    region(PIC, PIC_LEN, 0xff),
];

const fn socket(
    region: RegionId,
    offset: usize,
    length: usize,
    op: LoadOp,
    name: &'static str,
    crc32: u32,
    hash: &[u8; 40],
) -> RomEntry {
    RomEntry {
        region,
        offset,
        length,
        op,
        name,
        crc32,
        sha1: sha1(hash),
        flags: RomFlags::NONE,
    }
}

const fn mirror(region: RegionId, offset: usize, length: usize) -> RomEntry {
    RomEntry {
        region,
        offset,
        length,
        op: LoadOp::Reload,
        name: "",
        crc32: 0,
        sha1: [0; 20],
        flags: RomFlags::NONE,
    }
}

// Only the container is shared. Inheriting the parent would retain its extra graphics lanes.
#[rustfmt::skip]
pub const MKLA4: RomSetDef = RomSetDef {
    archive_parent: Some("mk"),
    regions: &[PROGRAM, region(Graphics, 0x80_0000, 0), WILLIAMS, OKI],
    entries: &[
        socket(MainCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16Low, "l4_mortal_kombat_game_rom_u-105.u105", 0x29af_348f, b"9f8a57606647c5ea056d61aa4ab1232538539fd8"),
        socket(MainCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16High, "l4_mortal_kombat_game_rom_u-89.u89", 0x1ad7_6662, b"bee4ab5371f58df799365e73ec0cc02e903f240c"),
        socket(AudioCpu, 0x1_0000, 0x4_0000, LoadOp::Raw, "l1_mortal_kombat_u3_sound_rom.u3", 0xc615_844c, b"5732f9053a5f73b0cc3b0166d7dc4430829d5bc7"),
        socket(Samples, 0x0_0000, 0x4_0000, LoadOp::Raw, "l1_mortal_kombat_u12_sound_rom.u12", 0x258b_d7f9, b"463890b23f17350fb9b8a85897b0777c45bc2d54"),
        mirror(Samples, 0x4_0000, 0x4_0000),
        socket(Samples, 0x8_0000, 0x4_0000, LoadOp::Raw, "l1_mortal_kombat_u13_sound_rom.u13", 0x7b7e_c3b6, b"6eec1b90d4a4855f34a7ebfbf93f3358d5627db4"),
        mirror(Samples, 0xc_0000, 0x4_0000),
        socket(Graphics, 0x0_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-111.u111", 0xd170_96c4, b"01ef390a372c9d94adf138f9543ebb88b89f4c38"),
        socket(Graphics, 0x8_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-112.u112", 0x993b_c2e4, b"7791edbec2b4b8971a3e790346dd7564ecf16d5c"),
        socket(Graphics, 0x10_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-113.u113", 0x6fb9_1ede, b"a3735b49f93b08c44fbc97e2b5aad394628fbe90"),
        socket(Graphics, 0x18_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-114.u114", 0xed1f_f88a, b"6b090b658ee6148af953bd0c9216f37162b6460f"),
        socket(Graphics, 0x20_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-95.u95", 0xa002_a155, b"3cf7909e92bcd428063596fc5b9953e0000d6eca"),
        socket(Graphics, 0x28_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-96.u96", 0xdcee_8492, b"a912b74d3b26ebd1b1613cc631080f83ececeaf8"),
        socket(Graphics, 0x30_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-97.u97", 0xde88_caef, b"a7927b504dc56ca5c9048373977fe5743b0a3f0b"),
        socket(Graphics, 0x38_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-98.u98", 0x37eb_01b4, b"06092460bd137e08d0f8df8560942ed877d40e09"),
        socket(Graphics, 0x40_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-106.u106", 0x45ac_af21, b"5edd36c55f4e5d3c74fb85171728ec0a58284b12"),
        socket(Graphics, 0x48_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-107.u107", 0x2a6c_10a0, b"cc90923c44f2961b945a0fd0f85ecc2ba04af2cb"),
        socket(Graphics, 0x50_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-108.u108", 0x2330_8979, b"0b36788624a1cf0d3f4c895be5ba967b8dfcf85e"),
        socket(Graphics, 0x58_0000, 0x8_0000, LoadOp::Raw, "l1_mortal_kombat_game_rom_u-109.u109", 0xcafc_47bb, b"8610af6e52f7089ff4acd850c53ab8b4119e4445"),
    ],
    ..RomSetDef::empty("mkla4")
};

#[rustfmt::skip]
pub const MK: RomSetDef = RomSetDef {
    regions: &[PROGRAM, region(Graphics, 0xc0_0000, 0), WILLIAMS, OKI],
    entries: &[
        socket(MainCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16Low, "l5_mortal_kombat_t-unit_uj12_game_rom.uj12", 0xf499_0bf2, b"796ec84d37c8d20ca36d6439c14dee626fb8481e"),
        socket(MainCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16High, "l5_mortal_kombat_t-unit_ug12_game_rom.ug12", 0xb06a_eac1, b"f66655eeab67c8cf5e496ae42dbae54d6400586f"),
        socket(AudioCpu, 0x1_0000, 0x4_0000, LoadOp::Raw, "sl1_mortal_kombat_u3_sound_rom.u3", 0xc615_844c, b"5732f9053a5f73b0cc3b0166d7dc4430829d5bc7"),
        socket(Samples, 0x0_0000, 0x4_0000, LoadOp::Raw, "sl1_mortal_kombat_u12_sound_rom.u12", 0x258b_d7f9, b"463890b23f17350fb9b8a85897b0777c45bc2d54"),
        mirror(Samples, 0x4_0000, 0x4_0000),
        socket(Samples, 0x8_0000, 0x4_0000, LoadOp::Raw, "sl1_mortal_kombat_u13_sound_rom.u13", 0x7b7e_c3b6, b"6eec1b90d4a4855f34a7ebfbf93f3358d5627db4"),
        mirror(Samples, 0xc_0000, 0x4_0000),
        socket(Graphics, 0x0_0000, 0x8_0000, LoadOp::Byte32(0), "l1_mortal_kombat_t-unit_ug14_game_rom.ug14", 0x9e00_834e, b"2b97b63f52ba1dba6af6ae56c223519a52b2ab9d"),
        socket(Graphics, 0x0_0000, 0x8_0000, LoadOp::Byte32(1), "l1_mortal_kombat_t-unit_uj14_game_rom.uj14", 0xf4b0_aaa7, b"4cc6ee34c89e3cde325ad24b29511f70ae6a5a72"),
        socket(Graphics, 0x0_0000, 0x8_0000, LoadOp::Byte32(2), "l1_mortal_kombat_t-unit_ug19_game_rom.ug19", 0x2d8c_7ba1, b"f891d6eb618dbf3e77f02e0f93da216e20571905"),
        socket(Graphics, 0x0_0000, 0x8_0000, LoadOp::Byte32(3), "l1_mortal_kombat_t-unit_uj19_game_rom.uj19", 0x33b9_b7a4, b"e8ceca4c049e1f55d480a03ff793b595bd04d344"),
        socket(Graphics, 0x20_0000, 0x8_0000, LoadOp::Byte32(0), "l1_mortal_kombat_t-unit_ug16_game_rom.ug16", 0x52c9_d1e5, b"7b1880fca0a11544782b70365c7dd96381ac48e7"),
        socket(Graphics, 0x20_0000, 0x8_0000, LoadOp::Byte32(1), "l1_mortal_kombat_t-unit_uj16_game_rom.uj16", 0xc94c_58cf, b"974d75667eee779497325d5be8df937f15417edf"),
        socket(Graphics, 0x20_0000, 0x8_0000, LoadOp::Byte32(2), "l1_mortal_kombat_t-unit_ug20_game_rom.ug20", 0x2f7e_55d3, b"bda6892ee6fcb46959e4d0892bbe7d9fc6072dd3"),
        socket(Graphics, 0x20_0000, 0x8_0000, LoadOp::Byte32(3), "l1_mortal_kombat_t-unit_uj20_game_rom.uj20", 0xeae9_6df0, b"b40532312ba61e4065abfd733dd0c93eecad48e9"),
        socket(Graphics, 0x40_0000, 0x8_0000, LoadOp::Byte32(0), "l1_mortal_kombat_t-unit_ug17_game_rom.ug17", 0xe34f_e253, b"6b010bee795c1770297c9557ded1fe83425857f2"),
        socket(Graphics, 0x40_0000, 0x8_0000, LoadOp::Byte32(1), "l1_mortal_kombat_t-unit_uj17_game_rom.uj17", 0xa56e_12f5, b"5db637c4710990cd06bb0069714b19621532e431"),
        socket(Graphics, 0x40_0000, 0x8_0000, LoadOp::Byte32(2), "l1_mortal_kombat_t-unit_ug22_game_rom.ug22", 0xb537_bb4e, b"05a447deee2e89b49bdb3ca2161a021d7ec5f11e"),
        socket(Graphics, 0x40_0000, 0x8_0000, LoadOp::Byte32(3), "l1_mortal_kombat_t-unit_uj22_game_rom.uj22", 0x5e12_523b, b"468f93ef9bb6addb45c1c939d24b6511f255426a"),
    ],
    ..RomSetDef::empty("mk")
};

#[rustfmt::skip]
pub const MK2: RomSetDef = RomSetDef {
    regions: &[
        PROGRAM,
        region(Graphics, 0xc0_0000, 0),
        region(AudioCpu, 0xc0_0000, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16Low, "l3.1_mortal_kombat_ii_game_rom_uj12.uj12", 0xcf10_0a75, b"c5cf739fdb08e311f47794eb93a8d34d4bc11cde"),
        socket(MainCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16High, "l3.1_mortal_kombat_ii_game_rom_ug12.ug12", 0x582c_7dfd, b"f32bd1213ce70f74caa97a2047815cf4baee56b5"),
        socket(AudioCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16Low, "l1_mortal_kombat_ii_sound_rom_u2.u2", 0x5f23_d71d, b"54c2afef243759e0f3dbe2907edbc4302f5c8bad"),
        mirror(AudioCpu, 0x10_0000, 0x8_0000),
        socket(AudioCpu, 0x20_0000, 0x8_0000, LoadOp::Byte16Low, "l1_mortal_kombat_ii_sound_rom_u3.u3", 0xd6d9_2bf9, b"397351c6b707f2595e36360471015f9fa494e894"),
        mirror(AudioCpu, 0x30_0000, 0x8_0000),
        socket(AudioCpu, 0x40_0000, 0x8_0000, LoadOp::Byte16Low, "l1_mortal_kombat_ii_sound_rom_u4.u4", 0xeebc_8e0f, b"705ab63ff7672a4857d546afda6dca4973cce1ad"),
        mirror(AudioCpu, 0x50_0000, 0x8_0000),
        socket(AudioCpu, 0x60_0000, 0x8_0000, LoadOp::Byte16Low, "l1_mortal_kombat_ii_sound_rom_u5.u5", 0x2b0b_7961, b"1cdc64aab74d14afbd8c3531e3d0bd49271a281f"),
        mirror(AudioCpu, 0x70_0000, 0x8_0000),
        socket(AudioCpu, 0x80_0000, 0x8_0000, LoadOp::Byte16Low, "l1_mortal_kombat_ii_sound_rom_u6.u6", 0xf694_b27f, b"d43e38a124665f49ebb4ffc5a55e8f19a1a64686"),
        mirror(AudioCpu, 0x90_0000, 0x8_0000),
        socket(AudioCpu, 0xa0_0000, 0x8_0000, LoadOp::Byte16Low, "l1_mortal_kombat_ii_sound_rom_u7.u7", 0x2038_7e0a, b"505d05173b2a1f1ee3ebc2898ccd3a95c98dd04a"),
        mirror(AudioCpu, 0xb0_0000, 0x8_0000),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(0), "l1_mortal_kombat_ii_game_rom_ug14.ug14", 0x01e7_3af6, b"6598cfd704cc92a7f358a0e1f1c973ab79dcc493"),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(1), "l1_mortal_kombat_ii_game_rom_uj14.uj14", 0xd498_5cbb, b"367865da7efae38d83de3c0868d02a705177ae63"),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(2), "l1_mortal_kombat_ii_game_rom_ug19.ug19", 0xfec1_37be, b"f11ecb8a7993f5c4f4449564b4911f69bd6e9bf8"),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(3), "l1_mortal_kombat_ii_game_rom_uj19.uj19", 0x2d76_3156, b"06536006da49ab5fb6b75b25f801b83fad000ff5"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(0), "l1_mortal_kombat_ii_game_rom_ug16.ug16", 0x8ba6_ae18, b"465fe907de4a1e502180c4e41642998dd3abc8e6"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(1), "l1_mortal_kombat_ii_game_rom_uj16.uj16", 0x39d8_85b4, b"2251826d247c3c6df421124718401fb35a672f83"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(2), "l1_mortal_kombat_ii_game_rom_ug20.ug20", 0x8091_18c1, b"86153e648834c749e34573151cd4fee403a81962"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(3), "l1_mortal_kombat_ii_game_rom_uj20.uj20", 0xb968_24f0, b"d42b122f9a57da330192abc7e5f97abc4065d718"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(0), "l1_mortal_kombat_ii_game_rom_ug17.ug17", 0x937d_8620, b"8b9f80a460b124a747a6d1495b53f01f580e28f1"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(1), "l1_mortal_kombat_ii_game_rom_uj17.uj17", 0x218d_e160, b"87aea173720d2a33d8183903f4fe8ba1d47e3348"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(2), "l1_mortal_kombat_ii_game_rom_ug22.ug22", 0x154d_53b1, b"58ff0aa59101f40a9a3b5fbae1c904d0b0b31612"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(3), "l1_mortal_kombat_ii_game_rom_uj22.uj22", 0x8891_d785, b"fd460df1ef8f4306ea42f7dc41488a80fd2c8f53"),
    ],
    ..RomSetDef::empty("mk2")
};

#[rustfmt::skip]
pub const MK3: RomSetDef = RomSetDef {
    regions: WOLF,
    entries: &[
        socket(MainCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16Low, "mk321u54.bin", 0x9e34_4401, b"5760b355f0a5c27c9746f33abfdedf4302f1af38"),
        socket(MainCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16High, "mk321u63.bin", 0x64d3_4776, b"d8f09e1e946dc13fec5e9f83fdaf61d4076ba9ea"),
        socket(AudioCpu, 0x0_0000, 0x10_0000, LoadOp::Byte16Low, "l1_mortal_kombat_3_u2_music_spch.u2", 0x5273_436f, b"e1735842a0159eafe79d878d44e3828df9bfa5bb"),
        socket(AudioCpu, 0x20_0000, 0x10_0000, LoadOp::Byte16Low, "l1_mortal_kombat_3_u3_music_spch.u3", 0x856f_e411, b"6165ebecfce7500e948d84492ffa19eed7f47091"),
        socket(AudioCpu, 0x40_0000, 0x10_0000, LoadOp::Byte16Low, "l1_mortal_kombat_3_u4_music_spch.u4", 0x428a_406f, b"e70ec83cd054de0da1e178720ed0035b8887f797"),
        socket(AudioCpu, 0x60_0000, 0x10_0000, LoadOp::Byte16Low, "l1_mortal_kombat_3_u5_music_spch.u5", 0x3b98_a09f, b"edf1d02a56dcf3349e6b4bb4097acfe7592305f4"),
        RomEntry {
            name: "u64",
            region: PIC,
            offset: 0,
            length: PIC_LEN,
            op: LoadOp::Raw,
            sha1: [0; 20],
            crc32: 0,
            flags: RomFlags::NO_DUMP,
        },
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(0), "l1_mortal_kombat_3_u133_game_rom.u133", 0x79b9_4667, b"31bba640c351fdccc6685cadb74dd79a3f910ce8"),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(1), "l1_mortal_kombat_3_u132_game_rom.u132", 0x13e9_5228, b"405b05f5a5a55667c2be17d4b399129bdacefd90"),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(2), "l1_mortal_kombat_3_u131_game_rom.u131", 0x4100_1e30, b"2cec91116771951c0380cec5debf4cbb40c14c61"),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(3), "l1_mortal_kombat_3_u130_game_rom.u130", 0x4937_9dd7, b"e6dfab4e23d9cc38ae56c1bbf10ccd160e8fad5e"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(0), "l1_mortal_kombat_3_u129_game_rom.u129", 0xa8b4_1803, b"9697e35e8bb51d6d36b1d7ae47377b446e57682f"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(1), "l1_mortal_kombat_3_u128_game_rom.u128", 0xb410_d72f, b"ac5c1c6f744186540f4ab100d9bd4ce6007e600b"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(2), "l1_mortal_kombat_3_u127_game_rom.u127", 0xbd98_5be7, b"f5183abea2e5eb2c2c8cefa72c9ed321679f5128"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(3), "l1_mortal_kombat_3_u126_game_rom.u126", 0xe7c3_2cf4, b"94ea7b2eed7dae66f5dd676c20d6b360140e3e0e"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(0), "l1_mortal_kombat_3_u125_game_rom.u125", 0x9a52_227e, b"0474a14fa8dbfea0b0889c1d1756b86391683558"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(1), "l1_mortal_kombat_3_u124_game_rom.u124", 0x5c75_0ebc, b"45d68af1a56994376e086d840502453c8d6be700"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(2), "l1_mortal_kombat_3_u123_game_rom.u123", 0xf0ab_88a8, b"cdc9dc12e162255845c6627b1e35182b7e8502d0"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(3), "l1_mortal_kombat_3_u122_game_rom.u122", 0x9b87_cdac, b"a5f8db559293978f23e6f105543d8b2e170a2e0d"),
        socket(Graphics, 0xc0_0000, 0x10_0000, LoadOp::Byte32(0), "l1_mortal_kombat_3_u121_game_rom.u121", 0xb6c6_296a, b"7b92a92d65493bb201daf5ece6f00140f017ac51"),
        socket(Graphics, 0xc0_0000, 0x10_0000, LoadOp::Byte32(1), "l1_mortal_kombat_3_u120_game_rom.u120", 0x8d1c_cc3b, b"35d91c00113718a08a9d56eb04366f8cf4069ba6"),
        socket(Graphics, 0xc0_0000, 0x10_0000, LoadOp::Byte32(2), "l1_mortal_kombat_3_u119_game_rom.u119", 0x6321_5b59, b"709bce15fba1520bcba40f0a5cb614542f1b460f"),
        socket(Graphics, 0xc0_0000, 0x10_0000, LoadOp::Byte32(3), "l1_mortal_kombat_3_u118_game_rom.u118", 0x8b68_1e34, b"524104ba2eb2deb3cfae9760e6b2125ce6b6633e"),
        socket(Graphics, 0x100_0000, 0x8_0000, LoadOp::Byte32(0), "l1_mortal_kombat_3_u117_game_rom.u117", 0x1ab2_0377, b"0c0d14464d8b23a60e0693669af2ddb82655eff8"),
        socket(Graphics, 0x100_0000, 0x8_0000, LoadOp::Byte32(1), "l1_mortal_kombat_3_u116_game_rom.u116", 0xba24_6ad0, b"ec6bdd4b9cd3007bb66bb8de36d148abb30e7f11"),
        socket(Graphics, 0x100_0000, 0x8_0000, LoadOp::Byte32(2), "l1_mortal_kombat_3_u115_game_rom.u115", 0x3ee8_b124, b"1523d51e36d3c336b134a562da36a29ba137c0f6"),
        socket(Graphics, 0x100_0000, 0x8_0000, LoadOp::Byte32(3), "l1_mortal_kombat_3_u114_game_rom.u114", 0xa8d9_9922, b"04ff8d85448701070672f44dbf5bcfd744f1bc8a"),
    ],
    ..RomSetDef::empty("mk3")
};

#[rustfmt::skip]
pub const UMK3: RomSetDef = RomSetDef {
    regions: WOLF,
    entries: &[
        socket(MainCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16Low, "l1.2_mortal_kombat_3_u54_ultimate.u54", 0x712b_4db6, b"7015a55f3d745c6aeb8630903e2d5cd9554b2766"),
        socket(MainCpu, 0x0_0000, 0x8_0000, LoadOp::Byte16High, "l1.2_mortal_kombat_3_u63_ultimate.u63", 0x6d30_1faf, b"18a8e29cc3e8ce5cc0e10f8386d43e7f44fd7b75"),
        socket(AudioCpu, 0x0_0000, 0x10_0000, LoadOp::Byte16Low, "l2.0_mortal_kombat_3_u2_ultimate.u2", 0x3838_cfe5, b"e3d2901f3bae1362742fc6ee0aa31c9f63b4dfa3"),
        socket(AudioCpu, 0x20_0000, 0x10_0000, LoadOp::Byte16Low, "l1_mortal_kombat_3_u3_music_spch.u3", 0x856f_e411, b"6165ebecfce7500e948d84492ffa19eed7f47091"),
        socket(AudioCpu, 0x40_0000, 0x10_0000, LoadOp::Byte16Low, "l1_mortal_kombat_3_u4_music_spch.u4", 0x428a_406f, b"e70ec83cd054de0da1e178720ed0035b8887f797"),
        socket(AudioCpu, 0x60_0000, 0x10_0000, LoadOp::Byte16Low, "l1_mortal_kombat_3_u5_music_spch.u5", 0x3b98_a09f, b"edf1d02a56dcf3349e6b4bb4097acfe7592305f4"),
        socket(PIC, 0x0_0000, 0x0_1009, LoadOp::Raw, "463_mk3_ultimate.u64", 0x4f42_5218, b"7f26045ed2c9ca94fadcb673ce10f28208aa720e"),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(0), "l1_mortal_kombat_3_u133_game_rom.u133", 0x79b9_4667, b"31bba640c351fdccc6685cadb74dd79a3f910ce8"),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(1), "l1_mortal_kombat_3_u132_game_rom.u132", 0x13e9_5228, b"405b05f5a5a55667c2be17d4b399129bdacefd90"),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(2), "l1_mortal_kombat_3_u131_game_rom.u131", 0x4100_1e30, b"2cec91116771951c0380cec5debf4cbb40c14c61"),
        socket(Graphics, 0x0_0000, 0x10_0000, LoadOp::Byte32(3), "l1_mortal_kombat_3_u130_game_rom.u130", 0x4937_9dd7, b"e6dfab4e23d9cc38ae56c1bbf10ccd160e8fad5e"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(0), "l1_mortal_kombat_3_u129_game_rom.u129", 0xa8b4_1803, b"9697e35e8bb51d6d36b1d7ae47377b446e57682f"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(1), "l1_mortal_kombat_3_u128_game_rom.u128", 0xb410_d72f, b"ac5c1c6f744186540f4ab100d9bd4ce6007e600b"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(2), "l1_mortal_kombat_3_u127_game_rom.u127", 0xbd98_5be7, b"f5183abea2e5eb2c2c8cefa72c9ed321679f5128"),
        socket(Graphics, 0x40_0000, 0x10_0000, LoadOp::Byte32(3), "l1_mortal_kombat_3_u126_game_rom.u126", 0xe7c3_2cf4, b"94ea7b2eed7dae66f5dd676c20d6b360140e3e0e"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(0), "l1_mortal_kombat_3_u125_game_rom.u125", 0x9a52_227e, b"0474a14fa8dbfea0b0889c1d1756b86391683558"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(1), "l1_mortal_kombat_3_u124_game_rom.u124", 0x5c75_0ebc, b"45d68af1a56994376e086d840502453c8d6be700"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(2), "l1_mortal_kombat_3_u123_game_rom.u123", 0xf0ab_88a8, b"cdc9dc12e162255845c6627b1e35182b7e8502d0"),
        socket(Graphics, 0x80_0000, 0x10_0000, LoadOp::Byte32(3), "l1_mortal_kombat_3_u122_game_rom.u122", 0x9b87_cdac, b"a5f8db559293978f23e6f105543d8b2e170a2e0d"),
        socket(Graphics, 0xc0_0000, 0x10_0000, LoadOp::Byte32(0), "umk-u121.bin", 0xcc4b_95db, b"3d53180eec649e9616c4b87db55573f12d9bfee3"),
        socket(Graphics, 0xc0_0000, 0x10_0000, LoadOp::Byte32(1), "umk-u120.bin", 0x1c81_44cd, b"77cdc1eaf630ccb7233f5532f8b08191d00f0816"),
        socket(Graphics, 0xc0_0000, 0x10_0000, LoadOp::Byte32(2), "umk-u119.bin", 0x5f10_c543, b"24dc83b7aa531ebd399258ffa7b2e028f1c4a28e"),
        socket(Graphics, 0xc0_0000, 0x10_0000, LoadOp::Byte32(3), "umk-u118.bin", 0xde0c_4488, b"227cab34798c440b2a45223567113df5f17d913f"),
        socket(Graphics, 0x140_0000, 0x10_0000, LoadOp::Byte32(0), "umk-u113.bin", 0x99d7_4a1e, b"ed3068afa98287ea290d1f537f5009d3b6d683da"),
        socket(Graphics, 0x140_0000, 0x10_0000, LoadOp::Byte32(1), "umk-u112.bin", 0xb5a4_6488, b"dbf22e55d200eb9ff550f48b223cf0c6114a9357"),
        socket(Graphics, 0x140_0000, 0x10_0000, LoadOp::Byte32(2), "umk-u111.bin", 0xa875_23c8, b"e70b7599fef82001f762fc2c48f7b85474431ccc"),
        socket(Graphics, 0x140_0000, 0x10_0000, LoadOp::Byte32(3), "umk-u110.bin", 0x0038_f205, b"059c1c71a2d92ee6db36c09831d213a48a7e81d0"),
    ],
    ..RomSetDef::empty("umk3")
};

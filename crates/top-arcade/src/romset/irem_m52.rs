// SPDX-License-Identifier: MPL-2.0
//! Irem M52 sets. Socket facts only, single-source, MAME
//! f34f02505e32c1993c6a782b6814232cbfc74e36, src/mame/irem/m52.cpp:989-1120.
//! See docs/research/irem-m52/README.md.
//!
//! The bottom board of the parent and of the Williams set also has a 512-byte
//! PROM at 7H, SHA-1 f9575bc59bf21dfecd10133264835e02890562f8. Its function is
//! not known and no model reads it, so a set does not have to contain it.

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, sha1};
use RegionId::{AudioCpu, MainCpu};

pub const TEXT: RegionId = RegionId::Other(0);
pub const SPRITES: RegionId = RegionId::Other(1);
pub const BACKGROUNDS: RegionId = RegionId::Other(2);
/// Text colours, background colours, sprite colours and sprite lookup table.
pub const PROMS: RegionId = RegionId::Other(3);

const fn region(id: RegionId, length: usize, erased: u8) -> RomRegion {
    RomRegion { id, length, erased }
}

const MOON_PATROL: &[RomRegion] = &[
    region(MainCpu, 0x4000, 0xff),
    region(AudioCpu, 0x8000, 0xff),
    region(TEXT, 0x2000, 0),
    region(SPRITES, 0x2000, 0),
    region(BACKGROUNDS, 0x3000, 0),
    region(PROMS, 0x340, 0),
];

const fn socket(
    region: RegionId,
    offset: usize,
    length: usize,
    name: &'static str,
    crc32: u32,
    hash: &[u8; 40],
) -> RomEntry {
    RomEntry {
        region,
        offset,
        length,
        op: LoadOp::Raw,
        name,
        crc32,
        sha1: sha1(hash),
        flags: RomFlags::NONE,
    }
}

#[rustfmt::skip]
pub const MPATROL: RomSetDef = RomSetDef {
    regions: MOON_PATROL,
    entries: &[
        socket(MainCpu, 0x0000, 0x1000, "mpa-1.3m", 0x5873_a860, b"8c03726d6e049c3edbc277440184e31679f78258"),
        socket(MainCpu, 0x1000, 0x1000, "mpa-2.3l", 0xf4b8_5974, b"dfb2efb57378a20af6f20569f4360cde95596f93"),
        socket(MainCpu, 0x2000, 0x1000, "mpa-3.3k", 0x2e1a_598c, b"112c3c9678db8a8540a8df3708020c87fd10c91b"),
        socket(MainCpu, 0x3000, 0x1000, "mpa-4.3j", 0xdd05_b587, b"727961b0dafa4a96b580d51013336db2a18aff1e"),
        socket(AudioCpu, 0x7000, 0x1000, "mp-s1.1a", 0x561d_3108, b"4998c68a9e9a8002251fa8f07aa1082444a9dc80"),
        socket(TEXT, 0x0000, 0x1000, "mpe-4.3f", 0xcca6_d023, b"fecb3059fb09897a096add9452b50aec55c07545"),
        socket(TEXT, 0x1000, 0x1000, "mpe-5.3e", 0xe3ee_7f75, b"b03d0d56150d3e9da4a4c871338097b4f450b649"),
        socket(SPRITES, 0x0000, 0x1000, "mpb-2.3m", 0x707a_ce5e, b"93c682e13e74bce29ced3a87bffb29569c114c3b"),
        socket(SPRITES, 0x1000, 0x1000, "mpb-1.3n", 0x9b72_133a, b"1393ef92ae1ad58a4b62ca1660c0793d30a8b5e2"),
        socket(BACKGROUNDS, 0x0000, 0x1000, "mpe-1.3l", 0xc46a_7f72, b"8bb7c9acaf6833fb6c0575b015991b873a305a84"),
        socket(BACKGROUNDS, 0x1000, 0x1000, "mpe-2.3k", 0xc7aa_1fb0, b"14c6c76e1d0db2c0745e5d6d33ea6945fac8e9ee"),
        socket(BACKGROUNDS, 0x2000, 0x1000, "mpe-3.3h", 0xa091_9392, b"8a090cb8d483a3d67c7360058e3fdd70e151cd62"),
        socket(PROMS, 0x0000, 0x0200, "mpc-4.2a", 0x07f9_9284, b"dfc52958f2520e1ce4446dd4c84c91413bbacf76"),
        socket(PROMS, 0x0200, 0x0020, "mpc-3.1m", 0x6a57_eff2, b"2d1c12dab5915da2ccd466e39436c88be434d634"),
        socket(PROMS, 0x0220, 0x0020, "mpc-1.1f", 0x2697_9b13, b"8c41a8cce4f3384c392a9f7a223a50d7be0e14a5"),
        socket(PROMS, 0x0240, 0x0100, "mpc-2.2h", 0x7ae4_cd97, b"bc0662fac82ffe65f02092d912b2c2b0c7a8ac2b"),
    ],
    ..RomSetDef::empty("mpatrol")
};

#[rustfmt::skip]
pub const MPATROLW: RomSetDef = RomSetDef {
    parent: Some("mpatrol"),
    entries: &[
        socket(MainCpu, 0x0000, 0x1000, "mpa-1w.3m", 0xbaa1_a1d4, b"7968a7f221e7f4c9c81ddc8de17f6568e17b9ea8"),
        socket(MainCpu, 0x1000, 0x1000, "mpa-2w.3l", 0x5245_9e51, b"ae685b7848baa1b87a3f2bce97356286171e16d4"),
        socket(MainCpu, 0x2000, 0x1000, "mpa-3w.3k", 0x9b24_9fe5, b"c01e0d572c4c163f3cf4b2aa9f4246427811b78d"),
        socket(MainCpu, 0x3000, 0x1000, "mpa-4w.3j", 0xfee7_6972, b"c3166b027f89f61964ead804d3c2da387454c4c2"),
        socket(TEXT, 0x0000, 0x1000, "mpe-4w.3f", 0xcaab_a2d9, b"7016a26c2d01e3209749598e993cd8ce91f12c88"),
        socket(TEXT, 0x1000, 0x1000, "mpe-5w.3e", 0xf56e_01fe, b"93f582d63b9cd5c6dca207aa57b213c939cdda1d"),
        socket(PROMS, 0x0000, 0x0200, "mpc-4a.2a", 0xcb0a_5ff3, b"d3f88b4e0c4858abac8b52105656ecece0cf4df9"),
    ],
    ..RomSetDef::empty("mpatrolw")
};

#[rustfmt::skip]
pub const MRANGER: RomSetDef = RomSetDef {
    parent: Some("mpatrol"),
    entries: &[
        socket(MainCpu, 0x1000, 0x1000, "mra-2.3l", 0x217d_d431, b"7b81f854209afc1fd3df11b7375f36de6bc4a7c3"),
        socket(MainCpu, 0x2000, 0x1000, "mra-3.3k", 0x9f0a_f7b2, b"3daaec15b0d3bc30723ebb14b50f66f288f0d096"),
        socket(MainCpu, 0x3000, 0x1000, "mra-4.3j", 0x7fe8_e2cd, b"4ffad9c7a9360999b213b790c6c76cc79c8e49d5"),
    ],
    ..RomSetDef::empty("mranger")
};

/// Original programs of this project, see the driver.
#[rustfmt::skip]
pub const DIAGNOSTIC: RomSetDef = RomSetDef {
    regions: MOON_PATROL,
    entries: &[
        socket(MainCpu, 0x0000, 0x0011, "main", 0xf2d9_2b8d, b"f7cdb3845ac3cf397fc6554dec5c1fc2d0aeb393"),
        socket(AudioCpu, 0x7000, 0x006b, "sound", 0x9f12_ae89, b"a031596d6975e1c97eacc7f280f0091b35633b11"),
        socket(AudioCpu, 0x7ffe, 0x0002, "vector", 0x5565_f342, b"f87458c9f5febf984973a4c6859c70637531eebd"),
        socket(PROMS, 0x0220, 0x0001, "colour", 0xfa00_5713, b"fe5dbbcea5ce7e2988b8c69bcfdfde8904aabc1f"),
    ],
    ..RomSetDef::empty("m52_diag")
};

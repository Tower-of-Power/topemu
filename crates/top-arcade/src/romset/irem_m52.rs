// SPDX-License-Identifier: MPL-2.0
//! Sets of the Irem M52 and M58. Socket facts only, single-source, MAME
//! f34f02505e32c1993c6a782b6814232cbfc74e36, src/mame/irem/m52.cpp:989-1120
//! and m58.cpp:571-773.
//! See docs/research/irem-m52/README.md.
//!
//! The bottom board of the parent and of the Williams set also has a 512-byte
//! PROM at 7H, SHA-1 f9575bc59bf21dfecd10133264835e02890562f8. Its function is
//! not known and no model reads it, so a set does not have to contain it.
//!
//! The sprite colour PROM of the two sets with the Taito license has its
//! address inputs the other way round, see `top-machine-arcade`.

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, sha1};
use RegionId::{AudioCpu, MainCpu};

pub const TEXT: RegionId = RegionId::Other(0);
pub const SPRITES: RegionId = RegionId::Other(1);
pub const BACKGROUNDS: RegionId = RegionId::Other(2);
/// M52: text colours, background colours, sprite colours and sprite lookup
/// table. M58: field colours, sprite colours, sprite lookup table and panel
/// colours.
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

const TEN_YARD_FIGHT: &[RomRegion] = &[
    region(MainCpu, 0x6000, 0xff),
    region(AudioCpu, 0x8000, 0xff),
    region(TEXT, 0x6000, 0),
    region(SPRITES, 0xc000, 0),
    region(PROMS, 0x520, 0),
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

#[rustfmt::skip]
pub const YARD: RomSetDef = RomSetDef {
    regions: TEN_YARD_FIGHT,
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "yf-a-3p-b", 0x2e20_5ec2, b"fcfa08f45423b35f2c99d4e6b5474ab1b3a84fec"),
        socket(MainCpu, 0x2000, 0x2000, "yf-a-3n-b", 0x82fc_d980, b"7846705b29961cb95ee1571ee7e16baceea522d4"),
        socket(MainCpu, 0x4000, 0x2000, "yf-a-3m-b", 0xa8d5_c311, b"28edb5cfd943a2262d7e37ef9a7245f7017cbc51"),
        socket(AudioCpu, 0x0000, 0x2000, "yf-s.3b", 0x0392_a60c, b"68030504eafc58db250099edd3c3323bdb9eff6b"),
        socket(AudioCpu, 0x2000, 0x2000, "yf-s.1b", 0x6588_f41a, b"209305efc68171886427216b9a0b37333f40daa8"),
        socket(AudioCpu, 0x4000, 0x2000, "yf-s.3a", 0xbd05_4e44, b"f10c32c70d60680229fc0891d0e1308015fa69d6"),
        socket(AudioCpu, 0x6000, 0x2000, "yf-s.1a", 0x2490_d4c3, b"e4da7b01e8ad075b7e3c8beb6668faff72db9aa2"),
        socket(TEXT, 0x0000, 0x2000, "yf-a.3e", 0x77e9_e9cc, b"90b0226fc125713dbee2804aeceeb5aa2c8e275e"),
        socket(TEXT, 0x2000, 0x2000, "yf-a.3d", 0x854d_5ff4, b"9ba09bfabf159facb57faecfe73a6258fa48d152"),
        socket(TEXT, 0x4000, 0x2000, "yf-a.3c", 0x0cd8_ffad, b"bd1262de3823c34f7394b718477fb5bc58a6e293"),
        socket(SPRITES, 0x0000, 0x2000, "yf-b.5b", 0x1299_ae30, b"07d47f827d8bc78a41011ec02ab64036fb8a7a18"),
        socket(SPRITES, 0x2000, 0x2000, "yf-b.5c", 0x8708_b888, b"8c4f305a339f23ec8ed40dfd72fac0f62ee65378"),
        socket(SPRITES, 0x4000, 0x2000, "yf-b.5f", 0xd9bb_8ab8, b"1325308b4c85355298fec4aa3e5fec1b4b13ad86"),
        socket(SPRITES, 0x6000, 0x2000, "yf-b.5e", 0x4707_7e8d, b"5f78b15fb360e9926ef11841d5d86f2bd9af04d1"),
        socket(SPRITES, 0x8000, 0x2000, "yf-b.5j", 0x713e_f31f, b"b48df9ed4f26fded3c7eaac3a52b580b2dd60477"),
        socket(SPRITES, 0xa000, 0x2000, "yf-b.5k", 0xf496_51cc, b"5b87d7360bcd5883ec265b2a01a3e02e10a85345"),
        socket(PROMS, 0x0000, 0x0100, "yard.1c", 0x08fa_5103, b"98af48dafbbaa42f58232bf74ccbf5da41723e71"),
        socket(PROMS, 0x0100, 0x0100, "yard.1d", 0x7c04_994c, b"790bf1616335b9df4943cffcafa48d8e8aee009e"),
        socket(PROMS, 0x0200, 0x0020, "yard.1f", 0xb855_4da5, b"963ca815b5f791b8a7b0937a5d392d5203049eb3"),
        socket(PROMS, 0x0220, 0x0100, "yard.2h", 0xe1cd_fb06, b"a8cc3456cfc272e3faac80370b2298d8e1f8c2fe"),
        socket(PROMS, 0x0320, 0x0100, "yard.2n", 0xcd85_b646, b"5268db705006058eec308afe474f4df3c15465bb"),
        socket(PROMS, 0x0420, 0x0100, "yard.2m", 0x4538_4397, b"e4c662ee81aef63efd8b4a45f85c4a78dc2d419e"),
    ],
    ..RomSetDef::empty("10yard")
};

#[rustfmt::skip]
pub const YARDJ: RomSetDef = RomSetDef {
    parent: Some("10yard"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "yf-a.3p", 0x4586_114f, b"a31c68770e7a7eed805c5ba46af302c2895e3cee"),
        socket(MainCpu, 0x2000, 0x2000, "yf-a.3n", 0x947f_a760, b"bd6c2ee6e6800b063b81dbdd9fc929120019439d"),
        socket(MainCpu, 0x4000, 0x2000, "yf-a.3m", 0xd497_5633, b"84a506ae680a9dd26ef6f33880400e965ccf8260"),
    ],
    ..RomSetDef::empty("10yardj")
};

#[rustfmt::skip]
pub const VSYARD: RomSetDef = RomSetDef {
    parent: Some("10yard"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "a.3p", 0x1eda_c08f, b"c6a3290e9dba663dccf0613853abfab8e912477d"),
        socket(MainCpu, 0x2000, 0x2000, "vyf-a.3m", 0x3b93_30f8, b"b35fe72cf724cfb887906060bbcf40b0c896ccf0"),
        socket(MainCpu, 0x4000, 0x2000, "a.3m", 0xcf78_3dad, b"0b1b875ac65ba90c92ca06d0aa01c477b7427322"),
        socket(TEXT, 0x0000, 0x2000, "vyf-a.3a", 0x354d_7330, b"0dac87e502d5e9089c4e5ca87c7626940a17e9b2"),
        socket(TEXT, 0x2000, 0x2000, "vyf-a.3c", 0xf48e_edca, b"6aef3208de8b1dd4078de20c0b5ce96219c79d40"),
        socket(TEXT, 0x4000, 0x2000, "vyf-a.3d", 0x7d1b_4d93, b"9389de1230b93f529c492af6fb911c00280cae8a"),
    ],
    ..RomSetDef::empty("vs10yard")
};

#[rustfmt::skip]
pub const VSYARDJ: RomSetDef = RomSetDef {
    parent: Some("10yard"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "vyf-a.3n", 0x418e_01fc, b"56a6515735cd88ec803e24574a28aef823a5d36b"),
        socket(MainCpu, 0x2000, 0x2000, "vyf-a.3m", 0x3b93_30f8, b"b35fe72cf724cfb887906060bbcf40b0c896ccf0"),
        socket(MainCpu, 0x4000, 0x2000, "vyf-a.3k", 0xa0ec_15bb, b"a5ce9341e9d05e33c025ac62a27faf738c88326e"),
        socket(TEXT, 0x0000, 0x2000, "vyf-a.3a", 0x354d_7330, b"0dac87e502d5e9089c4e5ca87c7626940a17e9b2"),
        socket(TEXT, 0x2000, 0x2000, "vyf-a.3c", 0xf48e_edca, b"6aef3208de8b1dd4078de20c0b5ce96219c79d40"),
        socket(TEXT, 0x4000, 0x2000, "vyf-a.3d", 0x7d1b_4d93, b"9389de1230b93f529c492af6fb911c00280cae8a"),
    ],
    ..RomSetDef::empty("vs10yardj")
};

#[rustfmt::skip]
pub const VSYARDU: RomSetDef = RomSetDef {
    parent: Some("10yard"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "yf-a-3p-vu.3p", 0xf524_3513, b"de3d2bbc07dd5532248e8335493e8d35d1de8003"),
        socket(MainCpu, 0x2000, 0x2000, "yf-a-3n-h-vs.3n", 0xa14d_7a14, b"1b900ed276dd2d918f82613399416cf399362405"),
        socket(MainCpu, 0x4000, 0x2000, "yf-a-3m-h-vs.3m", 0xdc4b_b0ce, b"9d9c960744720ffeddc7c9f1db4981fb6a0006d7"),
        socket(TEXT, 0x0000, 0x2000, "yf-a-3e-h-vs.3e", 0x354d_7330, b"0dac87e502d5e9089c4e5ca87c7626940a17e9b2"),
        socket(TEXT, 0x2000, 0x2000, "yf-a-3c-h-vs.3c", 0xf48e_edca, b"6aef3208de8b1dd4078de20c0b5ce96219c79d40"),
        socket(TEXT, 0x4000, 0x2000, "yf-a-3d-h-vs.3d", 0x7d1b_4d93, b"9389de1230b93f529c492af6fb911c00280cae8a"),
        socket(PROMS, 0x0200, 0x0020, "yf-b-2b.2b", 0xfcd2_83ea, b"6ebc3e966bb920685250f38edab5fe1f8a27c316"),
    ],
    ..RomSetDef::empty("vs10yardu")
};

#[rustfmt::skip]
pub const YARD85: RomSetDef = RomSetDef {
    parent: Some("10yard"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "yf-a-3p-h.3p", 0xc83d_a5e3, b"7f2dd11483158e389f5c39ee8de64be406501451"),
        socket(MainCpu, 0x2000, 0x2000, "yf-a-3n-h.3n", 0x8dc5_f32f, b"f550ed326711d1103711b99777f302f0d48e8eaf"),
        socket(MainCpu, 0x4000, 0x2000, "yf-a-3m-h.3m", 0x7d5d_0c20, b"38ada7a53881f7f812b02514d13fbf0fa013c0f1"),
        socket(TEXT, 0x0000, 0x2000, "yf-a-3e-h.3e", 0x5fba_9074, b"aa9881315850e86b49712a4afb551778ee57ae75"),
        socket(TEXT, 0x2000, 0x2000, "yf-a-3c-h.3c", 0xf48e_edca, b"6aef3208de8b1dd4078de20c0b5ce96219c79d40"),
        socket(TEXT, 0x4000, 0x2000, "yf-a-3d-h.3d", 0x7d1b_4d93, b"9389de1230b93f529c492af6fb911c00280cae8a"),
        socket(PROMS, 0x0200, 0x0020, "yf-b-2b.2b", 0xfcd2_83ea, b"6ebc3e966bb920685250f38edab5fe1f8a27c316"),
    ],
    ..RomSetDef::empty("10yard85")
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

/// The programs of [`DIAGNOSTIC`] on an M58, with another colour.
#[rustfmt::skip]
pub const M58_DIAGNOSTIC: RomSetDef = RomSetDef {
    regions: TEN_YARD_FIGHT,
    entries: &[
        socket(MainCpu, 0x0000, 0x0011, "main", 0xf2d9_2b8d, b"f7cdb3845ac3cf397fc6554dec5c1fc2d0aeb393"),
        socket(AudioCpu, 0x7000, 0x006b, "sound", 0x9f12_ae89, b"a031596d6975e1c97eacc7f280f0091b35633b11"),
        socket(AudioCpu, 0x7ffe, 0x0002, "vector", 0x5565_f342, b"f87458c9f5febf984973a4c6859c70637531eebd"),
        socket(PROMS, 0x0000, 0x0001, "colour", 0x4c66_7a2e, b"5d1be7e9dda1ee8896be5b7e34a85ee16452a7b4"),
    ],
    ..RomSetDef::empty("m58_diag")
};

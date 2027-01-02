// SPDX-License-Identifier: MPL-2.0
//! Sets of the Irem M52, M57, M58 and Traverse USA boards. Socket facts only,
//! single-source, MAME f34f02505e32c1993c6a782b6814232cbfc74e36,
//! src/mame/irem/m52.cpp:989-1165, m57.cpp:561-620, m58.cpp:571-773 and
//! travrusa.cpp:755-978.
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
/// M52 and Alpha One: text colours, background colours, sprite colours and sprite lookup
/// table. M58: field colours, sprite colours, sprite lookup table and panel
/// colours. Others: road or sea colours, sprite colours and sprite lookup table.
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

/// Traverse USA and Shot Rider.
const TRAVERSE_USA: &[RomRegion] = &[
    region(MainCpu, 0x8000, 0xff),
    region(AudioCpu, 0x8000, 0xff),
    region(TEXT, 0x6000, 0),
    region(SPRITES, 0x6000, 0),
    region(PROMS, 0x320, 0),
];

const TROPICAL_ANGEL: &[RomRegion] = &[
    region(MainCpu, 0x8000, 0xff),
    region(AudioCpu, 0x8000, 0xff),
    region(TEXT, 0x6000, 0),
    region(SPRITES, 0xc000, 0),
    region(PROMS, 0x320, 0),
];

const ALPHA_ONE: &[RomRegion] = &[
    region(MainCpu, 0x7000, 0xff),
    region(AudioCpu, 0x8000, 0xff),
    region(TEXT, 0x2000, 0),
    region(SPRITES, 0x3000, 0),
    region(BACKGROUNDS, 0x4000, 0),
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

#[rustfmt::skip]
pub const TRAVRUSA: RomSetDef = RomSetDef {
    regions: TRAVERSE_USA,
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "zr1-0.m3", 0xbe06_6c0a, b"fed0ef114b08519b99d77485b73768a838d2f06e"),
        socket(MainCpu, 0x2000, 0x2000, "zr1-5.l3", 0x145d_6b34, b"c9e2bd1d3e62c496e4c5057c4012b069dfcf592d"),
        socket(MainCpu, 0x4000, 0x2000, "zr1-6a.k3", 0xe1b5_1383, b"34f4476c1bcc28c53c8ffa7b614f443a329aae13"),
        socket(MainCpu, 0x6000, 0x2000, "zr1-7.j3", 0x85cd_1a51, b"7eb046514845cb9d2507ee24d1b2f7cc5402ac02"),
        socket(AudioCpu, 0x7000, 0x1000, "mr10.1a", 0xa02a_d8a0, b"aff80b506dbecabed2a36eb743693940f6a22d16"),
        socket(TEXT, 0x0000, 0x2000, "zippyrac.001", 0xaa89_94dd, b"9b326ce52a03d723e5c3c1b5fd4aa8fa7f70f904"),
        socket(TEXT, 0x2000, 0x2000, "mr8.3c", 0x3a04_6dd1, b"65c1dd1c0b5fb72ac5c04e11a577308245e4b312"),
        socket(TEXT, 0x4000, 0x2000, "mr9.3a", 0x1cc3_d3f4, b"e7ee365d43d783cb6b7df37c6edeadbed35318d9"),
        socket(SPRITES, 0x0000, 0x2000, "zr1-8.n3", 0x3e2c_7a6b, b"abc9eeb656ab6ed5f14e10fc988f75f21ccf037a"),
        socket(SPRITES, 0x2000, 0x2000, "zr1-9.l3", 0x13be_6a14, b"47861910fe4c46cd72634cf7d834be2da2a0a4f9"),
        socket(SPRITES, 0x4000, 0x2000, "zr1-10.k3", 0x6fcc_9fdb, b"88f878b9ebf07c5a16f8cb742016cac971ed3f10"),
        socket(PROMS, 0x0000, 0x0200, "mmi6349.ij", 0xc972_4350, b"1fac20cdc0a53d94e8f67b49d7dd71d1b9f1f7ef"),
        socket(PROMS, 0x0200, 0x0020, "tbp18s.2", 0xa113_0007, b"9deb0eed75dd06e86f83c819a3393158be7c9dce"),
        socket(PROMS, 0x0220, 0x0100, "tbp24s10.3", 0x7606_2638, b"7378a26cf455d9d3df90929dc665870514c34b54"),
    ],
    ..RomSetDef::empty("travrusa")
};

#[rustfmt::skip]
pub const TRAVRUSAB: RomSetDef = RomSetDef {
    parent: Some("travrusa"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "at4.m3", 0x704c_e6e4, b"77385d853e3d5085c6ab155417e2b42212aff6fc"),
        socket(MainCpu, 0x2000, 0x2000, "at5.l3", 0x686c_b0e6, b"64c7e682a181bae159cca60ffa617c532b1e16d3"),
        socket(MainCpu, 0x4000, 0x2000, "at6.k3", 0xbaf8_7d80, b"761d687ef3f3dde80a47f547d3c822704a2ac821"),
        socket(MainCpu, 0x6000, 0x2000, "at7.h3", 0x4809_1ebe, b"6146af6f08053a5955d9b388d25bfbab7ad6b0e5"),
        socket(AudioCpu, 0x7000, 0x1000, "11.a1", 0xd2c0_bc33, b"3a52ae514daf985d297416301dac0ac6cbe671d7"),
        socket(SPRITES, 0x0000, 0x2000, "8.n3", 0x00c0_f46b, b"5fccc188af653785f3fc0f9d36dbbbab472f6fdc"),
        socket(SPRITES, 0x2000, 0x2000, "9.m3", 0x73ad_e73b, b"4da012d71e7c1f46407343cc8d4fbe0397b7db71"),
        socket(SPRITES, 0x4000, 0x2000, "10.k3", 0xfcfe_aa69, b"a958caf70d2dc4a80298a395cb48db210e6ca16b"),
    ],
    ..RomSetDef::empty("travrusab")
};

#[rustfmt::skip]
pub const TRAVRUSAB2: RomSetDef = RomSetDef {
    parent: Some("travrusa"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "0.2m3", 0xc96e_81ac, b"5b01269ce05604239b14ba7eaab8250c8ff17591"),
        socket(MainCpu, 0x6000, 0x2000, "7.2j3", 0xab8a_3a33, b"e332b6e727083cf508ccec721ce42ccc3aa54e91"),
    ],
    ..RomSetDef::empty("travrusab2")
};

#[rustfmt::skip]
pub const MOTORACE: RomSetDef = RomSetDef {
    parent: Some("travrusa"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "mr.cpu", 0x8903_0b0c, b"dec4209385bbccff4a3c0d93d6507110ef841331"),
        socket(MainCpu, 0x2000, 0x2000, "mr1.3l", 0x0904_ed58, b"2776e031cb58f99103bc35299bffd7612d954608"),
        socket(MainCpu, 0x4000, 0x2000, "mr2.3k", 0x8a23_74ec, b"7159731f5ef2485e3c822e3e8e51e9583dd1c6bc"),
        socket(MainCpu, 0x6000, 0x2000, "mr3.3j", 0x2f04_c341, b"ae990d9d4abdd7d6ef9d21aa62125fe2e0067623"),
        socket(TEXT, 0x0000, 0x2000, "mr7.3e", 0x492a_60be, b"9a3d6407b834eb7c3e3c8bb292ff124550a2787c"),
        socket(SPRITES, 0x0000, 0x2000, "mr4.3n", 0x5cf1_a0d6, b"ef0883e71ee1e9c38cf3f444d9d8e79a08076b78"),
        socket(SPRITES, 0x2000, 0x2000, "mr5.3m", 0xf75f_2aad, b"e4a8a3da56cbc04f0c9041afac182d1bfceb1d0d"),
        socket(SPRITES, 0x4000, 0x2000, "mr6.3k", 0x5188_89a0, b"70b417104ce86132cb5542813c1e0509b2260756"),
    ],
    ..RomSetDef::empty("motorace")
};

#[rustfmt::skip]
pub const MOTOTOUR: RomSetDef = RomSetDef {
    parent: Some("travrusa"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "mt1-4.m3", 0xfe64_3567, b"2e47b6de43ff7fc1f070d34376fde697fc719b80"),
        socket(MainCpu, 0x2000, 0x2000, "mt1-5.l3", 0x38d9_d0f5, b"8b4531a28ff69df04a5eef687383dab57e0aa685"),
        socket(MainCpu, 0x4000, 0x2000, "mt1-6.k3", 0xefd3_25f2, b"0862c0ec87f601b6c1cba2bd25e3186b6ad0c68e"),
        socket(MainCpu, 0x6000, 0x2000, "mt1-7.j3", 0xab8a_3a33, b"e332b6e727083cf508ccec721ce42ccc3aa54e91"),
        socket(SPRITES, 0x0000, 0x2000, "mt1-8.n3", 0x600a_57f5, b"86c2b2efb9392b7eca44510587d2459388c40435"),
        socket(SPRITES, 0x2000, 0x2000, "mt1-9.m3", 0x6f9f_2a4e, b"8ebdd69895a4dd5de7fe84505359cccaa0aca6f8"),
        socket(SPRITES, 0x4000, 0x2000, "mt1-10.k3", 0xd958_def5, b"198adf7e87804bd018b8cfa8bbc68623255698a2"),
    ],
    ..RomSetDef::empty("mototour")
};

#[rustfmt::skip]
pub const SHTRIDER: RomSetDef = RomSetDef {
    regions: TRAVERSE_USA,
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "sr01a.bin", 0xde76_d537, b"5ad90571c451b0d7b7a569556cfe075ead00fa2b"),
        socket(MainCpu, 0x2000, 0x2000, "sr02a.bin", 0xcd1e_1bfc, b"fb156b5e5a5e7a24575264b391e0f3756ef3e021"),
        socket(MainCpu, 0x4000, 0x2000, "sr03a.bin", 0x3ade_11b9, b"70b9dbd510cf6192194acf6876856d4c19bdf279"),
        socket(MainCpu, 0x6000, 0x2000, "sr04a.bin", 0x02b9_6eaa, b"ba4d61cf57142192684c45dd22720234d3521241"),
        socket(AudioCpu, 0x6000, 0x2000, "sr11a.bin", 0xa839_6b76, b"614151fb1d25930e9fee4ab290a63f8fe97adbe6"),
        socket(TEXT, 0x0000, 0x2000, "sr05a.bin", 0x3444_9f79, b"30aa9da07bf32282d213f63e50c564a336fd0102"),
        socket(TEXT, 0x2000, 0x2000, "sr06a.bin", 0xde43_653d, b"a9fae236ee8e32d576123a4871ba3c46ca78ec3b"),
        socket(TEXT, 0x4000, 0x2000, "sr07a.bin", 0x3445_b81c, b"6768d411f8c3a347b10908e757a701d5b71ca2bc"),
        socket(SPRITES, 0x0000, 0x2000, "sr08a.bin", 0x4072_b096, b"e43482ac916a0fa259f74f99dc6ef72e86c23d9d"),
        socket(SPRITES, 0x2000, 0x2000, "sr09a.bin", 0xfd4c_c7e6, b"3852883d32354e8c90c6cf701581ebc57d830c8b"),
        socket(SPRITES, 0x4000, 0x2000, "sr10b.bin", 0x0a11_7925, b"e061254428874b6153c2e9e514122373395f4da1"),
        socket(PROMS, 0x0000, 0x0100, "1.bpr", 0xe9e2_58e5, b"b98df686e8e2afa9ed05a56e1d3acb0d7cee3888"),
        socket(PROMS, 0x0100, 0x0100, "2.bpr", 0x6cf4_591c, b"3a5795758811f4fe3518216491ac13c0d17e842f"),
        socket(PROMS, 0x0200, 0x0020, "4.bpr", 0xee97_c581, b"a5d0ba5e03f3bcbdd72f89f0495a98cef2821e59"),
        socket(PROMS, 0x0220, 0x0100, "3.bpr", 0x5db4_7092, b"8e234ee88143755a4fd5ec86a03b55be5f9c5db8"),
    ],
    ..RomSetDef::empty("shtrider")
};

#[rustfmt::skip]
pub const SHTRIDERA: RomSetDef = RomSetDef {
    parent: Some("shtrider"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "1.bin", 0xeb51_315c, b"0101c008b6731cd8ec796fee645113e2be79bd08"),
        socket(MainCpu, 0x2000, 0x2000, "2.bin", 0x9767_5d19, b"774ce4d370fcbbd8a4109df023bf21db92d2e839"),
        socket(MainCpu, 0x4000, 0x2000, "3.bin", 0x78d0_51cd, b"e1dc2dcfc4af35bdd5245d23977e8640d81a43f1"),
    ],
    ..RomSetDef::empty("shtridera")
};

/// One colour PROM has the place of two, so this set does not build on its
/// parent. The archive of the parent holds the members.
#[rustfmt::skip]
pub const SHTRIDERB: RomSetDef = RomSetDef {
    archive_parent: Some("shtrider"),
    regions: TRAVERSE_USA,
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "sr1.20.m3", 0x8bca_38d7, b"97482ea1b6e5415df7149184dd5662d96a3e155a"),
        socket(MainCpu, 0x2000, 0x2000, "sr2.21.l3", 0x56d4_a66a, b"e51a409ecc9f4d808678467ca7ce9bc0a35a7863"),
        socket(MainCpu, 0x4000, 0x2000, "sr3.22.k3", 0x44ca_b4cc, b"9e87d88353c858c25fb4ff9528c3f369505ffd88"),
        socket(MainCpu, 0x6000, 0x2000, "sr4.23.h3", 0x02b9_6eaa, b"ba4d61cf57142192684c45dd22720234d3521241"),
        socket(AudioCpu, 0x6000, 0x2000, "sr11.7.a1", 0xa839_6b76, b"614151fb1d25930e9fee4ab290a63f8fe97adbe6"),
        socket(TEXT, 0x0000, 0x2000, "sr5.f3", 0x3444_9f79, b"30aa9da07bf32282d213f63e50c564a336fd0102"),
        socket(TEXT, 0x2000, 0x2000, "sr6.c3", 0xde43_653d, b"a9fae236ee8e32d576123a4871ba3c46ca78ec3b"),
        socket(TEXT, 0x4000, 0x2000, "sr7.a3", 0x3445_b81c, b"6768d411f8c3a347b10908e757a701d5b71ca2bc"),
        socket(SPRITES, 0x0000, 0x2000, "sr8.17.n3", 0x4072_b096, b"e43482ac916a0fa259f74f99dc6ef72e86c23d9d"),
        socket(SPRITES, 0x2000, 0x2000, "sr9.18.m3", 0xfd4c_c7e6, b"3852883d32354e8c90c6cf701581ebc57d830c8b"),
        socket(SPRITES, 0x4000, 0x2000, "sr10.19.k3", 0x0a11_7925, b"e061254428874b6153c2e9e514122373395f4da1"),
        socket(PROMS, 0x0000, 0x0200, "6349-2.k2", 0x8544_87a7, b"5f3a2a7f7ba89f945fda97debb5436af8a2c6885"),
        socket(PROMS, 0x0200, 0x0020, "prom1.6.f1", 0xee97_c581, b"a5d0ba5e03f3bcbdd72f89f0495a98cef2821e59"),
        socket(PROMS, 0x0220, 0x0100, "prom2.12.h2", 0x5db4_7092, b"8e234ee88143755a4fd5ec86a03b55be5f9c5db8"),
    ],
    ..RomSetDef::empty("shtriderb")
};

#[rustfmt::skip]
pub const TROANGEL: RomSetDef = RomSetDef {
    regions: TROPICAL_ANGEL,
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "ta-a-3k", 0xf21f_8196, b"7cbf74b77a559ee70312b799e707394d9b849f5b"),
        socket(MainCpu, 0x2000, 0x2000, "ta-a-3m", 0x5880_1e55, b"91bdda778f2c4486001bc4ad26d6f21ba275ae08"),
        socket(MainCpu, 0x4000, 0x2000, "ta-a-3n", 0xde3d_ea44, b"1290755ffc04dc3b3667e063118669a0eab6fb79"),
        socket(MainCpu, 0x6000, 0x2000, "ta-a-3q", 0xfff0_fc2a, b"82f3f5a8817e956192323eb555daa85b7766676d"),
        socket(AudioCpu, 0x6000, 0x2000, "ta-s-1a", 0x15a8_3210, b"8ada510db689ffa372b2f4dc4bd1b1c69a0c5307"),
        socket(TEXT, 0x0000, 0x2000, "ta-a-3e", 0xe49f_7ad8, b"915de1084fd3c5fc81dd8c80107c28cc57b33226"),
        socket(TEXT, 0x2000, 0x2000, "ta-a-3d", 0x06ee_f241, b"4f327a54169046d8d84b5f5cf5d9f45e1df4dae6"),
        socket(TEXT, 0x4000, 0x2000, "ta-a-3c", 0x7ff5_482f, b"fe8c181fed113007d69d11e8aa467e86a6357ffb"),
        socket(SPRITES, 0x0000, 0x2000, "ta-b-5j", 0x8689_5c0c, b"b42b041e3e20dadd8411805d492133d371426ebf"),
        socket(SPRITES, 0x2000, 0x2000, "ta-b-5h", 0xf8cf_f29d, b"dabf3bbf50f73a381056131c2239c84dd966b63e"),
        socket(SPRITES, 0x4000, 0x2000, "ta-b-5e", 0x8b21_ee9a, b"1272722211d22d5b153e9415cc189a5aa9028543"),
        socket(SPRITES, 0x6000, 0x2000, "ta-b-5d", 0xcd47_3d47, b"854cb532bd62851a206da2affd66a1257b7085b6"),
        socket(SPRITES, 0x8000, 0x2000, "ta-b-5c", 0xc191_34c9, b"028660e66fd033473c468b694e870c633ca05ec6"),
        socket(SPRITES, 0xa000, 0x2000, "ta-b-5a", 0x0012_792a, b"b4380f5fbe5e9ce9b44f87ce48a8b402bab58b52"),
        socket(PROMS, 0x0000, 0x0100, "ta-a-5a", 0x01de_1167, b"b9070f8c70eb362fc4d6a0a92235ce0a5b2ab858"),
        socket(PROMS, 0x0100, 0x0100, "ta-a-5b", 0xefd1_1d4b, b"7c7c356063ab35e4ffb8d65cd20c27c2a4b36537"),
        socket(PROMS, 0x0200, 0x0020, "ta-b-1b", 0xf949_11ea, b"ad61a323476a97156a255a72048a28477b421284"),
        socket(PROMS, 0x0220, 0x0100, "ta-b-3d", 0xed3e_2aa4, b"cfdfc151803080d1ecdd04af1bfea3dbdce8dca0"),
    ],
    ..RomSetDef::empty("troangel")
};

#[rustfmt::skip]
pub const NEWTANGL: RomSetDef = RomSetDef {
    parent: Some("troangel"),
    entries: &[
        socket(MainCpu, 0x0000, 0x2000, "3k", 0x3c62_99a8, b"a21a8452b75ce6174076878128d4f20b39b6d69d"),
        socket(MainCpu, 0x2000, 0x2000, "3m", 0x8d09_056c, b"4d2585103cc6e6c04015501d3c9e1578a8f9c0f5"),
        socket(MainCpu, 0x4000, 0x2000, "3n", 0x17b5_a775, b"d85c3371080bea82f19ac96fa0f1b332e1c86e27"),
        socket(MainCpu, 0x6000, 0x2000, "3q", 0x2e5f_a773, b"9a34fa43bde021fc7b00d8c3762c248e7b96dbf1"),
        socket(AudioCpu, 0x6000, 0x2000, "ta-s-1a-", 0xea8a_05cb, b"5683e4dca93066ee788287ab73a766fa303ebe84"),
        socket(SPRITES, 0x0000, 0x2000, "5j", 0x8940_9130, b"3f37f820b1b86166cde7c039d657ebd036d490dd"),
        socket(SPRITES, 0x4000, 0x2000, "5e", 0x5460_a467, b"505c1d9e69c39a74369da17f354b90486ee6afcd"),
        socket(SPRITES, 0x8000, 0x2000, "5c", 0x4a20_637a, b"74099cb7f1727c2de2f066497097f1a9eeec0cea"),
    ],
    ..RomSetDef::empty("newtangl")
};

#[rustfmt::skip]
pub const ALPHA1V: RomSetDef = RomSetDef {
    regions: ALPHA_ONE,
    entries: &[
        socket(MainCpu, 0x0000, 0x1000, "2-m3", 0x3a67_9d34, b"1a54a43070c56dc91d4d258f29e29613bb309f1c"),
        socket(MainCpu, 0x1000, 0x1000, "3-l3", 0x2f09_df64, b"e91602e9e41ad24dd1d7f384ed81b9bdaadd03e1"),
        socket(MainCpu, 0x2000, 0x1000, "4-k3", 0x64fb_9c8a, b"735fd00cc42193a417e6cde75f12b4cf2e804942"),
        socket(MainCpu, 0x3000, 0x1000, "5-j3", 0xd164_3d18, b"7c794b82e17e2ba0a6237e3fc20d8314f6c2481c"),
        socket(MainCpu, 0x4000, 0x1000, "6-h3", 0xcf34_ab51, b"3696da71e2bc7edd1ee7aeaac87be5386608c09e"),
        socket(MainCpu, 0x5000, 0x1000, "7-f3", 0x99db_9781, b"a56a675cc4cbc9681bfe8052f51f19336eb2a0a6"),
        socket(MainCpu, 0x6000, 0x1000, "7a e3", 0x3b0b_4b0d, b"0d8eea1e2db269943611289b3490a578ee347f85"),
        socket(AudioCpu, 0x7000, 0x1000, "1-a1", 0x9e07_fdd5, b"ed4f462fcfe91fa8e88bfeaaba0a0c11fa0b4601"),
        socket(TEXT, 0x0000, 0x1000, "13-f3", 0x4b79_9229, b"42cbdcf787b08b041d30504d699a12c378224933"),
        socket(TEXT, 0x1000, 0x1000, "14-e3", 0xcf00_c737, b"415e90289039cac4d04cb1d559f1378ca6a32132"),
        socket(SPRITES, 0x0000, 0x1000, "15-n3", 0xdc26_df76, b"dd1cff7935f5559f9d1b440e02d5e5aa521b0054"),
        socket(SPRITES, 0x1000, 0x1000, "16-l3", 0x39b9_863b, b"da9da9a1066188f050c422dfed1bbbd3ba612ccc"),
        socket(SPRITES, 0x2000, 0x1000, "17-k3", 0xcfd9_0773, b"052e126888b6de636db9c521a090699c282b620b"),
        socket(BACKGROUNDS, 0x0000, 0x1000, "11-k3", 0x7659_440a, b"2efd27c82913513dd03e799f1ed3c10b0863677d"),
        socket(BACKGROUNDS, 0x1000, 0x1000, "12-jh3", 0x7659_440a, b"2efd27c82913513dd03e799f1ed3c10b0863677d"),
        socket(BACKGROUNDS, 0x2000, 0x1000, "9-n3", 0x0fdb_7d13, b"e828254a4f94df633d338b5772719276d41c6b7f"),
        socket(BACKGROUNDS, 0x3000, 0x1000, "10-lm3", 0x9dde_3a75, b"293d093485be19bfb20685d76a08ac78e24062bf"),
        socket(PROMS, 0x0000, 0x0200, "63s481-a2", 0x5867_8ea8, b"b13a78a5bca8ad5bdec1293512b53654768a7a7a"),
        socket(PROMS, 0x0200, 0x0020, "18s030-m1", 0x6a57_eff2, b"2d1c12dab5915da2ccd466e39436c88be434d634"),
        socket(PROMS, 0x0220, 0x0020, "mb7051-f1", 0xd8bd_d0df, b"ca522428927911808214d319af314f601497ded4"),
        socket(PROMS, 0x0240, 0x0100, "mb7052-h2", 0xce9f_0ef9, b"3afb94ed033f272983bbed22a59856df7824ef8a"),
    ],
    ..RomSetDef::empty("alpha1v")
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

/// The programs and the colour of [`M58_DIAGNOSTIC`] on an M57.
#[rustfmt::skip]
pub const M57_DIAGNOSTIC: RomSetDef = RomSetDef {
    regions: TROPICAL_ANGEL,
    entries: &[
        socket(MainCpu, 0x0000, 0x0011, "main", 0xf2d9_2b8d, b"f7cdb3845ac3cf397fc6554dec5c1fc2d0aeb393"),
        socket(AudioCpu, 0x7000, 0x006b, "sound", 0x9f12_ae89, b"a031596d6975e1c97eacc7f280f0091b35633b11"),
        socket(AudioCpu, 0x7ffe, 0x0002, "vector", 0x5565_f342, b"f87458c9f5febf984973a4c6859c70637531eebd"),
        socket(PROMS, 0x0000, 0x0001, "colour", 0x4c66_7a2e, b"5d1be7e9dda1ee8896be5b7e34a85ee16452a7b4"),
    ],
    ..RomSetDef::empty("m57_diag")
};

/// The programs and the colour of [`DIAGNOSTIC`] on a Traverse USA board.
#[rustfmt::skip]
pub const TRAVRUSA_DIAGNOSTIC: RomSetDef = RomSetDef {
    regions: TRAVERSE_USA,
    entries: &[
        socket(MainCpu, 0x0000, 0x0011, "main", 0xf2d9_2b8d, b"f7cdb3845ac3cf397fc6554dec5c1fc2d0aeb393"),
        socket(AudioCpu, 0x7000, 0x006b, "sound", 0x9f12_ae89, b"a031596d6975e1c97eacc7f280f0091b35633b11"),
        socket(AudioCpu, 0x7ffe, 0x0002, "vector", 0x5565_f342, b"f87458c9f5febf984973a4c6859c70637531eebd"),
        socket(PROMS, 0x0000, 0x0001, "colour", 0xfa00_5713, b"fe5dbbcea5ce7e2988b8c69bcfdfde8904aabc1f"),
    ],
    ..RomSetDef::empty("travrusa_diag")
};

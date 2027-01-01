// SPDX-License-Identifier: MPL-2.0
//! Shooter cabinets: 19XX, 1944, Progear, Giga Wing and Dimahoo.
//!
//! ## Socket map and quirks
//! The parent module describes the sockets. A revision lists only the
//! sockets that differ from its parent. Where a revision leaves a socket of
//! the parent empty, it lists its own whole board instead, and
//! `archive_parent` names the archive that holds its members.
//!
//! ## Known unknowns
//! Those of the parent module.
//!
//! ## References
//! - \[1] MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps2.cpp, the socket and cabinet lines given per set
//!   (single-source labels, capacities, offsets, CRC-32 and SHA-1).

use super::{
    BANKS, EXTRA, PHOENIX, QSOUND, RomSetDef, SECURITY, Z80, chip, half_pcm, pcm, program, regions,
    words,
};

// [1] cps2.cpp:2015-2043,12695.
#[rustfmt::skip]
pub static NINETEEN_XXU: RomSetDef = RomSetDef {
    parent: Some("19xx"),
    entries: &[
        chip(program(0), "19xu.03", 0x0595_5268, b"d3b6b416f1f9eb1c1cbca6647630d1155647082d"),
        chip(program(1), "19xu.04", 0x3111_ab7f, b"8bbce20ae7ba47949f4939b2f35014fb6decd283"),
        chip(program(2), "19xu.05", 0x38df_4a63, b"1303f7ab6296f1454907a24d64878bdbd1ef88a7"),
        chip(program(3), "19xu.06", 0x5c7e_60d3, b"26bf0936962051be871d7a7776cf78abfca5b5ee"),
        chip(SECURITY, "19xxu.key", 0x77e6_7ba1, b"8c995bd00941ffe0145cb80e4f105ef8ef0a0001"),
    ],
    ..RomSetDef::empty("19xxu")
};

// [1] cps2.cpp:2153-2181,12696.
#[rustfmt::skip]
pub static NINETEEN_XXA: RomSetDef = RomSetDef {
    parent: Some("19xx"),
    entries: &[
        chip(program(0), "09xa.03b", 0x2e99_4897, b"8dee5d84fd01f416fa6dfef76be0dfff90f45595"),
        chip(program(1), "09xa.04b", 0x6364_d001, b"a6f3f0015c9a3c27bc2109d557b88d0773a83465"),
        chip(program(2), "09xa.05b", 0x00c1_949b, b"4120a57d06638c637b74442b200e46d9b13fa431"),
        chip(program(3), "09xa.06b", 0x363c_1f6e, b"2e358e345f1d5963836b0ac8c6a1b455638bd19d"),
        chip(program(4), "19xa.07", 0x61c0_296c, b"9e225beccffd14bb53a32f8c0f2aef7f331dae30"),
        chip(SECURITY, "19xxa.key", 0x2cd3_2eb9, b"3c2df0e93175c2e25faae2ab3e062ac5d79b35a2"),
    ],
    ..RomSetDef::empty("19xxa")
};

// [1] cps2.cpp:2183-2211,12697.
#[rustfmt::skip]
pub static NINETEEN_XXAR1: RomSetDef = RomSetDef {
    parent: Some("19xx"),
    entries: &[
        chip(program(0), "19xa.03", 0x0c20_fd50, b"3aeb698ac67e6c8d0224e68d9258ef45f735432a"),
        chip(program(1), "19xa.04", 0x1fc3_7508, b"f4b858b5dc6243c5cd432d1a72d828831c8eca6f"),
        chip(program(2), "19xa.05", 0x6c9c_c4ed, b"2b01ffe0bba41640ffc0c13dfdacf3cf0e3e131d"),
        chip(program(3), "19xa.06", 0xca5b_9f76, b"961aed25cb445722de5001ba687dbe85b80cba29"),
        chip(SECURITY, "19xxa.key", 0x2cd3_2eb9, b"3c2df0e93175c2e25faae2ab3e062ac5d79b35a2"),
    ],
    ..RomSetDef::empty("19xxar1")
};

// [1] cps2.cpp:2045-2091,12698.
#[rustfmt::skip]
pub static NINETEEN_XXJ: RomSetDef = RomSetDef {
    parent: Some("19xx"),
    entries: &[
        chip(program(0), "19xj-03b.6a", 0xbcad_93dd, b"9b08cfdf278fc0cf60827518c4fecb99f224578b"),
        chip(program(1), "19xj-04b.7a", 0x9318_82a1, b"940a4fe52c1eb208071ab9d0a0c256eb39620091"),
        chip(program(2), "19xj-05b.8a", 0xe7ee_ddc4, b"40c79bc454d5fb8e5004db3df4fdcb10fae6c1e9"),
        chip(program(3), "19xj-06b.9a", 0xf27c_d6b8, b"7d38660703707382120e6af770543ff50d8190f6"),
        chip(program(4), "19xj-07.6d", 0x61c0_296c, b"9e225beccffd14bb53a32f8c0f2aef7f331dae30"),
        chip(SECURITY, "19xxj.key", 0x9aaf_a71a, b"82188cc69e59d5ce86d0e178cf6d9f8f04da0633"),
        chip(Z80, "19x-01.1a", 0xef55_195e, b"813f465f2d392f6abeadbf661c54cf51171fa006"),
        BANKS,
        chip(half_pcm(0), "19x-51.6a", 0xe9cd_7780, b"23c3d3968c2aec01ca25338b687be14407580b32"),
        chip(half_pcm(1), "19x-52.7a", 0xb27b_91a8, b"1fd424c118fabcdb70ea025804552e99b8f8348a"),
        chip(half_pcm(2), "19x-53.8a", 0x2e56_3ee2, b"ed91404f27e36ff7c4bf4c297e81c4ebeb125db7"),
        chip(half_pcm(3), "19x-54.9a", 0xf47c_1f24, b"3c2ae88946f86288886a901310165f5885b2d878"),
        chip(half_pcm(4), "19x-55.10a", 0x0b1a_f6e0, b"b889e58c8b223c38858680c5e2d0bab5cfa323da"),
        chip(half_pcm(5), "19x-56.11a", 0xdfa8_819f, b"b5112ced4632c888aee0ca6c1bc4b5097bbdabda"),
        chip(half_pcm(6), "19x-57.12a", 0x229b_a777, b"2506b967689697fdb4e43d8b01fc9b564641a70d"),
        chip(half_pcm(7), "19x-58.13a", 0xc7dc_eba4, b"6a2684bc9738a3f6d071d72ffa678316a029f1c5"),
        chip(words(0, 0, 512), "19x-69.4j", 0x427a_eb18, b"901029b5423e4bda85f592735036c06b7d426680"),
        chip(words(0, 1, 512), "19x-59.4d", 0x63bd_bf54, b"9beb64ef0a8c92490848599d5d979bf42532609d"),
        chip(words(0, 2, 512), "19x-79.4m", 0x2dfe_18b5, b"8a44364d9af6b9e1664b44b9235dc172182c9eb8"),
        chip(words(0, 3, 512), "19x-89.4p", 0xcbef_9579, b"172413f220b242411218c7865e04014ec6417537"),
        chip(words(8, 0, 512), "19x-73.8j", 0x8e81_f595, b"221016c97300b253301ad4da568ed912e3da6c24"),
        chip(words(10, 0, 512), "19x-74.9j", 0x6d7a_d22e, b"3280f2849361b443c64ca3de4e77390fee4c047a"),
        chip(words(12, 0, 512), "19x-75.10j", 0xcb1a_1b6a, b"e2b30956684c89525bbc3fed841ba839ca732e21"),
        chip(words(14, 0, 512), "19x-76.11j", 0x26fc_2b08, b"4d962e1172044c1996139cfd56cc6c00ee2137d5"),
        chip(words(8, 1, 512), "19x-63.8d", 0x6f8b_045e, b"41bc45c89c529011f755b6805ad8bad1a1f5e5e6"),
        chip(words(10, 1, 512), "19x-64.9d", 0xccd5_725a, b"20d599ff61632e44a0143957572cb74b934a4aef"),
        chip(words(12, 1, 512), "19x-65.10d", 0x6cf6_db35, b"4b28b61cb01c81a24b0aea3bafac049b50338515"),
        chip(words(14, 1, 512), "19x-66.11d", 0x1611_5dd3, b"e83886dba35cf31c956cd084141c3ae4078b3b72"),
        chip(words(8, 2, 512), "19x-83.8m", 0xc11f_88c1, b"3118843063a9caaf9c8627ca2adedcce437cf8d5"),
        chip(words(10, 2, 512), "19x-84.9m", 0x68cc_9cd8, b"acb530475e3c66b7e46445332d93fcf6b6058cd2"),
        chip(words(12, 2, 512), "19x-85.10m", 0xf213_666b, b"33ede06b46022fc348b9b81530892d132071da0d"),
        chip(words(14, 2, 512), "19x-86.11m", 0x574e_0473, b"6ac52750c1e4ddc0ed8fbe5ace2e827944aa9275"),
        chip(words(8, 3, 512), "19x-93.8p", 0x9fad_3c55, b"9774d015ae417acbcf14c1c84eabd754a299cd50"),
        chip(words(10, 3, 512), "19x-94.9p", 0xe10e_252c, b"6c4acc7f8b3f8f5df3768b2fabaf160502c17573"),
        chip(words(12, 3, 512), "19x-95.10p", 0x2b86_fa67, b"96a3cb8b203738fff33e2ca6340fdef928a816b9"),
        chip(words(14, 3, 512), "19x-96.11p", 0xae6e_b692, b"4b564a375a08872aea534635ec526cce62dcdadd"),
    ],
    ..RomSetDef::empty("19xxj")
};

// [1] cps2.cpp:2093-2121,12699.
#[rustfmt::skip]
pub static NINETEEN_XXJR1: RomSetDef = RomSetDef {
    parent: Some("19xx"),
    entries: &[
        chip(program(0), "19xj.03a", 0xed08_bdd1, b"4b49f988faf4a6a99d3596bb12e4685862a20a3e"),
        chip(program(1), "19xj.04a", 0xfb8e_3f29, b"513b85bfe5b86692faa4d20b755fe261a7f95bfc"),
        chip(program(2), "19xj.05a", 0xaa50_8ac4, b"c906f4a92872f4ecda662146690acbe5165ae79e"),
        chip(program(3), "19xj.06a", 0xff2d_785b, b"9294fb3ed378ecc9dccdeff05df09cbb4eeaa9b3"),
        chip(SECURITY, "19xxj.key", 0x9aaf_a71a, b"82188cc69e59d5ce86d0e178cf6d9f8f04da0633"),
    ],
    ..RomSetDef::empty("19xxjr1")
};

// [1] cps2.cpp:2123-2151,12700.
#[rustfmt::skip]
pub static NINETEEN_XXJR2: RomSetDef = RomSetDef {
    parent: Some("19xx"),
    entries: &[
        chip(program(0), "19xj.03", 0x26a3_81ed, b"9a6bd9a8c152096f653c0b5a161dd08314fdb5e7"),
        chip(program(1), "19xj.04", 0x3010_0cca, b"3fc964e6daffa5dd7b9f72c8ace3a4b9d515e9ce"),
        chip(program(2), "19xj.05", 0xde67_e938, b"5f977c07c6ffa816ccfa2c7bab8a77b64c232610"),
        chip(program(3), "19xj.06", 0x39f9_a409, b"45799204d2400a591c526f8c750e4728701372bf"),
        chip(SECURITY, "19xxj.key", 0x9aaf_a71a, b"82188cc69e59d5ce86d0e178cf6d9f8f04da0633"),
    ],
    ..RomSetDef::empty("19xxjr2")
};

// [1] cps2.cpp:2213-2241,12701.
#[rustfmt::skip]
pub static NINETEEN_XXH: RomSetDef = RomSetDef {
    parent: Some("19xx"),
    entries: &[
        chip(program(0), "19xh.03a", 0x357b_e2ac, b"660641d8cd2f7b574809badf99924f0a31a0cccd"),
        chip(program(1), "19xh.04a", 0xbb13_ea3b, b"3ae0fa09ae031e2a0f1ea8645a9baced44289383"),
        chip(program(2), "19xh.05a", 0xcbd7_6601, b"a6b64e5f4b35a120dc463a6c9e98e2ec8e739e59"),
        chip(program(3), "19xh.06a", 0xb362_de8b, b"0383a44efbfccdc78637995ed4f99740ef96cbad"),
        chip(SECURITY, "19xxh.key", 0x215c_f208, b"86b83775d0bb76a21d12be81d4dcdeb17d7787ef"),
    ],
    ..RomSetDef::empty("19xxh")
};

// [1] cps2.cpp:2243-2271,12702.
#[rustfmt::skip]
pub static NINETEEN_XXB: RomSetDef = RomSetDef {
    parent: Some("19xx"),
    entries: &[
        chip(program(0), "19xb.03a", 0x341b_df4a, b"e7deccd034f2a2664507dbb7fed9757c2424dbf7"),
        chip(program(1), "19xb.04a", 0xdff8_069e, b"3b31d1f66680cee1da3f3d3fd822739e99f48ccd"),
        chip(program(2), "19xb.05a", 0xa47a_92a8, b"20254ec70029ec027793d4fbd9a7067c2a756315"),
        chip(program(3), "19xb.06a", 0xc52d_f10d, b"88707c4d1ec8649a7e10ec60e5bbc6f5ffb26f73"),
        chip(SECURITY, "19xxb.key", 0x4200_e334, b"8adae391e2e62ca1cf3caece813bf7f7e9a1f164"),
    ],
    ..RomSetDef::empty("19xxb")
};

// [1] cps2.cpp:4514-4536,12823.
#[rustfmt::skip]
pub static GIGAWINGJ: RomSetDef = RomSetDef {
    parent: Some("gigawing"),
    entries: &[
        chip(program(0), "ggwj.03a", 0xfdd2_3b91, b"c805473d3dc6bdb7ce232a9d7181d213544b2e7b"),
        chip(program(1), "ggwj.04a", 0x8c6e_093c, b"a4864b3b54cf648af81f74e2936d2bb8b99d68a9"),
        chip(program(2), "ggwj.05a", 0x4381_1454, b"2a9563c840bd934c7e94f434a01686b7ff92e6d2"),
        chip(SECURITY, "gigawingj.key", 0x8121_a25e, b"6e21e1f639394e0e442f6250a60f9d78e160ec09"),
    ],
    ..RomSetDef::empty("gigawingj")
};

// [1] cps2.cpp:4538-4560,12824.
#[rustfmt::skip]
pub static GIGAWINGA: RomSetDef = RomSetDef {
    parent: Some("gigawing"),
    entries: &[
        chip(program(0), "ggwa.03a", 0x116f_8837, b"9ade6c2fae319e0111e7afd3af10096d8d88f0c5"),
        chip(program(1), "ggwa.04a", 0xe6e3_f0c4, b"3c28cc050f36fb070a8abf057f0972dc16bc5629"),
        chip(program(2), "ggwa.05a", 0x465e_8ac9, b"da94fb64c7ea64ac9e4e847b69e2b870f716dd34"),
        chip(SECURITY, "gigawinga.key", 0x7401_627e, b"efc33bf70953eeabf314ba0bf3d65d65113b4432"),
    ],
    ..RomSetDef::empty("gigawinga")
};

// [1] cps2.cpp:4562-4584,12825.
#[rustfmt::skip]
pub static GIGAWINGH: RomSetDef = RomSetDef {
    parent: Some("gigawing"),
    entries: &[
        chip(program(0), "ggwh.03a", 0xb9ee_36eb, b"7b977dcd27c1ed8f9d2ebaccf2497abeafcc6081"),
        chip(program(1), "ggwh.04a", 0x72e5_48fe, b"67d4870d6f7df4b947f1ac6f6605a2344bfc04c1"),
        chip(SECURITY, "gigawingh.key", 0x4319_8223, b"3285db4c4faffa57dcd506e08fe36739a5fa545d"),
    ],
    ..RomSetDef::empty("gigawingh")
};

// [1] cps2.cpp:4586-4608,12826.
#[rustfmt::skip]
pub static GIGAWINGB: RomSetDef = RomSetDef {
    parent: Some("gigawing"),
    entries: &[
        chip(program(0), "ggwb.03", 0xa1f8_a448, b"a88ed9fea9ec08fda59a1ca9622dfb9f8afdda78"),
        chip(program(1), "ggwb.04", 0x6a42_3e76, b"f6ed20f09e852b4fad78ee32617122d5deb98789"),
        chip(SECURITY, "gigawingb.key", 0x5e78_05fa, b"034ba943a9c190a99641301cc24422d4d299869f"),
    ],
    ..RomSetDef::empty("gigawingb")
};

// [1] cps2.cpp:4918-4944,12827.
#[rustfmt::skip]
pub static MMATRIX: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 8),
    entries: &[
        chip(program(0), "mmxu.03", 0xab65_b599, b"d4c35f5a6cf0b37a35c466f0e347a660b2e0b21b"),
        chip(program(1), "mmxu.04", 0x0135_fc6c, b"e40c8fa51dcb300b3ee72dc7de137e0b39dea490"),
        chip(program(2), "mmxu.05", 0xf1fd_2b84, b"d34816eff4af98009f94f5dd14097b39426e0468"),
        chip(SECURITY, "mmatrix.key", 0x8ed6_6bc4, b"324d7bf9d95220ecab140b1385eba7087f1a9669"),
        chip(Z80, "mmx.01", 0xc57e_8171, b"dedb92af1910d38727f816e6f507d25148f31b74"),
        BANKS,
        chip(pcm(0, 4), "mmx.11m", 0x4180_b39f, b"cabb1c358eae1bb6cfed07f5b92e4acd38650667"),
        chip(pcm(1, 4), "mmx.12m", 0x95e2_2a59, b"b3431d170c0a1a0d826ad0af21300b9180e3f114"),
        chip(words(0, 0, 4096), "mmx.13m", 0x0474_8718, b"d2e84d9dcc779c08469d815ccd709f30705954b8"),
        chip(words(0, 1, 4096), "mmx.15m", 0x3807_4f44, b"2002c4862c156b314bc4f3372b713c48e0667ec3"),
        chip(words(0, 2, 4096), "mmx.17m", 0xe463_5e35, b"48ef7a82df83b981ddd6138c241ca129ab770e8e"),
        chip(words(0, 3, 4096), "mmx.19m", 0x4400_a3f2, b"d0aa805ccbb153896e5983da1c398d1df4f40371"),
        chip(words(16, 0, 4096), "mmx.14m", 0xd52b_f491, b"2398895cfdcf86fc485472e33df2cc446539e977"),
        chip(words(16, 1, 4096), "mmx.16m", 0x23f7_0780, b"691ee8964815b0ce54704e7feb59ca79b634f26d"),
        chip(words(16, 2, 4096), "mmx.18m", 0x2562_c9d5, b"e7defc3d33db632c4035ae069f2f2332c58afaf5"),
        chip(words(16, 3, 4096), "mmx.20m", 0x583a_9687, b"1d0b08b1e88509245db3c2090f0201938fd750b4"),
    ],
    ..RomSetDef::empty("mmatrix")
};

// [1] cps2.cpp:4946-4972,12828.
#[rustfmt::skip]
pub static MMATRIXA: RomSetDef = RomSetDef {
    parent: Some("mmatrix"),
    entries: &[
        chip(program(0), "mmxa.03", 0x1d67_0ed7, b"10d1ae8f9586c658f73b2b27344c3c868fa2cb89"),
        chip(program(1), "mmxa.04", 0x43be_66d2, b"e5b772c15320c7f8804d6fc6f8f2edc53012fce2"),
        chip(program(2), "mmxa.05", 0x9bfe_3082, b"6119dee8e84e80243659ce43e90675a7a4409615"),
        chip(SECURITY, "mmatrixa.key", 0xf6a9_44b4, b"f76aa23c0c19a1a220be9cf3c55a8617b3c3dce5"),
    ],
    ..RomSetDef::empty("mmatrixa")
};

// [1] cps2.cpp:4974-5000,12829.
#[rustfmt::skip]
pub static MMATRIXJ: RomSetDef = RomSetDef {
    parent: Some("mmatrix"),
    entries: &[
        chip(program(0), "mmxj.03", 0x1d5d_e213, b"2d7ad9cb50540a14aa0ac564d4ab84a3779d595c"),
        chip(program(1), "mmxj.04", 0xd943_a339, b"ae3d217b35f92fc727bda3b14f13f3658dab3dd8"),
        chip(program(2), "mmxj.05", 0x0c8b_4abb, b"c136186b9f57d68c0b36f5a4273347f696a227c0"),
        chip(SECURITY, "mmatrixj.key", 0x3b50_d889, b"fb749a5da0a799322ec131a15a017971e586c5fc"),
    ],
    ..RomSetDef::empty("mmatrixj")
};

// [1] cps2.cpp:3966-3990,12847.
#[rustfmt::skip]
pub static DIMAHOO: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 8),
    entries: &[
        chip(program(0), "gmde.03", 0x968f_cecd, b"82d6eb6488df48bc7b977fc900c24b29bd6573a9"),
        chip(program(1), "gmd.04", 0x3748_5567, b"643c41fce6057bcaef0e0bedc62914c33d97eeaf"),
        chip(program(2), "gmd.05", 0xda26_9ffb, b"e99b04192030b6006cf67b563f40cea29c1b2e78"),
        chip(program(3), "gmd.06", 0x55b4_83c9, b"d47e077312f3c044d3647b79fa9e0581ccff5992"),
        chip(SECURITY, "dimahoo.key", 0x7d6d_2db9, b"b21f0e7b6c8952c53be43cd33044feeb7736cae6"),
        chip(Z80, "gmd.01", 0x3f9b_c985, b"1616bbee82877b1052a07531066f5009a80706be"),
        BANKS,
        chip(EXTRA, "gmd.02", 0x3fd3_9dde, b"6a6e3ef9baa430ee83ab2312aa0221bae4d73dbd"),
        chip(pcm(0, 4), "gmd.11m", 0x06a6_5542, b"a1b3df70c90055a3cd59d0149fd18a74eff5bcc9"),
        chip(pcm(1, 4), "gmd.12m", 0x50bc_7a31, b"7283569fc646c39f4c693f14e0ce7ff2ee49111a"),
        chip(words(0, 0, 4096), "gmd.13m", 0x80dd_19f0, b"0fd8b1e8d73cc83e6c34f0d94487938da2344f76"),
        chip(words(0, 1, 4096), "gmd.15m", 0xdfd9_3a78, b"c343d5ddcc25bd0739491e7439d7c0d0a8881a04"),
        chip(words(0, 2, 4096), "gmd.17m", 0x1635_6520, b"058713bef30c1b1d8b7dd0ceaaa57a3ab9751a70"),
        chip(words(0, 3, 4096), "gmd.19m", 0xdfc3_3031, b"a1ceaeddc2a79d5b79f1b107cac2ef6a5e621e77"),
    ],
    ..RomSetDef::empty("dimahoo")
};

// [1] cps2.cpp:3992-4016,12848.
#[rustfmt::skip]
pub static DIMAHOOU: RomSetDef = RomSetDef {
    parent: Some("dimahoo"),
    entries: &[
        chip(program(0), "gmdu.03", 0x43bc_b15f, b"8cf758f9b3b416273e5b20e5d1c09c0a67029a01"),
        chip(SECURITY, "dimahoou.key", 0x8254_d7ab, b"023ffb14dd03548a23ad4ab07d16041a31c75691"),
    ],
    ..RomSetDef::empty("dimahoou")
};

// [1] cps2.cpp:4018-4042,12849.
#[rustfmt::skip]
pub static GMAHOU: RomSetDef = RomSetDef {
    parent: Some("dimahoo"),
    entries: &[
        chip(program(0), "gmdj.03", 0xcd69_79e3, b"b033408f49299eac376fc798c3429e5db97dd4fe"),
        chip(SECURITY, "gmahou.key", 0x76a5_e659, b"7babf076dee618ec9f88d8ca0eaef6af29c43a3b"),
    ],
    ..RomSetDef::empty("gmahou")
};

// [1] cps2.cpp:1957-1983,12851.
#[rustfmt::skip]
pub static NINETEEN_44J: RomSetDef = RomSetDef {
    parent: Some("1944"),
    entries: &[
        chip(program(0), "nffj.03", 0x2475_21ef, b"c6a04f514dd5ab40d8813dcfb8430bce54e7aa28"),
        chip(program(1), "nffj.04", 0xdba1_c66e, b"4764e77d4da5d19d9acded27df1e1bcba06b0fcf"),
        chip(program(2), "nffj.05", 0x7f20_c2ef, b"380dc54d94c29c049a4c00ed58013e04eec87086"),
        chip(SECURITY, "1944j.key", 0x2102_02aa, b"e3ba1d675b3e16e90b709c5aaf10bad7233c9ecb"),
    ],
    ..RomSetDef::empty("1944j")
};

// [1] cps2.cpp:1929-1955,12852.
#[rustfmt::skip]
pub static NINETEEN_44U: RomSetDef = RomSetDef {
    parent: Some("1944"),
    entries: &[
        chip(program(0), "nffu.03", 0x9693_cf8f, b"c296cb008e282f77b44374d1c3638a3f4d5d5d4e"),
        chip(program(1), "nff.04", 0xdba1_c66e, b"4764e77d4da5d19d9acded27df1e1bcba06b0fcf"),
        chip(program(2), "nffu.05", 0xea81_3eb7, b"34e0175a5f22d08c3538369b4bfd077a7427a128"),
        chip(SECURITY, "1944u.key", 0x6173_4f5b, b"f0df9cf7772b48e6422e22bbce9340ee33bc09ba"),
    ],
    ..RomSetDef::empty("1944u")
};

// [1] cps2.cpp:6517-6544,12857.
#[rustfmt::skip]
pub static PROGEARJ: RomSetDef = RomSetDef {
    parent: Some("progear"),
    entries: &[
        chip(program(0), "pgaj.03", 0x06db_ba54, b"b0b808e9974c727bd187f2cdcba71a301b78c759"),
        chip(program(1), "pgaj.04", 0xa1f1_f1bc, b"839cdc89d9483632883c185951c76deb4ff7657e"),
        chip(SECURITY, "progearj.key", 0xd8d5_15e5, b"d0cfe4effac0e9ede8ad31db8972436638ff8d6f"),
    ],
    ..RomSetDef::empty("progearj")
};

// [1] cps2.cpp:6546-6573,12858.
#[rustfmt::skip]
pub static PROGEARA: RomSetDef = RomSetDef {
    parent: Some("progear"),
    entries: &[
        chip(program(0), "pgaa.03", 0x25e6_e2ce, b"15b702ccc2bab7f2f9e7724ed83931c686763ffe"),
        chip(program(1), "pgaa.04", 0x8104_307e, b"3ed134fcbf5c1c9f068f59b49b96d01a1ea33eeb"),
        chip(SECURITY, "progeara.key", 0x30a0_fab6, b"be3884a223e76750abe2556b000a821a262423f0"),
    ],
    ..RomSetDef::empty("progeara")
};

// [1] cps2.cpp:11111-11142,12879.
#[rustfmt::skip]
pub static NINETEEN_XXD: RomSetDef = RomSetDef {
    parent: Some("19xx"),
    entries: &[
        chip(program(0), "19xud.03", 0xf81b_60e5, b"6f246ed7779a3a75e7ad7fa8c913c901ea423828"),
        chip(program(1), "19xud.04", 0xcc44_638c, b"a11df36b98bb59cf64c47bab29721e80d64054ff"),
        chip(program(2), "19xud.05", 0x33a1_68de, b"11e1977cda6269f1a7d6a0f53b73e3094649bd2f"),
        chip(program(3), "19xud.06", 0xe011_1282, b"233bf939f79e5dd861a01d6d76ae57861d0438fd"),
        PHOENIX,
    ],
    ..RomSetDef::empty("19xxd")
};

// [1] cps2.cpp:11366-11391,12899.
#[rustfmt::skip]
pub static GIGAWINGD: RomSetDef = RomSetDef {
    parent: Some("gigawing"),
    entries: &[
        chip(program(0), "ggwu_d.03", 0xdde9_2dfa, b"37b052438663d771c256c6cc61cd3f15c560f1b8"),
        chip(program(1), "ggwu_d.04", 0xe050_9ae2, b"6962cda86351194fe901edd2b99d9da622c00c36"),
        chip(program(2), "ggw_d.05", 0x722d_0042, b"8587e42d4781c503bc8871b88d3f85e21659c50e"),
        PHOENIX,
    ],
    ..RomSetDef::empty("gigawingd")
};

// [1] cps2.cpp:11339-11364,12900.
#[rustfmt::skip]
pub static GIGAWINGJD: RomSetDef = RomSetDef {
    parent: Some("gigawing"),
    entries: &[
        chip(program(0), "ggwjd.03a", 0xcb1c_756e, b"f8b37120b429e14aad6e7d2106f8f8c422f2ce2b"),
        chip(program(1), "ggwjd.04a", 0xfa15_8e04, b"bd0f0351fabe376944c28e327bcf83a8d9229441"),
        chip(program(2), "ggwjd.05a", 0x1c5b_c4e7, b"7f338cb45686b24b9136dd1e575fd842f9fd0b05"),
        PHOENIX,
    ],
    ..RomSetDef::empty("gigawingjd")
};

// [1] cps2.cpp:11080-11109,12901.
#[rustfmt::skip]
pub static NINETEEN_44D: RomSetDef = RomSetDef {
    parent: Some("1944"),
    regions: &regions(32, 8),
    entries: &[
        chip(program(0), "nffud.03", 0x28e8_aae4, b"b2ae11bddbf156cbf38eafdc705067bff9256752"),
        chip(program(1), "nff.04", 0xdba1_c66e, b"4764e77d4da5d19d9acded27df1e1bcba06b0fcf"),
        chip(program(2), "nffu.05", 0xea81_3eb7, b"34e0175a5f22d08c3538369b4bfd077a7427a128"),
        PHOENIX,
    ],
    ..RomSetDef::empty("1944d")
};

// [1] cps2.cpp:12169-12193,12902.
#[rustfmt::skip]
pub static DIMAHOUD: RomSetDef = RomSetDef {
    parent: Some("dimahoo"),
    entries: &[
        chip(program(0), "gmdud.03", 0x1288_8435, b"38204359c505ae861341936cd0fd2517411b8995"),
        chip(program(3), "gmdud.06", 0xd825_efda, b"7299f3629d5136f567f5cf373754ea13b2190533"),
        PHOENIX,
    ],
    ..RomSetDef::empty("dimahoud")
};

// [1] cps2.cpp:12195-12221,12903.
#[rustfmt::skip]
pub static MMATRIXD: RomSetDef = RomSetDef {
    parent: Some("mmatrix"),
    entries: &[
        chip(program(0), "mmxud.03", 0x3671_1e60, b"a192e786798f69320761017437ee4d2d47dc80c5"),
        chip(program(1), "mmxud.04", 0x4687_226f, b"b831582f578eb1e40bce1d1cbf231e4c27f510cd"),
        chip(program(2), "mmxud.05", 0x5212_4398, b"0a18b9d2a7e3335ddf7ff9ac5c5f8298951f8c67"),
        PHOENIX,
    ],
    ..RomSetDef::empty("mmatrixd")
};

// [1] cps2.cpp:11906-11933,12905.
#[rustfmt::skip]
pub static PROGEARJD: RomSetDef = RomSetDef {
    parent: Some("progear"),
    entries: &[
        chip(program(0), "pgaj_d.03", 0x0271_f3a3, b"caf5ce19aa3471e65931ebd7ef06693e9fdf11a7"),
        chip(program(1), "pgaj_d.04", 0xbe4b_7799, b"0414922296079ca9380a41bf3c628ce67acec06d"),
        PHOENIX,
    ],
    ..RomSetDef::empty("progearjd")
};

// [1] cps2.cpp:11935-11956,12906.
#[rustfmt::skip]
pub static PROGEARJBL: RomSetDef = RomSetDef {
    archive_parent: Some("progear"),
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 8),
    entries: &[
        chip(program(0), "pgaj_bl.03", 0x4fef_676c, b"f50f32403315f77e115141bbee6a1b9a800821eb"),
        chip(program(1), "pgaj_bl.04", 0xa069_bd3b, b"6b7e20c883221da9b8eccb4f86017bb93e1fc11f"),
        PHOENIX,
        chip(Z80, "pga.01", 0xbdbf_a992, b"7c5496c1daaea6a7ab95c0b25625d325ec3427cc"),
        BANKS,
        chip(pcm(0, 4), "pga.11m", 0xabdd_224e, b"3316708e050204eeee91c642a2546fab80984c60"),
        chip(pcm(1, 4), "pga.12m", 0xdac5_3406, b"53fd271495429a7cbdeecbbc62b322f019f854a5"),
        chip(words(0, 0, 4096), "pga.13m", 0x5194_c198, b"f9ae16cad8b30547b8dd3a1ea1d6e845d76ccefe"),
        chip(words(0, 1, 4096), "pga.15m", 0xb794_e83f, b"0332fa798b2955464ab336929866c9185bd4b520"),
        chip(words(0, 2, 4096), "pga.17m", 0x87f2_2918, b"7f048d66593f385526bd2c669cf6b8ad58d12bbf"),
        chip(words(0, 3, 4096), "pga.19m", 0x65ff_b45b, b"9c21187519c1ec95c5a960b2c815ee41ace4fa7e"),
    ],
    ..RomSetDef::empty("progearjbl")
};

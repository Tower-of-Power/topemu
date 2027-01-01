// SPDX-License-Identifier: MPL-2.0
//! Darkstalkers cabinets: the original, Night Warriors and the Vampire Savior line.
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
    BANKS, EXTRA, PHOENIX, QSOUND, RomSetDef, SECURITY, Z80, chip, pcm, program, regions, words,
};

// [1] cps2.cpp:4078-4110,12620.
#[rustfmt::skip]
pub static DSTLKU: RomSetDef = RomSetDef {
    parent: Some("dstlk"),
    entries: &[
        chip(program(0), "vamu.03b", 0x68a6_343f, b"9e1b13e3419470b3c14065c85342b2dcf42eb4cd"),
        chip(program(1), "vamu.04b", 0x5816_1453, b"7b5674b8bdb7e3165e090105f6716073696d4bd0"),
        chip(program(2), "vamu.05b", 0xdfc0_38b8, b"1b8911033a458f2d20f740c1bd1b3a2157d24b8a"),
        chip(program(3), "vamu.06b", 0xc384_2c89, b"38137ae2c4ec2a6523413c0891287ad7ae70f005"),
        chip(program(4), "vamu.07b", 0x25b6_0b6e, b"8b7dc014d1953a6f4c003811ef8813d46136959d"),
        chip(program(5), "vamu.08b", 0x2113_c596, b"6c0e5c406c08af922920500679eaa89e0b83f029"),
        chip(program(6), "vamu.09b", 0x2d1e_9ae5, b"1c4aced7dd0356ee445ca1e5db2c3a2ad4ee56c6"),
        chip(program(7), "vamu.10b", 0x8114_5622, b"66c5439b564cea4b49c47db7e095283481d962c7"),
        chip(SECURITY, "dstlku.key", 0xc760_91ba, b"bfd2f74d0b4a4df128f2874f09b0e8b957d1f47b"),
    ],
    ..RomSetDef::empty("dstlku")
};

// [1] cps2.cpp:4112-4144,12621.
#[rustfmt::skip]
pub static DSTLKUR1: RomSetDef = RomSetDef {
    parent: Some("dstlk"),
    entries: &[
        chip(program(0), "vamu.03a", 0x6288_99f9, b"989414a62aed67504f15a542a148e32a4b349949"),
        chip(program(1), "vamu.04a", 0x696d_9b25, b"743c53ac7fc27960ecc80fed3f2a3c506ee655a1"),
        chip(program(2), "vamu.05a", 0x673e_d50a, b"7dff27dba1da55a18eb459e4a2d679cf699f2804"),
        chip(program(3), "vamu.06a", 0xf237_7be7, b"4520d44f94a03bd40c27062344e56ba8718c2fb8"),
        chip(program(4), "vamu.07a", 0xd8f4_98c4, b"569d9c309e9d95d2501a7c0a2c1291b49320d767"),
        chip(program(5), "vamu.08a", 0xe6a8_a1a0, b"adf621e12623a2af4dbf0858a8fa3816e7c7073b"),
        chip(program(6), "vamu.09a", 0x8dd5_5b24, b"d99c2cbc4a9899a3d187201e6e730b7b8fb13d1d"),
        chip(program(7), "vamu.10a", 0xc1a3_d9be, b"82b4ce3325a7ecf3a60dd781f9b224fdde8daa65"),
        chip(SECURITY, "dstlku.key", 0xc760_91ba, b"bfd2f74d0b4a4df128f2874f09b0e8b957d1f47b"),
    ],
    ..RomSetDef::empty("dstlkur1")
};

// [1] cps2.cpp:4248-4280,12622.
#[rustfmt::skip]
pub static DSTLKA: RomSetDef = RomSetDef {
    parent: Some("dstlk"),
    entries: &[
        chip(program(0), "vama.03a", 0x294e_0bec, b"e90844cd18ad431e999e606d076738384b346b9d"),
        chip(program(1), "vama.04a", 0xbc18_e128, b"53116cddb7123b573d76064640c3829fd978c67a"),
        chip(program(2), "vama.05a", 0xe709_fa59, b"824d2b22c5627b9dba046b76c1ff5a46f577eddd"),
        chip(program(3), "vama.06a", 0x55e4_d387, b"c8b9be072e5de44e6d50f7a80d4c79ae1449588e"),
        chip(program(4), "vama.07a", 0x24e8_f981, b"5dd28efa325fded290d9eb1643be83ab84a2ac8e"),
        chip(program(5), "vama.08a", 0x743f_3a8e, b"f7bde0f989582ba2cf93c9397cc38d3eec9ad92d"),
        chip(program(6), "vama.09a", 0x67fa_5573, b"2dab32cf0d361d2c52cce5eb41b389a0e32dd192"),
        chip(program(7), "vama.10a", 0x5e03_d747, b"044ef85ca927108f5e66967819dbf7c25bb34f77"),
        chip(SECURITY, "dstlka.key", 0xd31d_61bc, b"d008f22de82d6df1430ceb5c121962bd0e322057"),
    ],
    ..RomSetDef::empty("dstlka")
};

// [1] cps2.cpp:4282-4314,12623.
#[rustfmt::skip]
pub static DSTLKH: RomSetDef = RomSetDef {
    parent: Some("dstlk"),
    entries: &[
        chip(program(0), "vamh.03c", 0x4d7b_9e8f, b"08555da1b024e6ab4dfe802352065c132ddc2abb"),
        chip(program(1), "vamh.04c", 0x2217_e9a0, b"b86ee89457d8a0cf828f1bed247f3b2c0c91b170"),
        chip(program(2), "vamh.05c", 0x3a05_b13c, b"14b58954bdff8dd699f867037a86f0bae8095e9d"),
        chip(program(3), "vamh.06c", 0x11d7_0a1c, b"e13c5afeb9cb64ec60d570b81d7fac4869c76d1d"),
        chip(program(4), "vamh.07c", 0xdb5a_8767, b"86274080e4423d09e10f2db56a4e685b32acfa18"),
        chip(program(5), "vamh.08c", 0x2a4f_d79b, b"ff0398db43ef849365ad88b9b57661db3a3b65c6"),
        chip(program(6), "vamh.09c", 0x1518_7632, b"81b7166334dc3c331673822c31581e0e7809b698"),
        chip(program(7), "vamh.10c", 0x192d_2d81, b"ea99f2ea3e28edfc203e967924500dad10abb43f"),
        chip(SECURITY, "dstlkh.key", 0xd748_cb77, b"748be38bbc766be8eebf6a60770801942ad502f2"),
    ],
    ..RomSetDef::empty("dstlkh")
};

// [1] cps2.cpp:4146-4178,12624.
#[rustfmt::skip]
pub static VAMPJ: RomSetDef = RomSetDef {
    parent: Some("dstlk"),
    entries: &[
        chip(program(0), "vamj.03a", 0xf55d_3722, b"e26bbcc47a2485914d567a6cf1cddd0f668689a1"),
        chip(program(1), "vamj.04b", 0x4d9c_43c4, b"2087090306646fed959d503ee75e24996ad95b88"),
        chip(program(2), "vamj.05a", 0x6c49_7e92, b"7c1ccdfd77fb50afe024c8402376daaeab641a24"),
        chip(program(3), "vamj.06a", 0xf1bb_ecb6, b"6adba89393e05f16f70b57085cabd6b4c20f53e8"),
        chip(program(4), "vamj.07a", 0x1067_ad84, b"5e4cc75cfdfd512b6230c656e7304262b5143aee"),
        chip(program(5), "vamj.08a", 0x4b89_f41f, b"bd78f33a6d448655eecf7448921d282b302fa4cb"),
        chip(program(6), "vamj.09a", 0xfc0a_4aac, b"a2c79eb4dc838c238e182a4da3567ac8db3488d8"),
        chip(program(7), "vamj.10a", 0x9270_c26b, b"c2a7e199a74c9f27704cf935483ebddc6da256a1"),
        chip(SECURITY, "vampj.key", 0x8418_cc6f, b"e7128ac94fc7c37a64e4640db08f1769215769e5"),
    ],
    ..RomSetDef::empty("vampj")
};

// [1] cps2.cpp:4180-4212,12625.
#[rustfmt::skip]
pub static VAMPJA: RomSetDef = RomSetDef {
    parent: Some("dstlk"),
    entries: &[
        chip(program(0), "vamj.03a", 0xf55d_3722, b"e26bbcc47a2485914d567a6cf1cddd0f668689a1"),
        chip(program(1), "vamj.04a", 0xfdcb_dae3, b"46a1251a2affbe13b200448cf77a455d840f3c9f"),
        chip(program(2), "vamj.05a", 0x6c49_7e92, b"7c1ccdfd77fb50afe024c8402376daaeab641a24"),
        chip(program(3), "vamj.06a", 0xf1bb_ecb6, b"6adba89393e05f16f70b57085cabd6b4c20f53e8"),
        chip(program(4), "vamj.07a", 0x1067_ad84, b"5e4cc75cfdfd512b6230c656e7304262b5143aee"),
        chip(program(5), "vamj.08a", 0x4b89_f41f, b"bd78f33a6d448655eecf7448921d282b302fa4cb"),
        chip(program(6), "vamj.09a", 0xfc0a_4aac, b"a2c79eb4dc838c238e182a4da3567ac8db3488d8"),
        chip(program(7), "vamj.10a", 0x9270_c26b, b"c2a7e199a74c9f27704cf935483ebddc6da256a1"),
        chip(SECURITY, "vampj.key", 0x8418_cc6f, b"e7128ac94fc7c37a64e4640db08f1769215769e5"),
    ],
    ..RomSetDef::empty("vampja")
};

// [1] cps2.cpp:4214-4246,12626.
#[rustfmt::skip]
pub static VAMPJR1: RomSetDef = RomSetDef {
    parent: Some("dstlk"),
    entries: &[
        chip(program(0), "vamj.03", 0x8895_bf77, b"7977dad8c4baf89f28668f54225233a8e759aa3e"),
        chip(program(1), "vamj.04", 0x5027_db3d, b"64bd09f2b5fd2435d8ec86f64543b640ab08f82f"),
        chip(program(2), "vamj.05", 0x97c6_6fdb, b"fe5c099dd29797aef28a247913f8931aa8ce6160"),
        chip(program(3), "vamj.06", 0x9b4c_3426, b"a527535e5d23c3d12bac7617fd5d8e15c2522bbd"),
        chip(program(4), "vamj.07", 0x303b_c4fd, b"2e3b687c725d389afa7c3e1fe8720a53d0f40269"),
        chip(program(5), "vamj.08", 0x3dea_3646, b"3b3f7105284a04b12b3de40633bc8f21a8d73f58"),
        chip(program(6), "vamj.09", 0xc119_a827, b"422864dda2a12621175350b8a130f970ed690719"),
        chip(program(7), "vamj.10", 0x4659_3b79, b"ff003cc80ed4f3cfaff722b43a09076828c9a9d7"),
        chip(SECURITY, "vampj.key", 0x8418_cc6f, b"e7128ac94fc7c37a64e4640db08f1769215769e5"),
    ],
    ..RomSetDef::empty("vampjr1")
};

// [1] cps2.cpp:6182-6214,12656.
#[rustfmt::skip]
pub static NWARR: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 4),
    entries: &[
        chip(program(0), "vphe.03f", 0xa922_c44f, b"aa06c7ee9b9878d999a21201f4ff3134cef1fff0"),
        chip(program(1), "vphe.04c", 0x7312_d890, b"8cf2ff6eb2c13e308e65d7ac7a5f9664c44170df"),
        chip(program(2), "vphe.05d", 0xcde8_b506, b"1c4f7fa6799be1aa444ed31464cddb79fee22928"),
        chip(program(3), "vphe.06c", 0xbe99_e7d0, b"863c713ba7b6120a50835ee7a0153021fbbcef81"),
        chip(program(4), "vphe.07b", 0x69e0_e60c, b"8b9b7280dfbbb45a875d78d40703503ffce663bb"),
        chip(program(5), "vphe.08b", 0xd95a_3849, b"9ec77670fb83cf9beba95439b709c138e800bcc8"),
        chip(program(6), "vphe.09b", 0x9882_561c, b"cc6d4a50819cd4e6b8c39c60e7c8ce46ba0f05d8"),
        chip(program(7), "vphe.10b", 0x976f_a62f, b"ede8cb58365795f7068f3be52639383e226cf751"),
        chip(SECURITY, "nwarr.key", 0x618a_13ca, b"b22762b9e85f0e70e0ec4833bcca7c5b6b902c4c"),
        chip(Z80, "vph.01", 0x5045_dcac, b"fd1a6586fbdd48a707df1fa52309b4cf50e3cc4c"),
        BANKS,
        chip(EXTRA, "vph.02", 0x86b6_0e59, b"197d07ced8b9850729c83fa59b7afc283500bdee"),
        chip(pcm(0, 2), "vph.11m", 0xe183_7d33, b"e3cb69f64767bacbec7286d0b4cd0ce7a0ba13d8"),
        chip(pcm(1, 2), "vph.12m", 0xfbd3_cd90, b"4813c25802ad71b77ca04fd8f3a86344f99f0d6a"),
        chip(words(0, 0, 4096), "vph.13m", 0xc51b_af99, b"2fb6642908e542e404391eb17392f8270e87bf48"),
        chip(words(0, 1, 4096), "vph.15m", 0x3ce8_3c77, b"93369b23c6d7d834297434691bb047ee3dd9539c"),
        chip(words(0, 2, 4096), "vph.17m", 0x4f24_08e0, b"cd49c6b3c7e6470c6058f98ccc5210b052bb13e2"),
        chip(words(0, 3, 4096), "vph.19m", 0x9ff6_0250, b"d69ba4dc6bd37d003245f0cf3211d6e2623005b8"),
        chip(words(16, 0, 4096), "vph.14m", 0x7a0e_1add, b"6b28a91bd59bba97886fdea30116a5b1071109ed"),
        chip(words(16, 1, 4096), "vph.16m", 0x2f41_ca75, b"f4a67e60b62001e6fe75cb05b9c81040a8a09f54"),
        chip(words(16, 2, 4096), "vph.18m", 0x6449_8eed, b"d64e54a9ad1cbb927b7bac2eb16e1487834c5706"),
        chip(words(16, 3, 4096), "vph.20m", 0x17f2_433f, b"0cbf8c96f92016fefb4a9c668ce5fd260342d712"),
    ],
    ..RomSetDef::empty("nwarr")
};

// [1] cps2.cpp:6216-6248,12657.
#[rustfmt::skip]
pub static NWARRU: RomSetDef = RomSetDef {
    parent: Some("nwarr"),
    entries: &[
        chip(program(0), "vphu.03f", 0x85d6_a359, b"38f4bb5cf2e1e82ce9673b911329fdc8220ce0dc"),
        chip(program(1), "vphu.04c", 0xcb7f_ce77, b"85a8c8b1c71df0eee5f23e0bf28b2d95af2ce830"),
        chip(program(2), "vphu.05e", 0xe08f_2bba, b"0f6d01a3b05085df23ead4c09c5363a1587b527e"),
        chip(program(3), "vphu.06c", 0x08c0_4cdb, b"b78d87631a13c26cc1580d2ecc0d137105c23f0a"),
        chip(program(4), "vphu.07b", 0xb5a5_ab19, b"f7b35b8cba81f88a6bdfea7e2dc12eca480c276c"),
        chip(program(5), "vphu.08b", 0x51bb_20fb, b"a98c569dd45b4bd2275f9bd1df060d6eaead53df"),
        chip(program(6), "vphu.09b", 0x41a6_4205, b"1f5af658b7c3fb09cab3dd10d6dc433a0605f81a"),
        chip(program(7), "vphu.10b", 0x2b1d_43ae, b"fa9a456fe92783c7cb93ca231b24387cf56644d7"),
        chip(SECURITY, "nwarru.key", 0x1c59_3f9b, b"77a91d9a223238ce80e20eb7b385994fc414eee9"),
    ],
    ..RomSetDef::empty("nwarru")
};

// [1] cps2.cpp:6250-6282,12658.
#[rustfmt::skip]
pub static NWARRH: RomSetDef = RomSetDef {
    parent: Some("nwarr"),
    entries: &[
        chip(program(0), "vphh.03d", 0x6029_c7be, b"687c382d02d18ef5781c9d928e74f161461c2641"),
        chip(program(1), "vphh.04a", 0xd266_25ee, b"2b415a28ee39949a1e80e7e65b89f3d707bdfae7"),
        chip(program(2), "vphh.05c", 0x73ee_0b8a, b"d31ccb2cbc6133972f6dc76f0a40154368953625"),
        chip(program(3), "vphh.06a", 0xa5b3_a50a, b"de382ab707eeb4ec7ffbc637611296ee35acdce1"),
        chip(program(4), "vphh.07", 0x5fc2_bdc1, b"5936f2d3eb6becefa3ede98107eb03723555cc22"),
        chip(program(5), "vphh.08", 0xe655_88d9, b"4b15009d5aa2d91736af1ee7c52d6b49cc696724"),
        chip(program(6), "vphh.09", 0xa2ce_6d63, b"52aed61d0c7a6191016f1ec4b0a4372fbf55bf49"),
        chip(program(7), "vphh.10", 0xe2f4_f4b9, b"8d3e857ccd4654d2801ce6830c0d556a81c4d433"),
        chip(SECURITY, "nwarrh.key", 0x5fb1_6b23, b"c383c1df3deb8ca9d3b7677fbaa85424a18c8115"),
    ],
    ..RomSetDef::empty("nwarrh")
};

// [1] cps2.cpp:6284-6316,12659.
#[rustfmt::skip]
pub static NWARRB: RomSetDef = RomSetDef {
    parent: Some("nwarr"),
    entries: &[
        chip(program(0), "vphb.03d", 0x3a42_6d3f, b"76d7c39c901aa768bb1600179509752d1fc0d558"),
        chip(program(1), "vphb.04a", 0x51c4_bb2f, b"c885813ff13bfd251accf38da1bc0bd9c526e4c5"),
        chip(program(2), "vphb.05c", 0xac44_d997, b"b28e55d83a33e885125f2def76259d0ab21b0f9b"),
        chip(program(3), "vphb.06a", 0x5072_a5fe, b"78b3f2ef8bc16441d0d977dbec2246c9f9b28dbc"),
        chip(program(4), "vphb.07", 0x9b35_5192, b"10b5542fcc0af936868af9abf70d3303be543f21"),
        chip(program(5), "vphb.08", 0x4222_0f84, b"f6ef52b1dff86c25852aa05be4a5b39995c26dd7"),
        chip(program(6), "vphb.09", 0x029e_015d, b"441d0ea36484cbffe783cb0a1133537c09783022"),
        chip(program(7), "vphb.10", 0x37b3_ce37, b"5919b44415e4d5b242fcdd69efd0ab1722e4da8c"),
        chip(SECURITY, "nwarrb.key", 0x4ffc_0a54, b"632c0e2ac666a97bb5d8ac596cde8dd0bbfe303b"),
    ],
    ..RomSetDef::empty("nwarrb")
};

// [1] cps2.cpp:6318-6350,12660.
#[rustfmt::skip]
pub static NWARRA: RomSetDef = RomSetDef {
    parent: Some("nwarr"),
    entries: &[
        chip(program(0), "vpha.03b", 0x0a70_cdd6, b"08d3f3892bfc8e741c59071150e6c3a8bf5ffbef"),
        chip(program(1), "vpha.04b", 0x70ce_62e4, b"8bc9066071585805b6420bcc40eb03e641e3f027"),
        chip(program(2), "vpha.05b", 0x5692_a03f, b"7c2ba1022ee4045d985477a6c9026140b7809234"),
        chip(program(3), "vpha.06b", 0xb810_fe66, b"787198f546a0d3dbf0f2d54a4328aaaf4e3cdcae"),
        chip(program(4), "vpha.07b", 0x1be2_64f3, b"b08d0771963e6b8c1a2d32e6db3edd9bffea39e1"),
        chip(program(5), "vpha.08b", 0x86f1_ed52, b"95095ef7037cf5f90f00b15f224e4b35e3ea675e"),
        chip(program(6), "vpha.09b", 0x7e96_bd0a, b"f7750209b157a405710c0797e9eb30f980db582d"),
        chip(program(7), "vpha.10b", 0x58bc_e2fd, b"2df1460cb349d64ca84fd3372a9a64b6cdbe078f"),
        chip(SECURITY, "nwarra.key", 0x9baf_ff67, b"e8856b4e60a9e42bd5126323ad4f70f6a88b6f4c"),
    ],
    ..RomSetDef::empty("nwarra")
};

// [1] cps2.cpp:6352-6384,12661.
#[rustfmt::skip]
pub static VHUNTJ: RomSetDef = RomSetDef {
    parent: Some("nwarr"),
    entries: &[
        chip(program(0), "vphj.03f", 0x3de2_e333, b"2f9f756c5c91646625d70debd5b19b8dbd13a62f"),
        chip(program(1), "vphj.04c", 0xc95c_f304, b"0544ab9d0f398b558e1119d94885058ad4a7d929"),
        chip(program(2), "vphj.05d", 0x50de_5ddd, b"2bcc6c254ead06e9ea0a9ae4348195d3d55de277"),
        chip(program(3), "vphj.06c", 0xac3b_d3d5, b"c0aa04c43dba2876d97d95fffd4766a28193b300"),
        chip(program(4), "vphj.07b", 0x0761_309f, b"7c6f9ec4d93ea9dbd634142558baaaf170cd4c76"),
        chip(program(5), "vphj.08b", 0x5a5c_2bf5, b"296c6a5a0062b58bc71a297bc8b27eea099c8518"),
        chip(program(6), "vphj.09b", 0x823d_6d99, b"17be75b2ebfbf60a2141aef67c386454d23565f2"),
        chip(program(7), "vphj.10b", 0x32c7_d8f0, b"47075fa80ceff6adfa6cc58dbe32ed4ee01ba4fc"),
        chip(SECURITY, "vhuntj.key", 0x7285_4f68, b"657a4484c40a8b583abd74a8c7f0524ec6199dd2"),
    ],
    ..RomSetDef::empty("vhuntj")
};

// [1] cps2.cpp:6386-6418,12662.
#[rustfmt::skip]
pub static VHUNTJR1S: RomSetDef = RomSetDef {
    parent: Some("nwarr"),
    entries: &[
        chip(program(0), "vphjstop.03b", 0x9c4e_6191, b"a247beae3400583d5bf950b7c856befef45d3ad6"),
        chip(program(1), "vphj.04c", 0xc95c_f304, b"0544ab9d0f398b558e1119d94885058ad4a7d929"),
        chip(program(2), "vphj.05d", 0x50de_5ddd, b"2bcc6c254ead06e9ea0a9ae4348195d3d55de277"),
        chip(program(3), "vphj.06c", 0xac3b_d3d5, b"c0aa04c43dba2876d97d95fffd4766a28193b300"),
        chip(program(4), "vphj.07b", 0x0761_309f, b"7c6f9ec4d93ea9dbd634142558baaaf170cd4c76"),
        chip(program(5), "vphj.08b", 0x5a5c_2bf5, b"296c6a5a0062b58bc71a297bc8b27eea099c8518"),
        chip(program(6), "vphj.09b", 0x823d_6d99, b"17be75b2ebfbf60a2141aef67c386454d23565f2"),
        chip(program(7), "vphj.10b", 0x32c7_d8f0, b"47075fa80ceff6adfa6cc58dbe32ed4ee01ba4fc"),
        chip(SECURITY, "vhuntj.key", 0x7285_4f68, b"657a4484c40a8b583abd74a8c7f0524ec6199dd2"),
    ],
    ..RomSetDef::empty("vhuntjr1s")
};

// [1] cps2.cpp:6420-6452,12663.
#[rustfmt::skip]
pub static VHUNTJR1: RomSetDef = RomSetDef {
    parent: Some("nwarr"),
    entries: &[
        chip(program(0), "vphj.03c", 0x606b_682a, b"dd5c1b90a050e344b4f29fc468cfbd92aa392edf"),
        chip(program(1), "vphj.04b", 0xa3b4_0393, b"04929e24c14b40f55745e02f07ff6af61739a8b4"),
        chip(program(2), "vphj.05b", 0xfccd_5558, b"a4d0f4cad7666e61c11e2571850df79b48332f28"),
        chip(program(3), "vphj.06b", 0x07e1_0a73, b"d3f4f8d52dc3230fb3e8986adb2f00909782160a"),
        chip(program(4), "vphj.07b", 0x0761_309f, b"7c6f9ec4d93ea9dbd634142558baaaf170cd4c76"),
        chip(program(5), "vphj.08b", 0x5a5c_2bf5, b"296c6a5a0062b58bc71a297bc8b27eea099c8518"),
        chip(program(6), "vphj.09b", 0x823d_6d99, b"17be75b2ebfbf60a2141aef67c386454d23565f2"),
        chip(program(7), "vphj.10b", 0x32c7_d8f0, b"47075fa80ceff6adfa6cc58dbe32ed4ee01ba4fc"),
        chip(SECURITY, "vhuntj.key", 0x7285_4f68, b"657a4484c40a8b583abd74a8c7f0524ec6199dd2"),
    ],
    ..RomSetDef::empty("vhuntjr1")
};

// [1] cps2.cpp:6454-6486,12664.
#[rustfmt::skip]
pub static VHUNTJR2: RomSetDef = RomSetDef {
    parent: Some("nwarr"),
    entries: &[
        chip(program(0), "vphj.03b", 0x679c_3fa9, b"25c3f595e4d93c16ac483e4f9ba20ad714ecf4ef"),
        chip(program(1), "vphj.04a", 0xeb6e_71e4, b"7a7cd34f7a70d87b817c0a4242844103db3e9f66"),
        chip(program(2), "vphj.05a", 0xeaf6_34ea, b"d46cb9d5172bb626396354ff2742d4394f0816f1"),
        chip(program(3), "vphj.06a", 0xb70c_c6be, b"02fc8070bb75a2075de01b891249e6891687440a"),
        chip(program(4), "vphj.07a", 0x46ab_907d, b"18215ff19e2b0c6505b5b5dfe24ef09fc8539ae5"),
        chip(program(5), "vphj.08a", 0x1c00_355e, b"72b94b6c5a10ecd11169048d991bcb7550968cc9"),
        chip(program(6), "vphj.09a", 0x026e_6f82, b"4dffda5e2bcd2fbc9084782e9a79ebd2be1338e7"),
        chip(program(7), "vphj.10a", 0xaadf_b3ea, b"f42b76a98f657ba67aee69025476e8114acce4c5"),
        chip(SECURITY, "vhuntj.key", 0x7285_4f68, b"657a4484c40a8b583abd74a8c7f0524ec6199dd2"),
    ],
    ..RomSetDef::empty("vhuntjr2")
};

// [1] cps2.cpp:9674-9706,12761.
#[rustfmt::skip]
pub static VSAVU: RomSetDef = RomSetDef {
    parent: Some("vsav"),
    entries: &[
        chip(program(0), "vm3u.03d", 0x1f29_5274, b"c926d8af4fccee5104507ee0196b05dcd419ee20"),
        chip(program(1), "vm3u.04d", 0xc46a_df81, b"85ffb9b3282874d6ce9318a88429666e98f67cea"),
        chip(SECURITY, "vsavu.key", 0xff21_b9d7, b"214ea9a3bbb8e1c133f77844dbe7a4dea94e35e1"),
    ],
    ..RomSetDef::empty("vsavu")
};

// [1] cps2.cpp:9708-9740,12762.
#[rustfmt::skip]
pub static VSAVJ: RomSetDef = RomSetDef {
    parent: Some("vsav"),
    entries: &[
        chip(program(0), "vm3j.03d", 0x2a2e_74a4, b"e9e7bce3c2ad0c9eebcbcd5139979d1fa19187ad"),
        chip(program(1), "vm3j.04d", 0x1c24_27bc, b"9047ac0ccd875d91a8ceafdf1ccf9d21c4c71644"),
        chip(program(2), "vm3j.05a", 0x95ce_88d5, b"ba5e64c2551d97a71d2f4d7a78663aede4b722e8"),
        chip(program(3), "vm3j.06b", 0x2c42_97e0, b"3a7103456ba3937f63c28dd42020cac1955b5741"),
        chip(program(4), "vm3j.07b", 0xa38a_aae7, b"0a5719eb2b0bbde955f605b1057ed6a8eb54ad80"),
        chip(program(5), "vm3j.08a", 0x5773_e5c9, b"551afc5d921f9ef1fe928ca83d072b6a6105ab0e"),
        chip(program(6), "vm3j.09b", 0xd064_f8b9, b"09f77f7b466c147a5d894a4ec3b40bd068dfab26"),
        chip(program(7), "vm3j.10b", 0x4345_18e9, b"ce1c8557a9e6c5451ab41a96f01b0cd4ba02ea3e"),
        chip(SECURITY, "vsavj.key", 0x36d2_8ab8, b"7de11dbe4a7ea0e8b68ab332f80e32cb6c1bf48e"),
    ],
    ..RomSetDef::empty("vsavj")
};

// [1] cps2.cpp:9742-9774,12763.
#[rustfmt::skip]
pub static VSAVA: RomSetDef = RomSetDef {
    parent: Some("vsav"),
    entries: &[
        chip(program(0), "vm3a.03d", 0x44c1_198f, b"35714b2f6ebeafea93be6467b5b22ea41b9f3826"),
        chip(program(1), "vm3a.04d", 0x2218_b781, b"5dd28cc1b70b2953fbd4d5fd14abeeb3b83b193e"),
        chip(SECURITY, "vsava.key", 0x8a35_20f4, b"3865972f2400b035ac71b8144b0437bade8dde22"),
    ],
    ..RomSetDef::empty("vsava")
};

// [1] cps2.cpp:9776-9808,12764.
#[rustfmt::skip]
pub static VSAVH: RomSetDef = RomSetDef {
    parent: Some("vsav"),
    entries: &[
        chip(program(0), "vm3h.03a", 0x7cc6_2df8, b"716ad31f0e253868a5b1b89943ddc980f130d5b7"),
        chip(program(1), "vm3h.04d", 0xd716_f3b5, b"7900440071eafa4d1559b1fa8faefaa0588a65d5"),
        chip(SECURITY, "vsavh.key", 0xa7dd_6409, b"5c60390e540ea538b1cd0b31635a8ffa1844fa24"),
    ],
    ..RomSetDef::empty("vsavh")
};

// [1] cps2.cpp:9810-9842,12765.
#[rustfmt::skip]
pub static VSAVB: RomSetDef = RomSetDef {
    parent: Some("vsav"),
    entries: &[
        chip(program(0), "vm3b.03d", 0x22ff_ba4b, b"2c214c43115fc0978d5ebb814a19b8ee23faab3f"),
        chip(program(1), "vm3b.04d", 0x8862_4909, b"052c8f49ac3bc3d231cfea38c5bad89c3380834e"),
        chip(SECURITY, "vsavb.key", 0x5274_e635, b"4a36bc9cc4497bdfaecf7dd638b5deace131c111"),
    ],
    ..RomSetDef::empty("vsavb")
};

// [1] cps2.cpp:9572-9604,12787.
#[rustfmt::skip]
pub static VHUNT2: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 8),
    entries: &[
        chip(program(0), "vh2j.03a", 0x9ae8_f186, b"f4e3a1b6ae823737d3b18561469f206921b48587"),
        chip(program(1), "vh2j.04a", 0xe2fa_bf53, b"78c53f8e984b00245486b751515248879df77437"),
        chip(program(2), "vh2j.05", 0xde34_f624, b"60bbbd1765e76839b01c38765da2368c5188ec61"),
        chip(program(3), "vh2j.06", 0x6a3b_9897, b"4f3b37004db8a3d3dde709b51c94c392615134b5"),
        chip(program(4), "vh2j.07", 0xb021_c029, b"de4299197600608e83fe50775e3f352f5add844d"),
        chip(program(5), "vh2j.08", 0xac87_3dff, b"ad9a085b8403801035683b6f63eee33daf4e97ae"),
        chip(program(6), "vh2j.09", 0xeaef_ce9c, b"d842a824f0d0adc13a86f780084164c1273c45a4"),
        chip(program(7), "vh2j.10", 0x1173_0952, b"2966b80b99ab065614a6ddb546110f482b998e32"),
        chip(SECURITY, "vhunt2.key", 0x6130_6b20, b"f72cf44837f6d934dd6bc877c3c98db388e72a67"),
        chip(Z80, "vh2.01", 0x67b9_f779, b"3994c65f888004b56ea9f478b1feaa81e306347e"),
        BANKS,
        chip(EXTRA, "vh2.02", 0xaaf1_5fcb, b"6f61daa162c835165a8aabaf1d0ea8816fbfbd40"),
        chip(pcm(0, 4), "vh2.11m", 0x3892_2efd, b"8cfb36bdce3a524d0a81fec12ca0cba82222fa30"),
        chip(pcm(1, 4), "vh2.12m", 0x6e24_30af, b"b475faf943bec4171ba0130f287e1948743ca273"),
        chip(words(0, 0, 4096), "vh2.13m", 0x3b02_ddaa, b"a73b0554afbfc7ace41bdf8e6cafd4c1ef0b0a08"),
        chip(words(0, 1, 4096), "vh2.15m", 0x4e40_de66, b"e8b80eadffad6070aa04c8ab426311c44e7c5507"),
        chip(words(0, 2, 4096), "vh2.17m", 0xb31d_00c9, b"7e7be64690663f52d10c8946aabec4250c8a8740"),
        chip(words(0, 3, 4096), "vh2.19m", 0x149b_e3ab, b"afc8e96e6aa3cf1db6dfd8075030a6c50b4419a9"),
        chip(words(16, 0, 4096), "vh2.14m", 0xcd09_bd63, b"e582b20a948ae54f52590496051688dbfae2bc9c"),
        chip(words(16, 1, 4096), "vh2.16m", 0xe018_2c15, b"a924d53ab39f4d85173bdb92a197dde2db0dc3f7"),
        chip(words(16, 2, 4096), "vh2.18m", 0x778d_c4f6, b"8d0cd1c387b4b6ac7f92bb2e5a25983856328cdc"),
        chip(words(16, 3, 4096), "vh2.20m", 0x605d_9d1d, b"99bc27557741527ca678d7b6307164bc04ebedc6"),
    ],
    ..RomSetDef::empty("vhunt2")
};

// [1] cps2.cpp:9606-9638,12788.
#[rustfmt::skip]
pub static VHUNT2R1: RomSetDef = RomSetDef {
    parent: Some("vhunt2"),
    entries: &[
        chip(program(0), "vh2j.03", 0x1a5f_eb13, b"a6dd6af2601e2da14032bcbf17e9f79c7a4ba2db"),
        chip(program(1), "vh2j.04", 0x4346_11a5, b"ee093017405db6c16bfee3fe446bae659c6accc2"),
    ],
    ..RomSetDef::empty("vhunt2r1")
};

// [1] cps2.cpp:9844-9876,12789.
#[rustfmt::skip]
pub static VSAV2: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 8),
    entries: &[
        chip(program(0), "vs2j.03", 0x89fd_86b4, b"a52f40618d7f12f1df5862ad8e15fea60bef22a2"),
        chip(program(1), "vs2j.04", 0x107c_091b, b"bf5c2e4339e1a66b3c819900cc9b723a537adf6b"),
        chip(program(2), "vs2j.05", 0x6197_9638, b"4d5625a9a06926c1a42c8f6e3a4c943f17750ec2"),
        chip(program(3), "vs2j.06", 0xf37c_5bc2, b"d8c1040a6ee6b9fc677a6a32b99bf02b6a707812"),
        chip(program(4), "vs2j.07", 0x8f88_5809, b"69dac07e1f483b6478f792d20a137d6a081fbea3"),
        chip(program(5), "vs2j.08", 0x2018_c120, b"de1184ab771c6f075cdefa744a28b09f78d91643"),
        chip(program(6), "vs2j.09", 0xfac3_c217, b"0e9dd54e401e6d7c4fe81107ffd27e42ca810fcb"),
        chip(program(7), "vs2j.10", 0xeb49_0213, b"bf0416df66a33c7a4678ab4a047de334dfd3b31e"),
        chip(SECURITY, "vsav2.key", 0x2890_28ce, b"35779f0284dc15591493c8ec75ecda801148f3e0"),
        chip(Z80, "vs2.01", 0x3519_0139, b"07f8e53ea398461de5dcda9814dde7c09faf9f65"),
        BANKS,
        chip(EXTRA, "vs2.02", 0xc32d_ba09, b"1fe337ff334fab79847f9677ba0e168e93daa1c8"),
        chip(pcm(0, 4), "vs2.11m", 0xd67e_47b7, b"15a3f6779eccb10551ed94edf7e6e406a79b3de7"),
        chip(pcm(1, 4), "vs2.12m", 0x6d02_0a14, b"e98f862fac1e357c90949768bb2646263d9981a0"),
        chip(words(0, 0, 4096), "vs2.13m", 0x5c85_2f52, b"528ce7fc9a0451e2e2d221dbf5e4a5796584e053"),
        chip(words(0, 1, 4096), "vs2.15m", 0xa20f_58af, b"e873ad3e0fc8a06a5029113faf991f5c1b765316"),
        chip(words(0, 2, 4096), "vs2.17m", 0x39db_59ad, b"da94f1529da82a6bf2129f51548412e1ab2b001a"),
        chip(words(0, 3, 4096), "vs2.19m", 0x00c7_63a7, b"0ff528e12e255ebf699101ac71f05b1f6bef7165"),
        chip(words(16, 0, 4096), "vs2.14m", 0xcd09_bd63, b"e582b20a948ae54f52590496051688dbfae2bc9c"),
        chip(words(16, 1, 4096), "vs2.16m", 0xe018_2c15, b"a924d53ab39f4d85173bdb92a197dde2db0dc3f7"),
        chip(words(16, 2, 4096), "vs2.18m", 0x778d_c4f6, b"8d0cd1c387b4b6ac7f92bb2e5a25983856328cdc"),
        chip(words(16, 3, 4096), "vs2.20m", 0x605d_9d1d, b"99bc27557741527ca678d7b6307164bc04ebedc6"),
    ],
    ..RomSetDef::empty("vsav2")
};

// [1] cps2.cpp:11843-11875,12869.
#[rustfmt::skip]
pub static DSTLKU1D: RomSetDef = RomSetDef {
    parent: Some("dstlk"),
    entries: &[
        chip(program(0), "vamud.03a", 0x47b7_a680, b"ea51d784f1ed49b70aa8addce987a7c09a5c653c"),
        chip(program(1), "vamud.04a", 0x3b7a_4939, b"020f9768f4d3afb193b1d5a824674f7fb3434369"),
        chip(program(2), "vamu.05a", 0x673e_d50a, b"7dff27dba1da55a18eb459e4a2d679cf699f2804"),
        chip(program(3), "vamu.06a", 0xf237_7be7, b"4520d44f94a03bd40c27062344e56ba8718c2fb8"),
        chip(program(4), "vamu.07a", 0xd8f4_98c4, b"569d9c309e9d95d2501a7c0a2c1291b49320d767"),
        chip(program(5), "vamu.08a", 0xe6a8_a1a0, b"adf621e12623a2af4dbf0858a8fa3816e7c7073b"),
        chip(program(6), "vamud.09a", 0x8b33_3a19, b"5274510491433ac4a0ba3a0a120e95205d291ffe"),
        chip(program(7), "vamu.10a", 0xc1a3_d9be, b"82b4ce3325a7ecf3a60dd781f9b224fdde8daa65"),
        PHOENIX,
    ],
    ..RomSetDef::empty("dstlku1d")
};

// [1] cps2.cpp:11491-11526,12877.
#[rustfmt::skip]
pub static NWARRUD: RomSetDef = RomSetDef {
    parent: Some("nwarr"),
    entries: &[
        chip(program(0), "vphud.03f", 0x20d4_d5a8, b"420396c77a9f77feaba4be2e0faaab995842fb57"),
        chip(program(1), "vphud.04c", 0x61be_9b42, b"679381f279f51f28fdc4c4dbefabe6139855303b"),
        chip(program(2), "vphud.05e", 0x1ba9_06d8, b"9e1db8af4070c68f25b8fb898e9d29a97f775e4c"),
        chip(program(3), "vphu.06c", 0x08c0_4cdb, b"b78d87631a13c26cc1580d2ecc0d137105c23f0a"),
        chip(program(4), "vphu.07b", 0xb5a5_ab19, b"f7b35b8cba81f88a6bdfea7e2dc12eca480c276c"),
        chip(program(5), "vphu.08b", 0x51bb_20fb, b"a98c569dd45b4bd2275f9bd1df060d6eaead53df"),
        chip(program(6), "vphu.09b", 0x41a6_4205, b"1f5af658b7c3fb09cab3dd10d6dc433a0605f81a"),
        chip(program(7), "vphud.10b", 0x9619_adad, b"abbbe28659c031f34be23a38950d9b56f7f7ca86"),
        PHOENIX,
    ],
    ..RomSetDef::empty("nwarrud")
};

// [1] cps2.cpp:11731-11766,12893.
#[rustfmt::skip]
pub static VSAVD: RomSetDef = RomSetDef {
    parent: Some("vsav"),
    entries: &[
        chip(program(0), "vm3ed.03d", 0x97d8_05e3, b"394398fbeb0b375a79cefb48c57d14b330311247"),
        chip(program(1), "vm3ed.04d", 0x5e07_fdce, b"897d1c10fb0de2a62360d9b43cb78faaa9976eb9"),
        PHOENIX,
    ],
    ..RomSetDef::empty("vsavd")
};

// [1] cps2.cpp:12223-12255,12894.
#[rustfmt::skip]
pub static VHUNT2D: RomSetDef = RomSetDef {
    parent: Some("vhunt2"),
    entries: &[
        chip(program(0), "vh2j_d.03a", 0x696e_0157, b"a5c8c7e389f76952ce40ce5792eddb185dd76c41"),
        chip(program(1), "vh2j_d.04a", 0xced9_bba3, b"ef7be9d39ae93ffde7d940736de9711a24585ef4"),
        PHOENIX,
    ],
    ..RomSetDef::empty("vhunt2d")
};

// [1] cps2.cpp:12257-12289,12895.
#[rustfmt::skip]
pub static VSAV2D: RomSetDef = RomSetDef {
    parent: Some("vsav2"),
    entries: &[
        chip(program(0), "vs2j_d.03", 0x5086_5f7b, b"30914bde1caec55847f28167bfb48bc4473a376c"),
        chip(program(1), "vs2j_d.04", 0xc3bf_f0e3, b"5b81dfdc3bf4e78a9d023cd8c753ce0839c0e175"),
        PHOENIX,
    ],
    ..RomSetDef::empty("vsav2d")
};

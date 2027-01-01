// SPDX-License-Identifier: MPL-2.0
//! Marvel cabinets: X-Men, Super Heroes and the versus line.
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

// [1] cps2.cpp:9878-9910,12642.
#[rustfmt::skip]
pub static XMCOTA: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 4),
    entries: &[
        chip(program(0), "xmne.03f", 0x5a72_6d13, b"046d068f1f3c3d2a0b73df5b1f69a6afdde8d030"),
        chip(program(1), "xmne.04f", 0x06a8_3f3a, b"2f30de88fccb104bfd038310483a63de7bee4b94"),
        chip(program(2), "xmne.05b", 0x87b0_ed0f, b"f4d78fdd9fcf864e909d9a2bb351b49a5f8ec7a0"),
        chip(program(3), "xmn.06a", 0x1b86_a328, b"2469cd705139ee9f1142e6e379e68d0c9675b37e"),
        chip(program(4), "xmn.07a", 0x2c14_2a44, b"7624875f9c39b361fc83e52e87e0fd5e96279713"),
        chip(program(5), "xmn.08a", 0xf712_d44f, b"0d18d4a4eacad94a66beca6ec509ac7f690c6882"),
        chip(program(6), "xmn.09a", 0x9241_cae8, b"bb6980abf25aaf3eb14e230ca6942f3e2ab2c660"),
        chip(program(7), "xmne.10b", 0xcb36_b0a4, b"f21e3f2da405dfe43843ad32d381ea51f5d2fdd7"),
        chip(SECURITY, "xmcota.key", 0x6665_bbfb, b"beb8ac662ac901edf1a0e8a7999c24df64b8d219"),
        chip(Z80, "xmn.01a", 0x40f4_79ea, b"f29e15f537675305264ae2138a0a537fb9e2008b"),
        BANKS,
        chip(EXTRA, "xmn.02a", 0x39d9_b5ad, b"af502debfd36100d4fc971ed25fdf9d7121d6f18"),
        chip(pcm(0, 2), "xmn.11m", 0xc848_a6bc, b"ac8ac564d3c43225822f8bc330eba9f35b24b0a4"),
        chip(pcm(1, 2), "xmn.12m", 0x729c_188f, b"3279774ad8aebbcf0fc779cdfcbe21044dd192ad"),
        chip(words(0, 0, 4096), "xmn.13m", 0xbf4d_f073, b"4d2740c3a827f0ec2cf75ad99c65e393c6a11c23"),
        chip(words(0, 1, 4096), "xmn.15m", 0x4d7e_4cef, b"50b8797b8099a8d76ad063ba1201a13dbb88ae3a"),
        chip(words(0, 2, 4096), "xmn.17m", 0x513e_ea17, b"a497477ad9ac13180911d8745ef6ee1955c0b877"),
        chip(words(0, 3, 4096), "xmn.19m", 0xd238_97fc, b"1e31627999736652252164d32662779a1ac6ca29"),
        chip(words(16, 0, 4096), "xmn.14m", 0x7782_37b7, b"89a759ec383518ec52f5059d10ec342f2247aa20"),
        chip(words(16, 1, 4096), "xmn.16m", 0x67b3_6948, b"692fb6e4096b880aa22996d554b160f664bbd907"),
        chip(words(16, 2, 4096), "xmn.18m", 0x015a_7c4c, b"cccc95dafd076a1a9fa004710006149c42d058ba"),
        chip(words(16, 3, 4096), "xmn.20m", 0x9dde_2758, b"17ba259cad03c7b5d56c0a5eda9ab53521665729"),
    ],
    ..RomSetDef::empty("xmcota")
};

// [1] cps2.cpp:9912-9944,12643.
#[rustfmt::skip]
pub static XMCOTAR1: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmne.03e", 0xa9a0_9b09, b"e316f443d393139894592dbb1b676f3a2385ed14"),
        chip(program(1), "xmne.04e", 0x52fa_2106, b"6904eef0fb11e44046e160a1c0ff6ea48337f630"),
        chip(program(2), "xmn.05a", 0xac0d_7759, b"650d4474b13f16af7910a0f721fcda2ddb2414fd"),
        chip(program(7), "xmn.10a", 0x53c0_eab9, b"e3b1ec1fd517735f7801cfebb257c43185c6d3fb"),
    ],
    ..RomSetDef::empty("xmcotar1")
};

// [1] cps2.cpp:9946-9978,12644.
#[rustfmt::skip]
pub static XMCOTAU: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmnu.03e", 0x0baf_eb0e, b"170c819bd7ffafefb9b2a587509bdf2c0415474b"),
        chip(program(1), "xmnu.04e", 0xc29b_dae3, b"c605a4fd90336459c7b24cd7b2b243eef10f6407"),
        chip(program(2), "xmn.05a", 0xac0d_7759, b"650d4474b13f16af7910a0f721fcda2ddb2414fd"),
        chip(program(7), "xmn.10a", 0x53c0_eab9, b"e3b1ec1fd517735f7801cfebb257c43185c6d3fb"),
        chip(SECURITY, "xmcotau.key", 0x623d_3357, b"27e8209e5a0917b127f0e65c53e95c28d78e7a0e"),
    ],
    ..RomSetDef::empty("xmcotau")
};

// [1] cps2.cpp:10320-10352,12645.
#[rustfmt::skip]
pub static XMCOTAB: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmnb.03c", 0xab48_bcb0, b"856168752cdd4d248eb43b2794e989a3409dc8b0"),
        chip(program(1), "xmnb.04c", 0x8d8f_cbb1, b"f98712374006d44e6121abc65ba2c78c5ebf6de5"),
        chip(SECURITY, "xmcotab.key", 0xbb70_f10f, b"99f9d1eccd81c906b6adb08b5f1547636e649298"),
    ],
    ..RomSetDef::empty("xmcotab")
};

// [1] cps2.cpp:9980-10012,12646.
#[rustfmt::skip]
pub static XMCOTAH: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmnh.03f", 0xe4b8_5a90, b"1eaf94ce42438eea45cd5c813f2859abf258dd3a"),
        chip(program(1), "xmnh.04f", 0x7dfe_1406, b"4ddc0a8947d78ce587220f8188c8a8f00c7372c4"),
        chip(program(2), "xmnh.05b", 0x87b0_ed0f, b"f4d78fdd9fcf864e909d9a2bb351b49a5f8ec7a0"),
        chip(program(7), "xmnh.10b", 0xcb36_b0a4, b"f21e3f2da405dfe43843ad32d381ea51f5d2fdd7"),
        chip(SECURITY, "xmcotah.key", 0xc9a4_5a5a, b"6af21fe3c46133da9e0854375ff7ab2eaec64ce3"),
    ],
    ..RomSetDef::empty("xmcotah")
};

// [1] cps2.cpp:10014-10046,12647.
#[rustfmt::skip]
pub static XMCOTAHR1: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmnh.03d", 0x63b0_a84f, b"4a0d604ff11e68313a0711702803390cb0d2f234"),
        chip(program(1), "xmnh.04d", 0xb1b9_b727, b"b04ae3b7aab88cbb1a55068343ff9a9806d331a4"),
        chip(program(2), "xmn.05a", 0xac0d_7759, b"650d4474b13f16af7910a0f721fcda2ddb2414fd"),
        chip(program(7), "xmn.10a", 0x53c0_eab9, b"e3b1ec1fd517735f7801cfebb257c43185c6d3fb"),
        chip(SECURITY, "xmcotah.key", 0xc9a4_5a5a, b"6af21fe3c46133da9e0854375ff7ab2eaec64ce3"),
    ],
    ..RomSetDef::empty("xmcotahr1")
};

// [1] cps2.cpp:10048-10080,12648.
#[rustfmt::skip]
pub static XMCOTAJ: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmnj.03e", 0x0df2_9f5f, b"83993ea90e7a602c3db137d08c008dcd9bee3055"),
        chip(program(1), "xmnj.04e", 0x4a65_833b, b"cd899674ba6448fb3841247d3f434e82b19c5399"),
        chip(program(2), "xmn.05a", 0xac0d_7759, b"650d4474b13f16af7910a0f721fcda2ddb2414fd"),
        chip(program(7), "xmn.10a", 0x53c0_eab9, b"e3b1ec1fd517735f7801cfebb257c43185c6d3fb"),
        chip(SECURITY, "xmcotaj.key", 0xd278_b4ac, b"06d94e8a203172792f405c73f9cbb37f4738429f"),
    ],
    ..RomSetDef::empty("xmcotaj")
};

// [1] cps2.cpp:10082-10114,12649.
#[rustfmt::skip]
pub static XMCOTAJ1: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmnj.03d", 0x7908_6d62, b"d99a48bd40593aa9c1ff1fcbfc40cfe3bc882fc5"),
        chip(program(1), "xmnj.04d", 0x38ee_d613, b"86ecb58bf03adda705a39a9779862fe2c85cadad"),
        chip(program(2), "xmn.05", 0xc3ed_62a2, b"4e3317d7ca981e33318822103a16e59f4ce20deb"),
        chip(program(3), "xmn.06", 0xf03c_52e1, b"904b2312ee594f5ece0484cad0eed25cc758185e"),
        chip(program(4), "xmn.07", 0x3256_26b1, b"3f3a0aabbe5ffad8136ac91e0de785103b16059b"),
        chip(program(5), "xmn.08", 0x7194_ea10, b"40a5892d816f24cbfd4c310792eeabf689c6fa7e"),
        chip(program(6), "xmn.09", 0xae94_6df3, b"733671f76d766bda7110df9d338791cc5202b050"),
        chip(program(7), "xmn.10", 0x32a6_be1d, b"8f5fcb33b528abed670b4fc3fa62431a6e033c56"),
        chip(SECURITY, "xmcotaj.key", 0xd278_b4ac, b"06d94e8a203172792f405c73f9cbb37f4738429f"),
    ],
    ..RomSetDef::empty("xmcotaj1")
};

// [1] cps2.cpp:10116-10148,12650.
#[rustfmt::skip]
pub static XMCOTAJ2: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmnj.03b", 0xc817_5fb3, b"ea25bd165f8794324a1e07719312798cf9742924"),
        chip(program(1), "xmnj.04b", 0x54b3_fba3, b"47eaff5d36a45e4196f87ed3d02e54d5407e7962"),
        chip(program(2), "xmn.05", 0xc3ed_62a2, b"4e3317d7ca981e33318822103a16e59f4ce20deb"),
        chip(program(3), "xmn.06", 0xf03c_52e1, b"904b2312ee594f5ece0484cad0eed25cc758185e"),
        chip(program(4), "xmn.07", 0x3256_26b1, b"3f3a0aabbe5ffad8136ac91e0de785103b16059b"),
        chip(program(5), "xmn.08", 0x7194_ea10, b"40a5892d816f24cbfd4c310792eeabf689c6fa7e"),
        chip(program(6), "xmn.09", 0xae94_6df3, b"733671f76d766bda7110df9d338791cc5202b050"),
        chip(program(7), "xmn.10", 0x32a6_be1d, b"8f5fcb33b528abed670b4fc3fa62431a6e033c56"),
        chip(SECURITY, "xmcotaj.key", 0xd278_b4ac, b"06d94e8a203172792f405c73f9cbb37f4738429f"),
    ],
    ..RomSetDef::empty("xmcotaj2")
};

// [1] cps2.cpp:10150-10182,12651.
#[rustfmt::skip]
pub static XMCOTAJ3: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmnj.03a", 0x0076_1611, b"e780dbe1d21a0d5b6981f0395942c9fa59688113"),
        chip(program(1), "xmnj.04a", 0x614d_3f60, b"2272ae243557562a0bc85d2cd2b37dd876f6902c"),
        chip(program(2), "xmn.05", 0xc3ed_62a2, b"4e3317d7ca981e33318822103a16e59f4ce20deb"),
        chip(program(3), "xmn.06", 0xf03c_52e1, b"904b2312ee594f5ece0484cad0eed25cc758185e"),
        chip(program(4), "xmn.07", 0x3256_26b1, b"3f3a0aabbe5ffad8136ac91e0de785103b16059b"),
        chip(program(5), "xmn.08", 0x7194_ea10, b"40a5892d816f24cbfd4c310792eeabf689c6fa7e"),
        chip(program(6), "xmn.09", 0xae94_6df3, b"733671f76d766bda7110df9d338791cc5202b050"),
        chip(program(7), "xmn.10", 0x32a6_be1d, b"8f5fcb33b528abed670b4fc3fa62431a6e033c56"),
        chip(SECURITY, "xmcotaj.key", 0xd278_b4ac, b"06d94e8a203172792f405c73f9cbb37f4738429f"),
    ],
    ..RomSetDef::empty("xmcotaj3")
};

// [1] cps2.cpp:10184-10216,12652.
#[rustfmt::skip]
pub static XMCOTAJR: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmno.03a", 0x7ab1_9acf, b"ca02e58f1d713ee74c6c1515772da0ca26f9deb9"),
        chip(program(1), "xmno.04a", 0x7615_dd21, b"f393c985ae1c7f378f9184fd2c8530b7494ba06d"),
        chip(program(2), "xmno.05a", 0x0303_d672, b"4816b5ac6a9bf78665112d54a8f3569d590721b2"),
        chip(program(3), "xmno.06a", 0x3328_39a5, b"c7b80fad1130cc025de3fad372b727d360adc47b"),
        chip(program(4), "xmno.07", 0x6255_e8d5, b"159f7983b93ee82c2012a3a6a9f451a521f98ed6"),
        chip(program(5), "xmno.08", 0xb8eb_e77c, b"3ef06f19f2ba0aee8be9d9a9f0b1742f9ee1282a"),
        chip(program(6), "xmno.09", 0x5440_d950, b"d5338718964b6f36655ddd62dbbe2bbfb44db114"),
        chip(program(7), "xmno.10a", 0xb829_6966, b"b13496956d8288302bf5c9a7478d4791e41e1bfd"),
        chip(SECURITY, "xmcotaj.key", 0xd278_b4ac, b"06d94e8a203172792f405c73f9cbb37f4738429f"),
        chip(Z80, "xmn.01", 0x7178_336e, b"d94cddcc144336fa3ee2778b3531badcc4646e9d"),
        BANKS,
        chip(EXTRA, "xmn.02", 0x0ec5_8501, b"3af500049f901897086bd35b83ca83f4bbc8b3f6"),
    ],
    ..RomSetDef::empty("xmcotajr")
};

// [1] cps2.cpp:10218-10250,12653.
#[rustfmt::skip]
pub static XMCOTAA: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmna.03e", 0xf1ad_e6e7, b"b212b6107a7ab01db3a60ccc7e1376fdba6f2e6a"),
        chip(program(1), "xmna.04e", 0xb5a8_843d, b"e45381725a7356760dc71e027f3b7059e5919621"),
        chip(program(2), "xmn.05a", 0xac0d_7759, b"650d4474b13f16af7910a0f721fcda2ddb2414fd"),
        chip(program(7), "xmn.10a", 0x53c0_eab9, b"e3b1ec1fd517735f7801cfebb257c43185c6d3fb"),
        chip(SECURITY, "xmcotaa.key", 0x3fdd_2d42, b"effcfdf03e71d386356c32c2803c8c841871e24c"),
    ],
    ..RomSetDef::empty("xmcotaa")
};

// [1] cps2.cpp:10252-10284,12654.
#[rustfmt::skip]
pub static XMCOTAAR1: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmna.03b", 0x2280_d03f, b"554753ff7abd5b66d2ffede64e4c459f3df42209"),
        chip(program(1), "xmna.04b", 0xebbb_f11e, b"7f6c4555330923641310fae2beda1047a1c711b4"),
        chip(program(2), "xmn.05", 0xc3ed_62a2, b"4e3317d7ca981e33318822103a16e59f4ce20deb"),
        chip(program(3), "xmn.06", 0xf03c_52e1, b"904b2312ee594f5ece0484cad0eed25cc758185e"),
        chip(program(4), "xmn.07", 0x3256_26b1, b"3f3a0aabbe5ffad8136ac91e0de785103b16059b"),
        chip(program(5), "xmn.08", 0x7194_ea10, b"40a5892d816f24cbfd4c310792eeabf689c6fa7e"),
        chip(program(6), "xmn.09", 0xae94_6df3, b"733671f76d766bda7110df9d338791cc5202b050"),
        chip(program(7), "xmn.10", 0x32a6_be1d, b"8f5fcb33b528abed670b4fc3fa62431a6e033c56"),
        chip(SECURITY, "xmcotaa.key", 0x3fdd_2d42, b"effcfdf03e71d386356c32c2803c8c841871e24c"),
    ],
    ..RomSetDef::empty("xmcotaar1")
};

// [1] cps2.cpp:10286-10318,12655.
#[rustfmt::skip]
pub static XMCOTAAR2: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmna.03a", 0x7df8_b27e, b"2f0ce6b10857e04ddaf7a76edf126282c53511b3"),
        chip(program(1), "xmna.04a", 0xb44e_30a7, b"27b0a8b06aa11673dd145717c6286eb27186cf79"),
        chip(program(2), "xmn.05", 0xc3ed_62a2, b"4e3317d7ca981e33318822103a16e59f4ce20deb"),
        chip(program(3), "xmn.06", 0xf03c_52e1, b"904b2312ee594f5ece0484cad0eed25cc758185e"),
        chip(program(4), "xmn.07", 0x3256_26b1, b"3f3a0aabbe5ffad8136ac91e0de785103b16059b"),
        chip(program(5), "xmn.08", 0x7194_ea10, b"40a5892d816f24cbfd4c310792eeabf689c6fa7e"),
        chip(program(6), "xmn.09", 0xae94_6df3, b"733671f76d766bda7110df9d338791cc5202b050"),
        chip(program(7), "xmn.10", 0x32a6_be1d, b"8f5fcb33b528abed670b4fc3fa62431a6e033c56"),
        chip(SECURITY, "xmcotaa.key", 0x3fdd_2d42, b"effcfdf03e71d386356c32c2803c8c841871e24c"),
    ],
    ..RomSetDef::empty("xmcotaar2")
};

// [1] cps2.cpp:5036-5068,12687.
#[rustfmt::skip]
pub static MSHU: RomSetDef = RomSetDef {
    parent: Some("msh"),
    entries: &[
        chip(program(0), "mshu.03", 0xd280_5bdd, b"a6f78c31a82168bb5f7d614dcebbeab8231e2d75"),
        chip(program(1), "mshu.04", 0x743f_96ff, b"abb82359bb68966028ea33e94996803599f3e273"),
        chip(SECURITY, "mshu.key", 0x745c_1bee, b"86d31f266f0fc20ca5f1607eebf4db688323147f"),
    ],
    ..RomSetDef::empty("mshu")
};

// [1] cps2.cpp:5070-5102,12688.
#[rustfmt::skip]
pub static MSHJ: RomSetDef = RomSetDef {
    parent: Some("msh"),
    entries: &[
        chip(program(0), "mshj.03g", 0x261f_4091, b"f4509780768e3601720d0d78c8a9824d410d59da"),
        chip(program(1), "mshj.04g", 0x61d7_91c6, b"9f883bcc48058a99c4ba653d0855c58c5d081243"),
        chip(program(2), "msh.05a", 0xf375_39e6, b"770febc25ca5615b6c2023727edab3c68b15b2c4"),
        chip(SECURITY, "mshj.key", 0x8887_61ac, b"a1c72deedab2bafe5d594bba905a6274575b6e56"),
    ],
    ..RomSetDef::empty("mshj")
};

// [1] cps2.cpp:5104-5136,12689.
#[rustfmt::skip]
pub static MSHJR1: RomSetDef = RomSetDef {
    parent: Some("msh"),
    entries: &[
        chip(program(0), "mshj.03f", 0xff17_2fd2, b"2dd507e3fcf1a30fde1e6ce63d4233a67e7bfc9e"),
        chip(program(1), "mshj.04f", 0xebbb_205a, b"0b110ea4c71bdab819b72e6f9736368575e4cccf"),
        chip(SECURITY, "mshj.key", 0x8887_61ac, b"a1c72deedab2bafe5d594bba905a6274575b6e56"),
    ],
    ..RomSetDef::empty("mshjr1")
};

// [1] cps2.cpp:5138-5170,12690.
#[rustfmt::skip]
pub static MSHA: RomSetDef = RomSetDef {
    parent: Some("msh"),
    entries: &[
        chip(program(0), "msha.03e", 0xec84_ec44, b"4d434df6cf5c961f0dbba352d1353db0a8f353dc"),
        chip(program(1), "msha.04e", 0x098b_8503, b"4cc74754796d5e41f13bf5cd4e8868b0d0c7852c"),
        chip(SECURITY, "msha.key", 0x00f3_f2ca, b"cf51a47b9a03c845fa815183dc43dcd6bdee369b"),
    ],
    ..RomSetDef::empty("msha")
};

// [1] cps2.cpp:5172-5204,12691.
#[rustfmt::skip]
pub static MSHH: RomSetDef = RomSetDef {
    parent: Some("msh"),
    entries: &[
        chip(program(0), "mshh.03c", 0x8d84_b0fa, b"e1fd2869abbe4f8736e496f194e23a1ab0526811"),
        chip(program(1), "mshh.04c", 0xd638_f601, b"cbdd9776f71c6ef8d80be23a57cba3529d53a070"),
        chip(program(2), "msh.05a", 0xf375_39e6, b"770febc25ca5615b6c2023727edab3c68b15b2c4"),
        chip(SECURITY, "mshh.key", 0x5ddd_f5e7, b"318b450aa9501f506511a57e8c991659453c9a31"),
    ],
    ..RomSetDef::empty("mshh")
};

// [1] cps2.cpp:5206-5238,12692.
#[rustfmt::skip]
pub static MSHB: RomSetDef = RomSetDef {
    parent: Some("msh"),
    entries: &[
        chip(program(0), "mshb.03c", 0x1969_7f74, b"c3809ecbdb242bdbb57f8d9b029264e9c0ed8a13"),
        chip(program(1), "mshb.04c", 0x9531_7a6f, b"143a26e349f21d3a720320bb7010a26f767e5e73"),
        chip(program(2), "msh.05a", 0xf375_39e6, b"770febc25ca5615b6c2023727edab3c68b15b2c4"),
        chip(SECURITY, "mshb.key", 0x9219_6837, b"46042a8b846272102cc8f967a6b81e48013d19f4"),
    ],
    ..RomSetDef::empty("mshb")
};

// [1] cps2.cpp:5240-5272,12693.
#[rustfmt::skip]
pub static MSHBR1: RomSetDef = RomSetDef {
    parent: Some("msh"),
    entries: &[
        chip(program(0), "mshb.03b", 0xeb16_165b, b"37ca9d7f2ee5320aff1d9de56f766e2dcad5935c"),
        chip(program(1), "mshb.04b", 0x94fb_3c97, b"fd5fe7ed39bb1bae436ccd510f88979a16c1e4ab"),
        chip(SECURITY, "mshb.key", 0x9219_6837, b"46042a8b846272102cc8f967a6b81e48013d19f4"),
    ],
    ..RomSetDef::empty("mshbr1")
};

// [1] cps2.cpp:10387-10418,12742.
#[rustfmt::skip]
pub static XMVSFR1: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvse.03d", 0x5ae5_bd3b, b"f687f018008cef24f86f53373c3f5547741a4c5b"),
        chip(program(1), "xvse.04d", 0x5eb9_c02e, b"25a392913213b98ce1bbd463bf5e5e10729bde0c"),
    ],
    ..RomSetDef::empty("xmvsfr1")
};

// [1] cps2.cpp:10420-10451,12743.
#[rustfmt::skip]
pub static XMVSFU: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsu.03k", 0x8739_ef61, b"2eb5912d3026bed0f720d28e1bf3a7ceb5b80803"),
        chip(program(1), "xvsu.04k", 0xe11d_35c1, b"d838199b2767d9f02fa0f103c5d587a4c78c0d21"),
        chip(SECURITY, "xmvsfu.key", 0xeca1_3458, b"4de2691de7de104dbba1f10b3f738e6f2b708a15"),
    ],
    ..RomSetDef::empty("xmvsfu")
};

// [1] cps2.cpp:10453-10484,12744.
#[rustfmt::skip]
pub static XMVSFUR1: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsu.03i", 0x5481_155a, b"799a2488684cbead33206498d13261b79624a46e"),
        chip(program(1), "xvsu.04i", 0x1e23_6388, b"329c08103840fadbc4176785c4b24013a7a2b1bc"),
        chip(SECURITY, "xmvsfu.key", 0xeca1_3458, b"4de2691de7de104dbba1f10b3f738e6f2b708a15"),
    ],
    ..RomSetDef::empty("xmvsfur1")
};

// [1] cps2.cpp:10487-10518,12745.
#[rustfmt::skip]
pub static XMVSFUR2: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsu.03d", 0xbd8b_152f, b"6b029b7314ce2516c67e5a71508f86aa01d30ab8"),
        chip(program(1), "xvsu.04d", 0x7c7d_1da3, b"96dd1f83c8f8053177b91ad31c4c051b28dd0208"),
        chip(SECURITY, "xmvsfu.key", 0xeca1_3458, b"4de2691de7de104dbba1f10b3f738e6f2b708a15"),
    ],
    ..RomSetDef::empty("xmvsfur2")
};

// [1] cps2.cpp:10521-10552,12746.
#[rustfmt::skip]
pub static XMVSFJ: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsj.03m", 0xe294_4372, b"5ad99eb3f1fa1266a7310e8a39f4cb86105e8d5e"),
        chip(program(1), "xvsj.04m", 0xc20b_8524, b"1297332c94f4cad725c83a453baa63c1fa25d854"),
        chip(SECURITY, "xmvsfj.key", 0x8757_6cda, b"65905400f4462c175baa93b43e015e8596def31b"),
    ],
    ..RomSetDef::empty("xmvsfj")
};

// [1] cps2.cpp:10554-10585,12747.
#[rustfmt::skip]
pub static XMVSFJR1: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsj.03k", 0x2a16_7526, b"779d1be2149b1feb2c5f710ed70b162e11bd0de4"),
        chip(program(1), "xvsj.04k", 0xd993_436b, b"b3279f4fe3728700adf086bf27133c5a74c6302c"),
        chip(SECURITY, "xmvsfj.key", 0x8757_6cda, b"65905400f4462c175baa93b43e015e8596def31b"),
    ],
    ..RomSetDef::empty("xmvsfjr1")
};

// [1] cps2.cpp:10587-10618,12748.
#[rustfmt::skip]
pub static XMVSFJR2: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsj.03i", 0xef24_da96, b"8f4a2a626a059bcf36048770153a9ffc85bba304"),
        chip(program(1), "xvsj.04i", 0x70a5_9b35, b"786d9b243373024735848f785503c6aa883b1c2f"),
        chip(SECURITY, "xmvsfj.key", 0x8757_6cda, b"65905400f4462c175baa93b43e015e8596def31b"),
    ],
    ..RomSetDef::empty("xmvsfjr2")
};

// [1] cps2.cpp:10620-10651,12749.
#[rustfmt::skip]
pub static XMVSFJR3: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsj.03d", 0xbeb8_1de9, b"fce0d43b193a521d026be6508a91be6e2d03f480"),
        chip(program(1), "xvsj.04d", 0x23d1_1271, b"45e4ac52001f0c2b6cd6e07413b5e503c2b90329"),
        chip(SECURITY, "xmvsfj.key", 0x8757_6cda, b"65905400f4462c175baa93b43e015e8596def31b"),
    ],
    ..RomSetDef::empty("xmvsfjr3")
};

// [1] cps2.cpp:10653-10684,12750.
#[rustfmt::skip]
pub static XMVSFJR4: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsj.03c", 0x1806_56a1, b"aec2dfcfe8bcab03a48f749977e6f08fc21558bc"),
        chip(program(1), "xvsj.04c", 0x5832_811c, b"e900b343241310d4dd1b45f42573e1e90f2dcbda"),
        chip(program(2), "xvs.05", 0x030e_0e1e, b"164e3023bb1965768448e1bf6c45ff9e0ac964c7"),
        chip(program(3), "xvs.06", 0x5d04_a8ff, b"3b5a524f3f1c4b540c88275418bdaf50c7186713"),
        chip(SECURITY, "xmvsfj.key", 0x8757_6cda, b"65905400f4462c175baa93b43e015e8596def31b"),
    ],
    ..RomSetDef::empty("xmvsfjr4")
};

// [1] cps2.cpp:10686-10717,12751.
#[rustfmt::skip]
pub static XMVSFA: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsa.03k", 0xd0cc_a7a8, b"70e0dd0725a52208e9e71fed82fba1d851a6bb42"),
        chip(program(1), "xvsa.04k", 0x8c8e_76fd, b"ac1c8200951131bea0bda417b6bc2f77130b5fdd"),
        chip(SECURITY, "xmvsfa.key", 0x4494_1468, b"1938dee4bab79200576777a70b814ff1179135c4"),
    ],
    ..RomSetDef::empty("xmvsfa")
};

// [1] cps2.cpp:10719-10750,12752.
#[rustfmt::skip]
pub static XMVSFAR1: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsa.03", 0x5200_54df, b"98fd30aeb4cc9120607434f258a1c00204d75d63"),
        chip(program(1), "xvsa.04", 0x1308_6e55, b"0d9a4b2a4278a98423155702c66df3f2e1e8ef56"),
        chip(SECURITY, "xmvsfa.key", 0x4494_1468, b"1938dee4bab79200576777a70b814ff1179135c4"),
    ],
    ..RomSetDef::empty("xmvsfar1")
};

// [1] cps2.cpp:10752-10783,12753.
#[rustfmt::skip]
pub static XMVSFAR2: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsa.03e", 0x9bdd_e21c, b"56c295d9e908a1496d6a08ff1cd10c87de1d4ff5"),
        chip(program(1), "xvsa.04e", 0x3330_0edf, b"8ec4203c1bc23a6284c47ee873b151da9f072edc"),
        chip(SECURITY, "xmvsfa.key", 0x4494_1468, b"1938dee4bab79200576777a70b814ff1179135c4"),
    ],
    ..RomSetDef::empty("xmvsfar2")
};

// [1] cps2.cpp:10785-10816,12754.
#[rustfmt::skip]
pub static XMVSFAR3: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsa.03d", 0x2b16_4fd7, b"90eefa309202978c914897f30b2e6caf23fcd9f3"),
        chip(program(1), "xvsa.04d", 0x2d32_f039, b"515bdb1ad99106a5b8aa3a94be4fc4ceb31a6711"),
        chip(SECURITY, "xmvsfa.key", 0x4494_1468, b"1938dee4bab79200576777a70b814ff1179135c4"),
        chip(EXTRA, "xvsa.02", 0x1927_2e4c, b"8a4a85cbdfb867a2014af2405cc8214541250b50"),
    ],
    ..RomSetDef::empty("xmvsfar3")
};

// [1] cps2.cpp:10818-10849,12755.
#[rustfmt::skip]
pub static XMVSFH: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsh.03a", 0xd4ff_fb04, b"989ed975cfc1318998c2da26f450949bdac41d0c"),
        chip(program(1), "xvsh.04a", 0x1b4e_a638, b"7523be63c1eef153e47fc8e1c10eb99ab40b94a0"),
        chip(SECURITY, "xmvsfh.key", 0xf632_a36b, b"b3914e72d391e0d772542f7863680232fe3bc6f7"),
    ],
    ..RomSetDef::empty("xmvsfh")
};

// [1] cps2.cpp:10851-10882,12756.
#[rustfmt::skip]
pub static XMVSFB: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsb.03h", 0x05ba_ccca, b"7124e49e2180f77674ae014257a816cd4409d613"),
        chip(program(1), "xvsb.04h", 0xe350_c755, b"5e615fd4b9954410c05b34151fae70d910340a6c"),
        chip(SECURITY, "xmvsfb.key", 0xf038_4798, b"a221b888d9ed1f9d1da0aab1b4749c3c6d2586f6"),
    ],
    ..RomSetDef::empty("xmvsfb")
};

// [1] cps2.cpp:5274-5306,12766.
#[rustfmt::skip]
pub static MSHVSF: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 8),
    entries: &[
        chip(program(0), "mvse.03f", 0xb72d_c199, b"61bd581ea4b969298f8a39fe03023b5456cac750"),
        chip(program(1), "mvse.04f", 0x6ef7_99f9, b"2d45dbf7bc277b84c6bcd9615ab3b80c42af7781"),
        chip(program(2), "mvs.05a", 0x1a5d_e0cb, b"738a27f83704c208d36d73bf766d861ef2d51a89"),
        chip(program(3), "mvs.06a", 0x959f_3030, b"fbbaa915324815246738f3426232e623f039ce26"),
        chip(program(4), "mvs.07b", 0x7f91_5bdb, b"683da09c5ba55e31b59aa95a8e13c45dc574ab3c"),
        chip(program(5), "mvs.08a", 0xc281_3884, b"49e5d4bc48f90c8146cb6aafb9240aff0119f1a7"),
        chip(program(6), "mvs.09b", 0x3ba0_8818, b"9ab132a3cac55fcccebe6c99b6fb0ba1305f8f6e"),
        chip(program(7), "mvs.10b", 0xcf0d_ba98, b"f4c1f8a6e7a79ecc6241d5268b3039f8a09ea516"),
        chip(SECURITY, "mshvsf.key", 0x6466_0867, b"448eb440494c971800370f103b4d1f21a7266c6c"),
        chip(Z80, "mvs.01", 0x6825_2324, b"138ef320ef27956b2ab5591d49a1315b7b0a194c"),
        BANKS,
        chip(EXTRA, "mvs.02", 0xb34e_773d, b"3bcf44bf06c35814cff29d244142db7abe05bd39"),
        chip(pcm(0, 4), "mvs.11m", 0x8621_9770, b"4e5b68d382a5aa37f8b0b6434c53a2b95f5f9a4d"),
        chip(pcm(1, 4), "mvs.12m", 0xf2fd_7f68, b"28a30d55d3eaf963006c7cbe7c288099cd3ba536"),
        chip(words(0, 0, 4096), "mvs.13m", 0x29b0_5fd9, b"e8fdb1ee5515a560eb4256ae4fd99bb1192e1a87"),
        chip(words(0, 1, 4096), "mvs.15m", 0xfadd_ccf1, b"4ed03ea91883a0413325f57edcc1614120b5922c"),
        chip(words(0, 2, 4096), "mvs.17m", 0x97aa_f4c7, b"6a054921cc14fe080cb3f62c391f8ae3cc7e8ba9"),
        chip(words(0, 3, 4096), "mvs.19m", 0xcb70_e915, b"da4d2480d348ac6dfd01256a88f4f3db8357ae46"),
        chip(words(16, 0, 4096), "mvs.14m", 0xb3b1_972d, b"0f2c3fb7de014181ee481ec35d0578b2c116c2dc"),
        chip(words(16, 1, 4096), "mvs.16m", 0x08aa_db5d, b"3a2c222eca3e7df80ce69951b3db6442312751a4"),
        chip(words(16, 2, 4096), "mvs.18m", 0xc122_8b35, b"7afdfb552888c79d0fbb30242b3d917b87fad57a"),
        chip(words(16, 3, 4096), "mvs.20m", 0x366c_c6c2, b"6f2a789087c8e404c5227b927fa8328c03593243"),
    ],
    ..RomSetDef::empty("mshvsf")
};

// [1] cps2.cpp:5308-5340,12767.
#[rustfmt::skip]
pub static MSHVSFU: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsu.03g", 0x0664_ab15, b"939fb1e3c06c33fc212b26ecfceac3180e108e9d"),
        chip(program(1), "mvsu.04g", 0x97e0_60ee, b"787924e04508c83ecd4c3a872882d2be9e57eb50"),
        chip(program(2), "mvs.05d", 0x921f_c542, b"b813082a480d42d663c713062892245faabe9101"),
        chip(SECURITY, "mshvsfu.key", 0x4c04_797b, b"dc1d59862d07112b75348ae5ad925d3716099e82"),
    ],
    ..RomSetDef::empty("mshvsfu")
};

// [1] cps2.cpp:5342-5374,12768.
#[rustfmt::skip]
pub static MSHVSFU1: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsu.03d", 0xae60_a66a, b"1fa7e6534d02ec8059153705b1161a55b9cfe803"),
        chip(program(1), "mvsu.04d", 0x91f6_7d8a, b"e95f7a3fb281e1bafdbe7a1b22532c4fab5ec89d"),
        chip(SECURITY, "mshvsfu.key", 0x4c04_797b, b"dc1d59862d07112b75348ae5ad925d3716099e82"),
    ],
    ..RomSetDef::empty("mshvsfu1")
};

// [1] cps2.cpp:5376-5408,12769.
#[rustfmt::skip]
pub static MSHVSFJ: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsj.03i", 0xd8cb_b691, b"16820cf3bc7285477e61bd598a3ed4ea5e0e770d"),
        chip(program(1), "mvsj.04i", 0x3274_1ace, b"36db3a3aeaf29369977593c051bf5665cffefb2d"),
        chip(program(2), "mvs.05h", 0x7787_0dc3, b"924a7c82456bb44d7b0be65af11dbe1a2420a3f0"),
        chip(SECURITY, "mshvsfj.key", 0x565e_eebb, b"762844b59b2fcf529a26ad3dde8282415db926b3"),
    ],
    ..RomSetDef::empty("mshvsfj")
};

// [1] cps2.cpp:5410-5442,12770.
#[rustfmt::skip]
pub static MSHVSFJ1: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsj.03h", 0xfbe2_115f, b"b2d8a62e394c2eb4070cac742b0f403252e46a25"),
        chip(program(1), "mvsj.04h", 0xb528_a367, b"ecac71b032b431c63a4cf73a1d1d1be1faebc12b"),
        chip(program(2), "mvs.05g", 0x9515_a245, b"eafa877fd4a4e58e7c98336658e986a4a27d6b91"),
        chip(SECURITY, "mshvsfj.key", 0x565e_eebb, b"762844b59b2fcf529a26ad3dde8282415db926b3"),
    ],
    ..RomSetDef::empty("mshvsfj1")
};

// [1] cps2.cpp:5444-5476,12771.
#[rustfmt::skip]
pub static MSHVSFJ2: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsj.03g", 0xfdfa_7e26, b"e9fb93249e48e1bb7c769c3ce674dd4be404574f"),
        chip(program(1), "mvsj.04g", 0xc921_825f, b"471e44268cebba631b81f131bf31e27b8a28c548"),
        chip(SECURITY, "mshvsfj.key", 0x565e_eebb, b"762844b59b2fcf529a26ad3dde8282415db926b3"),
    ],
    ..RomSetDef::empty("mshvsfj2")
};

// [1] cps2.cpp:5478-5510,12772.
#[rustfmt::skip]
pub static MSHVSFH: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsh.03f", 0x4f60_f41e, b"dd926a9cac4bff05845615d0b61948e2dc4b1ed8"),
        chip(program(1), "mvsh.04f", 0xdc08_ec12, b"594e4383eb776c09075577cd1f4e42ef11748f0f"),
        chip(SECURITY, "mshvsfh.key", 0xb93d_576f, b"d7b83c72fe67394a8ee46fbb3168c0e5f4cab1b3"),
    ],
    ..RomSetDef::empty("mshvsfh")
};

// [1] cps2.cpp:5512-5544,12773.
#[rustfmt::skip]
pub static MSHVSFA: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsa.03f", 0x5b86_3716, b"6a129274711765bbf5acbb225e3fce6d93d7f421"),
        chip(program(1), "mvsa.04f", 0x4886_e65f, b"758fc9c453a864e32588c7fb33166c93e798a39c"),
        chip(SECURITY, "mshvsfa.key", 0x6810_a3af, b"6d5fff45e7cc4050b528debaec68a8fa60d40f34"),
    ],
    ..RomSetDef::empty("mshvsfa")
};

// [1] cps2.cpp:5546-5578,12774.
#[rustfmt::skip]
pub static MSHVSFA1: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsa.03", 0x92ef_1933, b"34e6a074734032af74afa52bfebbc213a9c886d7"),
        chip(program(1), "mvsa.04", 0x4b24_373c, b"f340dda7d5339645fd1ea523e72783fb7bb7aba1"),
        chip(program(2), "mvs.05", 0xac18_0c1c, b"1b368ebe7680796dc068b511b72359eec546cd9f"),
        chip(SECURITY, "mshvsfa.key", 0x6810_a3af, b"6d5fff45e7cc4050b528debaec68a8fa60d40f34"),
    ],
    ..RomSetDef::empty("mshvsfa1")
};

// [1] cps2.cpp:5580-5612,12775.
#[rustfmt::skip]
pub static MSHVSFB: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsb.03g", 0x1438_95ef, b"0664fad64996118df86e9887bd6e301d04d84978"),
        chip(program(1), "mvsb.04g", 0xdd8a_886c, b"a16f262fd14e726c7837980d0556a9c3bdc7fb11"),
        chip(program(2), "mvs.05d", 0x921f_c542, b"b813082a480d42d663c713062892245faabe9101"),
        chip(SECURITY, "mshvsfb.key", 0x3f5b_b6e4, b"dbebcebf24997de48e5174d82af5cd53dbe0dada"),
    ],
    ..RomSetDef::empty("mshvsfb")
};

// [1] cps2.cpp:5614-5646,12776.
#[rustfmt::skip]
pub static MSHVSFB1: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsb.03f", 0x9c4b_b950, b"85d0026a691682c195d6e617bf28def50029cb03"),
        chip(program(1), "mvsb.04f", 0xd332_0d13, b"c6fa2b8b727a1192fd21131496067447053b5547"),
        chip(SECURITY, "mshvsfb.key", 0x3f5b_b6e4, b"dbebcebf24997de48e5174d82af5cd53dbe0dada"),
    ],
    ..RomSetDef::empty("mshvsfb1")
};

// [1] cps2.cpp:5693-5725,12791.
#[rustfmt::skip]
pub static MVSCR1: RomSetDef = RomSetDef {
    parent: Some("mvsc"),
    entries: &[
        chip(program(0), "mvce.03", 0xe063_3fc0, b"d2feffb5505a2f8940192ae267f49561fc580b87"),
        chip(program(1), "mvce.04", 0xa450_a251, b"1e34fa55bb93c7573ab0205f8c5620a51765d3eb"),
        chip(program(2), "mvc.05", 0x7db7_1ce9, b"a0097109e9f4aba40791932269d600c0ffa099a7"),
        chip(program(3), "mvc.06", 0x4b0b_6d3e, b"375372adf0a508bb6fc6a79326b2d4171db9ca0f"),
    ],
    ..RomSetDef::empty("mvscr1")
};

// [1] cps2.cpp:5727-5759,12792.
#[rustfmt::skip]
pub static MVSCU: RomSetDef = RomSetDef {
    parent: Some("mvsc"),
    entries: &[
        chip(program(0), "mvcu.03d", 0xc600_7557, b"c027c1a204345ce611cb042d60939e4de156763f"),
        chip(program(1), "mvcu.04d", 0x724b_2b20, b"872bbcf5d344d634f3523318fa4763e6d6302bb5"),
        chip(SECURITY, "mvscu.key", 0xa83d_b333, b"7f7288ceadf233d913728f7c4a8841adcb5994e8"),
    ],
    ..RomSetDef::empty("mvscu")
};

// [1] cps2.cpp:5761-5793,12793.
#[rustfmt::skip]
pub static MVSCUR1: RomSetDef = RomSetDef {
    parent: Some("mvsc"),
    entries: &[
        chip(program(0), "mvcu.03", 0x13f2_be57, b"229520c5f4171abae1acdfb9544b356b568b5f2d"),
        chip(program(1), "mvcu.04", 0x5e9b_380d, b"8989192b575fb717c13bfb8175e83d7f1a285310"),
        chip(program(2), "mvcu.05", 0x12f3_21be, b"32942c4690253c1545ce05dc084de227e46d942a"),
        chip(program(3), "mvcu.06", 0x2f15_24bc, b"b6543d40fb98eabec82787e0fd60fbc59069e72e"),
        chip(program(4), "mvcu.07", 0x5fde_cadb, b"59726e535d1fd9cc4ddfdd02c936121d70723ced"),
        chip(program(7), "mvcu.10", 0x4f36_cd63, b"ee6bdbf14bd524f76f4f756f332315331d5e1e4b"),
        chip(SECURITY, "mvscu.key", 0xa83d_b333, b"7f7288ceadf233d913728f7c4a8841adcb5994e8"),
    ],
    ..RomSetDef::empty("mvscur1")
};

// [1] cps2.cpp:5795-5827,12794.
#[rustfmt::skip]
pub static MVSCJ: RomSetDef = RomSetDef {
    parent: Some("mvsc"),
    entries: &[
        chip(program(0), "mvcj.03a", 0x3df1_8879, b"2b91da6e5dd792967337e873ebb08ecf5194a97b"),
        chip(program(1), "mvcj.04a", 0x07d2_12e8, b"c5420e9bd580910c1f1d0264240aeef20aac30a7"),
        chip(SECURITY, "mvscj.key", 0x9ded_bcaf, b"6468dd20ba89e4f6dc03340d218694690151ebe0"),
    ],
    ..RomSetDef::empty("mvscj")
};

// [1] cps2.cpp:5829-5861,12795.
#[rustfmt::skip]
pub static MVSCJR1: RomSetDef = RomSetDef {
    parent: Some("mvsc"),
    entries: &[
        chip(program(0), "mvcj.03", 0x2164_213f, b"00e3500ed334bb80d4d159eacf439860a2bfc3b7"),
        chip(program(1), "mvcj.04", 0xc905_c86f, b"965fa3bdc29bd901e9efcc53b195c6be3a74c9f9"),
        chip(program(2), "mvc.05", 0x7db7_1ce9, b"a0097109e9f4aba40791932269d600c0ffa099a7"),
        chip(program(3), "mvc.06", 0x4b0b_6d3e, b"375372adf0a508bb6fc6a79326b2d4171db9ca0f"),
        chip(SECURITY, "mvscj.key", 0x9ded_bcaf, b"6468dd20ba89e4f6dc03340d218694690151ebe0"),
    ],
    ..RomSetDef::empty("mvscjr1")
};

// [1] cps2.cpp:5912-5944,12797.
#[rustfmt::skip]
pub static MVSCA: RomSetDef = RomSetDef {
    parent: Some("mvsc"),
    entries: &[
        chip(program(0), "mvca.03a", 0x2ff4_ae25, b"74cc3656a265f912c72cc6e591de14791fa9a50d"),
        chip(program(1), "mvca.04a", 0xf284_27ef, b"3e4c91753b19c6307abd0ad87a0184730a418efb"),
        chip(SECURITY, "mvsca.key", 0x31ed_aee8, b"17267ef1939348ad1f840df4913ff04e43a3aac8"),
    ],
    ..RomSetDef::empty("mvsca")
};

// [1] cps2.cpp:5946-5978,12798.
#[rustfmt::skip]
pub static MVSCAR1: RomSetDef = RomSetDef {
    parent: Some("mvsc"),
    entries: &[
        chip(program(0), "mvca.03", 0xfe5f_a7b9, b"c27b987ffb631c3433aa32a29989dbf2b3e53f1e"),
        chip(program(1), "mvca.04", 0x082b_701c, b"363770ecd5f4e160db6448845ba6d7fd0beea291"),
        chip(program(2), "mvc.05", 0x7db7_1ce9, b"a0097109e9f4aba40791932269d600c0ffa099a7"),
        chip(program(3), "mvc.06", 0x4b0b_6d3e, b"375372adf0a508bb6fc6a79326b2d4171db9ca0f"),
        chip(SECURITY, "mvsca.key", 0x31ed_aee8, b"17267ef1939348ad1f840df4913ff04e43a3aac8"),
    ],
    ..RomSetDef::empty("mvscar1")
};

// [1] cps2.cpp:5980-6012,12799.
#[rustfmt::skip]
pub static MVSCH: RomSetDef = RomSetDef {
    parent: Some("mvsc"),
    entries: &[
        chip(program(0), "mvch.03", 0x6a0e_c9f7, b"62d7b28cc9ddf975ccdc8992d51bd3d085e3e136"),
        chip(program(1), "mvch.04", 0x00f0_3fa4, b"3a79400a7ac6e7594ca7e0fbb2486ddf6c759d18"),
        chip(SECURITY, "mvsch.key", 0xdd64_7c0d, b"942a2d8a294e826de725aed25cb918fe815be33a"),
    ],
    ..RomSetDef::empty("mvsch")
};

// [1] cps2.cpp:6014-6046,12800.
#[rustfmt::skip]
pub static MVSCB: RomSetDef = RomSetDef {
    parent: Some("mvsc"),
    entries: &[
        chip(program(0), "mvcb.03a", 0x7155_953b, b"acd1f86bc24636a02aeef566994d38ffa6dbf72f"),
        chip(program(1), "mvcb.04a", 0xfb11_7d0e, b"c513f430e7c4f32e220a800c53ffdcea68c6cfcf"),
        chip(SECURITY, "mvscb.key", 0xd74a_7a3d, b"31ff54f75b73661fbfa8ebbb2395924fea3cbae3"),
    ],
    ..RomSetDef::empty("mvscb")
};

// [1] cps2.cpp:11768-11803,12873.
#[rustfmt::skip]
pub static XMCOTAR1D: RomSetDef = RomSetDef {
    parent: Some("xmcota"),
    entries: &[
        chip(program(0), "xmned.03e", 0xbef5_6003, b"4264f9d7236b00e513664932685b3d93ea636f21"),
        chip(program(1), "xmned.04e", 0xb1a2_1fa6, b"cbb577b180f28e2af5d6518679f3b16967129ef5"),
        chip(program(2), "xmn.05a", 0xac0d_7759, b"650d4474b13f16af7910a0f721fcda2ddb2414fd"),
        chip(program(7), "xmn.10a", 0x53c0_eab9, b"e3b1ec1fd517735f7801cfebb257c43185c6d3fb"),
        PHOENIX,
    ],
    ..RomSetDef::empty("xmcotar1d")
};

// [1] cps2.cpp:11597-11629,12874.
#[rustfmt::skip]
pub static MSHUD: RomSetDef = RomSetDef {
    parent: Some("msh"),
    entries: &[
        chip(program(0), "mshud.03", 0xc1d8_c4c6, b"9d367d23a438fd22edce58ce814a4b3b36e5fc2a"),
        chip(program(1), "mshud.04", 0xe73d_da16, b"f86cd74bdfa82bf0249770694de9419ffc3d3f63"),
        chip(program(2), "mshud.05", 0x3b49_3e84, b"875e616270e839218c924e09627bcf79211ee694"),
        PHOENIX,
    ],
    ..RomSetDef::empty("mshud")
};

// [1] cps2.cpp:11805-11841,12888.
#[rustfmt::skip]
pub static XMVSFU1D: RomSetDef = RomSetDef {
    parent: Some("xmvsf"),
    entries: &[
        chip(program(0), "xvsud.03h", 0x4e2e_76b7, b"812ebe4063a1c5d8c86200a51e6ab00e57e02869"),
        chip(program(1), "xvsud.04h", 0x290c_61a7, b"f0d409048c9d477ee98e6df92febcd4492a291ee"),
        PHOENIX,
    ],
    ..RomSetDef::empty("xmvsfu1d")
};

// [1] cps2.cpp:12404-12436,12891.
#[rustfmt::skip]
pub static MSHVSFU1D: RomSetDef = RomSetDef {
    parent: Some("mshvsf"),
    entries: &[
        chip(program(0), "mvsu_d.03d", 0x1c88_bee3, b"53ab6df85a900b221cabd62948e68d91cf6146e4"),
        chip(program(1), "mvsu_d.04d", 0x1e8b_2535, b"51ebede487f955e3f838b7906b619830e67fea52"),
        chip(program(2), "mvs_d.05a", 0x3738_56fb, b"777bf7c74110c029c44a363ce79e50c1863950c2"),
        PHOENIX,
    ],
    ..RomSetDef::empty("mshvsfu1d")
};

// [1] cps2.cpp:11454-11489,12896.
#[rustfmt::skip]
pub static MVSCUD: RomSetDef = RomSetDef {
    parent: Some("mvsc"),
    entries: &[
        chip(program(0), "mvcud.03d", 0x75cd_e3e5, b"5453056da68cdd4675cb585a9c6ae85e073193f5"),
        chip(program(1), "mvcud.04d", 0xb32e_a484, b"742b35a45eadea3457bfb93808cbba599e9744e3"),
        chip(program(4), "mvcd.07", 0x2052_93e9, b"b47a7057abd18d85ff9d86483ecb7ab783b3e791"),
        PHOENIX,
    ],
    ..RomSetDef::empty("mvscud")
};

// SPDX-License-Identifier: MPL-2.0
//! Street Fighter cabinets: Super II, Super II Turbo, Alpha 1 to 3 and Hyper II.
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

// [1] cps2.cpp:8668-8702,12572.
#[rustfmt::skip]
pub static SSF2R1: RomSetDef = RomSetDef {
    parent: Some("ssf2"),
    entries: &[
        chip(program(0), "ssfe.03", 0xa597_745d, b"5b12e09c14f0ea93b668b97ca2d27a686c85f641"),
        chip(program(3), "ssfe.06", 0x70d4_70c5, b"ba03c8f4c76f72f4483e91547e03d1a0cf6db485"),
        chip(Z80, "ssf.01", 0xeb24_7e8c, b"24296c18d9b1136d69712bf1c9d9d15463041e83"),
        BANKS,
    ],
    ..RomSetDef::empty("ssf2r1")
};

// [1] cps2.cpp:8740-8778,12574.
// The added chip hides the original ssfu.03a in the first socket.
#[rustfmt::skip]
pub static SSF2US2: RomSetDef = RomSetDef {
    parent: Some("ssf2"),
    entries: &[
        chip(program(0), "super stf 2 super ii rom-08 usa", 0xd48d_35c9, b"daa54f2ae6f5015330195aa6f568442bc777beb7"),
        chip(program(1), "ssfu.04a", 0x935c_ea44, b"1360254debf179919def1485b5758f529c94f65a"),
        chip(program(2), "ssfu.05", 0xa0ac_b28a, b"55c0c0ea9b9e6ef8d7c12f888cf42b6418bbf82e"),
        chip(program(3), "ssfu.06", 0x4741_3dcf, b"1a94e38ee899e6356ad22bde4f85e99dd3b6a934"),
        chip(program(4), "super stf 2 super ii rom-07 usa", 0x460d_f588, b"3f20d4ac509d03b276752c1f777178a7234ff821"),
        chip(SECURITY, "ssf2u.key", 0x2f4f_8e9d, b"93f7570846b76464b2ec7d37a1ee1148ef1ce76e"),
        chip(Z80, "ssf.01", 0xeb24_7e8c, b"24296c18d9b1136d69712bf1c9d9d15463041e83"),
        BANKS,
    ],
    ..RomSetDef::empty("ssf2us2")
};

// [1] cps2.cpp:8780-8814,12575.
#[rustfmt::skip]
pub static SSF2A: RomSetDef = RomSetDef {
    parent: Some("ssf2"),
    entries: &[
        chip(program(0), "ssfa.03b", 0x83a0_59bf, b"3279a792fb884f856cd5bac59eaae7d9e3be286c"),
        chip(program(1), "ssfa.04a", 0x5d87_3642, b"74e3541ed586454a8b56e331bc9ffdb8d69f7983"),
        chip(program(2), "ssfa.05", 0xf8fb_4de2, b"e3cde329405d4d59b7c234a30a7c178afb22deef"),
        chip(program(3), "ssfa.06b", 0x3185_d19d, b"9a354b0ee6243a3aaaa0027cce438dcfd9f93a74"),
        chip(program(4), "ssfa.07", 0x36e2_9217, b"86563b42676c923c6e3d760e22621e687de3a991"),
        chip(SECURITY, "ssf2a.key", 0x5fb6_013f, b"d027d04136e208ace6d31163c5e6de18e96694e6"),
        chip(Z80, "ssf.01", 0xeb24_7e8c, b"24296c18d9b1136d69712bf1c9d9d15463041e83"),
        BANKS,
    ],
    ..RomSetDef::empty("ssf2a")
};

// [1] cps2.cpp:8816-8850,12576.
#[rustfmt::skip]
pub static SSF2AR1: RomSetDef = RomSetDef {
    parent: Some("ssf2"),
    entries: &[
        chip(program(0), "ssfa.03a", 0xd2a3_c520, b"514131f0d8a7c6b5bf68630250e4b1b5983d490d"),
        chip(program(1), "ssfa.04a", 0x5d87_3642, b"74e3541ed586454a8b56e331bc9ffdb8d69f7983"),
        chip(program(2), "ssfa.05", 0xf8fb_4de2, b"e3cde329405d4d59b7c234a30a7c178afb22deef"),
        chip(program(3), "ssfa.06", 0xaa8a_cee7, b"e696b0391e41728f0cc7f190681c5fa7c96a3f81"),
        chip(program(4), "ssfa.07", 0x36e2_9217, b"86563b42676c923c6e3d760e22621e687de3a991"),
        chip(SECURITY, "ssf2a.key", 0x5fb6_013f, b"d027d04136e208ace6d31163c5e6de18e96694e6"),
        chip(Z80, "ssf.01", 0xeb24_7e8c, b"24296c18d9b1136d69712bf1c9d9d15463041e83"),
        BANKS,
    ],
    ..RomSetDef::empty("ssf2ar1")
};

// [1] cps2.cpp:8852-8886,12577.
#[rustfmt::skip]
pub static SSF2J: RomSetDef = RomSetDef {
    parent: Some("ssf2"),
    entries: &[
        chip(program(0), "ssfj.03b", 0x5c2e_356d, b"379f1e508778adda4a4087ec52c89b2253265f82"),
        chip(program(1), "ssfj.04a", 0x013b_d55c, b"2482f823a980d45baeea8009dadae7f996bcdb5d"),
        chip(program(2), "ssfj.05", 0x0918_d19a, b"c23be61dd193058eb1391d39fbc22fbcf0640ee0"),
        chip(program(3), "ssfj.06b", 0x014e_0c6d, b"4a5689a05900564c2544c95741cd450ce55da0a7"),
        chip(program(4), "ssfj.07", 0xeb6a_9b1b, b"daedb669b0025f6efb0f3302a40d88dcde2fc76f"),
        chip(SECURITY, "ssf2j.key", 0xbca4_5cc2, b"5e9ccfde4b476efdce4e4fcbaf8facefe41a4c89"),
        chip(Z80, "ssf.01", 0xeb24_7e8c, b"24296c18d9b1136d69712bf1c9d9d15463041e83"),
        BANKS,
    ],
    ..RomSetDef::empty("ssf2j")
};

// [1] cps2.cpp:8888-8922,12578.
#[rustfmt::skip]
pub static SSF2JR1: RomSetDef = RomSetDef {
    parent: Some("ssf2"),
    entries: &[
        chip(program(0), "ssfj.03a", 0x0bbf_1304, b"be93b559ebfcc0fd72cde787c5ea4f50eac52bbf"),
        chip(program(1), "ssfj.04a", 0x013b_d55c, b"2482f823a980d45baeea8009dadae7f996bcdb5d"),
        chip(program(2), "ssfj.05", 0x0918_d19a, b"c23be61dd193058eb1391d39fbc22fbcf0640ee0"),
        chip(program(3), "ssfj.06", 0xd808_a6cd, b"214a4281abacdf6b74b7f51379a93cc64b4c1d7d"),
        chip(program(4), "ssfj.07", 0xeb6a_9b1b, b"daedb669b0025f6efb0f3302a40d88dcde2fc76f"),
        chip(SECURITY, "ssf2j.key", 0xbca4_5cc2, b"5e9ccfde4b476efdce4e4fcbaf8facefe41a4c89"),
        chip(Z80, "ssf.01", 0xeb24_7e8c, b"24296c18d9b1136d69712bf1c9d9d15463041e83"),
        BANKS,
    ],
    ..RomSetDef::empty("ssf2jr1")
};

// [1] cps2.cpp:8924-8958,12579.
#[rustfmt::skip]
pub static SSF2JR2: RomSetDef = RomSetDef {
    parent: Some("ssf2"),
    entries: &[
        chip(program(0), "ssfj.03", 0x7eb0_efed, b"c389301cf26cc72ef10c20a7d37223622d05e9ca"),
        chip(program(1), "ssfj.04", 0xd732_2164, b"b83c8523d152384a3eb9f459685b11c6e77cd6d4"),
        chip(program(2), "ssfj.05", 0x0918_d19a, b"c23be61dd193058eb1391d39fbc22fbcf0640ee0"),
        chip(program(3), "ssfj.06", 0xd808_a6cd, b"214a4281abacdf6b74b7f51379a93cc64b4c1d7d"),
        chip(program(4), "ssfj.07", 0xeb6a_9b1b, b"daedb669b0025f6efb0f3302a40d88dcde2fc76f"),
        chip(SECURITY, "ssf2j.key", 0xbca4_5cc2, b"5e9ccfde4b476efdce4e4fcbaf8facefe41a4c89"),
        chip(Z80, "ssf.01", 0xeb24_7e8c, b"24296c18d9b1136d69712bf1c9d9d15463041e83"),
        BANKS,
    ],
    ..RomSetDef::empty("ssf2jr2")
};

// [1] cps2.cpp:8960-8994,12580.
#[rustfmt::skip]
pub static SSF2H: RomSetDef = RomSetDef {
    parent: Some("ssf2"),
    entries: &[
        chip(program(0), "ssfh.03", 0xb086_b355, b"c0ee70fa44081ebf09a72910ce1b733b019aaf71"),
        chip(program(1), "ssfh.04", 0x1e62_9b29, b"1c1043610cae9ea6cb3139a1c14d53a6fcd91d02"),
        chip(program(2), "ssfh.05", 0xb599_7e10, b"fe9502a5dfc1dfba80d0246056eae5f3b47897a7"),
        chip(program(3), "ssfh.06", 0x793b_8fad, b"e0e30dbd7a95636e592fc58577179f12b7b4ea76"),
        chip(program(4), "ssfh.07", 0xcbb9_2ac3, b"f5dd189757b11ea39ff8ead8d7e9bd3b97934a94"),
        chip(SECURITY, "ssf2h.key", 0x8331_bc8e, b"2d290871023f77cfe4eae3bd8611bb1a5f98df03"),
        chip(Z80, "ssf.01", 0xeb24_7e8c, b"24296c18d9b1136d69712bf1c9d9d15463041e83"),
        BANKS,
    ],
    ..RomSetDef::empty("ssf2h")
};

// [1] cps2.cpp:9359-9394,12607.
#[rustfmt::skip]
pub static SSF2TA: RomSetDef = RomSetDef {
    parent: Some("ssf2t"),
    entries: &[
        chip(program(0), "sfxa.03c", 0x04b9_ff34, b"69feb2c9c03634e6f964dae310d7b72b4c76140d"),
        chip(program(1), "sfxa.04a", 0x16ea_5f7a, b"08404c6a79b9a36eceb06e0d3e1d747a21fac186"),
        chip(program(2), "sfxa.05", 0x53d6_1f0c, b"b30e666d0dae7b738a76a27d1d68fbb9a630c27c"),
        chip(program(3), "sfxa.06a", 0x066d_09b5, b"221972629b094809f7c431f86b3f3b10354487b5"),
        chip(program(4), "sfxa.07", 0xa428_257b, b"620f3a264b2c82ef1af0e33310d110e1f3e6fddf"),
        chip(program(5), "sfxa.08", 0x39be_596c, b"f7ab80e64cbb703535dd39b875273eefa57df489"),
        chip(SECURITY, "ssf2ta.key", 0xc11f_a8e9, b"9e9fcfaa40e792b0ebf4585f1f8995e5e3fee3fd"),
    ],
    ..RomSetDef::empty("ssf2ta")
};

// [1] cps2.cpp:9396-9431,12608.
#[rustfmt::skip]
pub static SSF2TH: RomSetDef = RomSetDef {
    parent: Some("ssf2t"),
    entries: &[
        chip(program(0), "sfxh.03c", 0xfbe8_0dfe, b"b9c5f0a0f6ae7839e348c870ac87b16dbb665bd9"),
        chip(program(1), "sfxh.04a", 0xef9d_d4b1, b"3c5d76e6ae7db91f9287f341c32e3b7a75e256f6"),
        chip(program(2), "sfxh.05", 0x09e5_6ecc, b"a333a67994ca543826466a17342cfe4be6da0024"),
        chip(program(3), "sfxh.06a", 0xe6f2_10be, b"87107096863fc0c3d47b6e50f95cb26706728dbc"),
        chip(program(4), "sfxh.07", 0x900b_a1a4, b"4206de5f17def6a8a98fc9b0b52d3e2c4de587d3"),
        chip(program(5), "sfxh.08", 0xc15f_0424, b"de9f7075f02653c4edef0e6f4a1210a9b2711d28"),
        chip(program(6), "sfxh.09", 0x5b92_b3f9, b"20aabb87cceecf0e8ccd308c5853b223fb931750"),
        chip(SECURITY, "ssf2th.key", 0xf6ce_6a35, b"fc0704cb7f2da70f8d8b83d323c8eab851dfae89"),
    ],
    ..RomSetDef::empty("ssf2th")
};

// [1] cps2.cpp:9285-9320,12609.
#[rustfmt::skip]
pub static SSF2TU: RomSetDef = RomSetDef {
    parent: Some("ssf2t"),
    entries: &[
        chip(program(0), "sfxu.03e", 0xd6ff_689e, b"bea1a8aafbbbe9cb0895561a57dead1579361a8e"),
        chip(program(1), "sfxu.04a", 0x532b_5ffd, b"769a8a9d4e04e291ce7427b89e537bba2258ca82"),
        chip(program(2), "sfxu.05", 0xffa3_c6de, b"7cce55a3e07b5ba2e2e37e4c66a52678a1b19a63"),
        chip(program(3), "sfxu.06b", 0x83f9_382b, b"273ff4d4242ce22b755d35e5d2cf2517d625bdd2"),
        chip(program(4), "sfxu.07a", 0x6ab6_73e8, b"840af0d0ce634fb98e4f89173c4f1f95ec2cf94b"),
        chip(program(5), "sfxu.08", 0xb3c7_1810, b"b51515f4f4aee5bbbfc8b79372d0bc6e0c140912"),
        chip(SECURITY, "ssf2tu.key", 0xf7d6_2def, b"27a797fd6fe435e14ca334947df38d56f89f79de"),
    ],
    ..RomSetDef::empty("ssf2tu")
};

// [1] cps2.cpp:9322-9357,12610.
#[rustfmt::skip]
pub static SSF2TUR1: RomSetDef = RomSetDef {
    parent: Some("ssf2t"),
    entries: &[
        chip(program(0), "sfxu.03c", 0x86e4_a335, b"04db3fd519973aeb7b32be62871e0fb4605946eb"),
        chip(program(1), "sfxu.04a", 0x532b_5ffd, b"769a8a9d4e04e291ce7427b89e537bba2258ca82"),
        chip(program(2), "sfxu.05", 0xffa3_c6de, b"7cce55a3e07b5ba2e2e37e4c66a52678a1b19a63"),
        chip(program(3), "sfxu.06a", 0xe4c0_4c99, b"01fe284363e4795e7bdf4206f54a6108fcdac18b"),
        chip(program(4), "sfxu.07", 0xd819_9e41, b"aa5647446f7e076cdf895dd5cbc5b30a8d4fdac2"),
        chip(program(5), "sfxu.08", 0xb3c7_1810, b"b51515f4f4aee5bbbfc8b79372d0bc6e0c140912"),
        chip(SECURITY, "ssf2tu.key", 0xf7d6_2def, b"27a797fd6fe435e14ca334947df38d56f89f79de"),
    ],
    ..RomSetDef::empty("ssf2tur1")
};

// [1] cps2.cpp:9433-9468,12611.
#[rustfmt::skip]
pub static SSF2XJ: RomSetDef = RomSetDef {
    parent: Some("ssf2t"),
    entries: &[
        chip(program(0), "sfxj.03d", 0x50b5_2b37, b"dc0330fcbffbc0077faa20d34a28d6a49b04639e"),
        chip(program(1), "sfxj.04a", 0xaf77_67b4, b"61e7364408bf07c01634913c112b6245acce48ab"),
        chip(program(2), "sfxj.05", 0xf4ff_18f5, b"aa713c9e1a2eba35bf1c9b40bb262ff7e46b9ce4"),
        chip(program(3), "sfxj.06b", 0x4134_77c2, b"63bf120566db0c23cc726e7cdbf78428582c694f"),
        chip(program(4), "sfxj.07a", 0xa18b_3d83, b"f08dd30a1b864fdd5d05d58a0b43e65077702d32"),
        chip(program(5), "sfxj.08", 0x2de7_6f10, b"8cbe96dfeaa41306caa2819b82272ce3b0b9f926"),
        chip(SECURITY, "ssf2xj.key", 0x160d_1424, b"187baff83b54acfdcedd9b9222a4cc768040c622"),
    ],
    ..RomSetDef::empty("ssf2xj")
};

// [1] cps2.cpp:9471-9506,12612.
#[rustfmt::skip]
pub static SSF2XJR1: RomSetDef = RomSetDef {
    parent: Some("ssf2t"),
    entries: &[
        chip(program(0), "sfxj.03c", 0xa741_7b79, b"189c3ed546bb2844e9fa9fe7e9aacef728bc8939"),
        chip(program(1), "sfxj.04a", 0xaf77_67b4, b"61e7364408bf07c01634913c112b6245acce48ab"),
        chip(program(2), "sfxj.05", 0xf4ff_18f5, b"aa713c9e1a2eba35bf1c9b40bb262ff7e46b9ce4"),
        chip(program(3), "sfxj.06a", 0x260d_0370, b"5339cf87000caef74d491815391be59cfd701c8b"),
        chip(program(4), "sfxj.07", 0x1324_d02a, b"c23a6ea09819bd33b6e2f58aa28c317ce53a46a0"),
        chip(program(5), "sfxj.08", 0x2de7_6f10, b"8cbe96dfeaa41306caa2819b82272ce3b0b9f926"),
        chip(SECURITY, "ssf2xj.key", 0x160d_1424, b"187baff83b54acfdcedd9b9222a4cc768040c622"),
    ],
    ..RomSetDef::empty("ssf2xjr1")
};

// [1] cps2.cpp:9509-9570,12613.
#[rustfmt::skip]
pub static SSF2XJR1R: RomSetDef = RomSetDef {
    parent: Some("ssf2t"),
    entries: &[
        chip(program(0), "sfxo.03c", 0x2ba3_3dc6, b"ab31046c1604eae30e55eb0e03804c98765d578e"),
        chip(program(1), "sfxo.04a", 0xba66_3dd7, b"46baf0a48e4fd807098aa48e34625964b279a223"),
        chip(program(2), "sfxo.05", 0x1321_625c, b"af5bce813bc2d8d406c7cb30ba5cb61b17b74efd"),
        chip(program(3), "sfxo.06a", 0x0cc4_90ed, b"59c708ff3824964bddaa508e2aea2d6f26742d40"),
        chip(program(4), "sfxo.07", 0x64b9_015e, b"1b22029e2c8304e5dcda01c2e48c24e89d93b13b"),
        chip(program(5), "sfxo.08", 0xb60f_4b58, b"1db3876daef85713a22dbc42f76a26a47fa26079"),
        chip(program(6), "sfxo.09", 0x642f_ae3f, b"746df99b826b9837bba267104132161153c1daff"),
        chip(SECURITY, "ssf2xjr1r.key", 0x82c8_6e63, b"e99efc6a5652fb96489ffcd7bcc6a1726b08d56b"),
        chip(half_pcm(0), "ssf.51a", 0x9eda_6954, b"28e007e8dcea127ffd82fe243a4729fa765347d6"),
        chip(half_pcm(1), "ssf.52a", 0x355f_6589, b"86f7243bc8ed22760658779d0f8810b1e1f9cdd6"),
        chip(half_pcm(2), "ssf.53a", 0xd5d0_8a05, b"78549077a105384c7b1b609dc2e9e115dea4a220"),
        chip(half_pcm(3), "ssf.54a", 0x9307_25eb, b"5ff27e89f4c203207d2a762776fa014a31ab5409"),
        chip(half_pcm(4), "ssf.55a", 0x827a_bf3c, b"51d9ed9b182bcf24b0ccc3e99a781750609fec58"),
        chip(half_pcm(5), "ssf.56a", 0x3919_c0e5, b"23b21b13775c62f0c8ee6b9db403196397981b27"),
        chip(half_pcm(6), "ssf.57a", 0x1ba9_bfa6, b"e010e66aea28b2688ccf6feaf678728bab89a852"),
        chip(half_pcm(7), "ssf.58a", 0x0c89_a272, b"55eb7322c8498e0897165a689feb0406caa09db6"),
        chip(words(0, 0, 512), "ssf.69", 0xe912_3f9f, b"a44ea524cf4fba9c27d47b404f9e5f8ef0894365"),
        chip(words(2, 0, 512), "ssf.70", 0x2f82_01f3, b"630beb3b5ca018582d77f2ecfb72451ef934de43"),
        chip(words(4, 0, 512), "ssf.71", 0x0fa3_34b4, b"ae14a6be82e445c90af0ec6d439f0f0368dd0c56"),
        chip(words(6, 0, 512), "ssf.72", 0xb767_40d3, b"5d0e1624bc2b04483ad5ebc06dd10824d9f5599e"),
        chip(words(8, 0, 512), "ssf.73", 0x14f0_58ec, b"6c7f455e117f5419d7e2324cfd67f8f9c243be58"),
        chip(words(10, 0, 512), "ssf.74", 0x800c_3ae9, b"e4e7679495665811c043ef6cd9c949d95902e33e"),
        chip(words(12, 0, 512), "sfx.75", 0x06cf_540b, b"b0e68c2d199dcc9c9ea1f1926ee2691cced434d4"),
        chip(words(14, 0, 512), "sfx.76", 0x7108_4e42, b"9b8755b4c5a0c36ebcf6b12801d21fb7ef011638"),
        chip(words(0, 1, 512), "ssf.59", 0x6eb3_ee4d, b"7bb3aa3dc1a6e2ddde985463185035f63cd1f9e3"),
        chip(words(2, 1, 512), "ssf.60", 0x2bcf_1eda, b"64da42c81d42031f90636bf223277973ac3869b3"),
        chip(words(4, 1, 512), "ssf.61", 0x3330_cc11, b"d118fee0962470954638921e27f31ef8c1190ea5"),
        chip(words(6, 1, 512), "ssf.62", 0x96e2_ead3, b"47dfeea824d607e610201c816a81be33ee037993"),
        chip(words(8, 1, 512), "ssf.63", 0xe356_a275, b"36b750e5b9e4a3ec6c19af5865d4d262e2b67188"),
        chip(words(10, 1, 512), "ssf.64", 0xfec5_698b, b"53648953af987bcae5a9a5445c30f2ec594bfc30"),
        chip(words(12, 1, 512), "sfx.65", 0x69da_0751, b"fbc92b06348a15eeffd2f122cb39ff05a8025023"),
        chip(words(14, 1, 512), "sfx.66", 0xcc53_ec15, b"4caaa975fcc2fb4f5f63ff2c373a42a5e2dbd724"),
        chip(words(0, 2, 512), "ssf.79", 0xcf0d_44a8, b"02dc2ca7a7fed1af4f13298b5af7af986f085b60"),
        chip(words(2, 2, 512), "ssf.80", 0x56a1_53a4, b"29b9d53ab0d86a1d0e72d33a7c7968cc54f3f90b"),
        chip(words(4, 2, 512), "ssf.81", 0x5484_e5f6, b"70b085f280f562e624eb0b6ee22ba6c15b71cee9"),
        chip(words(6, 2, 512), "ssf.82", 0xfce6_b7f5, b"1d323f8aa522d7646dd23d841f6e4c2b264e5b27"),
        chip(words(8, 2, 512), "ssf.83", 0x042d_7970, b"dd4fae1666ceca24545ea665ad5d906f9066b2d6"),
        chip(words(10, 2, 512), "ssf.84", 0x88c4_72e6, b"a4681364b2434e40a2c881bf0aafb8eff39d823b"),
        chip(words(12, 2, 512), "sfx.85", 0xa7d6_6348, b"b9f8620106219bdb13cd7c497f1cac80514aa565"),
        chip(words(14, 2, 512), "sfx.86", 0xcf91_19c8, b"dccd5931e21568ef69f71798b07b681f1933027b"),
        chip(words(0, 3, 512), "ssf.89", 0x6d37_4ad9, b"1070e829e20b11f02bd64b213b08bd8487602f29"),
        chip(words(2, 3, 512), "ssf.90", 0x34cf_8bcf, b"ad19cdc16ebedb6614d7fa4228f14f3c3d2ee166"),
        chip(words(4, 3, 512), "ssf.91", 0xd796_ea3f, b"96887ddfefa267ed7628df1aa742285c62c97b0d"),
        chip(words(6, 3, 512), "ssf.92", 0xc85f_b7e3, b"0440813b52704285a591e3152643967c2cde8c63"),
        chip(words(8, 3, 512), "ssf.93", 0x6c50_c2b5, b"027963231450e075f9b2b7136f6499baca96594d"),
        chip(words(10, 3, 512), "ssf.94", 0x5954_9f63, b"019677eba92eb1cf463e15cd98383aab04de63bf"),
        chip(words(12, 3, 512), "sfx.95", 0x86c9_7869, b"179117e7c887685e322f97a21461eb05de44d1ee"),
        chip(words(14, 3, 512), "sfx.96", 0x1c0e_1989, b"fac63bae9129a656c12e5665dc0eaddc9017821f"),
    ],
    ..RomSetDef::empty("ssf2xjr1r")
};

// [1] cps2.cpp:7142-7167,12669.
#[rustfmt::skip]
pub static SFAR1: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfze.03c", 0xa1b6_9dd7, b"b41440eba8f33eed955c987a04d99fca6c5c90e5"),
        chip(program(1), "sfze.04b", 0xbb90_acd5, b"a19795963b90f1152f44cae29e78dd2ce67a41d6"),
    ],
    ..RomSetDef::empty("sfar1")
};

// [1] cps2.cpp:7169-7194,12670.
#[rustfmt::skip]
pub static SFAR2: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfze.03b", 0x2bf5_708e, b"6ce55082e0befef47f25b4be76c607d79ec0828c"),
        chip(program(1), "sfz.04a", 0x5f99_e9a5, b"e9f286315d17096adc08e6b4e6ff7c5351f5bef3"),
    ],
    ..RomSetDef::empty("sfar2")
};

// [1] cps2.cpp:7196-7221,12671.
#[rustfmt::skip]
pub static SFAR3: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfze.03a", 0xfdbc_d434, b"1d5f9b821d9e0d45be61896969500b877a112fad"),
        chip(program(1), "sfz.04", 0x0c43_6d30, b"84229896c99bb2a4fbbab33644f779c9f86704fb"),
        chip(program(2), "sfz.05", 0x1f36_3612, b"87203b5db2d3887762da431d6fc2f2b76d4feedb"),
    ],
    ..RomSetDef::empty("sfar3")
};

// [1] cps2.cpp:7223-7248,12672.
#[rustfmt::skip]
pub static SFAU: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfzu.03a", 0x49fc_7db9, b"2a13d987fade88e0372f418cf451f34de67372d5"),
        chip(program(1), "sfz.04a", 0x5f99_e9a5, b"e9f286315d17096adc08e6b4e6ff7c5351f5bef3"),
        chip(SECURITY, "sfau.key", 0x1dd0_998d, b"6fe6fc5a7984de068b4a31ae64cd06b57aac682e"),
    ],
    ..RomSetDef::empty("sfau")
};

// [1] cps2.cpp:7250-7275,12673.
#[rustfmt::skip]
pub static SFZA: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfza.03b", 0xca91_bed9, b"af238a4a1b87fa09ae7da7e0c41964c95dae6513"),
        chip(program(1), "sfz.04a", 0x5f99_e9a5, b"e9f286315d17096adc08e6b4e6ff7c5351f5bef3"),
        chip(SECURITY, "sfza.key", 0x2aa6_ac63, b"0dc4732d7f1dc5742db646d5dc22fab2dc1620dc"),
    ],
    ..RomSetDef::empty("sfza")
};

// [1] cps2.cpp:7277-7302,12674.
#[rustfmt::skip]
pub static SFZAR1: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfza.03a", 0xf38d_8c8d, b"06770ea1944da5867483e647a306591be454d25e"),
        chip(program(1), "sfz.04", 0x0c43_6d30, b"84229896c99bb2a4fbbab33644f779c9f86704fb"),
        chip(program(2), "sfz.05", 0x1f36_3612, b"87203b5db2d3887762da431d6fc2f2b76d4feedb"),
        chip(SECURITY, "sfza.key", 0x2aa6_ac63, b"0dc4732d7f1dc5742db646d5dc22fab2dc1620dc"),
    ],
    ..RomSetDef::empty("sfzar1")
};

// [1] cps2.cpp:7304-7329,12675.
#[rustfmt::skip]
pub static SFZJ: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfzj.03c", 0xf544_4120, b"22158894971754ad83b8eeb8bdfb9874794b98c0"),
        chip(SECURITY, "sfzj.key", 0x355d_85b8, b"5da2c407852ce7b28153f3f94de8328802ff2f2d"),
    ],
    ..RomSetDef::empty("sfzj")
};

// [1] cps2.cpp:7331-7356,12676.
#[rustfmt::skip]
pub static SFZJR1: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfzj.03b", 0x8442_20c2, b"ff295207e0f9679285d805aa494537ae7daf1634"),
        chip(program(1), "sfz.04a", 0x5f99_e9a5, b"e9f286315d17096adc08e6b4e6ff7c5351f5bef3"),
        chip(SECURITY, "sfzj.key", 0x355d_85b8, b"5da2c407852ce7b28153f3f94de8328802ff2f2d"),
    ],
    ..RomSetDef::empty("sfzjr1")
};

// [1] cps2.cpp:7358-7383,12677.
#[rustfmt::skip]
pub static SFZJR2: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfzj.03a", 0x3cfc_e93c, b"5f64e9707cb3d911f44e041d980e4b2250f49d75"),
        chip(program(1), "sfz.04", 0x0c43_6d30, b"84229896c99bb2a4fbbab33644f779c9f86704fb"),
        chip(program(2), "sfz.05", 0x1f36_3612, b"87203b5db2d3887762da431d6fc2f2b76d4feedb"),
        chip(SECURITY, "sfzj.key", 0x355d_85b8, b"5da2c407852ce7b28153f3f94de8328802ff2f2d"),
    ],
    ..RomSetDef::empty("sfzjr2")
};

// [1] cps2.cpp:7385-7410,12678.
#[rustfmt::skip]
pub static SFZH: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfzh.03d", 0x6e08_cbe0, b"c9d0e709004677b51efe0b62e0ae9b681dde1744"),
        chip(program(1), "sfz.04c", 0xbb90_acd5, b"a19795963b90f1152f44cae29e78dd2ce67a41d6"),
        chip(program(2), "sfz.05c", 0x0810_544d, b"5f39bda3e7b16508eb58e5a2e0cc58c09cf428ce"),
        chip(SECURITY, "sfzh.key", 0x4763_446f, b"f1397e31f85fc35f8d4aeee638c414595ca09ce1"),
    ],
    ..RomSetDef::empty("sfzh")
};

// [1] cps2.cpp:7412-7437,12679.
#[rustfmt::skip]
pub static SFZHR1: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfzh.03c", 0xbce6_35aa, b"323da2de6c3ff6fd8c2c66ce6bd1d287873db9b1"),
        chip(program(1), "sfz.04a", 0x5f99_e9a5, b"e9f286315d17096adc08e6b4e6ff7c5351f5bef3"),
        chip(SECURITY, "sfzh.key", 0x4763_446f, b"f1397e31f85fc35f8d4aeee638c414595ca09ce1"),
    ],
    ..RomSetDef::empty("sfzhr1")
};

// [1] cps2.cpp:7439-7464,12680.
#[rustfmt::skip]
pub static SFZB: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfzb.03g", 0x3488_62d4, b"b48c7df17f8b681fc726931dbf81f5aeb762a5b3"),
        chip(program(1), "sfzb.04e", 0x8d9b_2480, b"405305c1572908d00eab735f28676fbbadb4fac6"),
        chip(SECURITY, "sfzb.key", 0xb057_0359, b"1d35b79cc1c48c866d381f9a0a4b40626ec617c5"),
    ],
    ..RomSetDef::empty("sfzb")
};

// [1] cps2.cpp:7466-7491,12681.
#[rustfmt::skip]
pub static SFZBR1: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfzb.03e", 0xecba_89a3, b"5a3d7a978b6dc1f334eddf8e065318d60501f223"),
        chip(SECURITY, "sfzb.key", 0xb057_0359, b"1d35b79cc1c48c866d381f9a0a4b40626ec617c5"),
    ],
    ..RomSetDef::empty("sfzbr1")
};

// [1] cps2.cpp:7525-7555,12717.
#[rustfmt::skip]
pub static SFA2U: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2u.03a", 0xd03e_504f, b"14173d650ca4ca7f53e6dab76bac6e2724ff3d9d"),
        chip(program(1), "sz2u.04a", 0xfae0_e9c3, b"d84cfbf16079f9987df683911b83896b80b52b1a"),
        chip(program(2), "sz2u.05a", 0xd02d_d758, b"581bcd451b1d081b9b73d4a1b485da9f29756613"),
        chip(program(3), "sz2u.06", 0xc5c8_eb63, b"4ea033834c7b260877335296f88c0db484dea289"),
        chip(program(4), "sz2u.07", 0x5de0_1cc5, b"b19bfe970b217c96e782860fc3ae3fcb976ed30d"),
        chip(program(5), "sz2u.08", 0xbea1_1d56, b"a1d475066d36de7cc5d931671ccdcd89737bc7ee"),
        chip(SECURITY, "sfa2u.key", 0x4a8d_91ef, b"e22567ab83b35c39c6545742bc85ca98ae97f288"),
    ],
    ..RomSetDef::empty("sfa2u")
};

// [1] cps2.cpp:7557-7587,12718.
#[rustfmt::skip]
pub static SFA2UR1: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2u.03", 0x84a0_9006, b"334c33f9eb324d71443cc9c44e94f5a72451fa3f"),
        chip(program(1), "sz2u.04", 0xac46_e5ed, b"a01b57daba4c255d5f07465c553bcbfe51d9ab0d"),
        chip(program(2), "sz2u.05", 0x6c0c_79d3, b"ae2a4e2903beec1f10fff6edac1a2385d6ac1c38"),
        chip(program(3), "sz2u.06", 0xc5c8_eb63, b"4ea033834c7b260877335296f88c0db484dea289"),
        chip(program(4), "sz2u.07", 0x5de0_1cc5, b"b19bfe970b217c96e782860fc3ae3fcb976ed30d"),
        chip(program(5), "sz2u.08", 0xbea1_1d56, b"a1d475066d36de7cc5d931671ccdcd89737bc7ee"),
        chip(SECURITY, "sfa2u.key", 0x4a8d_91ef, b"e22567ab83b35c39c6545742bc85ca98ae97f288"),
    ],
    ..RomSetDef::empty("sfa2ur1")
};

// [1] cps2.cpp:7589-7619,12719.
#[rustfmt::skip]
pub static SFZ2J: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2j.03b", 0x3e1e_2e85, b"11447b08803d6bf7aeca7aa348b817bd6d448fe8"),
        chip(program(1), "sz2j.04b", 0xf53d_6c45, b"674c06b2775834887db3b7705941feea7367f500"),
        chip(program(2), "sz2j.05b", 0xdd22_4156, b"85d29f2a288430d51c53b88130f255131e5dc601"),
        chip(program(3), "sz2j.06b", 0xa45a_75a6, b"e9cd4ad08ac0d058e9e1660acb07eb350a141fd6"),
        chip(program(4), "sz2j.07b", 0x6352_f038, b"720a9865ecd0b34315c59ee88d137b4afcdd91cb"),
        chip(program(5), "sz2j.08b", 0x92b6_6e01, b"f09cb38aa49b22a9c98219fb2ad8a66b11fa5872"),
        chip(SECURITY, "sfz2j.key", 0x455b_d098, b"6a928a2d44f416ccdb0c09a8dd7466ac12f38110"),
    ],
    ..RomSetDef::empty("sfz2j")
};

// [1] cps2.cpp:7621-7651,12720.
#[rustfmt::skip]
pub static SFZ2JR1: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2j.03a", 0x9746_1e28, b"8fbe4c9a59f51612f86adb8ef5057e43be0348bf"),
        chip(program(1), "sz2j.04a", 0xae48_51a9, b"4771bc22fe1b376b753a68506c012c52bd4b886d"),
        chip(program(2), "sz2.05a", 0x98e8_e992, b"41745b63e6b3888081d189b8315ed3b7526b3d20"),
        chip(program(4), "sz2j.07a", 0xd910_b2a2, b"aa201660caa9cef993c147a1077c9e7767b34a78"),
        chip(SECURITY, "sfz2j.key", 0x455b_d098, b"6a928a2d44f416ccdb0c09a8dd7466ac12f38110"),
    ],
    ..RomSetDef::empty("sfz2jr1")
};

// [1] cps2.cpp:7653-7683,12721.
#[rustfmt::skip]
pub static SFZ2A: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2a.03a", 0x30d2_099f, b"d4c7d8c2ad08cae228544bd692aedecd4fab829c"),
        chip(program(1), "sz2a.04a", 0x1cc9_4db1, b"518151f443ff5219b20c9fd59b7614920302aecd"),
        chip(program(2), "sz2.05a", 0x98e8_e992, b"41745b63e6b3888081d189b8315ed3b7526b3d20"),
        chip(program(4), "sz2a.07a", 0x0aed_2494, b"7beb1a394f17cd78a27128292b626aae28754ca2"),
        chip(SECURITY, "sfz2a.key", 0x777b_7358, b"afae8510347495835936fa04acab72afbff7a3dd"),
    ],
    ..RomSetDef::empty("sfz2a")
};

// [1] cps2.cpp:7685-7715,12722.
#[rustfmt::skip]
pub static SFZ2B: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2b.03b", 0x1ac1_2812, b"b948b939021ffe20437b19325fe94daa072c1271"),
        chip(program(1), "sz2b.04b", 0xe4ff_af68, b"e22bb4f92a965108570c2beee1fd533380838d90"),
        chip(program(2), "sz2b.05a", 0xdd22_4156, b"85d29f2a288430d51c53b88130f255131e5dc601"),
        chip(program(3), "sz2b.06a", 0xa45a_75a6, b"e9cd4ad08ac0d058e9e1660acb07eb350a141fd6"),
        chip(program(4), "sz2b.07a", 0x7d19_d5ec, b"ab88dfcb2029499578837b8f97fbf55412c8f756"),
        chip(program(5), "sz2b.08", 0x92b6_6e01, b"f09cb38aa49b22a9c98219fb2ad8a66b11fa5872"),
        chip(SECURITY, "sfz2b.key", 0x35b1_df07, b"acdac3c4d422a34529f3c7a151d1d3ab9404f999"),
    ],
    ..RomSetDef::empty("sfz2b")
};

// [1] cps2.cpp:7717-7747,12723.
#[rustfmt::skip]
pub static SFZ2BR1: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2b.03", 0xe6ce_530b, b"044c3f6f6c64d18f4f9ce96b67ff86b3c8bcd065"),
        chip(program(1), "sz2b.04", 0x1605_a0cb, b"5041c87dbb3ed41fe1cb3e9eade195bc2f7cba2a"),
        chip(program(4), "sz2b.07", 0x947e_8ac6, b"da82be7cba9cd557da3ee35be9194130a959d5cb"),
        chip(program(5), "sz2b.08", 0x92b6_6e01, b"f09cb38aa49b22a9c98219fb2ad8a66b11fa5872"),
        chip(SECURITY, "sfz2b.key", 0x35b1_df07, b"acdac3c4d422a34529f3c7a151d1d3ab9404f999"),
    ],
    ..RomSetDef::empty("sfz2br1")
};

// [1] cps2.cpp:7749-7779,12724.
#[rustfmt::skip]
pub static SFZ2H: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2h.03", 0xbfed_df5b, b"dd4a748ba8674725a399b78e721ff9c7adaaf890"),
        chip(program(1), "sz2h.04", 0xea50_09fb, b"9186c702994f99488d52d4dbccb3823d2b9a6dd9"),
        chip(program(4), "sz2h.07", 0x947e_8ac6, b"da82be7cba9cd557da3ee35be9194130a959d5cb"),
        chip(program(5), "sz2h.08", 0x92b6_6e01, b"f09cb38aa49b22a9c98219fb2ad8a66b11fa5872"),
        chip(SECURITY, "sfz2h.key", 0x2719_ea16, b"f50ea318185133ca4aef296d70b471364372e060"),
    ],
    ..RomSetDef::empty("sfz2h")
};

// [1] cps2.cpp:7781-7811,12725.
#[rustfmt::skip]
pub static SFZ2N: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2n.03", 0x5892_4741, b"b077867a6a601b5f87a644ebfe9b8d0c87d0471f"),
        chip(program(1), "sz2n.04", 0x592a_17c5, b"7262f9017834e932858e81dadfba9d9feb946530"),
        chip(SECURITY, "sfz2n.key", 0xd1cc_49d5, b"bcf9f8d1fb5fe74dd2568a4a8d8a00d5384ea0db"),
    ],
    ..RomSetDef::empty("sfz2n")
};

// [1] cps2.cpp:7813-7843,12726.
#[rustfmt::skip]
pub static SFZ2AL: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(20, 4),
    entries: &[
        chip(program(0), "szaa.03", 0x88e7_023e, b"34e74ec54c05d75e5cf207abb6e536fcca233b8b"),
        chip(program(1), "szaa.04", 0xae8e_c36e, b"b2f3de9e33169f6266aaabd5eae6c057ea10dcab"),
        chip(program(2), "szaa.05", 0xf053_a55e, b"f98a8af5cd33a543a5596d59381f9adafed38854"),
        chip(program(3), "szaa.06", 0xcfc0_e7a8, b"31ed58451c7a6ac88a8fccab369167694698f044"),
        chip(program(4), "szaa.07", 0x5feb_8b20, b"13c79c9b72c3abf0a0b75d507d91ece71e460c06"),
        chip(program(5), "szaa.08", 0x6eb6_d412, b"c858fec9c1dfea70dfcca629c1c24306f8ae6d81"),
        chip(SECURITY, "sfz2al.key", 0x2904_963e, b"f4fa44646746ab4c6f2e76eaba57a7aee32e2933"),
        chip(Z80, "sza.01", 0x1bc3_23cf, b"83fbd6e9b327700dc9f1c59700b7385bc3705749"),
        BANKS,
        chip(EXTRA, "sza.02", 0xba6a_5013, b"7814f3e56b69529b9860dd61c3b1e8d700244b03"),
        chip(pcm(0, 2), "sza.11m", 0xaa47_a601, b"a4d1ee89c84a3b9db06469bb66e85293b5aa9ac9"),
        chip(pcm(1, 2), "sza.12m", 0x2237_bc53, b"96d5693047e4cf1ed10a8ee1905cea267a278e92"),
        chip(words(0, 0, 4096), "sza.13m", 0x4d1f_1f22, b"659fb4305bcf0cbbbbec97ede6e68a8323b13308"),
        chip(words(0, 1, 4096), "sza.15m", 0x19ce_a680, b"4cb88963a0fbcef191c8419b6379387c01b4c81e"),
        chip(words(0, 2, 4096), "sza.17m", 0xe01b_4588, b"c2936608fd75ff6cd5fa94c6d6d6f0c77c44a450"),
        chip(words(0, 3, 4096), "sza.19m", 0x0fee_da64, b"f5b350601437bd94b70d97feb23d791df19da6b3"),
        chip(words(16, 0, 1024), "sza.14m", 0x0560_c6aa, b"f2bed3a8efef18052b51a7f0f6a888a18db813a1"),
        chip(words(16, 1, 1024), "sza.16m", 0xae94_0f87, b"39ee26333abbe302ba76dced0196a2e6b3b1d02a"),
        chip(words(16, 2, 1024), "sza.18m", 0x4bc3_c8bc, b"6256963c515bf56f39b6e559afefd653ead56c54"),
        chip(words(16, 3, 1024), "sza.20m", 0x39e6_74c0, b"8e771a2d8c2accad0463bccd21d7b23af0c895a1"),
    ],
    ..RomSetDef::empty("sfz2al")
};

// [1] cps2.cpp:7845-7875,12727.
#[rustfmt::skip]
pub static SFZ2ALR1: RomSetDef = RomSetDef {
    parent: Some("sfz2al"),
    entries: &[
        chip(program(0), "szaa.03a", 0x9f67_c585, b"ff2196e1bf142230972dec7b70ffd2b35c4600b0"),
        chip(program(1), "szaa.04a", 0x5a44_7a54, b"4f5463209e753af2ab8b66ac34903ef409020b21"),
        chip(program(2), "szaa.05a", 0xf053_a55e, b"f98a8af5cd33a543a5596d59381f9adafed38854"),
        chip(program(3), "szaa.06a", 0xcfc0_e7a8, b"31ed58451c7a6ac88a8fccab369167694698f044"),
        chip(program(4), "szaa.07a", 0x5feb_8b20, b"13c79c9b72c3abf0a0b75d507d91ece71e460c06"),
        chip(program(5), "szaa.08a", 0x6eb6_d412, b"c858fec9c1dfea70dfcca629c1c24306f8ae6d81"),
        chip(words(0, 0, 4096), "sz2.13m", 0x4d1f_1f22, b"659fb4305bcf0cbbbbec97ede6e68a8323b13308"),
        chip(words(0, 1, 4096), "sz2.15m", 0x19ce_a680, b"4cb88963a0fbcef191c8419b6379387c01b4c81e"),
        chip(words(0, 2, 4096), "sz2.17m", 0xe01b_4588, b"c2936608fd75ff6cd5fa94c6d6d6f0c77c44a450"),
        chip(words(0, 3, 4096), "sz2.19m", 0x0fee_da64, b"f5b350601437bd94b70d97feb23d791df19da6b3"),
        chip(words(16, 0, 1024), "sz2.14m", 0x0560_c6aa, b"f2bed3a8efef18052b51a7f0f6a888a18db813a1"),
        chip(words(16, 1, 1024), "sz2.16m", 0xae94_0f87, b"39ee26333abbe302ba76dced0196a2e6b3b1d02a"),
        chip(words(16, 2, 1024), "sz2.18m", 0x4bc3_c8bc, b"6256963c515bf56f39b6e559afefd653ead56c54"),
        chip(words(16, 3, 1024), "sz2.20m", 0x39e6_74c0, b"8e771a2d8c2accad0463bccd21d7b23af0c895a1"),
    ],
    ..RomSetDef::empty("sfz2alr1")
};

// [1] cps2.cpp:7877-7907,12728.
#[rustfmt::skip]
pub static SFZ2ALJ: RomSetDef = RomSetDef {
    parent: Some("sfz2al"),
    entries: &[
        chip(program(0), "szaj.03a", 0xa380_2fe3, b"c983a15ed675b22aebfe6ac55890b4e0b5eb8d48"),
        chip(program(1), "szaj.04a", 0xe7ca_87c7, b"e44c930b27431dd2b983d93471a440d292e7a8bb"),
        chip(program(2), "szaj.05a", 0xc88e_bf88, b"e37cf232fc70b9a3254dea99754e288232f04e25"),
        chip(program(3), "szaj.06a", 0x35ed_5b7a, b"b03cb92f594eb35fa374445f74930e9040a2baff"),
        chip(program(4), "szaj.07a", 0x975d_cb3e, b"a2ca8e5a768e49cce9e2137ec0dcba9337ed2ad5"),
        chip(program(5), "szaj.08a", 0xdc73_f2d7, b"09fa10e7d1ff5f0dac87a6cf3d66730e3ab9ad25"),
        chip(SECURITY, "sfz2alj.key", 0x4c42_320f, b"0fabdab677416c5a8060526d997e6f80b26f9bb3"),
    ],
    ..RomSetDef::empty("sfz2alj")
};

// [1] cps2.cpp:7909-7939,12729.
#[rustfmt::skip]
pub static SFZ2ALH: RomSetDef = RomSetDef {
    parent: Some("sfz2al"),
    entries: &[
        chip(program(0), "szah.03", 0x06f9_3d1d, b"495de176ba55b35270fc05f19edf17a0f249ff0e"),
        chip(program(1), "szah.04", 0xe62e_e914, b"def4f27c1b64be5143234f1f402260adae66cdde"),
        chip(program(2), "szah.05", 0x2b7f_4b20, b"5511263f5f6e532ee7fe1995f08f16651a1d45a1"),
        chip(program(3), "sza.06", 0x0abd_a2fc, b"830da40f6a9bb3bc866ee9c5cab1b0eb3c4dcb71"),
        chip(program(4), "sza.07", 0xe943_0762, b"923aea8db5f9b59212ec6dbc35be0808ea015140"),
        chip(program(5), "sza.08", 0xb657_11a9, b"3918f44e1bb189e2a115625b35f477eb91a65f04"),
        chip(SECURITY, "sfz2alh.key", 0xf320_f655, b"2bedd94afd600da2f2a5c74bc0b0c2d33a4c13cf"),
    ],
    ..RomSetDef::empty("sfz2alh")
};

// [1] cps2.cpp:7941-7971,12730.
#[rustfmt::skip]
pub static SFZ2ALB: RomSetDef = RomSetDef {
    parent: Some("sfz2al"),
    entries: &[
        chip(program(0), "szab.03", 0xcb43_6eca, b"406bea614429f78c0150c2f5042abc8673a6722e"),
        chip(program(1), "szab.04", 0x1453_4bea, b"8fff2cd9221ef12de9364cc15429b6df6bacc48e"),
        chip(program(2), "szab.05", 0x7fb1_0658, b"f9eba0271d92d6d29156a7b4dd8b1cdb3dd8aa48"),
        chip(program(3), "sza.06", 0x0abd_a2fc, b"830da40f6a9bb3bc866ee9c5cab1b0eb3c4dcb71"),
        chip(program(4), "sza.07", 0xe943_0762, b"923aea8db5f9b59212ec6dbc35be0808ea015140"),
        chip(program(5), "sza.08", 0xb657_11a9, b"3918f44e1bb189e2a115625b35f477eb91a65f04"),
        chip(SECURITY, "sfz2alb.key", 0xc8b3_ac73, b"42feb1c5c3fc67574deef5cd0d783a29d108be08"),
    ],
    ..RomSetDef::empty("sfz2alb")
};

// [1] cps2.cpp:8007-8039,12802.
#[rustfmt::skip]
pub static SFA3U: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3u.03c", 0xe007_da2e, b"d190ac7ca2c27f11b9b4f96860b226bbea0ee403"),
        chip(program(1), "sz3u.04c", 0x5f78_f0e7, b"f4df30fd3515fe9f1125f470b96028052c61f57b"),
        chip(SECURITY, "sfa3u.key", 0x4a8f_98c1, b"11953de12ed8fbb6f60ad03b1ba5e22a429b7cfa"),
    ],
    ..RomSetDef::empty("sfa3u")
};

// [1] cps2.cpp:8042-8074,12803.
#[rustfmt::skip]
pub static SFA3UR1: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3u.03", 0xb598_4a19, b"e225dd1d3a5d1b94adcfc5f720775e9ba321996e"),
        chip(program(1), "sz3u.04", 0x7e81_58ba, b"a9984d7c9d02a9ebaf98cfd0dcbcf26e82e904de"),
        chip(program(2), "sz3.05", 0x9b21_518a, b"5a928307cb90a98a62e7598cb101fb66d62b85f9"),
        chip(program(3), "sz3.06", 0xe7a6_c3a7, b"63441eb19efcbf9149f4b723d3e9191fa972de2a"),
        chip(program(4), "sz3.07", 0xec4c_0cfd, b"1a5148e77bf633c728a8179dacb59c776f981bc4"),
        chip(program(5), "sz3.08", 0x5c7e_7240, b"33bdcdd1889f8fa77916373ed33b0854410d0263"),
        chip(program(6), "sz3.09", 0xc558_9553, b"cda1fdc2ab2f390a2358defd9923a2796093926d"),
        chip(program(7), "sz3.10", 0xa971_7252, b"7ee94ace2a49e4e5d30474e49c0da04a488010fe"),
        chip(SECURITY, "sfa3u.key", 0x4a8f_98c1, b"11953de12ed8fbb6f60ad03b1ba5e22a429b7cfa"),
    ],
    ..RomSetDef::empty("sfa3ur1")
};

// [1] cps2.cpp:8076-8108,12804.
#[rustfmt::skip]
pub static SFA3US: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3-usam_03.6a", 0x1431_9e29, b"6de0c08f887d334d720d4c8ba7d5745f5282adfb"),
        chip(program(1), "sz3-usam_04.7a", 0x65fb_c272, b"d320a3c0dae03ea7c32cd521b99afb0e2d62dfaf"),
        chip(program(2), "sz3-usam_05.8a", 0xe93c_47d1, b"18c388e55b852ad46b784e0cf3fd4c72e8bb6850"),
        chip(program(3), "sz3-usam_06.9a", 0x1bf0_9de3, b"8bd7f5ae7dbaccc65af835f166134f1bb44e6aae"),
        chip(program(4), "sz3-usam_07.6d", 0xf629_6d96, b"ff9376544968c6783fd98b9a714f0c25174f027a"),
        chip(program(5), "sz3-usam_08.7d", 0x1f40_08ff, b"f3fe9d6560bf97e7a3a15c1c43f74ac9ef3d5fbb"),
        chip(program(6), "sz3-usam_09.8d", 0x822f_c451, b"49ec9e3f33d6023b59b350a79fe2299f6ac90251"),
        chip(program(7), "sz3-usam_10.9d", 0x9271_3468, b"9855bb1dd54190e29c5935be4a6529ac0936a628"),
        chip(SECURITY, "sfa3u.key", 0x4a8f_98c1, b"11953de12ed8fbb6f60ad03b1ba5e22a429b7cfa"),
        chip(Z80, "sz3-usam_01.1a", 0xc180_947d, b"829c8cf45029676acde369b890ac1b941981f750"),
        BANKS,
        chip(EXTRA, "sz3-usam_02.2a", 0x9ebc_280f, b"33fa0934c046eaae3c841d5be0bbdf7b190ef5e7"),
    ],
    ..RomSetDef::empty("sfa3us")
};

// [1] cps2.cpp:8280-8312,12805.
#[rustfmt::skip]
pub static SFA3H: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3h.03c", 0xb3b5_63a3, b"27863508fedeb5d85e78b8d64361f0000d00e0a5"),
        chip(program(1), "sz3h.04c", 0x4789_1fec, b"c17421785a0f65edebb6abe54ff161ace4aa67e5"),
        chip(SECURITY, "sfa3h.key", 0x1b34_998c, b"d20e2b1bb2b90278a7667d525a022c6c05b8c778"),
    ],
    ..RomSetDef::empty("sfa3h")
};

// [1] cps2.cpp:8314-8346,12806.
#[rustfmt::skip]
pub static SFA3HR1: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3h.03", 0x4b16_cb3e, b"2e1f45c9076ce231a545146d475f410397f20e27"),
        chip(program(1), "sz3h.04", 0x88ad_2e6a, b"2a1de667ebeffd247ab9ee11687813b3397fc8de"),
        chip(program(2), "sz3.05", 0x9b21_518a, b"5a928307cb90a98a62e7598cb101fb66d62b85f9"),
        chip(program(3), "sz3.06", 0xe7a6_c3a7, b"63441eb19efcbf9149f4b723d3e9191fa972de2a"),
        chip(program(4), "sz3.07", 0xec4c_0cfd, b"1a5148e77bf633c728a8179dacb59c776f981bc4"),
        chip(program(5), "sz3.08", 0x5c7e_7240, b"33bdcdd1889f8fa77916373ed33b0854410d0263"),
        chip(program(6), "sz3.09", 0xc558_9553, b"cda1fdc2ab2f390a2358defd9923a2796093926d"),
        chip(program(7), "sz3.10", 0xa971_7252, b"7ee94ace2a49e4e5d30474e49c0da04a488010fe"),
        chip(SECURITY, "sfa3h.key", 0x1b34_998c, b"d20e2b1bb2b90278a7667d525a022c6c05b8c778"),
    ],
    ..RomSetDef::empty("sfa3hr1")
};

// [1] cps2.cpp:8348-8380,12807.
#[rustfmt::skip]
pub static SFA3B: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3b.03", 0x046c_9b4d, b"aa2b19f2d4a9bab6e273635b43da7538025f9d77"),
        chip(program(1), "sz3b.04", 0xda21_1919, b"bffeca36c9c78168f44e288ba34bb682a1626f8f"),
        chip(program(2), "sz3.05", 0x9b21_518a, b"5a928307cb90a98a62e7598cb101fb66d62b85f9"),
        chip(program(3), "sz3.06", 0xe7a6_c3a7, b"63441eb19efcbf9149f4b723d3e9191fa972de2a"),
        chip(program(4), "sz3.07", 0xec4c_0cfd, b"1a5148e77bf633c728a8179dacb59c776f981bc4"),
        chip(program(5), "sz3.08", 0x5c7e_7240, b"33bdcdd1889f8fa77916373ed33b0854410d0263"),
        chip(program(6), "sz3.09", 0xc558_9553, b"cda1fdc2ab2f390a2358defd9923a2796093926d"),
        chip(program(7), "sz3.10", 0xa971_7252, b"7ee94ace2a49e4e5d30474e49c0da04a488010fe"),
        chip(SECURITY, "sfa3b.key", 0x2d0a_1351, b"9973f186967a4737060978b2ee5d0cb2da4aa78a"),
    ],
    ..RomSetDef::empty("sfa3b")
};

// [1] cps2.cpp:8110-8142,12808.
#[rustfmt::skip]
pub static SFZ3J: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3j.03c", 0xcadf_4a51, b"a0511512f55c0befa4a905ceff8c6f5775cf40ba"),
        chip(program(1), "sz3j.04c", 0xfcb3_1228, b"093f40083b5a4e4cae433d5856c48014063fe6ad"),
        chip(SECURITY, "sfz3j.key", 0xd30c_ca8d, b"b05869902d4d5968d5f79ed6165eb4b78e1ddcdd"),
    ],
    ..RomSetDef::empty("sfz3j")
};

// [1] cps2.cpp:8144-8176,12809.
#[rustfmt::skip]
pub static SFZ3JR1: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3j.03a", 0x6ee0_beae, b"243436fb64628f70cd130c7029d365ae97f3f42d"),
        chip(program(1), "sz3j.04a", 0xa6e2_978d, b"27e350e78aa204670c0ee6c60baddee46a92a584"),
        chip(program(2), "sz3.05a", 0x0596_4b7d, b"ac9fa2c69c712a01647f0572381d875b1eb90886"),
        chip(program(3), "sz3.06a", 0x78ce_2179, b"98a6f55bbdc45167fcc04cd6c3b7d71ffab31911"),
        chip(program(4), "sz3.07a", 0x398b_f52f, b"2c8880b65b83724b956294b903b5038091b543c5"),
        chip(program(5), "sz3.08a", 0x866d_0588, b"f2e9ca1bb606e4d2e3c9b62dd80074670a2e8e45"),
        chip(program(6), "sz3.09a", 0x2180_892c, b"65a44c612b1c6dd527b306c262caa5040897ce7b"),
        chip(program(7), "sz3.10", 0xa971_7252, b"7ee94ace2a49e4e5d30474e49c0da04a488010fe"),
        chip(SECURITY, "sfz3j.key", 0xd30c_ca8d, b"b05869902d4d5968d5f79ed6165eb4b78e1ddcdd"),
    ],
    ..RomSetDef::empty("sfz3jr1")
};

// [1] cps2.cpp:8178-8210,12810.
#[rustfmt::skip]
pub static SFZ3JR2: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3j.03", 0xf7cb_4b13, b"5f86d23cf3725d9440200732405b437545ac8dd7"),
        chip(program(1), "sz3j.04", 0x0846_c29d, b"f2e96b4f6e0187c382411276ff3a485cdc2df289"),
        chip(program(2), "sz3.05", 0x9b21_518a, b"5a928307cb90a98a62e7598cb101fb66d62b85f9"),
        chip(program(3), "sz3.06", 0xe7a6_c3a7, b"63441eb19efcbf9149f4b723d3e9191fa972de2a"),
        chip(program(4), "sz3.07", 0xec4c_0cfd, b"1a5148e77bf633c728a8179dacb59c776f981bc4"),
        chip(program(5), "sz3.08", 0x5c7e_7240, b"33bdcdd1889f8fa77916373ed33b0854410d0263"),
        chip(program(6), "sz3.09", 0xc558_9553, b"cda1fdc2ab2f390a2358defd9923a2796093926d"),
        chip(program(7), "sz3.10", 0xa971_7252, b"7ee94ace2a49e4e5d30474e49c0da04a488010fe"),
        chip(SECURITY, "sfz3j.key", 0xd30c_ca8d, b"b05869902d4d5968d5f79ed6165eb4b78e1ddcdd"),
    ],
    ..RomSetDef::empty("sfz3jr2")
};

// [1] cps2.cpp:8212-8244,12811.
#[rustfmt::skip]
pub static SFZ3A: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3a.03d", 0xd7e1_40d6, b"7eae4dc61432e1aaf73194377f787093379d53a9"),
        chip(program(1), "sz3a.04d", 0xe068_69a2, b"9442f7dda95d20c5eff549bfdd60b89eea5483a9"),
        chip(SECURITY, "sfz3a.key", 0x0904_5d61, b"0cfeb0b53973fff08b673a10b1f7e6e3b46aa214"),
    ],
    ..RomSetDef::empty("sfz3a")
};

// [1] cps2.cpp:8246-8278,12812.
#[rustfmt::skip]
pub static SFZ3AR1: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3a.03a", 0x29c6_81fd, b"5ee4c4e282789e4cdba5a317c7049e8c0d8b774b"),
        chip(program(1), "sz3a.04", 0x9ddd_1484, b"d484b93d1653f522ee33285e58139167b3214902"),
        chip(program(2), "sz3.05", 0x9b21_518a, b"5a928307cb90a98a62e7598cb101fb66d62b85f9"),
        chip(program(3), "sz3.06", 0xe7a6_c3a7, b"63441eb19efcbf9149f4b723d3e9191fa972de2a"),
        chip(program(4), "sz3.07", 0xec4c_0cfd, b"1a5148e77bf633c728a8179dacb59c776f981bc4"),
        chip(program(5), "sz3.08", 0x5c7e_7240, b"33bdcdd1889f8fa77916373ed33b0854410d0263"),
        chip(program(6), "sz3.09", 0xc558_9553, b"cda1fdc2ab2f390a2358defd9923a2796093926d"),
        chip(program(7), "sz3.10", 0xa971_7252, b"7ee94ace2a49e4e5d30474e49c0da04a488010fe"),
        chip(SECURITY, "sfz3a.key", 0x0904_5d61, b"0cfeb0b53973fff08b673a10b1f7e6e3b46aa214"),
    ],
    ..RomSetDef::empty("sfz3ar1")
};

// [1] cps2.cpp:4610-4637,12814.
#[rustfmt::skip]
pub static HSF2: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(32, 8),
    entries: &[
        chip(program(0), "hs2u.03", 0xb308_151e, b"afdfd3b049c6435e2291bc35d8c26ff5bff223d8"),
        chip(program(1), "hs2u.04", 0x327a_a49c, b"6719cd6ecc2a4487fdbf5cbcd47e35fc43000607"),
        chip(program(2), "hs2.05", 0xdde3_4a35, b"f5be2d2916db6e86e0886d61d55bddf138273ebc"),
        chip(program(3), "hs2.06", 0xf4e5_6dda, b"c6490707c2a416ab88612c2d73abbe5853d8cb92"),
        chip(program(4), "hs2.07", 0xee44_20fc, b"06cf76660b0c794d2460c52d9fe8334fff51e9de"),
        chip(program(5), "hs2.08", 0xc944_1533, b"bf178fac1f060fcce3ff9118333c8517dadc9429"),
        chip(program(6), "hs2.09", 0x3fc6_38a8, b"2a42877b26c8abc437da46225701f0bba6e40058"),
        chip(program(7), "hs2.10", 0x20d0_f9e4, b"80a5eeef9472e327b0d4ee26434bad109a9434ea"),
        chip(SECURITY, "hsf2.key", 0xfc9b_18c9, b"457b6ba05458f1be9ebb8aa9cbab0a8808cb6857"),
        chip(Z80, "hs2.01", 0xc1a1_3786, b"c7392c7efb15ea4042e75bd9007e974293d8935d"),
        BANKS,
        chip(EXTRA, "hs2.02", 0x2d87_94aa, b"c634affdc2568020cce6af97b4fa79925d9943f3"),
        chip(pcm(0, 8), "hs2.11m", 0x0e15_c359, b"176108b0d76d821a849324680aba0cd04b5016c1"),
        chip(words(0, 0, 8192), "hs2.13m", 0xa6ec_ab17, b"6749a4c8dc81f4b10f910c31c82cf6674e2a44eb"),
        chip(words(0, 1, 8192), "hs2.15m", 0x10a0_ae4d, b"701b4900fbc8bef20efa1a706891c8df4bf14641"),
        chip(words(0, 2, 8192), "hs2.17m", 0xadfa_7726, b"8d36ec125a8c91abfe5213893d794f8bc11c8acd"),
        chip(words(0, 3, 8192), "hs2.19m", 0xbb3a_e322, b"ecd289d7a0fe365fdd7c5527cb17796002beb553"),
    ],
    ..RomSetDef::empty("hsf2")
};

// [1] cps2.cpp:4639-4666,12815.
#[rustfmt::skip]
pub static HSF2A: RomSetDef = RomSetDef {
    parent: Some("hsf2"),
    entries: &[
        chip(program(0), "hs2a.03", 0xd50a_17e0, b"5d8d6d309260cc2d862aa080d44a72886ee08c77"),
        chip(program(1), "hs2a.04", 0xa27f_42de, b"7a355831b57a35e327b2618fd5dca11afed2a233"),
        chip(SECURITY, "hsf2a.key", 0x2cd9_eb99, b"65f999569d8479bb8d27ba8c3e3c92f880b69195"),
    ],
    ..RomSetDef::empty("hsf2a")
};

// [1] cps2.cpp:4668-4695,12816.
#[rustfmt::skip]
pub static HSF2J: RomSetDef = RomSetDef {
    parent: Some("hsf2"),
    entries: &[
        chip(program(0), "hs2j.03c", 0x6efe_661f, b"5e8df6183cc04ae0f3002f85ffedaa09b4397cd9"),
        chip(program(1), "hs2j.04b", 0x93f2_500a, b"d340e8afd0a05066e19d795fdea31b4d1e00ad97"),
        chip(program(2), "hs2j.05", 0xdde3_4a35, b"f5be2d2916db6e86e0886d61d55bddf138273ebc"),
        chip(program(3), "hs2j.06", 0xf4e5_6dda, b"c6490707c2a416ab88612c2d73abbe5853d8cb92"),
        chip(program(4), "hs2j.07", 0xee44_20fc, b"06cf76660b0c794d2460c52d9fe8334fff51e9de"),
        chip(program(5), "hs2j.08", 0xc944_1533, b"bf178fac1f060fcce3ff9118333c8517dadc9429"),
        chip(program(6), "hs2j.09", 0x3fc6_38a8, b"2a42877b26c8abc437da46225701f0bba6e40058"),
        chip(program(7), "hs2j.10", 0x20d0_f9e4, b"80a5eeef9472e327b0d4ee26434bad109a9434ea"),
        chip(SECURITY, "hsf2j.key", 0x1945_5a93, b"925cee29b37cb7a4048383ac715ad96f83280d37"),
    ],
    ..RomSetDef::empty("hsf2j")
};

// [1] cps2.cpp:4697-4724,12817.
#[rustfmt::skip]
pub static HSF2J1: RomSetDef = RomSetDef {
    parent: Some("hsf2"),
    entries: &[
        chip(program(0), "hs2j.03a", 0x76c7_d980, b"792e798833eac653e8e464122c76fd53aace3cea"),
        chip(program(1), "hs2j.04a", 0x3d1f_5d9b, b"2a9703ac4e5f7e1b3486d453d3a75aae106a7443"),
        chip(SECURITY, "hsf2j.key", 0x1945_5a93, b"925cee29b37cb7a4048383ac715ad96f83280d37"),
    ],
    ..RomSetDef::empty("hsf2j1")
};

// [1] cps2.cpp:4726-4753,12818.
#[rustfmt::skip]
pub static HSF2J2: RomSetDef = RomSetDef {
    parent: Some("hsf2"),
    entries: &[
        chip(program(0), "hs2j.03", 0x0073_8f73, b"99947a621f21a88dc4c425d9bfbc30b3c5f76ecd"),
        chip(program(1), "hs2j.04", 0x4007_2c4a, b"85b95bd3c907b4276a31777e092b8c40d3763257"),
        chip(SECURITY, "hsf2j.key", 0x1945_5a93, b"925cee29b37cb7a4048383ac715ad96f83280d37"),
    ],
    ..RomSetDef::empty("hsf2j2")
};

// [1] cps2.cpp:12067-12102,12871.
#[rustfmt::skip]
pub static SSF2TAD: RomSetDef = RomSetDef {
    parent: Some("ssf2t"),
    entries: &[
        chip(program(0), "sfxad.03c", 0xe3c9_2ece, b"8b0d6f632f51719c3e13add5d27701578b6ce0d6"),
        chip(program(1), "sfxad.04a", 0x9bf3_bb2e, b"4bdc6fa585cc67d3b6695f390c95c518cba2bea6"),
        chip(program(2), "sfxad.05", 0xc633_58d0, b"dde4d9e9adce4dee02322c0fd71615eed0af62e6"),
        chip(program(3), "sfxad.06a", 0xccb2_9808, b"10e7b135a936409fe7c4d7959ea375634a8c68e4"),
        chip(program(4), "sfxad.07", 0x61f9_4982, b"d2f22f50c21393deda7d5838dbd2b265722acd38"),
        chip(program(5), "sfxad.08", 0xd399_c36c, b"b4c4217843e5c3ef00ab04d58ca9368d2d734065"),
        chip(program(6), "sfxad.09", 0x4367_84ae, b"4f0c8a46842128acf4ef15e3ece5abad859d181f"),
        PHOENIX,
    ],
    ..RomSetDef::empty("ssf2tad")
};

// [1] cps2.cpp:12030-12065,12872.
#[rustfmt::skip]
pub static SSF2XJR1D: RomSetDef = RomSetDef {
    parent: Some("ssf2t"),
    entries: &[
        chip(program(0), "sfxjd.03c", 0x316d_e996, b"4036539a554a9ccd8b5fc364dfc4c97f3d5efa96"),
        chip(program(1), "sfxjd.04a", 0x9bf3_bb2e, b"4bdc6fa585cc67d3b6695f390c95c518cba2bea6"),
        chip(program(2), "sfxjd.05", 0xc633_58d0, b"dde4d9e9adce4dee02322c0fd71615eed0af62e6"),
        chip(program(3), "sfxjd.06a", 0xccb2_9808, b"10e7b135a936409fe7c4d7959ea375634a8c68e4"),
        chip(program(4), "sfxjd.07", 0x61f9_4982, b"d2f22f50c21393deda7d5838dbd2b265722acd38"),
        chip(program(5), "sfxjd.08", 0xd399_c36c, b"b4c4217843e5c3ef00ab04d58ca9368d2d734065"),
        chip(program(6), "sfxd.09", 0x0b3a_6196, b"a0480ac878e82ef6ec0f64dbbd621f10bc7906ea"),
        PHOENIX,
    ],
    ..RomSetDef::empty("ssf2xjr1d")
};

// [1] cps2.cpp:11567-11595,12878.
#[rustfmt::skip]
pub static SFAD: RomSetDef = RomSetDef {
    parent: Some("sfa"),
    entries: &[
        chip(program(0), "sfzed.03d", 0xa1a5_4827, b"85dd1a6f807af56b63cd2880e6e32794eb11c61e"),
        PHOENIX,
    ],
    ..RomSetDef::empty("sfad")
};

// [1] cps2.cpp:11144-11174,12883.
#[rustfmt::skip]
pub static SFZ2AD: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2ad.03a", 0x017f_8fab, b"5546d935c569464c29999914c697c2a171659f42"),
        chip(program(1), "sz2ad.04a", 0xf50e_5ea2, b"ec75aa69bd18cdfac4f5783d9c6c3691bb4914c9"),
        chip(program(2), "sz2.05a", 0x98e8_e992, b"41745b63e6b3888081d189b8315ed3b7526b3d20"),
        chip(program(4), "sz2a.07a", 0x0aed_2494, b"7beb1a394f17cd78a27128292b626aae28754ca2"),
        PHOENIX,
    ],
    ..RomSetDef::empty("sfz2ad")
};

// [1] cps2.cpp:12500-12530,12884.
#[rustfmt::skip]
pub static SFZ2JD: RomSetDef = RomSetDef {
    parent: Some("sfa2"),
    entries: &[
        chip(program(0), "sz2j_d.03a", 0xb732_5df8, b"cd6e242a5681017463102dcb9133d8dcb262f923"),
        chip(program(1), "sz2j_d.04a", 0xa102_2a3e, b"4806637ddf22169f12d31f959982cb2f11693066"),
        chip(program(2), "sz2.05a", 0x98e8_e992, b"41745b63e6b3888081d189b8315ed3b7526b3d20"),
        chip(program(4), "sz2j.07a", 0xd910_b2a2, b"aa201660caa9cef993c147a1077c9e7767b34a78"),
        PHOENIX,
    ],
    ..RomSetDef::empty("sfz2jd")
};

// [1] cps2.cpp:11631-11664,12887.
#[rustfmt::skip]
pub static SFZ2ALD: RomSetDef = RomSetDef {
    parent: Some("sfz2al"),
    entries: &[
        chip(program(0), "szaad.03", 0x89f9_483b, b"5da4f82ddc79d9b5697ba2fea96dcaf460118248"),
        chip(program(1), "szaad.04", 0xaef2_7ae5, b"5877a05e7355195d686a4d0a97062aacbd3277ee"),
        PHOENIX,
        chip(Z80, "sz2.01a", 0x1bc3_23cf, b"83fbd6e9b327700dc9f1c59700b7385bc3705749"),
        BANKS,
        chip(EXTRA, "sz2.02a", 0xba6a_5013, b"7814f3e56b69529b9860dd61c3b1e8d700244b03"),
        chip(pcm(0, 2), "sz2.11m", 0xaa47_a601, b"a4d1ee89c84a3b9db06469bb66e85293b5aa9ac9"),
        chip(pcm(1, 2), "sz2.12m", 0x2237_bc53, b"96d5693047e4cf1ed10a8ee1905cea267a278e92"),
        chip(words(0, 0, 4096), "sz2.13m", 0x4d1f_1f22, b"659fb4305bcf0cbbbbec97ede6e68a8323b13308"),
        chip(words(0, 1, 4096), "sz2.15m", 0x19ce_a680, b"4cb88963a0fbcef191c8419b6379387c01b4c81e"),
        chip(words(0, 2, 4096), "sz2.17m", 0xe01b_4588, b"c2936608fd75ff6cd5fa94c6d6d6f0c77c44a450"),
        chip(words(0, 3, 4096), "sz2.19m", 0x0fee_da64, b"f5b350601437bd94b70d97feb23d791df19da6b3"),
        chip(words(16, 0, 1024), "sz2.14m", 0x0560_c6aa, b"f2bed3a8efef18052b51a7f0f6a888a18db813a1"),
        chip(words(16, 1, 1024), "sz2.16m", 0xae94_0f87, b"39ee26333abbe302ba76dced0196a2e6b3b1d02a"),
        chip(words(16, 2, 1024), "sz2.18m", 0x4bc3_c8bc, b"6256963c515bf56f39b6e559afefd653ead56c54"),
        chip(words(16, 3, 1024), "sz2.20m", 0x39e6_74c0, b"8e771a2d8c2accad0463bccd21d7b23af0c895a1"),
    ],
    ..RomSetDef::empty("sfz2ald")
};

// [1] cps2.cpp:11666-11701,12897.
#[rustfmt::skip]
pub static SFA3UD: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3ud.03c", 0x6db8_add7, b"f6dc8ed330254acab16e42a8e729bca7713c8dc1"),
        chip(program(1), "sz3ud.04c", 0xd9c6_5a26, b"8293ef112eaa534b58a3b56721af5d2f53fd1576"),
        PHOENIX,
    ],
    ..RomSetDef::empty("sfa3ud")
};

// [1] cps2.cpp:12466-12498,12898.
#[rustfmt::skip]
pub static SFZ3JR2D: RomSetDef = RomSetDef {
    parent: Some("sfa3"),
    entries: &[
        chip(program(0), "sz3j_d.03", 0xb043_6151, b"5170390d5d38bb003602d5714d557005bd7218be"),
        chip(program(1), "sz3j_d.04", 0x642d_8170, b"1a73f6090a384e7399e49e3a13fe02aa284d4775"),
        chip(program(2), "sz3.05", 0x9b21_518a, b"5a928307cb90a98a62e7598cb101fb66d62b85f9"),
        chip(program(3), "sz3.06", 0xe7a6_c3a7, b"63441eb19efcbf9149f4b723d3e9191fa972de2a"),
        chip(program(4), "sz3.07", 0xec4c_0cfd, b"1a5148e77bf633c728a8179dacb59c776f981bc4"),
        chip(program(5), "sz3.08", 0x5c7e_7240, b"33bdcdd1889f8fa77916373ed33b0854410d0263"),
        chip(program(6), "sz3.09", 0xc558_9553, b"cda1fdc2ab2f390a2358defd9923a2796093926d"),
        chip(program(7), "sz3.10", 0xa971_7252, b"7ee94ace2a49e4e5d30474e49c0da04a488010fe"),
        PHOENIX,
    ],
    ..RomSetDef::empty("sfz3jr2d")
};

// [1] cps2.cpp:11393-11423,12908.
#[rustfmt::skip]
pub static HSF2D: RomSetDef = RomSetDef {
    parent: Some("hsf2"),
    entries: &[
        chip(program(0), "hs2ad.03", 0x0153_d371, b"137f89b4ca41346abd8d1ef4a17605f6622b741e"),
        chip(program(1), "hs2ad.04", 0x0276_b78a, b"3f5502f77eb9889ca4658eb323579e05b35c9868"),
        PHOENIX,
    ],
    ..RomSetDef::empty("hsf2d")
};

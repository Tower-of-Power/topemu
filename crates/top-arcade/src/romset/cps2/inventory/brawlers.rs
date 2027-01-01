// SPDX-License-Identifier: MPL-2.0
//! Side-scrolling and arena cabinets for two to four players.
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

// [1] cps2.cpp:3193-3221,12595.
#[rustfmt::skip]
pub static DDTODR1: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dade.03a", 0x665a_035e, b"4aa81f7055bc288be1282dcbf9a33c77d3c963f5"),
        chip(program(1), "dade.04a", 0x0261_3207, b"a29258848e8f6ac7469c88668a83e07bf325f96a"),
        chip(program(2), "dade.05a", 0x3684_5996, b"a767564b62c1e25c62e4d31201f10d8c4a368197"),
        chip(program(3), "dad.06", 0x13aa_3e56, b"ccd3cda528d625bbf4dc0e8c5ad629af6080d705"),
        chip(program(4), "dad.07", 0x431c_b6dd, b"ad3342e2fb8f0b3d7f57e845d5b80a871923324d"),
    ],
    ..RomSetDef::empty("ddtodr1")
};

// [1] cps2.cpp:3223-3251,12596.
#[rustfmt::skip]
pub static DDTODU: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dadu.03b", 0xa519_905f, b"7f846d7ac5d5e0d06657f712a7a09bee984a4f4b"),
        chip(program(1), "dadu.04b", 0x5256_2d38, b"3ee21399a19ee5e2db2a8c2a893d8a31a3419399"),
        chip(program(2), "dadu.05b", 0xee1c_fbfe, b"4107e495827ada1712a2393dffcdf52d98aca2e0"),
        chip(program(3), "dad.06", 0x13aa_3e56, b"ccd3cda528d625bbf4dc0e8c5ad629af6080d705"),
        chip(program(4), "dad.07", 0x431c_b6dd, b"ad3342e2fb8f0b3d7f57e845d5b80a871923324d"),
        chip(SECURITY, "ddtodu.key", 0x7c03_ec9e, b"4fbcb1484dd5b8d569e54a96c81b3aa0faf37789"),
    ],
    ..RomSetDef::empty("ddtodu")
};

// [1] cps2.cpp:3253-3281,12597.
#[rustfmt::skip]
pub static DDTODUR1: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dadu.03a", 0x4413_f177, b"26c8d06adc83ffc5bec4abf05aa64e874e85d539"),
        chip(program(1), "dadu.04a", 0x168d_e230, b"3f8af1625bb0d9097e538f8ba7cd23d95b0233aa"),
        chip(program(2), "dadu.05a", 0x03d3_9e91, b"92461b87c55cb41bbe89bcb3e3f2e9b1ed521067"),
        chip(program(3), "dad.06", 0x13aa_3e56, b"ccd3cda528d625bbf4dc0e8c5ad629af6080d705"),
        chip(program(4), "dad.07", 0x431c_b6dd, b"ad3342e2fb8f0b3d7f57e845d5b80a871923324d"),
        chip(SECURITY, "ddtodu.key", 0x7c03_ec9e, b"4fbcb1484dd5b8d569e54a96c81b3aa0faf37789"),
    ],
    ..RomSetDef::empty("ddtodur1")
};

// [1] cps2.cpp:3283-3311,12598.
#[rustfmt::skip]
pub static DDTODJ: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dadj.03c", 0x0b1b_5798, b"ce2749164a6cf4c99db4bfa7e515a9022006cf92"),
        chip(program(1), "dadj.04c", 0xc6a2_fbc8, b"cb7105e9d35c9e64f5535eb5f491e3f2cf6de64e"),
        chip(program(2), "dadj.05c", 0x189b_15fe, b"91baef189549a25122fd5ab238a849bad2766862"),
        chip(SECURITY, "ddtodj.key", 0x5414_dfca, b"f8cc1e2b9d9b897899e55cc3679b836b27d22453"),
    ],
    ..RomSetDef::empty("ddtodj")
};

// [1] cps2.cpp:3313-3341,12599.
#[rustfmt::skip]
pub static DDTODJR1: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dadj.03b", 0x8760_6b85, b"1311c9ae321207db4632572f6c838b732974b087"),
        chip(program(1), "dadj.04b", 0x24d4_9575, b"419d7d2f970c23c39334a7f2e8c5caa237769c5d"),
        chip(program(2), "dadj.05b", 0x56ce_51f7, b"3a15537c479e3798ec30d5e313a727d7f91955c0"),
        chip(program(3), "dad.06", 0x13aa_3e56, b"ccd3cda528d625bbf4dc0e8c5ad629af6080d705"),
        chip(program(4), "dad.07", 0x431c_b6dd, b"ad3342e2fb8f0b3d7f57e845d5b80a871923324d"),
        chip(SECURITY, "ddtodj.key", 0x5414_dfca, b"f8cc1e2b9d9b897899e55cc3679b836b27d22453"),
    ],
    ..RomSetDef::empty("ddtodjr1")
};

// [1] cps2.cpp:3343-3371,12600.
#[rustfmt::skip]
pub static DDTODJR2: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dadj.03a", 0x7116_38dc, b"30c1d1a694aa8e51d072b26b47ba55aed6d77b7b"),
        chip(program(1), "dadj.04a", 0x4869_639c, b"1544813e6712a78267c1d27b6b49148d42c11127"),
        chip(program(2), "dadj.05a", 0x484c_0efa, b"d4ddef54149ef0141dcbe05df5f669fccf462559"),
        chip(program(3), "dad.06", 0x13aa_3e56, b"ccd3cda528d625bbf4dc0e8c5ad629af6080d705"),
        chip(program(4), "dad.07", 0x431c_b6dd, b"ad3342e2fb8f0b3d7f57e845d5b80a871923324d"),
        chip(SECURITY, "ddtodj.key", 0x5414_dfca, b"f8cc1e2b9d9b897899e55cc3679b836b27d22453"),
    ],
    ..RomSetDef::empty("ddtodjr2")
};

// [1] cps2.cpp:3373-3401,12601.
#[rustfmt::skip]
pub static DDTODA: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dada.03c", 0xbf24_3e15, b"6ee212defb69064a9caddf2e3aab71c24cb67a82"),
        chip(program(1), "dada.04c", 0x7655_1eec, b"71f4fd59ccbca6b212ec21729ac024933abafb74"),
        chip(program(2), "dada.05c", 0x0a0a_d827, b"f17a3100f40c24862d717edc8e2a75b9cb29f4fe"),
        chip(SECURITY, "ddtoda.key", 0xe5e8_d1b8, b"04667003776e2dbd207933b5c707bed635871cac"),
    ],
    ..RomSetDef::empty("ddtoda")
};

// [1] cps2.cpp:3403-3431,12602.
#[rustfmt::skip]
pub static DDTODAR1: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dada.03a", 0xfc6f_2dd7, b"82f59670ec77a11e9765e2acd0e846d1c768b542"),
        chip(program(1), "dada.04a", 0xd4be_4009, b"c914ddc8f0c237efb52dd1a8f56395b17a6583be"),
        chip(program(2), "dada.05a", 0x6712_d1cf, b"a716ee5ca434badc57f67e0802c6b184bf243dbb"),
        chip(program(3), "dad.06", 0x13aa_3e56, b"ccd3cda528d625bbf4dc0e8c5ad629af6080d705"),
        chip(program(4), "dad.07", 0x431c_b6dd, b"ad3342e2fb8f0b3d7f57e845d5b80a871923324d"),
        chip(SECURITY, "ddtoda.key", 0xe5e8_d1b8, b"04667003776e2dbd207933b5c707bed635871cac"),
    ],
    ..RomSetDef::empty("ddtodar1")
};

// [1] cps2.cpp:3433-3461,12603.
#[rustfmt::skip]
pub static DDTODH: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dadh.03c", 0x5750_a861, b"3b94999779f1b5f7cdaf78468256e2b60ba8c076"),
        chip(program(1), "dadh.04c", 0xcfbf_1b56, b"d8919397f1d6dacddc6811889b69b65cd91be683"),
        chip(program(2), "dadh.05c", 0xa6e5_62ba, b"42998024a3bb4464843411ebe7283c6f5369694d"),
        chip(SECURITY, "ddtodh.key", 0x65f3_3a1c, b"4bc2c0968115365fd8cd721b769f62ed32b02cf5"),
    ],
    ..RomSetDef::empty("ddtodh")
};

// [1] cps2.cpp:3463-3491,12604.
#[rustfmt::skip]
pub static DDTODHR1: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dadh.03b", 0xae0c_b98e, b"e85fb56d8f55fd1626a47301953b66597814e516"),
        chip(program(1), "dadh.04b", 0xb577_4363, b"c91a6b257de4355a29d0a9742909592e69d287fb"),
        chip(program(2), "dadh.05b", 0x6ce2_a485, b"7397105bbf88f6f2aa46614395df38b205e6461c"),
        chip(program(3), "dad.06", 0x13aa_3e56, b"ccd3cda528d625bbf4dc0e8c5ad629af6080d705"),
        chip(program(4), "dad.07", 0x431c_b6dd, b"ad3342e2fb8f0b3d7f57e845d5b80a871923324d"),
        chip(SECURITY, "ddtodh.key", 0x65f3_3a1c, b"4bc2c0968115365fd8cd721b769f62ed32b02cf5"),
    ],
    ..RomSetDef::empty("ddtodhr1")
};

// [1] cps2.cpp:3493-3521,12605.
#[rustfmt::skip]
pub static DDTODHR2: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "dadh.03a", 0x43d0_4aa3, b"550fcc8ebf48d704223347abee759d0ed903432b"),
        chip(program(1), "dadh.04a", 0x8b8d_296c, b"4cd6612855317ba13dd4c6b0dd024243677b5fbe"),
        chip(program(2), "dadh.05a", 0xdaae_6b14, b"ee132b19f8d8c17da6fd2d2da24205f2404a62d1"),
        chip(program(3), "dad.06", 0x13aa_3e56, b"ccd3cda528d625bbf4dc0e8c5ad629af6080d705"),
        chip(program(4), "dad.07", 0x431c_b6dd, b"ad3342e2fb8f0b3d7f57e845d5b80a871923324d"),
        chip(SECURITY, "ddtodh.key", 0x65f3_3a1c, b"4bc2c0968115365fd8cd721b769f62ed32b02cf5"),
    ],
    ..RomSetDef::empty("ddtodhr2")
};

// [1] cps2.cpp:2608-2635,12615.
#[rustfmt::skip]
pub static AVSPU: RomSetDef = RomSetDef {
    parent: Some("avsp"),
    entries: &[
        chip(program(0), "avpu.03d", 0x4275_7950, b"e6acae73a300c0e07c21f776e6aa87628184b152"),
        chip(program(1), "avpu.04d", 0x5abc_dee6, b"205e1ac8f4e359fd04e3a1e12425ba0b8330b1c1"),
        chip(SECURITY, "avspu.key", 0x4e68_e346, b"60d5a12c77d07efc01f48968f4a12c59bf6b629e"),
    ],
    ..RomSetDef::empty("avspu")
};

// [1] cps2.cpp:2637-2664,12616.
#[rustfmt::skip]
pub static AVSPJ: RomSetDef = RomSetDef {
    parent: Some("avsp"),
    entries: &[
        chip(program(0), "avpj.03d", 0x4979_9119, b"71a938b779291c3092ef6ef22935d89fd9c1186c"),
        chip(program(1), "avpj.04d", 0x8cd2_bba8, b"1ea493d0d4b6e202ad38843b93035fa3f7e1b8c7"),
        chip(SECURITY, "avspj.key", 0x3d5c_cc08, b"85b30ccde86e2e1f50e662598dc81d47219519a1"),
    ],
    ..RomSetDef::empty("avspj")
};

// [1] cps2.cpp:2666-2693,12617.
#[rustfmt::skip]
pub static AVSPA: RomSetDef = RomSetDef {
    parent: Some("avsp"),
    entries: &[
        chip(program(0), "avpa.03d", 0x6c1c_1858, b"29af268cf070ea2adc0aac0c5187debdd9706037"),
        chip(program(1), "avpa.04d", 0x94f5_0b0c, b"607b13e4cb4968c47a598f7dfec965c6d6ba68f0"),
        chip(SECURITY, "avspa.key", 0x728e_fc00, b"3f74bdab733af431f83fc99b112c6085d8973753"),
    ],
    ..RomSetDef::empty("avspa")
};

// [1] cps2.cpp:2695-2722,12618.
#[rustfmt::skip]
pub static AVSPH: RomSetDef = RomSetDef {
    parent: Some("avsp"),
    entries: &[
        chip(program(0), "avph.03d", 0x3e44_0447, b"5b7431de6b9e243f041d0e76b3a69002662c321a"),
        chip(program(1), "avph.04d", 0xaf6f_c82f, b"c0293d71a657dbbe14ce15121d0970ccc7e584cf"),
        chip(SECURITY, "avsph.key", 0xcae7_b680, b"b5f7c90c6c258ee9d0943028298bc8a0fcba63fb"),
    ],
    ..RomSetDef::empty("avsph")
};

// [1] cps2.cpp:6717-6751,12627.
#[rustfmt::skip]
pub static RINGDEST: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(18, 4),
    entries: &[
        chip(program(0), "smbe.03b", 0xb801_6278, b"f744b08b27c11b8567ca7a94fbd75e398563c008"),
        chip(program(1), "smbe.04b", 0x18c4_c447, b"3723ad6d6939fa1ac7dd016254b32017b5e7b24e"),
        chip(program(2), "smbe.05b", 0x18eb_da7f, b"eacc3e76af5c47abe0a778be7a7beacf0924884e"),
        chip(program(3), "smbe.06b", 0x89c8_0007, b"4c85aa5b224fdbb64f719a7b8b5b2e7413107c70"),
        chip(program(4), "smb.07", 0xb9a1_1577, b"e9b58ef8acd1fedd3c9e0a3489593c7e931106c0"),
        chip(program(5), "smb.08", 0xf931_b76b, b"0b7e8d1278dcba89f0063bd09cda96d6ae1bc282"),
        chip(SECURITY, "ringdest.key", 0x17f9_269c, b"596d94ba937a407da94e85d9c2026a7c7d592173"),
        chip(Z80, "smb.01", 0x0abc_229a, b"967f574e6358dfc1b01e6a4a4df1a8f34eb3d814"),
        BANKS,
        chip(EXTRA, "smb.02", 0xd051_679a, b"583c2521a30db1740d95dd94a38751fbeff3aae5"),
        chip(pcm(0, 2), "smb.11m", 0xc569_35f9, b"ca1705e48e31ddc13505e6297bceca2bec1bb209"),
        chip(pcm(1, 2), "smb.12m", 0x955b_0782, b"ee09500e7b44e923126533613bfe26cdabc7ab5f"),
        chip(words(0, 0, 2048), "smb.13m", 0xd9b2_d1de, b"e8658983070dadcd1300a680a42c8431579e2b4f"),
        chip(words(0, 1, 2048), "smb.15m", 0x9a76_6d92, b"afdf88afbec527268d63c11ea32f861b52e11489"),
        chip(words(0, 2, 2048), "smb.17m", 0x5180_0f0f, b"9526cd69a23340a81841271b51de03d9bf2b979f"),
        chip(words(0, 3, 2048), "smb.19m", 0x3575_7e96, b"c915f3b9e4fdec3defc7eecb2c1f7377e6072228"),
        chip(words(8, 0, 2048), "smb.14m", 0xe5bf_d0e7, b"327e626df4c2152f921f15535c01dda6c4437527"),
        chip(words(8, 1, 2048), "smb.16m", 0xc56c_0866, b"1e2218e852ae72a9a95861dd37129fe78d4b1329"),
        chip(words(8, 2, 2048), "smb.18m", 0x4ded_3910, b"d883541ce4d83f4e7ab095f2ef273408d9911f9a"),
        chip(words(8, 3, 2048), "smb.20m", 0x26ea_1ec5, b"22be249b1f73272feacf4026f09fc877f5d86353"),
        chip(words(16, 0, 512), "smb.21m", 0x0a08_c5fc, b"ff3fad4fbc98e3013291c7ba7ee5e057a2628b36"),
        chip(words(16, 1, 512), "smb.23m", 0x0911_b6c4, b"e7a7061b192658724d98cae8693f63dd5bc40c00"),
        chip(words(16, 2, 512), "smb.25m", 0x82d6_c4ec, b"ed8ed02a00f59a048b9891ec2a77720bb6a5e03d"),
        chip(words(16, 3, 512), "smb.27m", 0x9b48_678b, b"4fa300d356c538947983ae85bb5c5cfd1fb835e7"),
    ],
    ..RomSetDef::empty("ringdest")
};

// [1] cps2.cpp:6825-6859,12628.
#[rustfmt::skip]
pub static RINGDESTA: RomSetDef = RomSetDef {
    parent: Some("ringdest"),
    entries: &[
        chip(program(0), "smba.03a", 0xd374_4dfd, b"462dbdbdda75c498680889355cc4897d67ceddec"),
        chip(program(1), "smba.04a", 0xf32d_5b4f, b"de001ff00c4bc7797f4dd4c2d0b59b9b0cbb6d1f"),
        chip(program(2), "smba.05a", 0x1016_454f, b"3b176afdf550d565a75a0f3e8238c79d4e6863ac"),
        chip(program(3), "smba.06a", 0x94b4_20cd, b"4cc43d3f7fed224443e26df5b0076bd24e6cd04b"),
        chip(SECURITY, "ringdesta.key", 0x905c_9065, b"88ccc95cc2184b7e37e09b19ff88ef056a1561af"),
    ],
    ..RomSetDef::empty("ringdesta")
};

// [1] cps2.cpp:6861-6895,12629.
#[rustfmt::skip]
pub static RINGDESTH: RomSetDef = RomSetDef {
    parent: Some("ringdest"),
    entries: &[
        chip(program(0), "smbh.03b", 0x2e31_6584, b"7a7c2ec21bd46d784c2971e1dbb8d8312362371a"),
        chip(program(1), "smbh.04b", 0x9950_a23a, b"5afd12ae7f3e7283ba42f844f2ee5a96875dc74e"),
        chip(program(2), "smbh.05b", 0x41e0_b3fc, b"67fea6e194650c2a45cc0408ab1b0c2743ec6efa"),
        chip(program(3), "smbh.06b", 0x89c8_0007, b"4c85aa5b224fdbb64f719a7b8b5b2e7413107c70"),
        chip(program(4), "smbh.07b", 0xb9a1_1577, b"e9b58ef8acd1fedd3c9e0a3489593c7e931106c0"),
        chip(program(5), "smbh.08b", 0xf931_b76b, b"0b7e8d1278dcba89f0063bd09cda96d6ae1bc282"),
        chip(SECURITY, "ringdesth.key", 0xffb8_d049, b"c6d111412c3960b24a1be5c49fe4ec4d17324e06"),
    ],
    ..RomSetDef::empty("ringdesth")
};

// [1] cps2.cpp:6907-6941,12630.
#[rustfmt::skip]
pub static RINGDESTB: RomSetDef = RomSetDef {
    parent: Some("ringdest"),
    entries: &[
        chip(program(0), "smbb.03b", 0x234e_ebcc, b"61ae407d0b2fb6e685231849f4db7ddf249466d1"),
        chip(program(1), "smbb.04b", 0x9950_a23a, b"5afd12ae7f3e7283ba42f844f2ee5a96875dc74e"),
        chip(program(2), "smbb.05b", 0x41e0_b3fc, b"67fea6e194650c2a45cc0408ab1b0c2743ec6efa"),
        chip(program(3), "smbb.06b", 0x89c8_0007, b"4c85aa5b224fdbb64f719a7b8b5b2e7413107c70"),
        chip(program(4), "smbb.07b", 0xb9a1_1577, b"e9b58ef8acd1fedd3c9e0a3489593c7e931106c0"),
        chip(program(5), "smbb.08b", 0xf931_b76b, b"0b7e8d1278dcba89f0063bd09cda96d6ae1bc282"),
        chip(SECURITY, "ringdesth.key", 0xffb8_d049, b"c6d111412c3960b24a1be5c49fe4ec4d17324e06"),
    ],
    ..RomSetDef::empty("ringdestb")
};

// [1] cps2.cpp:6753-6787,12631.
#[rustfmt::skip]
pub static SMBOMB: RomSetDef = RomSetDef {
    parent: Some("ringdest"),
    entries: &[
        chip(program(0), "smbj.03a", 0x1c56_13de, b"e6257078ad2e18537aa606b0d0c5e04806244386"),
        chip(program(1), "smbj.04a", 0x2907_1ed7, b"eb438fcb42e3fbe38e20bc021be079a3dd7a89fa"),
        chip(program(2), "smbj.05a", 0xeb20_bce4, b"b78a447d3d1d3f9a62a6b5abcd893f5e091f1bbc"),
        chip(program(3), "smbj.06a", 0x94b4_20cd, b"4cc43d3f7fed224443e26df5b0076bd24e6cd04b"),
        chip(SECURITY, "smbomb.key", 0xf690_069b, b"efd40f5ff900b2ba1e1da5e31d4a4717adacfe79"),
    ],
    ..RomSetDef::empty("smbomb")
};

// [1] cps2.cpp:6789-6823,12632.
#[rustfmt::skip]
pub static SMBOMBR1: RomSetDef = RomSetDef {
    parent: Some("ringdest"),
    entries: &[
        chip(program(0), "smbj.03", 0x52ea_fb10, b"5abfe07e948748eba982dc8f2e21462aec187590"),
        chip(program(1), "smbj.04", 0xaa6e_8078, b"58b4e15e7e3209e59a37ce48d8b9f0dc8b933cdc"),
        chip(program(2), "smbj.05", 0xb69e_7d5f, b"e66430ef05ed0d1c848d24c7436ee5f1b511dcea"),
        chip(program(3), "smbj.06", 0x8d85_7b56, b"48c4e5f195e4343a8b7b9ec496fa1a77d659f72e"),
        chip(SECURITY, "smbomb.key", 0xf690_069b, b"efd40f5ff900b2ba1e1da5e31d4a4717adacfe79"),
    ],
    ..RomSetDef::empty("smbombr1")
};

// [1] cps2.cpp:2273-2305,12633.
#[rustfmt::skip]
pub static ARMWAR: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(20, 4),
    entries: &[
        chip(program(0), "pwge.03c", 0x31f7_4931, b"66150fc9896acca1691c9d586abeb2c7299bb9ad"),
        chip(program(1), "pwge.04c", 0x16f3_4f5f, b"b831e3915d8cbffdfe4720d356e5196cdebdb6e7"),
        chip(program(2), "pwge.05b", 0x4403_ed08, b"cc78c84105a58e43e7a6429281397d68b91e86e5"),
        chip(program(3), "pwg.06", 0x87a6_0ce8, b"e2085c7c8c6792d055dbbb023c7f4e4aa38ae924"),
        chip(program(4), "pwg.07", 0xf7b1_48df, b"f369669713cf647222094c570a2eacd48a8637cf"),
        chip(program(5), "pwg.08", 0xcc62_823e, b"edaf9bebdfc65ae5414090abd6844176eec39a00"),
        chip(program(6), "pwg.09a", 0x4c26_baee, b"685f050206b9b904ce6a1ae9a8e8f019012cea43"),
        chip(program(7), "pwg.10", 0x07c4_fb28, b"58a1ff3d105be7df833dd4f32973766649efcbcf"),
        chip(SECURITY, "armwar.key", 0xfe97_9382, b"ec4e0b24d6de9660221e63063fba04df48682e1a"),
        chip(Z80, "pwg.01", 0x18a5_c0e4, b"bb1353dd74884aaeec9b5f1d0b284d9cad53c0ff"),
        BANKS,
        chip(EXTRA, "pwg.02", 0xc9df_ffa6, b"64e71028befe9a2514074be765dd020e1d2ea70b"),
        chip(pcm(0, 2), "pwg.11m", 0xa78f_7433, b"e47ffba7b9dac9d0dda985c5d966194be18260f7"),
        chip(pcm(1, 2), "pwg.12m", 0x7743_8ed0, b"733ca6c6a792e66e2aa12c5fc06dd459527afe4b"),
        chip(words(0, 0, 4096), "pwg.13m", 0xae8f_e08e, b"b6f09663dcda69b5d7ac13e4afaf1efd692fb61e"),
        chip(words(0, 1, 4096), "pwg.15m", 0xdb56_0f58, b"0c3716b32eb24544ff5d16b5dcadce195cd10d00"),
        chip(words(0, 2, 4096), "pwg.17m", 0xbc47_5b94, b"a157664450895a146a532581dd6f4b63dff21c86"),
        chip(words(0, 3, 4096), "pwg.19m", 0x0743_9ff7, b"f71e07c6d77c32828f5e319268b24b13a1a4b0c2"),
        chip(words(16, 0, 1024), "pwg.14m", 0xc3f9_ba63, b"66191a52c39daa89b17ede5804ee41c028036f14"),
        chip(words(16, 1, 1024), "pwg.16m", 0x815b_0e7b, b"549785daac3122253fb94f6541bc7016147f5306"),
        chip(words(16, 2, 1024), "pwg.18m", 0x0109_c71b, b"eb51284ee0c85ff8f605fe1d166b7aa202be1344"),
        chip(words(16, 3, 1024), "pwg.20m", 0xeb75_ffbe, b"e9d1deca60be696ac5bff2017fb5de3525e5239a"),
    ],
    ..RomSetDef::empty("armwar")
};

// [1] cps2.cpp:2341-2373,12634.
#[rustfmt::skip]
pub static ARMWARR1: RomSetDef = RomSetDef {
    parent: Some("armwar"),
    entries: &[
        chip(program(0), "pwge.03b", 0xe822_e3e9, b"dcd153bb70f6c2baffa2f3687def30d85fca44ba"),
        chip(program(1), "pwge.04b", 0x4f89_de39, b"1e54ed70a6ed9330ec83fb189f76e9417c6dfc13"),
        chip(program(2), "pwge.05a", 0x83df_24e5, b"39801452769569c3271b26c6be8d3ce5e72b0629"),
        chip(program(6), "pwg.09", 0xddc8_5ca6, b"e794c679531632e2142c6a5e3b858494389ce65e"),
    ],
    ..RomSetDef::empty("armwarr1")
};

// [1] cps2.cpp:2375-2407,12635.
#[rustfmt::skip]
pub static ARMWARU: RomSetDef = RomSetDef {
    parent: Some("armwar"),
    entries: &[
        chip(program(0), "pwgu.03b", 0x8b95_497a, b"0c037b8a484d69f5e8c9600de71177fb78e9ede0"),
        chip(program(1), "pwgu.04b", 0x29eb_5661, b"7ee9150072882c9e158ca8231f26a9f62c8fa50e"),
        chip(program(2), "pwgu.05b", 0xa54e_9e44, b"e235dcdbd0111f018519d9c8eef130121ea20a20"),
        chip(SECURITY, "armwaru.key", 0xfb9a_ada5, b"3a9b133930be67fad4d2de6e0ca51377e73edd25"),
    ],
    ..RomSetDef::empty("armwaru")
};

// [1] cps2.cpp:2409-2441,12636.
#[rustfmt::skip]
pub static ARMWARU1: RomSetDef = RomSetDef {
    parent: Some("armwar"),
    entries: &[
        chip(program(0), "pwgu.03a", 0x73d3_97b1, b"43c33f5268e98411fbbb27f8b59c2ff5dcaf3c34"),
        chip(program(1), "pwgu.04a", 0x1f1d_e215, b"b0a74a4effddd30fbc972d94e4bf3848c4893363"),
        chip(program(2), "pwgu.05a", 0x835f_be73, b"6218aa1b480105ffabded980c92679fafb19b824"),
        chip(program(6), "pwg.09", 0xddc8_5ca6, b"e794c679531632e2142c6a5e3b858494389ce65e"),
        chip(SECURITY, "armwaru.key", 0xfb9a_ada5, b"3a9b133930be67fad4d2de6e0ca51377e73edd25"),
    ],
    ..RomSetDef::empty("armwaru1")
};

// [1] cps2.cpp:2307-2339,12637.
#[rustfmt::skip]
pub static ARMWARB: RomSetDef = RomSetDef {
    parent: Some("armwar"),
    entries: &[
        chip(program(0), "pwgb.03b", 0xd016_1e14, b"605a3ce5016a5fa2c35a4c172e4a2fba28fc7be9"),
        chip(program(1), "pwgb.04b", 0x7fb3_9864, b"471b80196eceebad84659a1480cb94ec83ff662c"),
        chip(program(2), "pwgb.05b", 0x52a1_c12c, b"52fe325b29319402f35ae5dfd69ef942cfe6ef4f"),
        chip(SECURITY, "armwarb.key", 0xeeb9_7bdb, b"1c4e45240a5a24537b2a512c033d2e9048ea3e24"),
    ],
    ..RomSetDef::empty("armwarb")
};

// [1] cps2.cpp:2443-2475,12638.
#[rustfmt::skip]
pub static PGEAR: RomSetDef = RomSetDef {
    parent: Some("armwar"),
    entries: &[
        chip(program(0), "pwgj.03a", 0xc79c_0c02, b"4e24d34be255bb3886bd6b767779ee5fc81dca6e"),
        chip(program(1), "pwgj.04a", 0x167c_6ed8, b"23a4a7faae817ffc6c5faa4db5b96b8c8c0dfe86"),
        chip(program(2), "pwgj.05a", 0xa63f_b400, b"b27464b000cd12d9247254f843be27639fbf3a48"),
        chip(SECURITY, "pgear.key", 0xc576_d6fd, b"e480d16bcfb58f9a8402bbb81aedd686a0f2f754"),
    ],
    ..RomSetDef::empty("pgear")
};

// [1] cps2.cpp:2477-2509,12639.
#[rustfmt::skip]
pub static PGEARR1: RomSetDef = RomSetDef {
    parent: Some("armwar"),
    entries: &[
        chip(program(0), "pwgj.03", 0xf264_e74b, b"db0a675a9d46df9227334259db633e27f7dc79ab"),
        chip(program(1), "pwgj.04", 0x23a8_4983, b"a3ed606f6213bb6e447c4ff84d6d3435a0170762"),
        chip(program(2), "pwgj.05", 0xbef5_8c62, b"178c255171c4010cec758ee11d96bdcee85abee0"),
        chip(program(6), "pwg.09", 0xddc8_5ca6, b"e794c679531632e2142c6a5e3b858494389ce65e"),
        chip(SECURITY, "pgear.key", 0xc576_d6fd, b"e480d16bcfb58f9a8402bbb81aedd686a0f2f754"),
    ],
    ..RomSetDef::empty("pgearr1")
};

// [1] cps2.cpp:2511-2543,12640.
#[rustfmt::skip]
pub static ARMWARA: RomSetDef = RomSetDef {
    parent: Some("armwar"),
    entries: &[
        chip(program(0), "pwga.03b", 0x3477_43e1, b"0cf27209792e70c361e2981b82a4d37643d1b298"),
        chip(program(1), "pwga.04b", 0x42db_fb2e, b"cbb7ac2a97de977394eb015f3582ea72432a4529"),
        chip(program(2), "pwga.05b", 0x835f_be73, b"6218aa1b480105ffabded980c92679fafb19b824"),
        chip(SECURITY, "armwara.key", 0x5254_39c0, b"51cca388e36712cbc8312774d07fa5fc6d06618e"),
    ],
    ..RomSetDef::empty("armwara")
};

// [1] cps2.cpp:2545-2577,12641.
#[rustfmt::skip]
pub static ARMWARAR1: RomSetDef = RomSetDef {
    parent: Some("armwar"),
    entries: &[
        chip(program(0), "pwga.03a", 0x8d47_4ab1, b"46baa3a263189001cfc6003fcb346a1996be8b24"),
        chip(program(1), "pwga.04a", 0x81b5_aec7, b"f1371149a00e7c52d022d5c0cb6f8821c6474d35"),
        chip(program(2), "pwga.05a", 0x2618_e819, b"58c857988e0ad2839d936d3e405637d8e2a45fe9"),
        chip(program(6), "pwg.09", 0xddc8_5ca6, b"e794c679531632e2142c6a5e3b858494389ce65e"),
        chip(SECURITY, "armwara.key", 0x5254_39c0, b"51cca388e36712cbc8312774d07fa5fc6d06618e"),
    ],
    ..RomSetDef::empty("armwarar1")
};

// [1] cps2.cpp:3557-3589,12704.
#[rustfmt::skip]
pub static DDSOMR1: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2e.03d", 0x6c08_4ab5, b"edfb4094086836c9ba47fed149b5756cf40d8bc1"),
        chip(program(1), "dd2e.04d", 0x9b94_a947, b"6b170d9d07c5fe98a186c2eb7d65639cbbe828fc"),
        chip(program(2), "dd2e.05d", 0x5d6a_63c6, b"2f1cefe2531688c305b3ddcc4c8adae39dcadb33"),
        chip(program(3), "dd2e.06d", 0x31bd_e8ee, b"ec409a38ce9b5d464e19a1c93caab2f2de191fa1"),
    ],
    ..RomSetDef::empty("ddsomr1")
};

// [1] cps2.cpp:3591-3623,12705.
#[rustfmt::skip]
pub static DDSOMR2: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2e.03b", 0xcd2d_eb66, b"8a3fa5aca364f11bea76f69504e82416efc0ec11"),
        chip(program(1), "dd2e.04b", 0xbfee_43cc, b"16cb34103bede42599ff3083a70ff918fdce9929"),
        chip(program(2), "dd2e.05b", 0x049a_b19d, b"dfd2ed64c409389fed9b1d96955cbe0cf2abd2b7"),
        chip(program(3), "dd2e.06b", 0x3994_fb8b, b"9b864f6cbd9b12d9409fcc2739e12f9a0775f205"),
    ],
    ..RomSetDef::empty("ddsomr2")
};

// [1] cps2.cpp:3625-3657,12706.
#[rustfmt::skip]
pub static DDSOMR3: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2e.03a", 0x6de6_7678, b"df4846b963ea0449fbd16152600a9628d20b278a"),
        chip(program(1), "dd2e.04a", 0x0e45_739a, b"4fa9dc8109fad30e4037047ddec1b367b5b7600f"),
        chip(program(2), "dd2e.05a", 0x3dce_8025, b"5fb0a58b7cccc889507b0085b5e74d7aef507f08"),
        chip(program(3), "dd2e.06a", 0x51ba_fbef, b"08edeca2339e4b48e78ff9b71f576379ae03f5f4"),
    ],
    ..RomSetDef::empty("ddsomr3")
};

// [1] cps2.cpp:3659-3691,12707.
#[rustfmt::skip]
pub static DDSOMU: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2u.03g", 0xfb08_9b39, b"2d00ad87d5e862745d730a84a8b9b9a8c9423282"),
        chip(program(1), "dd2u.04g", 0xcd43_2b73, b"7c5ddad66f9f08fef79efb01ccf230a9eae366c6"),
        chip(program(2), "dd2.05g", 0x5eb1_991c, b"429a60b5396ff4192904867fbe0524268f0edbcb"),
        chip(program(3), "dd2.06g", 0xc26b_5e55, b"9590206f30459941880ff4b56c7f276cc78e3a22"),
        chip(program(4), "dd2.07", 0x909a_0b8b, b"58bda17c36063a79df8b5031755c7909a9bda221"),
        chip(program(5), "dd2.08", 0xe53c_4d01, b"bad872e4e793a39f68bc0e580772e982714b5876"),
        chip(program(6), "dd2.09", 0x5f86_279f, b"c2a454e5f821b1cdd49f2cf0602e9bfb7ba63340"),
        chip(program(7), "dd2.10", 0xad95_4c26, b"468c01735dbdb1114b37060546a660678290a97f"),
        chip(SECURITY, "ddsomu.key", 0x09ae_0f7c, b"c8c4e8298c8a6c37b91f9ae95474a15dfad3e986"),
    ],
    ..RomSetDef::empty("ddsomu")
};

// [1] cps2.cpp:3693-3725,12708.
#[rustfmt::skip]
pub static DDSOMUR1: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2u.03d", 0x0f70_0d84, b"f4788d4046e0f6aba146c18a930196f5f9f8f14a"),
        chip(program(1), "dd2u.04d", 0xb99e_b254, b"507ad31b0d77dfbaaaf0fa5830c4ef14845a80de"),
        chip(program(2), "dd2.05d", 0xb230_61f3, b"471a1238770a5109f34a0b450b214a5490cc6ecb"),
        chip(program(3), "dd2.06d", 0x8bf1_d8ce, b"384dda9dfa2a851d30432f29bba456e138a5ca28"),
        chip(program(4), "dd2.07", 0x909a_0b8b, b"58bda17c36063a79df8b5031755c7909a9bda221"),
        chip(program(5), "dd2.08", 0xe53c_4d01, b"bad872e4e793a39f68bc0e580772e982714b5876"),
        chip(program(6), "dd2.09", 0x5f86_279f, b"c2a454e5f821b1cdd49f2cf0602e9bfb7ba63340"),
        chip(program(7), "dd2.10", 0xad95_4c26, b"468c01735dbdb1114b37060546a660678290a97f"),
        chip(SECURITY, "ddsomu.key", 0x09ae_0f7c, b"c8c4e8298c8a6c37b91f9ae95474a15dfad3e986"),
    ],
    ..RomSetDef::empty("ddsomur1")
};

// [1] cps2.cpp:3727-3759,12709.
#[rustfmt::skip]
pub static DDSOMJ: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2j.03g", 0xe6c8_c985, b"0736a84d7d9d37d51826eac6826a7728260bc625"),
        chip(program(1), "dd2j.04g", 0x8386_c0bd, b"59bfc71914ec2bb7d1b9f327b25d2399181d4bb2"),
        chip(program(2), "dd2.05g", 0x5eb1_991c, b"429a60b5396ff4192904867fbe0524268f0edbcb"),
        chip(program(3), "dd2.06g", 0xc26b_5e55, b"9590206f30459941880ff4b56c7f276cc78e3a22"),
        chip(program(4), "dd2.07", 0x909a_0b8b, b"58bda17c36063a79df8b5031755c7909a9bda221"),
        chip(program(5), "dd2.08", 0xe53c_4d01, b"bad872e4e793a39f68bc0e580772e982714b5876"),
        chip(program(6), "dd2.09", 0x5f86_279f, b"c2a454e5f821b1cdd49f2cf0602e9bfb7ba63340"),
        chip(program(7), "dd2.10", 0xad95_4c26, b"468c01735dbdb1114b37060546a660678290a97f"),
        chip(SECURITY, "ddsomj.key", 0xd8da_db22, b"e07b50ae464c35439333dd983e2acac48a1ce529"),
    ],
    ..RomSetDef::empty("ddsomj")
};

// [1] cps2.cpp:3761-3793,12710.
#[rustfmt::skip]
pub static DDSOMJR1: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2j.03e", 0xb2fd_4a24, b"6b5bd11e665e84a9de56d167a5d8957a3a967f8c"),
        chip(program(1), "dd2j.04e", 0x3a68_c310, b"8806ea2765e82f396158f0ae8a906cda90bd3472"),
        chip(program(2), "dd2.05e", 0xaa56_f42f, b"2795a1c8978c5f459daaca57985c24027139d7e1"),
        chip(program(3), "dd2.06e", 0x2f8c_d040, b"f2ec09d06432a5f44dd85557d94b35d01b0ece6a"),
        chip(program(4), "dd2.07", 0x909a_0b8b, b"58bda17c36063a79df8b5031755c7909a9bda221"),
        chip(program(5), "dd2.08", 0xe53c_4d01, b"bad872e4e793a39f68bc0e580772e982714b5876"),
        chip(program(6), "dd2.09", 0x5f86_279f, b"c2a454e5f821b1cdd49f2cf0602e9bfb7ba63340"),
        chip(program(7), "dd2.10", 0xad95_4c26, b"468c01735dbdb1114b37060546a660678290a97f"),
        chip(SECURITY, "ddsomj.key", 0xd8da_db22, b"e07b50ae464c35439333dd983e2acac48a1ce529"),
    ],
    ..RomSetDef::empty("ddsomjr1")
};

// [1] cps2.cpp:3795-3827,12711.
#[rustfmt::skip]
pub static DDSOMJR2: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2j.03b", 0x965d_74e5, b"d7aa1b78043cdf09ee71a6dd5fe78e0588ca7875"),
        chip(program(1), "dd2j.04b", 0x958e_b8f3, b"3d9747bc9091b0b42c953a19992b94cb2bf69159"),
        chip(program(2), "dd2.05b", 0xd385_71ca, b"f0105a4f201e11f489e44c8061b0025de2e32f93"),
        chip(program(3), "dd2.06b", 0x6d5a_3bbb, b"549e31398e706a80d41db6600555e27e902c335c"),
        chip(program(4), "dd2.07", 0x909a_0b8b, b"58bda17c36063a79df8b5031755c7909a9bda221"),
        chip(program(5), "dd2.08", 0xe53c_4d01, b"bad872e4e793a39f68bc0e580772e982714b5876"),
        chip(program(6), "dd2.09", 0x5f86_279f, b"c2a454e5f821b1cdd49f2cf0602e9bfb7ba63340"),
        chip(program(7), "dd2.10", 0xad95_4c26, b"468c01735dbdb1114b37060546a660678290a97f"),
        chip(SECURITY, "ddsomj.key", 0xd8da_db22, b"e07b50ae464c35439333dd983e2acac48a1ce529"),
    ],
    ..RomSetDef::empty("ddsomjr2")
};

// [1] cps2.cpp:3829-3861,12712.
#[rustfmt::skip]
pub static DDSOMA: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2a.03g", 0x0b4f_ec22, b"4dd69637898e0bc64d1b1dc34561ce1807da314b"),
        chip(program(1), "dd2a.04g", 0x055b_7019, b"5dab39552fee20bd6f94c992c1c3a995595fdf94"),
        chip(program(2), "dd2.05g", 0x5eb1_991c, b"429a60b5396ff4192904867fbe0524268f0edbcb"),
        chip(program(3), "dd2.06g", 0xc26b_5e55, b"9590206f30459941880ff4b56c7f276cc78e3a22"),
        chip(program(4), "dd2.07", 0x909a_0b8b, b"58bda17c36063a79df8b5031755c7909a9bda221"),
        chip(program(5), "dd2.08", 0xe53c_4d01, b"bad872e4e793a39f68bc0e580772e982714b5876"),
        chip(program(6), "dd2.09", 0x5f86_279f, b"c2a454e5f821b1cdd49f2cf0602e9bfb7ba63340"),
        chip(program(7), "dd2.10", 0xad95_4c26, b"468c01735dbdb1114b37060546a660678290a97f"),
        chip(SECURITY, "ddsoma.key", 0x8c3c_c560, b"ad19e78b938a67c9f5ed0dcd5c68b383e6ce0575"),
    ],
    ..RomSetDef::empty("ddsoma")
};

// [1] cps2.cpp:3864-3896,12713.
#[rustfmt::skip]
pub static DDSOMAR1: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2a.03c", 0x1716_2039, b"d6e161cc888c2c7cd7b955ef9f1fc47a5302e29d"),
        chip(program(1), "dd2a.04c", 0x950b_ec38, b"99b50388015730142d28263de1b4f918f7a353fa"),
        chip(program(2), "dd2a.05c", 0xfa29_8eba, b"64d248de4e5655129bb3a420020ca041f5e7b740"),
        chip(program(3), "dd2a.06c", 0x28f7_5b35, b"01f8eb18918a674e5076ef2c09508b90d05d2e7d"),
        chip(program(4), "dd2.07", 0x909a_0b8b, b"58bda17c36063a79df8b5031755c7909a9bda221"),
        chip(program(5), "dd2.08", 0xe53c_4d01, b"bad872e4e793a39f68bc0e580772e982714b5876"),
        chip(program(6), "dd2.09", 0x5f86_279f, b"c2a454e5f821b1cdd49f2cf0602e9bfb7ba63340"),
        chip(program(7), "dd2.10", 0xad95_4c26, b"468c01735dbdb1114b37060546a660678290a97f"),
        chip(SECURITY, "ddsoma.key", 0x8c3c_c560, b"ad19e78b938a67c9f5ed0dcd5c68b383e6ce0575"),
    ],
    ..RomSetDef::empty("ddsomar1")
};

// [1] cps2.cpp:3932-3964,12714.
#[rustfmt::skip]
pub static DDSOMH: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2h.03a", 0xe472_c9f3, b"43e0767cca3ce0c151f1bd12d476cc2f0013b5e5"),
        chip(program(1), "dd2h.04a", 0x315a_7706, b"de6ced251a483455b0d0371c60bce0c209879b43"),
        chip(program(2), "dd2h.05a", 0x9b25_34eb, b"04a9f9b75f817dff1b94641aba399d487b57a9f7"),
        chip(program(3), "dd2h.06a", 0x3b21_ba59, b"0b9be23253c42047ebfe3e656670ebf5e792766f"),
        chip(program(4), "dd2h.07a", 0xfce2_558d, b"67041b550bcb357f1c76e3ab703c7db3cc071515"),
        chip(SECURITY, "ddsomh.key", 0xcaf6_b540, b"c17ea2dab973f54ce2eee457f83c519b86087117"),
    ],
    ..RomSetDef::empty("ddsomh")
};

// [1] cps2.cpp:3898-3930,12715.
#[rustfmt::skip]
pub static DDSOMB: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2b.03a", 0xe8ce_7fbb, b"645133fb07b34f663709896a0f55a9a51de4ee9b"),
        chip(program(1), "dd2b.04a", 0x6b67_9664, b"480d8b225c69d528528b6a4db86797a9d9e6ac80"),
        chip(program(2), "dd2b.05a", 0x9b25_34eb, b"04a9f9b75f817dff1b94641aba399d487b57a9f7"),
        chip(program(3), "dd2b.06a", 0x3b21_ba59, b"0b9be23253c42047ebfe3e656670ebf5e792766f"),
        chip(program(4), "dd2b.07", 0xfce2_558d, b"67041b550bcb357f1c76e3ab703c7db3cc071515"),
        chip(SECURITY, "ddsomb.key", 0x00b4_cc49, b"f905cfa6d97741f77994c8c9d0a1164f064f9343"),
    ],
    ..RomSetDef::empty("ddsomb")
};

// [1] cps2.cpp:8382-8411,12783.
#[rustfmt::skip]
pub static SGEMF: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(20, 8),
    entries: &[
        chip(program(0), "pcfu.03", 0xac2e_8566, b"5975aae46bded231c0f478f40c7257434ade36b0"),
        chip(program(1), "pcf.04", 0xf431_4c96, b"c40ed74039bf0096eb3648b7243a8e697638e0a6"),
        chip(program(2), "pcf.05", 0x2156_55f6, b"242c0f4401520f2a3b0deafc3a807b18b987e496"),
        chip(program(3), "pcf.06", 0xea6f_13ea, b"1bc924a8a9da1d2ad7667685cdb92fe317a39aba"),
        chip(program(4), "pcf.07", 0x5ac6_d5ea, b"9ce8e4668b565658597a868830545fb75a5eeaa6"),
        chip(SECURITY, "sgemf.key", 0x3d60_4021, b"f6189a7dcdd110f4d624cddfe2e51e49c40a0fdb"),
        chip(Z80, "pcf.01", 0x254e_5f33, b"c413ec0630b9bdd15e64f42893eba8958a09b573"),
        BANKS,
        chip(EXTRA, "pcf.02", 0x6902_f4f9, b"9bfe4ddade3c666076d26a2b545120f6d059fd7c"),
        chip(pcm(0, 4), "pcf.11m", 0xa5de_a005, b"3ae79baf6ff5bd527f82b26f164c7e3c65423ae2"),
        chip(pcm(1, 4), "pcf.12m", 0x4ce2_35fe, b"795b94557e954cc0e45fd3778b609064d57a34a2"),
        chip(words(0, 0, 4096), "pcf.13m", 0x22d7_2ab9, b"653efd95c34b4b9d2ab0d219f41a99ca84e12214"),
        chip(words(0, 1, 4096), "pcf.15m", 0x16a4_813c, b"bf5fce6008214f353414d1b64bea4ed0c7673670"),
        chip(words(0, 2, 4096), "pcf.17m", 0x1097_e035, b"4bd51e4e9447af27d2cac1f6d2201e37c949912b"),
        chip(words(0, 3, 4096), "pcf.19m", 0xd362_d874, b"30c42af18440496cc05e4418e4efa41172ae4ced"),
        chip(words(16, 0, 1024), "pcf.14m", 0x0383_897c, b"aba14afa1d0c971afcee4317f480e88117d77b5e"),
        chip(words(16, 1, 1024), "pcf.16m", 0x76f9_1084, b"3d1e32467f2aa5dd6fb96bd5c866ecc9691660fc"),
        chip(words(16, 2, 1024), "pcf.18m", 0x756c_3754, b"be2f709b90222a567f198f851cf07ffb0ad433d7"),
        chip(words(16, 3, 1024), "pcf.20m", 0x9ec9_277d, b"b7ceeaca30dfcdf498b61a6961f0aa1a068b8ec4"),
    ],
    ..RomSetDef::empty("sgemf")
};

// [1] cps2.cpp:8413-8442,12784.
#[rustfmt::skip]
pub static PFGHTJ: RomSetDef = RomSetDef {
    parent: Some("sgemf"),
    entries: &[
        chip(program(0), "pcfj.03", 0x681d_a43e, b"1bd4b6b395ac7208c0208b254455276719e98c4b"),
        chip(SECURITY, "pfghtj.key", 0x6229_7638, b"efe090ffa8992823cfd787ade736df5487d69ca7"),
    ],
    ..RomSetDef::empty("pfghtj")
};

// [1] cps2.cpp:8444-8473,12785.
#[rustfmt::skip]
pub static SGEMFA: RomSetDef = RomSetDef {
    parent: Some("sgemf"),
    entries: &[
        chip(program(0), "pcfa.03", 0xe17c_089a, b"59529957aeb430df48a88414637e67848fdaaaca"),
        chip(SECURITY, "sgemfa.key", 0xdd51_3738, b"1a5f1adac6ebf1bf212d59376afacb459f5be23d"),
    ],
    ..RomSetDef::empty("sgemfa")
};

// [1] cps2.cpp:8475-8504,12786.
#[rustfmt::skip]
pub static SGEMFH: RomSetDef = RomSetDef {
    parent: Some("sgemf"),
    entries: &[
        chip(program(0), "pcfh.03", 0xe910_3347, b"7a32a151146a15bf5fb5ed993fee2f616077a58c"),
        chip(SECURITY, "sgemfh.key", 0xf97f_4b7d, b"19d43a7fc3c39fe71c9b28880d43dd4a6c2ebdbb"),
    ],
    ..RomSetDef::empty("sgemfh")
};

// [1] cps2.cpp:11240-11271,12863.
#[rustfmt::skip]
pub static DDTODD: RomSetDef = RomSetDef {
    parent: Some("ddtod"),
    entries: &[
        chip(program(0), "daded.03c", 0x8433_30f4, b"3f77876ac5d61b595c22697724a16034b16954af"),
        chip(program(1), "daded.04c", 0x306f_14fc, b"b684ee72acc3087ada20b2d13202366c3cff1014"),
        chip(program(2), "daded.05c", 0x8c6b_8328, b"ab5d2c608bd3cdb298a9743d819616bf2df02ddd"),
        chip(program(4), "dadd.07a", 0x0f0d_f6cc, b"5da5f989ed71faf5e2950fdf9650d94918616ae4"),
        PHOENIX,
    ],
    ..RomSetDef::empty("ddtodd")
};

// [1] cps2.cpp:12135-12167,12867.
#[rustfmt::skip]
pub static ARMWAR1D: RomSetDef = RomSetDef {
    parent: Some("armwar"),
    entries: &[
        chip(program(0), "pwged.03b", 0x496b_d483, b"c3a116ea019843aba666a0d7e7bd2975622306e3"),
        chip(program(1), "pwged.04b", 0x9bd6_a38f, b"da90162b7bff223df59ac362a5f61c580a86d967"),
        chip(program(2), "pwged.05a", 0x4c11_d30f, b"463ba1845b1239c839e9419cbc6762d52b7918db"),
        chip(program(6), "pwg.09", 0xddc8_5ca6, b"e794c679531632e2142c6a5e3b858494389ce65e"),
        PHOENIX,
    ],
    ..RomSetDef::empty("armwar1d")
};

// [1] cps2.cpp:11176-11206,12868.
#[rustfmt::skip]
pub static AVSPD: RomSetDef = RomSetDef {
    parent: Some("avsp"),
    entries: &[
        chip(program(0), "avped.03d", 0x66aa_8aad, b"eb1928393d0dd4cc1a96c00324508f83f36a7622"),
        chip(program(1), "avped.04d", 0x5793_06c2, b"cabee3fdb624e681013a5a57d2a37339b96518fb"),
        chip(program(3), "avpd.06", 0x6309_4539, b"f1b776cf4334fa7fa1ee0e5ce81a5996b930996b"),
        PHOENIX,
    ],
    ..RomSetDef::empty("avspd")
};

// [1] cps2.cpp:11528-11565,12870.
#[rustfmt::skip]
pub static RINGDSTD: RomSetDef = RomSetDef {
    parent: Some("ringdest"),
    entries: &[
        chip(program(0), "smbed.03b", 0xf6fb_a4cd, b"aecea7a4c3ed2153017b465b075c7558d914cdc8"),
        chip(program(1), "smbed.04b", 0x193b_c493, b"d2c6af56d3514c6d392aa3f2ea4778bbe5ef513f"),
        chip(program(2), "smbed.05b", 0x168c_ccbb, b"c3e1695e013f1197f7093aa499482ff8d7f75b5b"),
        chip(program(3), "smbed.06b", 0x0467_3262, b"6ebdfb2adfa0039f6db4d1e81e9ea0a692be4fdc"),
        PHOENIX,
    ],
    ..RomSetDef::empty("ringdstd")
};

// [1] cps2.cpp:11273-11308,12880.
#[rustfmt::skip]
pub static DDSOMUD: RomSetDef = RomSetDef {
    parent: Some("ddsom"),
    entries: &[
        chip(program(0), "dd2ud.03g", 0x816f_695a, b"5e590d36c04ceac1b48954c0554a733b4c3a5277"),
        chip(program(1), "dd2ud.04g", 0x7cc8_1c6b, b"2619cb25d5ae62adc5c2292e25c0d33674f5cc13"),
        chip(program(2), "dd2.05g", 0x5eb1_991c, b"429a60b5396ff4192904867fbe0524268f0edbcb"),
        chip(program(3), "dd2.06g", 0xc26b_5e55, b"9590206f30459941880ff4b56c7f276cc78e3a22"),
        chip(program(4), "dd2.07", 0x909a_0b8b, b"58bda17c36063a79df8b5031755c7909a9bda221"),
        chip(program(5), "dd2.08", 0xe53c_4d01, b"bad872e4e793a39f68bc0e580772e982714b5876"),
        chip(program(6), "dd2.09", 0x5f86_279f, b"c2a454e5f821b1cdd49f2cf0602e9bfb7ba63340"),
        chip(program(7), "dd2d.10", 0x0c17_2f8f, b"4f0ad9ab401f9f2d7d8f605a5ef78add4f4ced38"),
        PHOENIX,
    ],
    ..RomSetDef::empty("ddsomud")
};

// [1] cps2.cpp:12104-12133,12892.
#[rustfmt::skip]
pub static SGEMFD: RomSetDef = RomSetDef {
    parent: Some("sgemf"),
    entries: &[
        chip(program(0), "pcfud.03", 0x8b83_674a, b"053a2cb6aab9aa43f4c0d4ba9f0eb5a964133b28"),
        chip(program(1), "pcfd.04", 0xb58f_1d03, b"592649956471363967b9920f47bde23da3e9cc2b"),
        PHOENIX,
    ],
    ..RomSetDef::empty("sgemfd")
};

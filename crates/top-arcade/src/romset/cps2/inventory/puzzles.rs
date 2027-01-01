// SPDX-License-Identifier: MPL-2.0
//! Puzzle, platform, quiz and sport cabinets.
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
    BANKS, EXTRA, PHOENIX, QSOUND, RomSetDef, SECURITY, Z80, ZERO_LOW, chip, flat_pcm, half_pcm,
    pcm, program, regions, simm, simm_pcm, words,
};
use crate::romset::LoadOp::{Byte16High, Byte16Low};

// [1] cps2.cpp:6943-6984,12682.
#[rustfmt::skip]
pub static MMANCP2U: RomSetDef = RomSetDef {
    archive_parent: Some("megaman"),
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "rcmu.03b", 0xc39f_037f, b"eefc5aa0fde322c6f895a37399424060c702a459"),
        chip(program(1), "rcmu.04b", 0xcd6f_5e99, b"46d5298bdf7dd3ccfe5d491c61f3c2e2da011e3b"),
        chip(program(2), "rcm.05b", 0x4376_ea95, b"7370ceffca513aa9f68a74f6869d561476589200"),
        chip(SECURITY, "mmancp2u.key", 0x17ca_6659, b"f1f01efafd16019a150dce2b80bd0349b4015d76"),
        chip(Z80, "rcm.01", 0xd60c_f8a3, b"dccd84b93e62489c703011422d0fe84444c7f7db"),
        BANKS,
        chip(half_pcm(0), "rcm.51", 0xb6d0_7080, b"b8f07553c01b1f67b0696110cd4e35e4cf4fa158"),
        chip(half_pcm(1), "rcm.52", 0xdfdd_c493, b"56b5129f24d05d2c85a767b0a632bf260f5425b2"),
        chip(half_pcm(2), "rcm.53", 0x6062_ae3a, b"28a4d59bce0c341c240ee8cc92f85850ea8ffb10"),
        chip(half_pcm(3), "rcm.54", 0x08c6_f3bf, b"6b8175748ff25b90572f914e4565935e27aa09a5"),
        chip(half_pcm(4), "rcm.55", 0xf97d_fccc, b"752a3855d78e55dc31291e14d0223104691784f4"),
        chip(half_pcm(5), "rcm.56", 0xade4_75bc, b"02ae6bc21d5e41e05595845f264c9ad040d70b37"),
        chip(half_pcm(6), "rcm.57", 0x075e_ffb3, b"4be02d966d933c0d92908c5e05842c6b33c9703b"),
        chip(half_pcm(7), "rcm.58", 0xf6c1_f87b, b"d6cd8d2bac96404b6983d738093b7177d478f12e"),
        ZERO_LOW,
        chip(words(8, 0, 512), "rcm.73", 0x774c_6e04, b"6bd14960218e31d5a043b20a1b9d2d69cace761e"),
        chip(words(8, 1, 512), "rcm.63", 0xacad_7c62, b"eec10990339c9fd8fdae896a5fd98d5bf0220ed1"),
        chip(words(8, 2, 512), "rcm.83", 0x6af3_0499, b"a97bf2f382b6edc1e920e18d8ad5ca18131a2f21"),
        chip(words(8, 3, 512), "rcm.93", 0x7a5a_5166, b"2160015e2e43e2c024a3af56da961ac02ffc74e9"),
        chip(words(10, 0, 512), "rcm.74", 0x004e_c725, b"b1d3bcf920b0a1d0f4b59c77f5962e8162bbef65"),
        chip(words(10, 1, 512), "rcm.64", 0x65c0_464e, b"4a035f4d28fc8aa72bfe0a06392b93b0abfba458"),
        chip(words(10, 2, 512), "rcm.84", 0xfb30_97cc, b"7bff2372809cdfa4dcd8537a448b177c0e86a94e"),
        chip(words(10, 3, 512), "rcm.94", 0x2e16_557a, b"f4a916c1524a8de23fc6afabc8c724a89530c631"),
        chip(words(12, 0, 512), "rcm.75", 0x70a7_3f99, b"6dd126b4e64e34d5911ed5877b1b94b503404249"),
        chip(words(12, 1, 512), "rcm.65", 0xeced_ad3d, b"dea1377f086ea3a45ced983e258beb6607b295c9"),
        chip(words(12, 2, 512), "rcm.85", 0x3d61_86d8, b"70f1ff678dd1ec533360458a564953fc5634cbc5"),
        chip(words(12, 3, 512), "rcm.95", 0x8c77_00f1, b"84846af535e9e333e911486d545988568554b67b"),
        chip(words(14, 0, 512), "rcm.76", 0x89a8_89ad, b"1ffe112051a3afc94df1326f17ef58dc2fc531aa"),
        chip(words(14, 1, 512), "rcm.66", 0x1300_eb7b, b"db4f53b1cf521df99d073dcf0bfafe7b113e95d5"),
        chip(words(14, 2, 512), "rcm.86", 0x6d97_4ebd, b"41de66481a64fa8a6471c512fc5dcaf96d95ee69"),
        chip(words(14, 3, 512), "rcm.96", 0x7da4_cd24, b"dd44377ff9f83f15cac032c4e7ef2071adcfa196"),
    ],
    ..RomSetDef::empty("mmancp2u")
};

// [1] cps2.cpp:6986-7027,12683.
#[rustfmt::skip]
pub static MMANCP2UR1: RomSetDef = RomSetDef {
    parent: Some("mmancp2u"),
    archive_parent: Some("megaman"),
    entries: &[
        chip(program(0), "rcmu.03a", 0xc6b7_5320, b"652aa5cf916fa50ce5e4023cebc234fbf404cd01"),
        chip(program(1), "rcmu.04a", 0x4788_0111, b"893da977b3b1153646a524b106407c43ef8209c8"),
        chip(program(2), "rcmu.05a", 0x4376_ea95, b"7370ceffca513aa9f68a74f6869d561476589200"),
    ],
    ..RomSetDef::empty("mmancp2ur1")
};

// [1] cps2.cpp:7029-7070,12684.
#[rustfmt::skip]
pub static MMANCP2UR2: RomSetDef = RomSetDef {
    parent: Some("mmancp2u"),
    archive_parent: Some("megaman"),
    entries: &[
        chip(program(0), "rcmu.03", 0x3cfd_b1bb, b"4dfef21dffc01b5f5bd7d8cc1eb1ba009fa846e8"),
        chip(program(1), "rcmu.04", 0x169b_f5e8, b"8a967fa36474aea229a247b70e03d229b7bc2c17"),
        chip(program(2), "rcmu.05", 0x4376_ea95, b"7370ceffca513aa9f68a74f6869d561476589200"),
    ],
    ..RomSetDef::empty("mmancp2ur2")
};

// [1] cps2.cpp:7072-7113,12685.
#[rustfmt::skip]
pub static RMANCP2J: RomSetDef = RomSetDef {
    parent: Some("mmancp2u"),
    archive_parent: Some("megaman"),
    entries: &[
        chip(program(0), "rcmj.03a", 0x3055_9f60, b"7a7c7c00613e379317383d68cac47dfbbb2200c9"),
        chip(program(1), "rcmj.04a", 0x5efc_9366, b"33420ac6ccf3c4982ce7644c574414574f706bd3"),
        chip(program(2), "rcm.05a", 0x517c_cde2, b"492256c192f0c4814efa1ee1dd390453dd2e5865"),
        chip(SECURITY, "rmancp2j.key", 0x1730_9a70, b"7d72a07bd556874a4b9b5cf3727d3c547051bb7a"),
    ],
    ..RomSetDef::empty("rmancp2j")
};

// [1] cps2.cpp:8531-8554,12732.
#[rustfmt::skip]
pub static SPF2TU: RomSetDef = RomSetDef {
    parent: Some("spf2t"),
    entries: &[
        chip(program(0), "pzfu.03a", 0x346e_62ef, b"9db5ea0aac2d459be957f8b6e2e0d18421587d4d"),
        chip(SECURITY, "spf2tu.key", 0x5d7b_15e8, b"c14c6b148761856bf83b31b52df83be461ac8d62"),
    ],
    ..RomSetDef::empty("spf2tu")
};

// [1] cps2.cpp:8557-8580,12733.
#[rustfmt::skip]
pub static SPF2XJ: RomSetDef = RomSetDef {
    parent: Some("spf2t"),
    entries: &[
        chip(program(0), "pzfj.03a", 0x2070_554a, b"fa818e6bd2e11667345d3d8f2397b60802ef72f9"),
        chip(SECURITY, "spf2xj.key", 0xdc39_fd34, b"d18f015070d08e772677ef79b542f12664cfba53"),
    ],
    ..RomSetDef::empty("spf2xj")
};

// [1] cps2.cpp:8582-8605,12734.
#[rustfmt::skip]
pub static SPF2TA: RomSetDef = RomSetDef {
    parent: Some("spf2t"),
    entries: &[
        chip(program(0), "pzfa.03", 0x3cec_fa78, b"c315531de87f7dc579f744e84ad2dbf068e61f46"),
        chip(SECURITY, "spf2ta.key", 0x61e9_3a18, b"b42e89be4bd36aa57dc3c9b134d8a021aca0814b"),
    ],
    ..RomSetDef::empty("spf2ta")
};

// [1] cps2.cpp:8607-8630,12735.
#[rustfmt::skip]
pub static SPF2TH: RomSetDef = RomSetDef {
    parent: Some("spf2t"),
    entries: &[
        chip(program(0), "pzfh.03", 0x2051_0f2d, b"dcdfc0f6b849499732b76811edb682fea758f530"),
        chip(SECURITY, "spf2th.key", 0x292d_b449, b"e0b82bd471ceadcee1e52ff5a4a8835d53a84a66"),
    ],
    ..RomSetDef::empty("spf2th")
};

// [1] cps2.cpp:4781-4805,12736.
#[rustfmt::skip]
pub static MEGAMAN2: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "rm2u.03", 0x8ffc_2cd1, b"919ef08311008288b31ed42fb13172580d50433a"),
        chip(program(1), "rm2u.04", 0xbb30_083a, b"466b818a01ad367a8df6df8661f616f5a0236714"),
        chip(program(2), "rm2.05", 0x02ee_9efc, b"1b80c40389b51a03b930051f232630616c12e6c5"),
        chip(SECURITY, "megaman2.key", 0x6828_ed6d, b"1039ed396ee580dc46d104fa4cd97b6e67930ede"),
        chip(Z80, "rm2.01a", 0xd18e_7859, b"0939fac70042d0b4db5c2fdcef1f79b95febd45e"),
        BANKS,
        chip(EXTRA, "rm2.02", 0xc463_ece0, b"5c3e41eb61610b3f8c431206f6672907e3a0bdb0"),
        chip(pcm(0, 2), "rm2.11m", 0x2106_174d, b"0a35d9ca8ebcad74904b20648d5320f839d6377e"),
        chip(pcm(1, 2), "rm2.12m", 0x546c_1636, b"f96b172ab899f2c6ee17a5dd1fb61af9432e3cd2"),
        ZERO_LOW,
        chip(words(8, 0, 2048), "rm2.14m", 0x9b1f_00b4, b"c1c5c2d9d00121425ae6598444d704f420ef4eef"),
        chip(words(8, 1, 2048), "rm2.16m", 0xc2bb_0c24, b"38724c49d9db49765a4ed9bc2dc8f57cec45ec7c"),
        chip(words(8, 2, 2048), "rm2.18m", 0x1225_7251, b"20cb58afda0e6200991277817485340a6a41ae2b"),
        chip(words(8, 3, 2048), "rm2.20m", 0xf9b6_e786, b"aeb4acff7208e66a35198143fd2478039fdaa3a6"),
    ],
    ..RomSetDef::empty("megaman2")
};

// [1] cps2.cpp:4807-4831,12737.
#[rustfmt::skip]
pub static MEGAMAN2A: RomSetDef = RomSetDef {
    parent: Some("megaman2"),
    entries: &[
        chip(program(0), "rm2a.03", 0x2b33_0ca7, b"afa86ef73f5660600d18ff221ed135c026042e05"),
        chip(program(1), "rm2a.04", 0x8b47_942b, b"160574a38e89d31b975c56264f3f5a7a68ce760c"),
        chip(SECURITY, "megaman2a.key", 0xd6e8_dcd7, b"8aef786fc619ecc7572f4dc166bae789bf436c6b"),
    ],
    ..RomSetDef::empty("megaman2a")
};

// [1] cps2.cpp:4833-4857,12738.
#[rustfmt::skip]
pub static ROCKMAN2J: RomSetDef = RomSetDef {
    parent: Some("megaman2"),
    entries: &[
        chip(program(0), "rm2j.03", 0xdbaa_1437, b"849572090bdbde7d9f191959f4b6ad26f46811f4"),
        chip(program(1), "rm2j.04", 0xcf5b_a612, b"f0b56db8df7ad676e00325c97cf16791f409e35a"),
        chip(SECURITY, "rockman2j.key", 0xc590_187a, b"f9140da0849711938c4d8a98fb38bc1504582a43"),
    ],
    ..RomSetDef::empty("rockman2j")
};

// [1] cps2.cpp:4859-4883,12739.
#[rustfmt::skip]
pub static MEGAMAN2H: RomSetDef = RomSetDef {
    parent: Some("megaman2"),
    entries: &[
        chip(program(0), "rm2h.03", 0xbb18_0378, b"ecf5e9907500139073e3b1b4e384039957dca354"),
        chip(program(1), "rm2h.04", 0x205f_fcd6, b"d1e3a164f4fd4f372ad2f3b4e2026d6487395503"),
        chip(SECURITY, "megaman2h.key", 0x99cb_8d19, b"24b059ec7ef2188cce0636eacfbc9e676e8d558b"),
    ],
    ..RomSetDef::empty("megaman2h")
};

// [1] cps2.cpp:6691-6715,12740.
#[rustfmt::skip]
pub static QNDREAM: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "tqzj.03a", 0x7acf_3e30, b"5e2a697f98185731afc4130286a2699033dd02af"),
        chip(program(1), "tqzj.04", 0xf104_4a87, b"3fd6e5dd6be8c037c8a77cb840bf7d387497a98b"),
        chip(program(2), "tqzj.05", 0x4105_ba0e, b"73aacdf4176029f8e21506319e41ce03ed480122"),
        chip(program(3), "tqzj.06", 0xc371_e8a5, b"5a93e46e46acfdc93fcb069e2426627e948655bf"),
        chip(SECURITY, "qndream.key", 0x97ee_e4ff, b"541da3a62311e35e563cbf720389988464b6ed7d"),
        chip(Z80, "tqz.01", 0xe9ce_9d0a, b"29f2987788e914e0a55f9130a99e411d15a7cc9b"),
        BANKS,
        chip(pcm(0, 2), "tqz.11m", 0x78e7_884f, b"82fbbf704ac4bc0e0e7a6f407686861aa3693c23"),
        chip(pcm(1, 2), "tqz.12m", 0x2e04_9b13, b"e026f444b905e679e8240c7dd371658c4a3fd713"),
        ZERO_LOW,
        chip(words(8, 0, 2048), "tqz.14m", 0x98af_88a2, b"d3620faf2162a1f3a62a238715da4da429376d3c"),
        chip(words(8, 1, 2048), "tqz.16m", 0xdf82_d491, b"fd3c8303cbcacb132a90398ff61f47d2d68157ae"),
        chip(words(8, 2, 2048), "tqz.18m", 0x42f1_32ff, b"0e0a128524010dba033a9b9ab2c56fe92a1767da"),
        chip(words(8, 3, 2048), "tqz.20m", 0xb2e1_28a3, b"8ae3161749d5206f16b755c29466cd5ca249b665"),
    ],
    ..RomSetDef::empty("qndream")
};

// [1] cps2.cpp:2862-2905,12777.
#[rustfmt::skip]
pub static CSCLUB: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "csce.03a", 0x8240_82be, b"a44e7e17d73e089b4e7784317f2387d135d01482"),
        chip(program(1), "csce.04a", 0x74e6_a4fe, b"2a732a6e57088885e77256eb17ddd3ae523db09f"),
        chip(program(2), "csce.05a", 0x8ae0_df19, b"88e7bf1ee0e18d74748cecd875cb96524dfa01cf"),
        chip(program(3), "csce.06a", 0x51f2_f0d3, b"067a0bded69767b9f30073012ad62f4608b7610a"),
        chip(program(4), "csce.07a", 0x0039_68fd, b"95f59a29a404a1c1e86d5f43526a80aa97f25621"),
        chip(SECURITY, "csclub.key", 0x9039_07d7, b"d70384b64637dbbcc064d39f984f73fc48bbac44"),
        chip(Z80, "csc.01", 0xee16_2111, b"ce8d4bd32bb10ee8b0274ba6fcef05a583b39d48"),
        BANKS,
        chip(half_pcm(0), "csc.51", 0x5a52_afd5, b"ab873ec556933b75be82ba249357cceb01a7a0bd"),
        chip(half_pcm(1), "csc.52", 0x1408_a811, b"1d31e3cd505245b5ff4d3c55d5fa7017c0f1e168"),
        chip(half_pcm(2), "csc.53", 0x4fb9_f57c, b"093e8e3a03b62783a84fe4ae239e9eb46cbfd71e"),
        chip(half_pcm(3), "csc.54", 0x9a8f_40ec, b"c8db1ecfd6b08e9c83ae53a1d25c1387ab95535c"),
        chip(half_pcm(4), "csc.55", 0x9152_9a91, b"183569100ae98e17688e0e25932850e73a41eb88"),
        chip(half_pcm(5), "csc.56", 0x9a34_5334, b"330291400a73215c9797457507a86c90ba415247"),
        chip(half_pcm(6), "csc.57", 0xaedc_27f2, b"55137f0f22c4823558e6a8ba76011695579a4f1f"),
        chip(half_pcm(7), "csc.58", 0x2300_b7b3, b"f5ecbb45c24f7de1c1aa435870695551d4e343ca"),
        ZERO_LOW,
        chip(words(8, 0, 512), "csc.73", 0x335f_07c3, b"44e0385120e2c81fd1072e19b7e3ff05d42be226"),
        chip(words(10, 0, 512), "csc.74", 0xab21_5357, b"c2600b5ba62a570f8a32de9c06f93ea8ae6cd854"),
        chip(words(12, 0, 512), "csc.75", 0xa236_7381, b"49d562be42c10cdf4e55e3b76c388f0b0121a967"),
        chip(words(14, 0, 512), "csc.76", 0x728a_ac1f, b"2d04e8803f41af2372fc342fcd8a076c14338198"),
        chip(words(8, 1, 512), "csc.63", 0x3711_b8ca, b"ff7ba4f73d227212377327f4fcbe8f555ac4b9c9"),
        chip(words(10, 1, 512), "csc.64", 0x828a_06d8, b"ce1d147f1d747fcd90d93f7dcca0cdd24c85a971"),
        chip(words(12, 1, 512), "csc.65", 0x86ee_4569, b"725d82a1669f6f78fb4ef8756ceac8b444dcbd43"),
        chip(words(14, 1, 512), "csc.66", 0xc24f_577f, b"d3b97091e1f0171e087feb9d497c94a48872cd21"),
        chip(words(8, 2, 512), "csc.83", 0x0750_d12a, b"4c36cba88c58bdbfed923f56a6d489f42a4d0f6e"),
        chip(words(10, 2, 512), "csc.84", 0x90a9_2f39, b"75bef2440147bac417b48d61ff64b71ed5b9eb67"),
        chip(words(12, 2, 512), "csc.85", 0xd08a_b012, b"7f2e71b6bd85c6a3efbd417977261c21f3d6cb7c"),
        chip(words(14, 2, 512), "csc.86", 0x4165_2583, b"7132647dc9a29ce98866f489140703c5ed3d6051"),
        chip(words(8, 3, 512), "csc.93", 0xa756_c7f7, b"d0f44f8ded12291d5c79282eac45d088cb365b09"),
        chip(words(10, 3, 512), "csc.94", 0xfb7c_cc73, b"763e6fe1baf73341747c74d89df9443561fca4fa"),
        chip(words(12, 3, 512), "csc.95", 0x4d01_4297, b"df172a3723793b9955ff1f65e76fe5c20fc37b89"),
        chip(words(14, 3, 512), "csc.96", 0x6754_b1ef, b"ab5d62056b19999ccecd0eeec7b7c5869ca8fea8"),
    ],
    ..RomSetDef::empty("csclub")
};

// [1] cps2.cpp:2907-2932,12778.
#[rustfmt::skip]
pub static CSCLUB1: RomSetDef = RomSetDef {
    archive_parent: Some("csclub"),
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "csce.03", 0xf2c8_52ef, b"bc2d403958640d7ab0785d01a3df79ec31d0c239"),
        chip(program(1), "csce.04", 0x1184_530f, b"18565f6a06e6078fc20dd9cf70802ac1da60c67a"),
        chip(program(2), "csce.05", 0x804e_2b6b, b"e638f73442e3165ace84cdb1bd2a9d419e2d8c41"),
        chip(program(3), "csce.06", 0x0927_7cb9, b"51a0d335b5d6cde61c32f4e7ea49403f400db7fb"),
        chip(program(4), "csc.07", 0x01b0_5caa, b"5b84487da68e6b6f2889c76bf9e070e25941988c"),
        chip(SECURITY, "csclub.key", 0x9039_07d7, b"d70384b64637dbbcc064d39f984f73fc48bbac44"),
        chip(Z80, "csc.01", 0xee16_2111, b"ce8d4bd32bb10ee8b0274ba6fcef05a583b39d48"),
        BANKS,
        chip(pcm(0, 2), "csc.11m", 0xa027_b827, b"6d58a63efc7bd5d07353d9b55826c01a3c416c33"),
        chip(pcm(1, 2), "csc.12m", 0xcb7f_6e55, b"b64e6b663fd09e887d2dc0f4b545e88688c0af55"),
        ZERO_LOW,
        chip(words(8, 0, 2048), "csc.14m", 0xe890_4afa, b"39713ffca4e3a754c7c44c0ef4d99fb5a77d8da7"),
        chip(words(8, 1, 2048), "csc.16m", 0xc98c_8079, b"22d68ba2ef62b51981bb3e99ec2cde8d1b36514b"),
        chip(words(8, 2, 2048), "csc.18m", 0xc030_df5a, b"6d5e5a05531e168d0d44c591f9185ae300908fc2"),
        chip(words(8, 3, 2048), "csc.20m", 0xb4e5_5863, b"da66f0a36266b906e4c149aec152c323bb184c57"),
    ],
    ..RomSetDef::empty("csclub1")
};

// [1] cps2.cpp:3007-3032,12779.
#[rustfmt::skip]
pub static CSCLUBA: RomSetDef = RomSetDef {
    archive_parent: Some("csclub"),
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "csca.03", 0xb6ac_d708, b"27d316053b0e74b1e9db979d500767cfa49fbce3"),
        chip(program(1), "csca.04", 0xd44a_e35f, b"cd464792fe777183b0b0587239fb1b52bd7f9ec7"),
        chip(program(2), "csca.05", 0x8da7_6aec, b"04552f2c9c424d808703136a7909df903aec290a"),
        chip(program(3), "csca.06", 0xa1b7_b1ee, b"77ba745f094a29521bb686982399b8b9babd7cc6"),
        chip(program(4), "csc.07", 0x01b0_5caa, b"5b84487da68e6b6f2889c76bf9e070e25941988c"),
        chip(SECURITY, "cscluba.key", 0x5919_08dc, b"aacc663cd0a34505fc6aa94fdeaddfa3409a9ded"),
        chip(Z80, "csc.01", 0xee16_2111, b"ce8d4bd32bb10ee8b0274ba6fcef05a583b39d48"),
        BANKS,
        chip(pcm(0, 2), "csc.11m", 0xa027_b827, b"6d58a63efc7bd5d07353d9b55826c01a3c416c33"),
        chip(pcm(1, 2), "csc.12m", 0xcb7f_6e55, b"b64e6b663fd09e887d2dc0f4b545e88688c0af55"),
        ZERO_LOW,
        chip(words(8, 0, 2048), "csc.14m", 0xe890_4afa, b"39713ffca4e3a754c7c44c0ef4d99fb5a77d8da7"),
        chip(words(8, 1, 2048), "csc.16m", 0xc98c_8079, b"22d68ba2ef62b51981bb3e99ec2cde8d1b36514b"),
        chip(words(8, 2, 2048), "csc.18m", 0xc030_df5a, b"6d5e5a05531e168d0d44c591f9185ae300908fc2"),
        chip(words(8, 3, 2048), "csc.20m", 0xb4e5_5863, b"da66f0a36266b906e4c149aec152c323bb184c57"),
    ],
    ..RomSetDef::empty("cscluba")
};

// [1] cps2.cpp:2934-2959,12780.
#[rustfmt::skip]
pub static CSCLUBJ: RomSetDef = RomSetDef {
    archive_parent: Some("csclub"),
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "cscj.03", 0xec4d_daa2, b"f84af8bd01cc994ecd6ac24e829e2bd33817d862"),
        chip(program(1), "cscj.04", 0x60c6_32bb, b"0d42c33aa476d2cc4efcdad78667353b88225966"),
        chip(program(2), "cscj.05", 0xad04_2003, b"1e167c88f3b0617c38c9f43bdc816045ac0296e0"),
        chip(program(3), "cscj.06", 0x169e_4d40, b"6540d89df5e76189d32b696be7626087fe26e33b"),
        chip(program(4), "csc.07", 0x01b0_5caa, b"5b84487da68e6b6f2889c76bf9e070e25941988c"),
        chip(SECURITY, "csclubj.key", 0x519a_04db, b"8f792831dc7e07fb621806c4e320a047f801e9b8"),
        chip(Z80, "csc.01", 0xee16_2111, b"ce8d4bd32bb10ee8b0274ba6fcef05a583b39d48"),
        BANKS,
        chip(pcm(0, 2), "csc.11m", 0xa027_b827, b"6d58a63efc7bd5d07353d9b55826c01a3c416c33"),
        chip(pcm(1, 2), "csc.12m", 0xcb7f_6e55, b"b64e6b663fd09e887d2dc0f4b545e88688c0af55"),
        ZERO_LOW,
        chip(words(8, 0, 2048), "csc.14m", 0xe890_4afa, b"39713ffca4e3a754c7c44c0ef4d99fb5a77d8da7"),
        chip(words(8, 1, 2048), "csc.16m", 0xc98c_8079, b"22d68ba2ef62b51981bb3e99ec2cde8d1b36514b"),
        chip(words(8, 2, 2048), "csc.18m", 0xc030_df5a, b"6d5e5a05531e168d0d44c591f9185ae300908fc2"),
        chip(words(8, 3, 2048), "csc.20m", 0xb4e5_5863, b"da66f0a36266b906e4c149aec152c323bb184c57"),
    ],
    ..RomSetDef::empty("csclubj")
};

// [1] cps2.cpp:2961-3004,12781.
#[rustfmt::skip]
pub static CSCLUBJY: RomSetDef = RomSetDef {
    parent: Some("csclub"),
    entries: &[
        chip(program(0), "cscj.03", 0xec4d_daa2, b"f84af8bd01cc994ecd6ac24e829e2bd33817d862"),
        chip(program(1), "cscj.04", 0x60c6_32bb, b"0d42c33aa476d2cc4efcdad78667353b88225966"),
        chip(program(2), "cscj.05", 0xad04_2003, b"1e167c88f3b0617c38c9f43bdc816045ac0296e0"),
        chip(program(3), "cscj.06", 0x169e_4d40, b"6540d89df5e76189d32b696be7626087fe26e33b"),
        chip(program(4), "csc.07", 0x01b0_5caa, b"5b84487da68e6b6f2889c76bf9e070e25941988c"),
        chip(SECURITY, "csclubj.key", 0x519a_04db, b"8f792831dc7e07fb621806c4e320a047f801e9b8"),
    ],
    ..RomSetDef::empty("csclubjy")
};

// [1] cps2.cpp:3034-3059,12782.
#[rustfmt::skip]
pub static CSCLUBH: RomSetDef = RomSetDef {
    archive_parent: Some("csclub"),
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "csch.03", 0x0dd7_e46d, b"deacd350b8954998636065cf070c9955d08402b8"),
        chip(program(1), "csch.04", 0x486e_8143, b"d50ab8a5fdc194a9cded74cff94e5b3b69069826"),
        chip(program(2), "csch.05", 0x9e50_9dfb, b"4a6cd8488a63ad3f7d5a08f2a6af4728dc147790"),
        chip(program(3), "csch.06", 0x817b_a313, b"674e10e642c09d26886f3deb829dee330ff472be"),
        chip(program(4), "csc.07", 0x01b0_5caa, b"5b84487da68e6b6f2889c76bf9e070e25941988c"),
        chip(SECURITY, "csclubh.key", 0xb0ad_c39e, b"37f29580497d24c8f248031acdfab06374ed77fd"),
        chip(Z80, "csc.01", 0xee16_2111, b"ce8d4bd32bb10ee8b0274ba6fcef05a583b39d48"),
        BANKS,
        chip(pcm(0, 2), "csc.11m", 0xa027_b827, b"6d58a63efc7bd5d07353d9b55826c01a3c416c33"),
        chip(pcm(1, 2), "csc.12m", 0xcb7f_6e55, b"b64e6b663fd09e887d2dc0f4b545e88688c0af55"),
        ZERO_LOW,
        chip(words(8, 0, 2048), "csc.14m", 0xe890_4afa, b"39713ffca4e3a754c7c44c0ef4d99fb5a77d8da7"),
        chip(words(8, 1, 2048), "csc.16m", 0xc98c_8079, b"22d68ba2ef62b51981bb3e99ec2cde8d1b36514b"),
        chip(words(8, 2, 2048), "csc.18m", 0xc030_df5a, b"6d5e5a05531e168d0d44c591f9185ae300908fc2"),
        chip(words(8, 3, 2048), "csc.20m", 0xb4e5_5863, b"da66f0a36266b906e4c149aec152c323bb184c57"),
    ],
    ..RomSetDef::empty("csclubh")
};

// [1] cps2.cpp:4755-4779,12813.
#[rustfmt::skip]
pub static JYANGOKU: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "majj.03", 0x4614_a3b2, b"f7226006feafaf561046ae7fce18bf62289d41df"),
        chip(SECURITY, "jyangoku.key", 0x95b0_a560, b"6c0684ab321bd555ec9f8f16e63f6c358318ad7e"),
        chip(Z80, "maj.01", 0x1fe8_c213, b"e0045566337851d8261ed65d5bea483f09ae96b4"),
        BANKS,
        chip(simm_pcm(Byte16Low), "maj5_a.simm5", 0x5ad9_ee53, b"acfb7ec137209409c1a439ebc62d8fa3f87e7012"),
        chip(simm_pcm(Byte16High), "maj5_b.simm5", 0xefb3_dbfb, b"3b32b9890f79805b6a2e1ec63f2cadaca14cf11a"),
        chip(simm(0), "maj1_d.simm1", 0xba0f_e27b, b"60a4fdee8da663777af1e126a1aa6308c9d9a5a9"),
        chip(simm(1), "maj1_c.simm1", 0x2cd1_41bf, b"57ec73ea24d594fc1e4d2d194a3c548a7043666e"),
        chip(simm(2), "maj1_b.simm1", 0xe29e_4c26, b"51e99536f40481c4c208695354e90fb3fe9416d5"),
        chip(simm(3), "maj1_a.simm1", 0x7f68_b88a, b"944bf34dc998dffe39b25c3e9fcec17ad421ce81"),
        chip(simm(4), "maj3_d.simm3", 0x3aae_b90b, b"d426d5c7ae5ca99321ec1280abdd1fdfe4882829"),
        chip(simm(5), "maj3_c.simm3", 0x9789_4cea, b"a501cd80e6da75409e3381d66bd0a13e021e89f3"),
        chip(simm(6), "maj3_b.simm3", 0xec73_7d9d, b"cfff42cc24ac011fab2670dec42cab16f4e0d84d"),
        chip(simm(7), "maj3_a.simm3", 0xc23b_6f22, b"fb3120ea28c67ecb7c4a2b61a64feb62c033ef68"),
    ],
    ..RomSetDef::empty("jyangoku")
};

// [1] cps2.cpp:6048-6073,12833.
#[rustfmt::skip]
pub static MPANG: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "mpne.03c", 0xfe16_fc9f, b"be22bf8a0abd53d2e7ebc12d3d0020bf799a25e9"),
        chip(program(1), "mpne.04c", 0x2cc5_ec22, b"c188349c26a64bad325cfa218849ed1e94303087"),
        chip(SECURITY, "mpang.key", 0x9535_4b0f, b"6e015eda29ac94aa420d7c70cdebffee52fde032"),
        chip(Z80, "mpn.01", 0x90c7_adb6, b"a2653e977e5e0457b249e098e5ca0abc93dac336"),
        BANKS,
        chip(pcm(0, 2), "mpn-simm.05a", 0x318a_2e21, b"c573cd88f8279a062c73ef1d79cd8421dbdcd93e"),
        chip(pcm(1, 2), "mpn-simm.05b", 0x5462_f4e8, b"299fbdab700e735e6395c5d9e3f079bb2e3dbd73"),
        chip(simm(0), "mpn-simm.01c", 0x388d_b66b, b"7416cce3d0dbea71c92ea9f72f5536146f757b45"),
        chip(simm(1), "mpn-simm.01d", 0xaff1_b494, b"d376c02ce01e71a7707d3d3fe5b0ae59ce781686"),
        chip(simm(2), "mpn-simm.01a", 0xa9c4_857b, b"66f538105c710d1480141e48a15b1a760f5ce985"),
        chip(simm(3), "mpn-simm.01b", 0xf759_df22, b"1678e3e819dd808f3a6fdd52b7c933eac4777b5b"),
        chip(simm(4), "mpn-simm.03c", 0xdec6_b720, b"331776e1cba3fb82071e7c2195dc4ae27b3613a2"),
        chip(simm(5), "mpn-simm.03d", 0xf877_4c18, b"58e0ea4dd62e39bcfaa3a2be4ef08eb2f0bd3c00"),
        chip(simm(6), "mpn-simm.03a", 0xc2ae_a4ec, b"f5e2a815fa802598611efa48e5de97e929155e77"),
        chip(simm(7), "mpn-simm.03b", 0x84d6_dc33, b"f5ababb479facc08c425381570644230c09334e7"),
    ],
    ..RomSetDef::empty("mpang")
};

// [1] cps2.cpp:6075-6100,12834.
#[rustfmt::skip]
pub static MPANGR1: RomSetDef = RomSetDef {
    parent: Some("mpang"),
    entries: &[
        chip(program(0), "mpne.03b", 0x6ef0_f9b2, b"fd1c76e151466fe27b02a6d07683fdd9c6a4816d"),
        chip(program(1), "mpne.04b", 0x30a4_68bb, b"f2f8f600a079ff050c9a0c12e1a6368943bdc536"),
    ],
    ..RomSetDef::empty("mpangr1")
};

// [1] cps2.cpp:6102-6126,12835.
#[rustfmt::skip]
pub static MPANGU: RomSetDef = RomSetDef {
    archive_parent: Some("mpang"),
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "mpnu.03", 0x6e7e_d03c, b"3562362d9573252d4d19dbfd0ec7e47e9eaa5f46"),
        chip(program(1), "mpnu.04", 0xde07_9131, b"95da2a03cb642963aabfebd8337003961ca4db71"),
        chip(SECURITY, "mpang.key", 0x9535_4b0f, b"6e015eda29ac94aa420d7c70cdebffee52fde032"),
        chip(Z80, "mpn.01", 0x90c7_adb6, b"a2653e977e5e0457b249e098e5ca0abc93dac336"),
        BANKS,
        chip(flat_pcm(0), "mpn.q1", 0xd21c_1f5a, b"94cfcf01e656c0fb690e6204964ac70fbc89064d"),
        chip(flat_pcm(1), "mpn.q2", 0xd220_90b1, b"0ba65c0efb46af3cfb8ea3fe5087186248c57420"),
        chip(flat_pcm(2), "mpn.q3", 0x60aa_5ef2, b"03fa994d7f5b43e05e8417a8769e07c22548a27a"),
        chip(flat_pcm(3), "mpn.q4", 0x3a67_d203, b"7213364745d0c4c7fe11573afb9678483e24acb4"),
        ZERO_LOW,
        chip(words(8, 0, 2048), "mpn.13m", 0xc5f1_23dc, b"e459571416ab64f0280cda7dfa0d8836faa745c9"),
        chip(words(8, 1, 2048), "mpn.15m", 0x8e03_3265, b"d05ca8fb825423ff6b099c06aaa500c0a947454a"),
        chip(words(8, 2, 2048), "mpn.17m", 0xcfcd_73d2, b"3415c063ac3632159df0fa74899bde8c90f4a2a1"),
        chip(words(8, 3, 2048), "mpn.19m", 0x2db1_ffbc, b"ca58c9359c2c629896c40e78c14907f562e2cdad"),
    ],
    ..RomSetDef::empty("mpangu")
};

// [1] cps2.cpp:6128-6153,12836.
#[rustfmt::skip]
pub static MPANGJ: RomSetDef = RomSetDef {
    parent: Some("mpang"),
    entries: &[
        chip(program(0), "mpnj.03a", 0xbf59_7b1c, b"0412e826eec7a9f3e70c84b64c9fbcecf7e0c56a"),
        chip(program(1), "mpnj.04a", 0xf4a3_ab0f, b"2e54bbc95304827fcd24dab35e4895f4e6566be0"),
    ],
    ..RomSetDef::empty("mpangj")
};

// [1] cps2.cpp:6155-6180,12837.
#[rustfmt::skip]
pub static MPANGA: RomSetDef = RomSetDef {
    parent: Some("mpang"),
    entries: &[
        chip(program(0), "mpn_03a.6a", 0xb05e_bc34, b"b30784dcc1aaf0f37930c125331dfa41240c5859"),
        chip(program(1), "mpn_04a.7a", 0x8e48_14b4, b"f86e0b7986de115b76c579e6ffd4e77da2360a01"),
    ],
    ..RomSetDef::empty("mpanga")
};

// [1] cps2.cpp:6575-6602,12838.
#[rustfmt::skip]
pub static PZLOOP2: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "pl2e.03", 0x3b12_85b2, b"f90f98fb15068306a57109ad954845be0a99e8ab"),
        chip(program(1), "pl2e.04", 0x40a2_d647, b"d1c5fa87b368efe0d2cc3f614d0165bd95748b81"),
        chip(program(2), "pl2e.05", 0x0f11_d818, b"ca2d5ea892aebfa1a2a825fb45c57b7923936917"),
        chip(program(3), "pl2e.06", 0x86fb_bdf4, b"325ba5dc54f3d82f39e1299d5f27de7227a458b2"),
        chip(SECURITY, "pzloop2.key", 0xae13_be78, b"5c715f0ef1e0664027faa6c2a7f0f878462cb7ae"),
        chip(Z80, "pl2.01", 0x3569_7569, b"13718923cffb9ec53cef9e22d8875370b5f3dd74"),
        BANKS,
        chip(pcm(0, 2), "pl2-simm.05a", 0x85d8_fbe8, b"c19d5e9084d07e610379b6e1b6be7bdf0b9b7f7f"),
        chip(pcm(1, 2), "pl2-simm.05b", 0x1ed6_2584, b"28411f610f48cca6424a2d53e2a4ac691e826317"),
        chip(simm(0), "pl2-simm.01c", 0x137b_13a7, b"a1ca1bc8699ddfc54d5de1b39a9db9a5ac8b12e5"),
        chip(simm(1), "pl2-simm.01d", 0xa2db_1507, b"61c84c8d698a846d54a571b5f7b4824e22136db7"),
        chip(simm(2), "pl2-simm.01a", 0x7e80_ff8e, b"afcebfa995ace8b8973e75f1589980c5c4535bca"),
        chip(simm(3), "pl2-simm.01b", 0xcd93_e6ed, b"e4afce48fe481d8291ed2475d5de446afad65351"),
        chip(simm(4), "pl2-simm.03c", 0x0f52_bbca, b"e76c29d445062f5e16d06bdc4ab44640ba35aaac"),
        chip(simm(5), "pl2-simm.03d", 0xa627_12c3, b"2abfe0209e188010a0ae969f0d9eb7d28820b3f2"),
        chip(simm(6), "pl2-simm.03a", 0xb60c_9f8e, b"40c7985e04463fb2bd59b3bb6aa5897328d37ff3"),
        chip(simm(7), "pl2-simm.03b", 0x83fe_f284, b"ef4429f54c456d6485a7d642d49dffafef4435fe"),
    ],
    ..RomSetDef::empty("pzloop2")
};

// [1] cps2.cpp:6604-6631,12839.
#[rustfmt::skip]
pub static PZLOOP2J: RomSetDef = RomSetDef {
    parent: Some("pzloop2"),
    entries: &[
        chip(program(0), "pl2j.03c", 0x3b76_b806, b"743808ccd470da075ca2f4a8872b22feb7e993ef"),
        chip(program(1), "pl2j.04c", 0x8878_a42a, b"178efe9be9ab7f209489f35d653cb5fef4e9565b"),
        chip(program(2), "pl2j.05c", 0x5108_1ea4, b"175dc70ba0b6a158d23e7271dd65f28e7beea746"),
        chip(program(3), "pl2j.06c", 0x51c6_8494, b"c3b2055af11138f5280fe89e248536069a22ddca"),
    ],
    ..RomSetDef::empty("pzloop2j")
};

// [1] cps2.cpp:6633-6660,12840.
#[rustfmt::skip]
pub static PZLOOP2JR1: RomSetDef = RomSetDef {
    parent: Some("pzloop2"),
    entries: &[
        chip(program(0), "pl2j.03a", 0x0a75_1bd0, b"a5a0b60387aacdafdf46ecd1acd764c9cb086b90"),
        chip(program(1), "pl2j.04a", 0xc3f7_2afe, b"597a302e4bba50193c53f239e715962fcc4e3e5e"),
        chip(program(2), "pl2j.05a", 0x6ea9_dbfc, b"c3065e02516755e8b94a741dd2ab960c96d0ff8c"),
        chip(program(3), "pl2j.06a", 0x0f14_848d, b"94a3ee00d65cd9a310b3a330e2c37467b5863c64"),
    ],
    ..RomSetDef::empty("pzloop2jr1")
};

// [1] cps2.cpp:6662-6689,12841.
#[rustfmt::skip]
pub static PZLOOP2JP: RomSetDef = RomSetDef {
    archive_parent: Some("pzloop2"),
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "pl2j_03.bin", 0xe9f9_04c3, b"544fdcf9ca121d34b20108b459ab2aba6f225210"),
        chip(program(1), "pl2j_04.bin", 0x61c7_c18f, b"45c889ca68357604cec5426bb76ca83c72c3a381"),
        chip(program(2), "pl2j_05.bin", 0xee6d_a97c, b"ac098327b58b5d84d6df61d076d1030ae4cf492d"),
        chip(program(3), "pl2j_06.bin", 0x97e1_c3ac, b"70e590e6897a6e3eabaf2190c178da5f72439b0f"),
        PHOENIX,
        chip(Z80, "pl2_01.bin", 0x3569_7569, b"13718923cffb9ec53cef9e22d8875370b5f3dd74"),
        BANKS,
        chip(pcm(0, 2), "pl2-11m.bin", 0x85d8_fbe8, b"c19d5e9084d07e610379b6e1b6be7bdf0b9b7f7f"),
        chip(pcm(1, 2), "pl2-12m.bin", 0x1ed6_2584, b"28411f610f48cca6424a2d53e2a4ac691e826317"),
        chip(words(0, 0, 2048), "pl2-13m.bin", 0x5f3b_5f91, b"ad2a27bbbf5a903df6e2e583e5b374baa19ae891"),
        chip(words(0, 1, 2048), "pl2-15m.bin", 0x3702_f309, b"72b95a87405c04f322afbe24d1f32b5714e0c2b3"),
        chip(words(0, 2, 2048), "pl2-17m.bin", 0x62d3_fce9, b"b80e0c4ad6c889cecdfa6166b5eb0f432614f37b"),
        chip(words(0, 3, 2048), "pl2-19m.bin", 0x6dcb_d8ce, b"eddb5638f159d3d77262ffb1367ddbe9ee2c447b"),
        chip(words(8, 0, 2048), "pl2-14m.bin", 0x2e22_e71a, b"6cc1b72d4323eccc8cdf2deee3668c38e1b356c4"),
        chip(words(8, 1, 2048), "pl2-16m.bin", 0x3809_0022, b"4db7ea3f75da31d32e1c94f512d89ce51c90a122"),
        chip(words(8, 2, 2048), "pl2-18m.bin", 0x33af_dd44, b"1ea971bc2551dcdfe2849c44a373bcad6915d02d"),
        chip(words(8, 3, 2048), "pl2-20m.bin", 0xd4ae_0278, b"f25fd5b6f079194b0bffabd3d9e63f023bca59b3"),
    ],
    ..RomSetDef::empty("pzloop2jp")
};

// [1] cps2.cpp:2811-2836,12842.
#[rustfmt::skip]
pub static CHOKO: RomSetDef = RomSetDef {
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 4),
    entries: &[
        chip(program(0), "tkoj.03", 0x11f5_452f, b"1575729cdbb857a3a780df6e3e0efd6968926fb8"),
        chip(program(1), "tkoj.04", 0x6865_5378, b"a2d82996394cc28622e93f6c338f9b78aa798775"),
        chip(SECURITY, "choko.key", 0x0850_5e8b, b"5c481ffaa93faec57d0b80b678c8c0cca1a699c0"),
        chip(Z80, "tko.01", 0x6eda_50c2, b"7e67c104094a3ced8b3fdd81f52ee42483b30fc5"),
        BANKS,
        chip(simm_pcm(Byte16Low), "tkoj5_a.simm5", 0xab45_d509, b"c58cf87d3828dfe0643cf4c58615f3352bd45508"),
        chip(simm_pcm(Byte16High), "tkoj5_b.simm5", 0xfa90_5c3d, b"3eae65b01d50ec4ec4aeff49f434b9b88a50463c"),
        chip(simm(0), "tkoj1_d.simm1", 0x6933_377d, b"a79e129e5faaadd401379905ac76a24fa616d736"),
        chip(simm(1), "tkoj1_c.simm1", 0x7f66_8950, b"247b2b3fa24afd43b0fe6cfb3df987a38c7385cf"),
        chip(simm(2), "tkoj1_b.simm1", 0xcfb6_8ca9, b"36460724b8df36a4ccf88228d9d5f027714c6628"),
        chip(simm(3), "tkoj1_a.simm1", 0x437e_21c5, b"2c4ace6fa421c91effab8ab8db931b8451b8e6b1"),
        chip(simm(4), "tkoj3_d.simm3", 0xa9e3_2b57, b"0ddbfefa0cc110e46297ecbfbf4b8bc87ce43c95"),
        chip(simm(5), "tkoj3_c.simm3", 0xb7ab_9338, b"0bb57640eed167e672b5f40cdff0a7b177ff2507"),
        chip(simm(6), "tkoj3_b.simm3", 0x4d3f_919a, b"eb7f90415a263f0a2b94d9699d72c1d14b4fdaad"),
        chip(simm(7), "tkoj3_a.simm3", 0xcfef_17ab, b"1de738c1e537c3df80171e82bc1cc05a25d9cc13"),
    ],
    ..RomSetDef::empty("choko")
};

// [1] cps2.cpp:2838-2860,12843.
#[rustfmt::skip]
pub static CHOKOP: RomSetDef = RomSetDef {
    archive_parent: Some("choko"),
    device_sets: &[QSOUND.set_name],
    regions: &regions(16, 3),
    entries: &[
        chip(program(0), "tkojp_03.bin", 0x4d85_7f39, b"bc941e8333889345da58f20370e758d4a15f587f"),
        chip(program(1), "tkojp_04.bin", 0x137a_fb29, b"a020b5f2d8cdcd9d6c8302f1535a3502297a55c2"),
        PHOENIX,
        chip(Z80, "tko_01.bin", 0x6eda_50c2, b"7e67c104094a3ced8b3fdd81f52ee42483b30fc5"),
        BANKS,
        chip(pcm(0, 2), "tko_11.bin", 0xca71_79b1, b"98d0c9d8766843b289d49ccae7083b262adfc83a"),
        chip(pcm(2, 1), "tko_12.bin", 0x83a4_e635, b"933d02264ce922fb12a2c08b8c06167c75fe2241"),
        ZERO_LOW,
        chip(words(8, 0, 2048), "tko_14.bin", 0x336e_8aa2, b"bebe4f56bcd96d573a4fa0e887b8b9aaabff58eb"),
        chip(words(8, 1, 2048), "tko_16.bin", 0xe842_9b54, b"9833db4c6378f1f04d1747a0daa268503bc7cc5e"),
        chip(words(8, 2, 2048), "tko_18.bin", 0x6209_2fbd, b"293abb3ab4f43323ea4b11a1786532549bcac8e1"),
        chip(words(8, 3, 2048), "tko_20.bin", 0xb468_a666, b"86c228152ae778ab8459e813a80c67e7e1eee80e"),
    ],
    ..RomSetDef::empty("chokop")
};

// [1] cps2.cpp:11425-11452,12882.
#[rustfmt::skip]
pub static MEGAMN2D: RomSetDef = RomSetDef {
    parent: Some("megaman2"),
    entries: &[
        chip(program(0), "rm2ud.03", 0xd363_5f25, b"69a5a44bdc040754efa7fb96a267f8dcc2c5a23f"),
        chip(program(1), "rm2ud.04", 0x768a_1705, b"9b0f206ef15d72c9d0cb496845353ce7fdf2d25e"),
        PHOENIX,
    ],
    ..RomSetDef::empty("megamn2d")
};

// [1] cps2.cpp:12438-12464,12885.
#[rustfmt::skip]
pub static SPF2TD: RomSetDef = RomSetDef {
    parent: Some("spf2t"),
    entries: &[
        chip(program(0), "pzfu_d.03a", 0x7836_b903, b"9a96a9080716a0cc4d13f51490fd850afe4479a7"),
        PHOENIX,
    ],
    ..RomSetDef::empty("spf2td")
};

// [1] cps2.cpp:11703-11729,12886.
#[rustfmt::skip]
pub static SPF2XJD: RomSetDef = RomSetDef {
    parent: Some("spf2t"),
    entries: &[
        chip(program(0), "pzfjd.03a", 0x5e85_ed08, b"8242030daf24d8058368d2e7bfe8199db62966c3"),
        PHOENIX,
    ],
    ..RomSetDef::empty("spf2xjd")
};

// [1] cps2.cpp:12291-12334,12890.
#[rustfmt::skip]
pub static CSCLUB1D: RomSetDef = RomSetDef {
    parent: Some("csclub"),
    entries: &[
        chip(program(0), "csce_d.03", 0x5aed_c6e6, b"1330959ac96b0c267e81237974ec44ed7189495a"),
        chip(program(1), "csce_d.04", 0xa3d9_aa25, b"d7a98cf4506c30b321d8c5a0687fa6938740f951"),
        chip(program(2), "csce_d.05", 0x0915_c9d1, b"071c6bcfb0ed1047f06c2fbe43a0340aef73dc1d"),
        chip(program(3), "csce_d.06", 0x09c7_7d99, b"16b21f975ad07dd3156291e8c274a0c52d783938"),
        chip(program(4), "csc_d.07", 0x7747_8e25, b"d2648a8d57a156c5a0416007dedb4c65af8403d5"),
        PHOENIX,
    ],
    ..RomSetDef::empty("csclub1d")
};

// [1] cps2.cpp:12532-12559,12907.
#[rustfmt::skip]
pub static PZLOOP2JD: RomSetDef = RomSetDef {
    parent: Some("pzloop2"),
    entries: &[
        chip(program(0), "pl2j_d.03a", 0x1f5d_41c9, b"a205f8c73136d22c127ee547df724e300647c45a"),
        chip(program(1), "pl2j_d.04a", 0x6072_1b73, b"48918d94b8a21c1bb2bd2fc6166cde6bb427d862"),
        chip(program(2), "pl2j_d.05a", 0x0c39_799f, b"3c16a814a5bbb2b00bd82a01f17e0ca797192c98"),
        chip(program(3), "pl2j_d.06a", 0xf397_4d76, b"01f8caf5a85d27b24a18a313e459f508ba98a123"),
        PHOENIX,
    ],
    ..RomSetDef::empty("pzloop2jd")
};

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
    BANKS, EXTRA, PHOENIX, QSOUND, RomSetDef, SECURITY, Z80, ZERO_LOW, chip, half_pcm, pcm,
    program, regions, words,
};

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

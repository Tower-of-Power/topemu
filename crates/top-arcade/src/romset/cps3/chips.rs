// SPDX-License-Identifier: MPL-2.0
//! Names and hashes of the CP System III flash chips, one table for each part
//! of a title that its sets share. See the parent module for the sockets.
//!
//! # References
//! - MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:2579–2853 (boot flash and discs), 2861–4143
//!   (SIMM contents). `single-source`.

use super::super::{ChdEntry, ChdKind, RegionId, RomEntry, RomFlags, sha1};
use super::{part, simm};

const fn boot(name: &'static str, crc32: u32, hash: &[u8; 40]) -> [RomEntry; 1] {
    [part(RegionId::MainCpu, name, crc32, hash)]
}

const fn cd(name: &'static str, hash: &[u8; 40]) -> [ChdEntry; 1] {
    [ChdEntry {
        region: RegionId::Disk,
        name,
        sha1: sha1(hash),
        kind: ChdKind::CdRom,
        flags: RomFlags::NONE,
        writable: false,
    }]
}

// Boot flash.
pub const REDEARTH_EURO: [RomEntry; 1] = boot("redearth_euro.29f400.u2", 0x02e0_f336, b"acc37e830dfeb9674f5a0fb24f4cc23217ae4ff5");
pub const WARZARD_JAPAN: [RomEntry; 1] = boot("warzard_japan.29f400.u2", 0xf8e2_f0c6, b"93d6a986f44c211fff014e55681eca4d2a2774d6");
pub const REDEARTH_ASIA_NOCD: [RomEntry; 1] = boot("redearth_asia_nocd.29f400.u2", 0x7a4f_0851, b"660ca716960ec761038e5ad4de636be13b0dddd8");
pub const SFIII_EURO: [RomEntry; 1] = boot("sfiii_euro.29f400.u2", 0x2769_9ddc, b"d8b525cd27e584560b129598df31fd2c5b2a682a");
pub const SFIII_USA_B1: [RomEntry; 1] = boot("sfiii_usa_region_b1.29f400.u2", 0xfb17_2a8e, b"48ebf59910f246835f7dc0c588da30f7a908072f");
pub const SFIII_ASIA_BD: [RomEntry; 1] = boot("sfiii_asia_region_bd.29f400.u2", 0xcbd2_8de7, b"9c15ecb73b9587d20850e62e8683930a45caa01b");
pub const SFIII_JAPAN: [RomEntry; 1] = boot("sfiii_japan.29f400.u2", 0x7420_5250, b"c3e83ace7121d32da729162662ec6b5285a31211");
pub const SFIII_HISPANIC: [RomEntry; 1] = boot("sfiii_hispanic.29f400.u2", 0xd2b3_cd48, b"00ebb270c24a66515c97e35331de54ff5358000e");
pub const SFIII_ASIA_NOCD: [RomEntry; 1] = boot("sfiii_asia_nocd.29f400.u2", 0xca2b_715f, b"86319987f9af4afd272a2488e73de8382743cb37");
pub const SFIII_ASIA_NOCD_2: [RomEntry; 1] = boot("sfiii_asia_nocd.29f400.u2", 0x73e3_2463, b"45d144e533e4b20cc5a744ca4f618e288430c601");
pub const SFIII2_USA: [RomEntry; 1] = boot("sfiii2_usa.29f400.u2", 0x75dd_72e0, b"5a12d6ea6734df5de00ecee6f9ef470749d2f242");
pub const SFIII2_JAPAN: [RomEntry; 1] = boot("sfiii2_japan.29f400.u2", 0xfaea_0a3e, b"a03cd63bcf52e4d57f7a598c8bc8e243694624ec");
pub const SFIII2_HISPANIC: [RomEntry; 1] = boot("sfiii2_hispanic.29f400.u2", 0x5c79_9526, b"5a56345b500cd7e20d5fb6cabc791655c6ff4ed2");
pub const SFIII2_ASIA_NOCD: [RomEntry; 1] = boot("sfiii2_asia_nocd.29f400.u2", 0xfd29_7c0d, b"4323deda2789f104b53f32a663196ec16de73215");
pub const JOJO_EURO: [RomEntry; 1] = boot("jojo_euro.29f400.u2", 0x513e_40ec, b"03b91f0fbd5be56d24feed4698c7543d4df07837");
pub const JOJO_USA: [RomEntry; 1] = boot("jojo_usa.29f400.u2", 0x8d40_f7be, b"2a4bd83db2f959c33b071e517941aa55a0f919c0");
pub const JOJO_ASIA: [RomEntry; 1] = boot("jojo_asia.29f400.u2", 0x789a_a72a, b"afcefb963d7c103514585f4a6738b2deb5b7d27a");
pub const JOJO_JAPAN: [RomEntry; 1] = boot("jojo_japan.29f400.u2", 0x0277_8f60, b"a167f9ebe030592a0cdb0c6a3c75835c6a43be4c");
pub const JOJO_ASIA_NOCD: [RomEntry; 1] = boot("jojo_asia_nocd.29f400.u2", 0x05b4_f953, b"c746c7bb5359acc9adced817cb4870b1912eaefd");
pub const SFIII3_EURO: [RomEntry; 1] = boot("sfiii3_euro.29f400.u2", 0x30bb_f293, b"f094c2eeaf4f6709060197aca371a4532346bf78");
pub const SFIII3_USA: [RomEntry; 1] = boot("sfiii3_usa.29f400.u2", 0xecc5_45c1, b"e39083820aae914fd8b80c9765129bedb745ceba");
pub const SFIII3_JAPAN: [RomEntry; 1] = boot("sfiii3_japan.29f400.u2", 0x63f2_3d1f, b"58559403c325454f8c8d3eb0f569a531aa22db26");
pub const SFIII3_JAPAN_NOCD: [RomEntry; 1] = boot("sfiii3_japan_nocd.29f400.u2", 0x1edc_6366, b"60b4b9adeb030a33059d74fdf03873029e465b52");
pub const SFIII3_ASIA_NOCD: [RomEntry; 1] = boot("sfiii3_asia_nocd.29f400.u2", 0xa12e_bcd1, b"f0925a3099e3279da42d2d292dfa69e834219197");
pub const JOJOBA_EURO_NOCD: [RomEntry; 1] = boot("jojoba_euro_nocd.29f400.u2", 0x1ee2_d679, b"9e129b454a376606b3f7e8aec64de425cf9c635c");
pub const JOJOBA_JAPAN_NOCD: [RomEntry; 1] = boot("jojoba_japan_nocd.29f400.u2", 0x4dab_19f5, b"ba07190e7662937fc267f07285c51e99a45c061e");
pub const JOJOBA_EURO: [RomEntry; 1] = boot("jojoba_euro.29f400.u2", 0x63cc_8800, b"f0c7e6abb205a16dab7a114e017b193521071a4b");
pub const JOJOBA_JAPAN: [RomEntry; 1] = boot("jojoba_japan.29f400.u2", 0x3085_478c, b"055eab1fc42816f370a44b17fd7e87ffcb10e8b7");

// Discs.
pub const CAP_WZD_5: [ChdEntry; 1] = cd("cap-wzd-5", b"034c375c3f2f68723eef530b40da909a7be7b556");
pub const CAP_WZD_3: [ChdEntry; 1] = cd("cap-wzd-3", b"a6ff67093db6bc80ee5fc46e4300e0177b213a52");
pub const CAP_SF3_3: [ChdEntry; 1] = cd("cap-sf3-3", b"20aa46f8ffeb235205dc95cfd8fba42c7d102355");
pub const CAP_3GA000: [ChdEntry; 1] = cd("cap-3ga000", b"a0c11a5c3057dc1ad3962aa38adf95acb3430bec");
pub const CAP_JJK_3: [ChdEntry; 1] = cd("cap-jjk-3", b"dc6e74b5e02e13f62cb8c4e234dd6061501e49c1");
pub const CAP_JJK_2: [ChdEntry; 1] = cd("cap-jjk-2", b"ce22d10f2b35a0e00f8d83642b97842c9b2327fa");
pub const CAP_JJK000: [ChdEntry; 1] = cd("cap-jjk000", b"a24e174aaaf47f98312a38129645026a613cd344");
pub const CAP_33S_2: [ChdEntry; 1] = cd("cap-33s-2", b"5a090956fc6d68e496ac42854199059898f2fe16");
pub const CAP_33S_1: [ChdEntry; 1] = cd("cap-33s-1", b"92e146fea751404077919da91f4c5112742627ed");
pub const CAP_JJM_1: [ChdEntry; 1] = cd("cap-jjm-1", b"8628d3fa555fbd5f4121082e925c1834b76c5e65");
pub const CAP_JJM_0: [ChdEntry; 1] = cd("cap-jjm-0", b"1651896d127dbf32af99175ae91227cd90675aaa");

/// Program of 961121.
pub const RED_EARTH_961121: [RomEntry; 4] = [
    part(simm(1, 0), "redearth-simm1.0", 0xcad4_68f8, b"b3aa4f7d3fae84e8821417ccde9528d3eda2b7a6"),
    part(simm(1, 1), "redearth-simm1.1", 0xe972_1d89, b"5c63d10bdbce52d50b6dde14d4a0f1369383d656"),
    part(simm(1, 2), "redearth-simm1.2", 0x2889_ec98, b"a94310eb4777f908d87e9d90969db8504b4140ff"),
    part(simm(1, 3), "redearth-simm1.3", 0x5a6c_d148, b"d65c6e8378a91828474a16a3bbcd13c4b3b15f13"),
];

/// Program of 961023.
pub const RED_EARTH_961023: [RomEntry; 4] = [
    part(simm(1, 0), "redearthr1-simm1.0", 0x65ba_c346, b"6f4ba0c2cae91a37fc97bea5fc8a50aaf6ca6513"),
    part(simm(1, 1), "redearthr1-simm1.1", 0xa8ec_4aae, b"0012cb6ba630ddd74958f7759de34706bf919338"),
    part(simm(1, 2), "redearthr1-simm1.2", 0x2caf_8995, b"ca012b6dec0481b043edf9c7e931bd952ec74ebb"),
    part(simm(1, 3), "redearthr1-simm1.3", 0x13eb_c21d, b"465bdea0633526a8bf07b35495a5311c8bf213d5"),
];

/// Graphics and sound of both revisions.
pub const RED_EARTH_DATA: [RomEntry; 18] = [
    part(simm(3, 0), "redearth-simm3.0", 0x8335_0cc5, b"922b1abf80a4a89f35279b66311a7369d3965bd0"),
    part(simm(3, 1), "redearth-simm3.1", 0x5673_4de6, b"75699fa6efe5bec335e4b02e15b3c45726b68fa8"),
    part(simm(3, 2), "redearth-simm3.2", 0x800e_a0f1, b"33871ab56dc1cd24441389d53e43fb8e43b149d9"),
    part(simm(3, 3), "redearth-simm3.3", 0x97e9_146c, b"ab7744709615081440bee72f4080d6fd5b938668"),
    part(simm(3, 4), "redearth-simm3.4", 0x0cb1_d648, b"7042a590c2b7ec55323062127e254da3cdc790a1"),
    part(simm(3, 5), "redearth-simm3.5", 0x7a10_99f0, b"c6a92ec86eb24485f1db530e0e78f647e8432231"),
    part(simm(3, 6), "redearth-simm3.6", 0xaeff_8f54, b"fd760e237c2e5fb2da45e32a1c12fd3defb4c3e4"),
    part(simm(3, 7), "redearth-simm3.7", 0xf770_acd0, b"4b3ccb6f91568f95f04ede6c574144918d131201"),
    part(simm(4, 0), "redearth-simm4.0", 0x301e_56f2, b"4847d971bff70a2aeed4599e1201c7ec9677da60"),
    part(simm(4, 1), "redearth-simm4.1", 0x2048_e103, b"b21f95b05cd99749bd3f25cc71b2671c2026847b"),
    part(simm(4, 2), "redearth-simm4.2", 0xc943_3455, b"63a269d76bac332c2e991d0f6a20c35e0e88680a"),
    part(simm(4, 3), "redearth-simm4.3", 0xc021_71a8, b"2e9228729b27a6113d9f2e42af310a834979f714"),
    part(simm(4, 4), "redearth-simm4.4", 0x2ddb_f276, b"b232baaa8edc8db18f8a3bdcc2d38fe984a94a34"),
    part(simm(4, 5), "redearth-simm4.5", 0xfea8_20a6, b"55ee8ef95751f5a509fb126513e1b2a70a3414e5"),
    part(simm(4, 6), "redearth-simm4.6", 0xc752_8df1, b"aa312f80c2d7759d18d1aa8d416cf932b2850824"),
    part(simm(4, 7), "redearth-simm4.7", 0x2449_cf3b, b"c60d8042136d74e547f668ad787cae529c42eed9"),
    part(simm(5, 0), "redearth-simm5.0", 0x4244_51b9, b"250fb92254c9e7ff5bc8dbeea5872f8a771dc9bd"),
    part(simm(5, 1), "redearth-simm5.1", 0x9b8c_b56b, b"2ff1081dc99bb7c2f1e036f4c112137c96b83d23"),
];

/// Program, graphics and sound of 970204.
pub const NEW_GENERATION_970204: [RomEntry; 22] = [
    part(simm(1, 0), "sfiii-simm1.0", 0xcfc9_e45a, b"5d9061f76680642e730373e3ac29b24926dc5c0c"),
    part(simm(1, 1), "sfiii-simm1.1", 0x5792_0546, b"c8452e7e101b8888fb806d1c9874c6be49fc7dbd"),
    part(simm(1, 2), "sfiii-simm1.2", 0x0d8f_2680, b"ade7b28acd11023696c4b20136f3d2f34da6b1be"),
    part(simm(1, 3), "sfiii-simm1.3", 0xea4c_a054, b"f91c55c4e4fc428ce15d27be38aeed3a483d028c"),
    part(simm(3, 0), "sfiii-simm3.0", 0x080b_3bd3, b"f51bc5de95ab22b87ba09ea721285b308afd0bda"),
    part(simm(3, 1), "sfiii-simm3.1", 0x5c35_6f2f, b"e969ce388f6e565d9612e65b0895560c7bb472e6"),
    part(simm(3, 2), "sfiii-simm3.2", 0xf9c9_7a45, b"58a9691696c3f26a1150a451567c501f55cf1874"),
    part(simm(3, 3), "sfiii-simm3.3", 0x09de_3ead, b"2f41d84a96cb5e0d169200a4e9358ad5f407a2b7"),
    part(simm(3, 4), "sfiii-simm3.4", 0x7dd7_e1f3, b"bcf1023287457d97f09d9f6e9c93fdf24cc24a07"),
    part(simm(3, 5), "sfiii-simm3.5", 0x47a0_3a3a, b"2509e5737059251888e4e1efbcdfac86a89ff1a1"),
    part(simm(3, 6), "sfiii-simm3.6", 0xe9eb_7a26, b"b8547edb7085e9149aa59d5226ad2d1976cab2bd"),
    part(simm(3, 7), "sfiii-simm3.7", 0x7f44_395c, b"f4d2e283cb3a4aad4eae4e13963a74e20be7c181"),
    part(simm(4, 0), "sfiii-simm4.0", 0x9ac0_80fc, b"2e5024b35b147513ee42eda8748df9d669410377"),
    part(simm(4, 1), "sfiii-simm4.1", 0x6e2c_4c94, b"5a185cb76b5999bd826bc9b5ea584a5c3498f69d"),
    part(simm(4, 2), "sfiii-simm4.2", 0x8afc_22d4, b"04a419a3092c98fc4a7693e6acf30ae5a849e5c1"),
    part(simm(4, 3), "sfiii-simm4.3", 0x9f38_73b8, b"33499d6f02bc84c80acb56be078aaed7f8d1300d"),
    part(simm(4, 4), "sfiii-simm4.4", 0x166b_3c97, b"40e6e9d43cbbd8496b430931b8ab7db01dc1c6d5"),
    part(simm(4, 5), "sfiii-simm4.5", 0xe5ea_2547, b"a823c689098f37a3054d728bddb0033a4b8396f1"),
    part(simm(4, 6), "sfiii-simm4.6", 0xe85b_9fdd, b"264cb10fe9b3ede384c7db42bfc58ed5c21ea8f8"),
    part(simm(4, 7), "sfiii-simm4.7", 0x362c_01b7, b"9c404312a6aabe8e91e68dde193e3972bc1636cd"),
    part(simm(5, 0), "sfiii-simm5.0", 0x9bc1_08b2, b"894dadab7957044bf877029c7f8e556d5d6e85d3"),
    part(simm(5, 1), "sfiii-simm5.1", 0xc6f1_c066, b"00de492dd1ef7aef05027a8c501c296b6602e917"),
];

/// Program, graphics and sound of 970930.
pub const SECOND_IMPACT_970930: [RomEntry; 32] = [
    part(simm(1, 0), "sfiii2-simm1.0", 0x2d66_6f0b, b"68de034b3a3aeaf4b26122a84ad48b0b763e4122"),
    part(simm(1, 1), "sfiii2-simm1.1", 0x2a3a_8ef6, b"31fb58fd1360ed8c951e2c4ac898a5a7104528d6"),
    part(simm(1, 2), "sfiii2-simm1.2", 0x161d_2206, b"58999f876e64c1a088e8765962a9cd504f22a706"),
    part(simm(1, 3), "sfiii2-simm1.3", 0x87de_d8a3, b"4ccef64f80d2ee63940b0958b500364ee515db51"),
    part(simm(2, 0), "sfiii2-simm2.0", 0x94a4_ce0f, b"2c8e26a66d1dcd17c22c70baa2a3ff5a54511514"),
    part(simm(2, 1), "sfiii2-simm2.1", 0x6758_5033, b"24df9968a54c330fbe95f8e4dfe6e7dfd144ed0c"),
    part(simm(2, 2), "sfiii2-simm2.2", 0xfabf_fcd5, b"9399f64c42f63a64e44a21a2690e44779943a2b2"),
    part(simm(2, 3), "sfiii2-simm2.3", 0x623c_09ca, b"dc9618a08bb7f44e569ac17605d268511155a14e"),
    part(simm(3, 0), "sfiii2-simm3.0", 0xdab2_d766, b"d265cc8b1b497eb4bedd63b3f1de60eb1c1db0df"),
    part(simm(3, 1), "sfiii2-simm3.1", 0x1f2a_a34b, b"38b224d34c4550f1f33c2c368e2a252d0d176cc0"),
    part(simm(3, 2), "sfiii2-simm3.2", 0x6f1a_04eb, b"980ca929114075d1920e2da44f9a22087cc92e55"),
    part(simm(3, 3), "sfiii2-simm3.3", 0xe05e_f205, b"e604e3832549740f953581fc91e850beda6a73c8"),
    part(simm(3, 4), "sfiii2-simm3.4", 0xaffb_074f, b"0e76973807039bc66fd0f3233401cea8d2c45f84"),
    part(simm(3, 5), "sfiii2-simm3.5", 0x6962_872e, b"f16b2d0792697345145d0e9d950e912a2ffabe0d"),
    part(simm(3, 6), "sfiii2-simm3.6", 0x6eed_87de, b"5d5067ad36234c5efd57a2baebeffa2f44f2caec"),
    part(simm(3, 7), "sfiii2-simm3.7", 0xe18f_479e, b"cd4c1812ab422336bfa414e0b2098b472d2f9251"),
    part(simm(4, 0), "sfiii2-simm4.0", 0x764c_2503, b"cad3f20ade2e1d3ac52f8c318443da20062ae943"),
    part(simm(4, 1), "sfiii2-simm4.1", 0x3e16_af6e, b"afde2ed4bf3a3e95035fc02c572c5b83178a9467"),
    part(simm(4, 2), "sfiii2-simm4.2", 0x2157_05e6, b"42d3849f8a9242a89ba465dbc205f310186c67cd"),
    part(simm(4, 3), "sfiii2-simm4.3", 0xe30c_bd9c, b"c205101ada86154921e09fed4f6908d15ec60761"),
    part(simm(4, 4), "sfiii2-simm4.4", 0x4185_ded9, b"24bf9b5f25d7753f1feb09b82611f7482f30d304"),
    part(simm(4, 5), "sfiii2-simm4.5", 0x4e8d_b013, b"6816df2b6c60005fb375530ea93bb30a960c9b01"),
    part(simm(4, 6), "sfiii2-simm4.6", 0x08df_48ce, b"e8a3b68ebeab193539446c3f6e0a19b37f1f3495"),
    part(simm(4, 7), "sfiii2-simm4.7", 0xbb8f_80a5, b"35d9e86637d54405c97fdb7da9c42cc53907cae3"),
    part(simm(5, 0), "sfiii2-simm5.0", 0xebdc_4787, b"f86e8ebf4b2214be166dbe4ea921058a552364ea"),
    part(simm(5, 1), "sfiii2-simm5.1", 0x6b7c_550e, b"77cdabccf3ecebf142ac86dffe6e24052941e3a1"),
    part(simm(5, 2), "sfiii2-simm5.2", 0x56ff_8c50, b"16f7602a4549a5b724e3fcdb75b0f3c397077b81"),
    part(simm(5, 3), "sfiii2-simm5.3", 0x3f2a_c3e9, b"a7b631f18ce572a42f46314f37a01d9840abc765"),
    part(simm(5, 4), "sfiii2-simm5.4", 0x48cd_a50e, b"35e9f27fb8b69e3b3a313ea33dc53b1102e5f66e"),
    part(simm(5, 5), "sfiii2-simm5.5", 0x520c_0af6, b"7bed1b6707974eafbfb62ccb84a51df8a100e070"),
    part(simm(5, 6), "sfiii2-simm5.6", 0x2edc_5986, b"761ab2c67d0d873ffd74158eb77f7722c076f3e3"),
    part(simm(5, 7), "sfiii2-simm5.7", 0x93ff_a199, b"33ec2379f30c6fdf47ba72c1d0cad8bdd02f17df"),
];

/// Program of 990128.
pub const VENTURE_990128: [RomEntry; 8] = [
    part(simm(1, 0), "jojo-simm1.0", 0x9516_948b, b"4d7e6c1eb7d1bebff2a5069bcd186070a9105474"),
    part(simm(1, 1), "jojo-simm1.1", 0xa847_848d, b"4df70309395f1d2a2e8f85bc34e17453d4a76f81"),
    part(simm(1, 2), "jojo-simm1.2", 0x853e_8846, b"d120b7e2de9502e3261e8dd101f97589b2ed1c38"),
    part(simm(1, 3), "jojo-simm1.3", 0xc04f_e00e, b"d09409b77460d19b56aaaf4a64356f3d37a1ee41"),
    part(simm(2, 0), "jojo-simm2.0", 0xe1a4_b3c8, b"5dc298431644e1ca470aaab752a7d74f2f9dc7a1"),
    part(simm(2, 1), "jojo-simm2.1", 0x189c_ef95, b"ebe42a019358461557f69fb17d65d84d0f733415"),
    part(simm(2, 2), "jojo-simm2.2", 0x47db_5ec6, b"e80271e4013e4391c2cc4229ff1fbd4a2b7c6f04"),
    part(simm(2, 3), "jojo-simm2.3", 0xe3d3_a155, b"75e9b5da93dd8894cf70fa4dac56f3958be4c766"),
];

/// Program of 990108.
pub const VENTURE_990108: [RomEntry; 8] = [
    part(simm(1, 0), "jojo-simm1.0", 0xcfbc_38d6, b"c33e3a51fe8ab54e0912a1d6e662fe1ade73cee7"),
    part(simm(1, 1), "jojo-simm1.1", 0x4257_8d94, b"fa46f92ac1a6716430adec9ab27214a11fa61749"),
    part(simm(1, 2), "jojo-simm1.2", 0x1b40_c566, b"9833799e9b4fecf7f9ce14bca64936646b3fdbde"),
    part(simm(1, 3), "jojo-simm1.3", 0xbba7_09b4, b"0dd71e575f2193505f2ab960568ac1eccf40d53f"),
    part(simm(2, 0), "jojo-simm2.0", 0x417e_5dc1, b"54ee9596c1c51811f3bdef7dbe77b44b34f230ca"),
    part(simm(2, 1), "jojo-simm2.1", 0xd3b3_267d, b"eb2cff347880f1489fb5b1b8bd16df8f50c7f494"),
    part(simm(2, 2), "jojo-simm2.2", 0xc66d_96b1, b"909d5aac165748b549b6056a6091c41df012f5df"),
    part(simm(2, 3), "jojo-simm2.3", 0xaa34_cc85, b"7677cc6fa913755fc699691b350698bbe8904118"),
];

/// Program of 981202.
pub const VENTURE_981202: [RomEntry; 8] = [
    part(simm(1, 0), "jojo-simm1.0", 0xe06b_a886, b"4defd5e8e1e6d0c439fed8a6454e89a59e24ea4c"),
    part(simm(1, 1), "jojo-simm1.1", 0x6dd1_77c8, b"c39db980f6fcca9c221e9be6f777eaf38f1b136b"),
    part(simm(1, 2), "jojo-simm1.2", 0xd35a_15e0, b"576b92a94505764a10b9bcf82c02335e7ef62014"),
    part(simm(1, 3), "jojo-simm1.3", 0x66d8_65ac, b"5248c3f124af62b4a672d954ef15f86629feeacb"),
    part(simm(2, 0), "jojo-simm2.0", 0x417e_5dc1, b"54ee9596c1c51811f3bdef7dbe77b44b34f230ca"),
    part(simm(2, 1), "jojo-simm2.1", 0xc891_c887, b"42e84f774ee655e9a39b016a3cfe94262ed2e9f1"),
    part(simm(2, 2), "jojo-simm2.2", 0x1e10_1f30, b"56518c1646bb9452334856bb8bcc58892f9f93b9"),
    part(simm(2, 3), "jojo-simm2.3", 0x1fd1_d3e4, b"bed2b77d58f1fdf7ba5ca7126d3db1dd0f8c80b4"),
];

/// Graphics and sound of the three revisions.
pub const VENTURE_DATA: [RomEntry; 18] = [
    part(simm(3, 0), "jojo-simm3.0", 0xde7f_c9c1, b"662b85a990b04c855773506c936317e62fab4a05"),
    part(simm(3, 1), "jojo-simm3.1", 0x43d0_53d3, b"54ff0e9c164e0d1649522c330ccc7e5d79e0bc85"),
    part(simm(3, 2), "jojo-simm3.2", 0x2ffd_7fa5, b"9018c8e2b286a333ba606208e90caa764951ea3f"),
    part(simm(3, 3), "jojo-simm3.3", 0x4da4_985b, b"2552b1730a21ce17d58b69a79ad212a6a5829439"),
    part(simm(3, 4), "jojo-simm3.4", 0xfde9_8d72, b"654563e12d033e8656dc74a268a08b15b171470d"),
    part(simm(3, 5), "jojo-simm3.5", 0xedb2_a266, b"19ebada8422c7f4bf70d0c9ad42b84268967b316"),
    part(simm(3, 6), "jojo-simm3.6", 0xbe7c_f319, b"7893f5907992e6b903b2683980bba6d3d003bb06"),
    part(simm(3, 7), "jojo-simm3.7", 0x56fe_1a9f, b"01741fe1256f4e682f687e94040f4e8bbb8bedb2"),
    part(simm(4, 0), "jojo-simm4.0", 0xc4e7_bf68, b"a4d1ddea58a3d42db82a63a5e974cbf38d9b792a"),
    part(simm(4, 1), "jojo-simm4.1", 0xb62b_2719, b"cb577b89e9e14fda67715716fefd47a782d518ab"),
    part(simm(4, 2), "jojo-simm4.2", 0x18d1_5809, b"2b406cd1aaa4799a436213dcaa65473eacb4c6d7"),
    part(simm(4, 3), "jojo-simm4.3", 0x9af0_ad79, b"075ee048e17b50188876f25d7a6571d6ace84d7d"),
    part(simm(4, 4), "jojo-simm4.4", 0x4124_c1f0, b"e4946a8029adc5d0bacead8d766521b4ccd1722b"),
    part(simm(4, 5), "jojo-simm4.5", 0x5e00_1fd1, b"6457a39f336381b46e587aa2f5f719810ee5bcf9"),
    part(simm(4, 6), "jojo-simm4.6", 0x9aff_a23b, b"e3d77e777c47277d841a9dadc1dd6e3157706a2e"),
    part(simm(4, 7), "jojo-simm4.7", 0x2511_572a, b"725adcf71bcee5c8bb839d2d1c5e3456b8c6886b"),
    part(simm(5, 0), "jojo-simm5.0", 0x7976_15fc, b"29874be9f1da5515c90f5d601aa5924c263f8feb"),
    part(simm(5, 1), "jojo-simm5.1", 0x734f_d162, b"16cdfac74d18a6c2216afb1ce6afbd7f15297c32"),
];

/// First program SIMM of 990608.
pub const THIRD_STRIKE_990608: [RomEntry; 4] = [
    part(simm(1, 0), "sfiii3-simm1.0", 0x11df_d3cd, b"dba1f77c46e80317e3279298411154dfb6db2309"),
    part(simm(1, 1), "sfiii3-simm1.1", 0xc505_85e6, b"a289237957ea1c7f58b1c65e24c54ceb34cb1712"),
    part(simm(1, 2), "sfiii3-simm1.2", 0x8e01_1d9b, b"e0861bcd3c4f865474d7ce47aa9eeec7b3d28da6"),
    part(simm(1, 3), "sfiii3-simm1.3", 0xdca8_d92f, b"7cd241641c943df446e2c75b88b5cf2d2ebf7b2e"),
];

/// First program SIMM of 990512.
pub const THIRD_STRIKE_990512: [RomEntry; 4] = [
    part(simm(1, 0), "sfiii3-simm1.0", 0x66e6_6235, b"0a98038721d176458d4f85dbd76c5edb93a65322"),
    part(simm(1, 1), "sfiii3-simm1.1", 0x186e_8c5f, b"a63040201a660b56217a8cbab32f5c2c466ee5dd"),
    part(simm(1, 2), "sfiii3-simm1.2", 0xbce1_8cab, b"a5c28063d98c22403756fc926a20631456fb7dcc"),
    part(simm(1, 3), "sfiii3-simm1.3", 0x129d_c2c9, b"c1e634d94b1c8f7f02a47703622de5cab3d0da3f"),
];

/// The other SIMMs of both revisions.
pub const THIRD_STRIKE_DATA: [RomEntry; 36] = [
    part(simm(2, 0), "sfiii3-simm2.0", 0x06eb_969e, b"d89f6a6585b76692d57d337f0f8186398fb056da"),
    part(simm(2, 1), "sfiii3-simm2.1", 0xe703_9f82, b"8e81e66b5a4f45ae14b070a491bde47a6a74499f"),
    part(simm(2, 2), "sfiii3-simm2.2", 0x645c_96f7, b"06d5a54874d4bf100b776131ec9060da209ad037"),
    part(simm(2, 3), "sfiii3-simm2.3", 0x610e_fab1, b"bbc21ed6ff6220ff6017a3f02ebd9a341fbc9040"),
    part(simm(3, 0), "sfiii3-simm3.0", 0x7baa_1f79, b"3f409df28c24dd7221966b5340d59898ea756b6f"),
    part(simm(3, 1), "sfiii3-simm3.1", 0x234b_f8fe, b"2191781ae4d726cab28de97f27efa4a13f3bdd69"),
    part(simm(3, 2), "sfiii3-simm3.2", 0xd9eb_c308, b"af6a0dca77e5181c9f20533a06760a782c5fd51d"),
    part(simm(3, 3), "sfiii3-simm3.3", 0x293c_ba77, b"294604cacdc24261aec4d39e489de91c41fa1758"),
    part(simm(3, 4), "sfiii3-simm3.4", 0x6055_e747, b"3813852c5a4a5355ef739ca8f0913bbd390b984b"),
    part(simm(3, 5), "sfiii3-simm3.5", 0x499a_a6fc, b"5b9b6eab3e99ff3e1d7c1f50b9d8bc6a81f3f8a9"),
    part(simm(3, 6), "sfiii3-simm3.6", 0x6c13_879e, b"de189b0b8f42bc7dd89983e62bc2ecb4237b3277"),
    part(simm(3, 7), "sfiii3-simm3.7", 0xcf4f_8ede, b"e0fb68fcb0e445f824c62fa828d6e1dcd7e3683a"),
    part(simm(4, 0), "sfiii3-simm4.0", 0x091f_d5ba, b"3327ad7c2623c119bf728af717ea2ce3b74673a9"),
    part(simm(4, 1), "sfiii3-simm4.1", 0x0bca_8917, b"b7b284e2f16f46d46bcfaae779b232c5b980924f"),
    part(simm(4, 2), "sfiii3-simm4.2", 0xa0fd_578b, b"100c9db9f00ecd88d518076f5a0822e6ac3695b3"),
    part(simm(4, 3), "sfiii3-simm4.3", 0x4bf8_c699, b"2c0b4288b5ebc5e54d9e782dfc39eb8c78fd4c21"),
    part(simm(4, 4), "sfiii3-simm4.4", 0x137b_8785, b"56a579520a8ce2abbf36be57777f024e80474eee"),
    part(simm(4, 5), "sfiii3-simm4.5", 0x4fb7_0671, b"9aba83c18cfc099a5ce18793119bff0c2b9c777f"),
    part(simm(4, 6), "sfiii3-simm4.6", 0x8323_74a4, b"c84629e32fbf47cb7b5b4ee7555bfc2ac9b3857f"),
    part(simm(4, 7), "sfiii3-simm4.7", 0x1c88_576d, b"0f039944d0c2305999ed5dbd351c3eb87812dc3b"),
    part(simm(5, 0), "sfiii3-simm5.0", 0xc67d_9190, b"d265475244099d0ec153059986f3445c7bd910a3"),
    part(simm(5, 1), "sfiii3-simm5.1", 0x6cb7_9868, b"c94237f30e05bfcb2e23945530c812d9e4c73416"),
    part(simm(5, 2), "sfiii3-simm5.2", 0xdf69_930e, b"c76b7c559a1d5558138afbc796249efa2f49f6a8"),
    part(simm(5, 3), "sfiii3-simm5.3", 0x3337_54e0, b"4c18a569c26524a492ecd6f4c8b3c8e803a077d3"),
    part(simm(5, 4), "sfiii3-simm5.4", 0x78f6_d417, b"a69577cc5399fcf0a24548661168f27f3e7e8e40"),
    part(simm(5, 5), "sfiii3-simm5.5", 0x8cca_d9b1, b"f8bda399f87be2497b7ac39e9661f9863bf4f873"),
    part(simm(5, 6), "sfiii3-simm5.6", 0x85de_59e5, b"748b5c91f15777b85d8c1d35b685cd90d3185ec6"),
    part(simm(5, 7), "sfiii3-simm5.7", 0xee7e_29b3, b"63dc30c6904ca2f58d229249bee5eef51fafa158"),
    part(simm(6, 0), "sfiii3-simm6.0", 0x8da6_9042, b"fd3d08295342635b2136e48d543c9350d287bb22"),
    part(simm(6, 1), "sfiii3-simm6.1", 0x1c8c_7ac4, b"ac9f8353a4c356ef98aa7c226baba00b01f5a80f"),
    part(simm(6, 2), "sfiii3-simm6.2", 0xa671_341d, b"636f4c04962bc1e1ddb29d2e01244b00389b234f"),
    part(simm(6, 3), "sfiii3-simm6.3", 0x1a99_0249, b"2acc639e2c0c53bf24096b8620eab090bc25d03b"),
    part(simm(6, 4), "sfiii3-simm6.4", 0x20cb_39ac, b"7d13a0fea1ef719dd2ff77dfb547d53c6023cc9e"),
    part(simm(6, 5), "sfiii3-simm6.5", 0x5f84_4b2f, b"564e4934f89ed3b92a4c4874519f8f00f3b48696"),
    part(simm(6, 6), "sfiii3-simm6.6", 0x450e_8d28, b"885db658132aa27926df617ec2d2a1f38abdbb60"),
    part(simm(6, 7), "sfiii3-simm6.7", 0xcc5f_4187, b"248ddace21ed4736a56e92f77cc6ad219d7fef0b"),
];

/// First program SIMM of 991015.
pub const BIZARRE_ADVENTURE_991015: [RomEntry; 4] = [
    part(simm(1, 0), "jojoba-simm1.0", 0xb3cc_516d, b"cac67a5bf9d01af226be377e2b1b8ed4ea7fd164"),
    part(simm(1, 1), "jojoba-simm1.1", 0xdab4_bdc7, b"47283071de152a0b2b96d3f3fc22537677c35d3f"),
    part(simm(1, 2), "jojoba-simm1.2", 0xa6a4_bf48, b"1684663252894538de4855eee336ffc031142ba9"),
    part(simm(1, 3), "jojoba-simm1.3", 0x7312_29ee, b"2171ffa115752b0dcc1695f4a5d0557237a73db8"),
];

/// First program SIMM of 990927.
pub const BIZARRE_ADVENTURE_990927: [RomEntry; 4] = [
    part(simm(1, 0), "jojoba-simm1.0", 0xadcd_8377, b"f1aacbe061e3bcade5cca34435c3f86aec5f1499"),
    part(simm(1, 1), "jojoba-simm1.1", 0xd759_0b59, b"bfee627ebb7cb7b28216527b17e1b06a4e6f19f4"),
    part(simm(1, 2), "jojoba-simm1.2", 0xe62e_240b, b"70468cae67c009a80b45954c2a30794577343c77"),
    part(simm(1, 3), "jojoba-simm1.3", 0xc954_50c3, b"55616e009b007180d1ac6290c8da44b0d864a494"),
];

/// Second program SIMM of 991015 and 990927.
pub const BIZARRE_ADVENTURE_SIMM2: [RomEntry; 4] = [
    part(simm(2, 0), "jojoba-simm2.0", 0x535f_2eba, b"167bec0dccfc2f91cb10cb1e2631ee619b3eb9fe"),
    part(simm(2, 1), "jojoba-simm2.1", 0x01dd_3a01, b"08c462219796baa3ec28d78d038a18187cd838bb"),
    part(simm(2, 2), "jojoba-simm2.2", 0x6143_2672, b"d0416a75d395926041f90a3d34edb96a080acfd6"),
    part(simm(2, 3), "jojoba-simm2.3", 0xacdc_9aca, b"89f77ddd6286709182a676fd9bd6c333a3b16271"),
];

/// Both program SIMMs of 990913.
pub const BIZARRE_ADVENTURE_990913: [RomEntry; 8] = [
    part(simm(1, 0), "jojoba-simm1.0", 0x7697_6231, b"90adde7e5983ec6a4e02789d5cefe9e85c9c52d5"),
    part(simm(1, 1), "jojoba-simm1.1", 0xcedd_78e7, b"964988b90a2f14c1da2cfc48d943e16e54da3fd3"),
    part(simm(1, 2), "jojoba-simm1.2", 0x2955_b77f, b"2a907a5cd91448bfc420c318584e5ef4bbe55a91"),
    part(simm(1, 3), "jojoba-simm1.3", 0x2801_39d7, b"b7c28f6f0218688fb873a3106d2f95ea2e1e927c"),
    part(simm(2, 0), "jojoba-simm2.0", 0x305c_4914, b"c3a73ffe58f61ab8f1cd9e3f0891037638dc5a9b"),
    part(simm(2, 1), "jojoba-simm2.1", 0x18af_4f3b, b"04b8fdf23a782b10c203b111cc634a6d3474044a"),
    part(simm(2, 2), "jojoba-simm2.2", 0x397e_5c9e, b"021d86ee66bf951fb6a1dd90fb7007c6865cbb8b"),
    part(simm(2, 3), "jojoba-simm2.3", 0xa9d0_a7d7, b"b2cfc0661f8903ddbeea8a604ee8b42097e10ab8"),
];

/// Graphics and sound of the three revisions.
pub const BIZARRE_ADVENTURE_DATA: [RomEntry; 24] = [
    part(simm(3, 0), "jojoba-simm3.0", 0x4d16_e111, b"f198007375be65e89856d64ee2b3857a18b4eab8"),
    part(simm(3, 1), "jojoba-simm3.1", 0x9b34_06d3, b"54e90cd334d13e2c74305c6b87ebce1365ef3d59"),
    part(simm(3, 2), "jojoba-simm3.2", 0xf241_4997, b"fb89d5784250538ad17fd527267b513afb6eca20"),
    part(simm(3, 3), "jojoba-simm3.3", 0x954b_9c7d, b"0d64d97167d4e669d7e4f3a388f9d5ec1e18ed42"),
    part(simm(3, 4), "jojoba-simm3.4", 0x625a_dc1d, b"533d62759ecece10c711d99bfca403e5cba279b5"),
    part(simm(3, 5), "jojoba-simm3.5", 0x20a7_0bb4, b"3bd8376304ffc974fb8031eac8bebff27969538c"),
    part(simm(3, 6), "jojoba-simm3.6", 0xa10e_c5af, b"9b403260e8fbdacaa5369ab79fc05855cc6a6bdb"),
    part(simm(3, 7), "jojoba-simm3.7", 0x0bd0_de7a, b"1debecda5f282f2a1dd17e887e522a4d00c5dc9d"),
    part(simm(4, 0), "jojoba-simm4.0", 0x6ea1_4adc, b"696b2ec66f3c197817a60f507a1b4c78db37f488"),
    part(simm(4, 1), "jojoba-simm4.1", 0x8f4c_42fb, b"363d769b0b066ce139125426d2da6dfa15d1eb28"),
    part(simm(4, 2), "jojoba-simm4.2", 0xef05_86d1, b"8fcc350da20e3e59fa76fa14e10f2c47233ba9dc"),
    part(simm(4, 3), "jojoba-simm4.3", 0x93cc_c470, b"5d267679e61c0fb592ad5f696d3c06ec1746d0b3"),
    part(simm(4, 4), "jojoba-simm4.4", 0x3d9e_c7d2, b"665b867bab928be183c2006527e55f9b8ec4a271"),
    part(simm(4, 5), "jojoba-simm4.5", 0x03e6_6850, b"8478662dc9db20d9a186d315a883bd1cbb5e5000"),
    part(simm(4, 6), "jojoba-simm4.6", 0x0160_6ac3, b"ccc74edeca6abdd86fc1cf42ececa1ea393b3261"),
    part(simm(4, 7), "jojoba-simm4.7", 0x3639_2b87, b"e62080c8461775c1e180400dfb44414679fd0fc1"),
    part(simm(5, 0), "jojoba-simm5.0", 0x2ef8_c60c, b"dea87a73a11b8edd27c3c9c5ab2af295cb5508f9"),
    part(simm(5, 1), "jojoba-simm5.1", 0xcf7d_7ca6, b"b347707b1e5bc71d28b282273f893592e5f9e333"),
    part(simm(5, 2), "jojoba-simm5.2", 0xb781_5bfa, b"0b5a3a2ffe1b3c0ca765dcedc297e78e5928302b"),
    part(simm(5, 3), "jojoba-simm5.3", 0x9bfe_c049, b"62cc9a1920047863205544b77344ee18f310f084"),
    part(simm(5, 4), "jojoba-simm5.4", 0xd167_536b, b"e2637d3486f168ce44e0a00413d38960cb86db4c"),
    part(simm(5, 5), "jojoba-simm5.5", 0x55e7_a042, b"c18bda61fa005d9174a27b7b7d324004262a4525"),
    part(simm(5, 6), "jojoba-simm5.6", 0x4fb3_2906, b"3a5965b3197517932c8aa4c07a6ea6a190a338d7"),
    part(simm(5, 7), "jojoba-simm5.7", 0x8c8b_e520, b"c461f3f76a83592b36b29afb316679a7c8972404"),
];

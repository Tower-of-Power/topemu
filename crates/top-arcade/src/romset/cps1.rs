// SPDX-License-Identifier: MPL-2.0
//! Standard CP System socket inventories and load recipes. Family ownership
//! and the PAL revision belong to the two machines. Single-source inventory
//! facts below cite MAME src/mame/capcom/cps1.cpp by revision and line.
//! Layout evidence: docs/research/cps1/plan.md:82-118 and README.md §7.
//! The audio socket stays contiguous: the board maps the upper half itself.

mod conversions;
pub use conversions::*;

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef};
use RegionId::{AudioCpu, Graphics, MainCpu, Samples};

const fn regions(program: usize, graphics: usize) -> [RomRegion; 4] {
    [
        RomRegion {
            id: MainCpu,
            length: program,
            erased: 0xff,
        },
        RomRegion {
            id: Graphics,
            length: graphics,
            erased: 0xff,
        },
        RomRegion {
            id: AudioCpu,
            length: 0x1_0000,
            erased: 0xff,
        },
        RomRegion {
            id: Samples,
            length: 0x4_0000,
            erased: 0xff,
        },
    ]
}

const fn hex(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => panic!("invalid digest"),
    }
}

// Two byte sockets per 256 KiB pair or one swapped 512 KiB socket.
// Each 2 MiB graphics bank uses four parallel 16-bit lanes.
const fn socket(
    region: RegionId,
    address: usize,
    length: usize,
    name: &'static str,
    crc32: u32,
    digest: &[u8; 40],
) -> RomEntry {
    let (offset, op) = match region {
        MainCpu if length == 0x2_0000 => (
            address & !1,
            if address & 1 == 0 {
                LoadOp::Byte16Low
            } else {
                LoadOp::Byte16High
            },
        ),
        MainCpu => (address, LoadOp::Word16Swap),
        Graphics => (address, LoadOp::Group { width: 2, skip: 6 }),
        _ => (address, LoadOp::Raw),
    };
    let mut sha1 = [0; 20];
    let mut i = 0;
    while i < 20 {
        sha1[i] = hex(digest[2 * i]) << 4 | hex(digest[2 * i + 1]);
        i += 1;
    }
    RomEntry {
        name,
        region,
        offset,
        length,
        sha1,
        crc32,
        op,
        flags: RomFlags::NONE,
    }
}

#[rustfmt::skip]
pub const FFIGHT: RomSetDef = RomSetDef {
    regions: &regions(0x10_0000, 0x20_0000),
    entries: &[
        socket(MainCpu, 0x0_0000, 0x2_0000, "ff_36.11f", 0xf9a5_ce83, b"0756ae576a1f6d5b8b22f8630dca40ef38567ea6"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5558
        socket(MainCpu, 0x0_0001, 0x2_0000, "ff_42.11h", 0x65f1_1215, b"5045a467f3e228c02b4a355b52f58263ffa90113"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5559
        socket(MainCpu, 0x4_0000, 0x2_0000, "ff_37.12f", 0xe103_3784, b"38f44434c8befd623953ae23d6e5ff4e201d6627"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5560
        socket(MainCpu, 0x4_0001, 0x2_0000, "ffe_43.12h", 0x995e_968a, b"de16873d1639ac1738be0937270b108a9914f263"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5561
        socket(MainCpu, 0x8_0000, 0x8_0000, "ff-32m.8h", 0xc747_696e, b"d3362dadded31ccb7eaf71ef282d698d18edd722"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5562
        socket(Graphics, 0x0_0000, 0x8_0000, "ff-5m.7a", 0x9c28_4108, b"7868f5801347340867720255f8380548ad1a65a7"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5565
        socket(Graphics, 0x0_0002, 0x8_0000, "ff-7m.9a", 0xa758_4dfb, b"f7b00a3ca8cb85264ab293089f9f540a8292b49c"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5566
        socket(Graphics, 0x0_0004, 0x8_0000, "ff-1m.3a", 0x0b60_5e44, b"5ce16af72858a57aefbf6efed820c2c51935882a"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5567
        socket(Graphics, 0x0_0006, 0x8_0000, "ff-3m.5a", 0x5229_1cd2, b"df5f3d3aa96a7a33ff22f2a31382942c4c4f1111"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5568
        socket(AudioCpu, 0x0_0000, 0x1_0000, "ff_09.12b", 0xb836_7eb5, b"ec3db29fdd6200e9a8f4f8073a7e34aef731354f"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5571
        socket(Samples, 0x0_0000, 0x2_0000, "ff_18.11c", 0x375c_66e7, b"36189e23209ce4ae5d9cbabd1574540d0591e7b3"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5575
        socket(Samples, 0x2_0000, 0x2_0000, "ff_19.12c", 0x1ef1_37f9, b"974b5e72aa28b87ebfa7438efbdfeda769dedf5e"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:5576
    ],
    ..RomSetDef::empty("ffight")
};

#[rustfmt::skip]
pub const SF2: RomSetDef = RomSetDef {
    regions: &regions(0x10_0000, 0x60_0000),
    entries: &[
        socket(MainCpu, 0x0_0000, 0x2_0000, "sf2e_30g.11e", 0xfe39_ee33, b"22558eb15e035b09b80935a32b8425d91cd79669"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7096
        socket(MainCpu, 0x0_0001, 0x2_0000, "sf2e_37g.11f", 0xfb92_cd74, b"bf1ccfe7cc1133f0f65556430311108722add1f2"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7097
        socket(MainCpu, 0x4_0000, 0x2_0000, "sf2e_31g.12e", 0x69a0_a301, b"86a3954335310865b14ce8b4e0e4499feb14fc12"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7098
        socket(MainCpu, 0x4_0001, 0x2_0000, "sf2e_38g.12f", 0x5e22_db70, b"6565946591a18eaf46f04c1aa449ee0ae9ac2901"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7099
        socket(MainCpu, 0x8_0000, 0x2_0000, "sf2e_28g.9e", 0x8bf9_f1e5, b"bbcef63f35e5bff3f373968ba1278dd6bd86b593"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7100
        socket(MainCpu, 0x8_0001, 0x2_0000, "sf2e_35g.9f", 0x626e_f934, b"507bda3e4519de237aca919cf72e543403ec9724"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7101
        socket(MainCpu, 0xc_0000, 0x2_0000, "sf2_29b.10e", 0xbb4a_f315, b"75f0827f4f7e9f292add46467f8d4fe19b2514c9"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7102
        socket(MainCpu, 0xc_0001, 0x2_0000, "sf2_36b.10f", 0xc02a_13eb, b"b807cc495bff3f95d03b061fc629c95f965cb6d8"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7103
        socket(Graphics, 0x0_0000, 0x8_0000, "sf2-5m.4a", 0x22c9_cc8e, b"b9194fb337b30502c1c9501cd6c64ae4035544d4"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7106
        socket(Graphics, 0x0_0002, 0x8_0000, "sf2-7m.6a", 0x5721_3be8, b"3759b851ac0904ec79cbb67a2264d384b6f2f9f9"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7107
        socket(Graphics, 0x0_0004, 0x8_0000, "sf2-1m.3a", 0xba52_9b4f, b"520840d727161cf09ca784919fa37bc9b54cc3ce"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7108
        socket(Graphics, 0x0_0006, 0x8_0000, "sf2-3m.5a", 0x4b1b_33a8, b"2360cff890551f76775739e2d6563858bff80e41"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7109
        socket(Graphics, 0x20_0000, 0x8_0000, "sf2-6m.4c", 0x2c7e_2229, b"357c2275af9133fd0bd6fbb1fa9ad5e0b490b3a2"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7110
        socket(Graphics, 0x20_0002, 0x8_0000, "sf2-8m.6c", 0xb554_8f17, b"baa92b91cf616bc9e2a8a66adc777ffbf962a51b"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7111
        socket(Graphics, 0x20_0004, 0x8_0000, "sf2-2m.3c", 0x14b8_4312, b"2eea16673e60ba7a10bd4d8f6c217bb2441a5b0e"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7112
        socket(Graphics, 0x20_0006, 0x8_0000, "sf2-4m.5c", 0x5e9c_d89a, b"f787aab98668d4c2c54fc4ba677c0cb808e4f31e"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7113
        socket(Graphics, 0x40_0000, 0x8_0000, "sf2-13m.4d", 0x994b_fa58, b"5669b845f624b10e7be56bfc89b76592258ce48b"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7114
        socket(Graphics, 0x40_0002, 0x8_0000, "sf2-15m.6d", 0x3e66_ad9d, b"9af9df0826988872662753e9717c48d46f2974b0"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7115
        socket(Graphics, 0x40_0004, 0x8_0000, "sf2-9m.3d", 0xc1be_faa8, b"a6a7f4725e52678cbd8d557285c01cdccb2c2602"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7116
        socket(Graphics, 0x40_0006, 0x8_0000, "sf2-11m.5d", 0x0627_c831, b"f9a92d614e8877d648449de2612fc8b43c85e4c2"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7117
        socket(AudioCpu, 0x0_0000, 0x1_0000, "sf2_9.12a", 0xa482_3a1b, b"7b6bf59dfd578bfbbdb64c27988796783442d659"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7120
        socket(Samples, 0x0_0000, 0x2_0000, "sf2_18.11c", 0x7f16_2009, b"346bf42992b4c36c593e21901e22c87ae4a7d86d"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7124
        socket(Samples, 0x2_0000, 0x2_0000, "sf2_19.12c", 0xbead_e53f, b"277c397dc12752719ec6b47d2224750bd1c07f79"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7125
    ],
    ..RomSetDef::empty("sf2")
};

#[rustfmt::skip]
pub const SF2EE: RomSetDef = RomSetDef {
    parent: Some("sf2"),
    entries: &[
        socket(MainCpu, 0x0_0000, 0x2_0000, "sf2e_30e.11e", 0xf37c_d088, b"48b71e44ce88d5f682ed679c737e7ec5262bb0df"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7294
        socket(MainCpu, 0x0_0001, 0x2_0000, "sf2e_37e.11f", 0xc394_68e6, b"0b1ce83dbc4dcf9b205c67fa6a4b074570baf59b"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7295
        socket(MainCpu, 0x4_0000, 0x2_0000, "sf2e_31e.12e", 0x7c47_71b4, b"6637b24194c86ec72a1775d4e976891243cd66fd"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7296
        socket(MainCpu, 0x4_0001, 0x2_0000, "sf2e_38e.12f", 0xa4bd_0cd9, b"32a2bc18d1f860668141e53cbca862ceec238c19"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7297
        socket(MainCpu, 0x8_0000, 0x2_0000, "sf2e_28e.9e", 0xe3b9_5625, b"f7277f9980040f96434d1bd162eaf9ba0dfbb005"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7298
        socket(MainCpu, 0x8_0001, 0x2_0000, "sf2e_35e.9f", 0x3648_769a, b"74e5934b0e3b4da35ff48086f41e7502b42731c6"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7299
    ],
    ..RomSetDef::empty("sf2ee")
};

#[rustfmt::skip]
pub const SF2UE: RomSetDef = RomSetDef {
    parent: Some("sf2"),
    entries: &[
        socket(MainCpu, 0x0_0000, 0x2_0000, "sf2u_30e.11e", 0xf37c_d088, b"48b71e44ce88d5f682ed679c737e7ec5262bb0df"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7700
        socket(MainCpu, 0x0_0001, 0x2_0000, "sf2u_37e.11f", 0x6c61_a513, b"6dc9ccd58fd5ef15ff9df20c865ff6c850f2b7dc"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7701
        socket(MainCpu, 0x4_0000, 0x2_0000, "sf2u_31e.12e", 0x7c47_71b4, b"6637b24194c86ec72a1775d4e976891243cd66fd"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7702
        socket(MainCpu, 0x4_0001, 0x2_0000, "sf2u_38e.12f", 0xa4bd_0cd9, b"32a2bc18d1f860668141e53cbca862ceec238c19"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7703
        socket(MainCpu, 0x8_0000, 0x2_0000, "sf2u_28e.9e", 0xe3b9_5625, b"f7277f9980040f96434d1bd162eaf9ba0dfbb005"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7704
        socket(MainCpu, 0x8_0001, 0x2_0000, "sf2u_35e.9f", 0x3648_769a, b"74e5934b0e3b4da35ff48086f41e7502b42731c6"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:7705
    ],
    ..RomSetDef::empty("sf2ue")
};

#[rustfmt::skip]
pub const SF2CE: RomSetDef = RomSetDef {
    regions: &regions(0x18_0000, 0x60_0000),
    entries: &[
        socket(MainCpu, 0x0_0000, 0x8_0000, "s92e_23b.8f", 0x0aaa_1a3a, b"774a2b52f7c1876c0e10d8d57a0850ad2d016cf6"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10018
        socket(MainCpu, 0x8_0000, 0x8_0000, "s92_22b.7f", 0x2bbe_15ed, b"a8e2edef62fa99c5ef701b28bfb6bc42f3af183d"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10019
        socket(MainCpu, 0x10_0000, 0x8_0000, "s92_21a.6f", 0x925a_7877, b"1960dca35f0ca6f2b399a9fccfbc0132ac6425d1"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10020
        socket(Graphics, 0x0_0000, 0x8_0000, "s92-1m.3a", 0x03b0_d852, b"f370f25c96ad2b94f8c53d6b7139100285a25bef"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10023
        socket(Graphics, 0x0_0002, 0x8_0000, "s92-3m.5a", 0x8402_89ec, b"2fb42a242f60ba7e74009b5a90eb26e035ba1e82"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10024
        socket(Graphics, 0x0_0004, 0x8_0000, "s92-2m.4a", 0xcdb5_f027, b"4c7d944fef200fdfcaf57758b901b5511188ed2e"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10025
        socket(Graphics, 0x0_0006, 0x8_0000, "s92-4m.6a", 0xe279_9472, b"27d3796429338d82a8de246a0ea06dd487a87768"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10026
        socket(Graphics, 0x20_0000, 0x8_0000, "s92-5m.7a", 0xba8a_2761, b"4b696d66c51611e43522bed752654314e76d33b6"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10027
        socket(Graphics, 0x20_0002, 0x8_0000, "s92-7m.9a", 0xe584_bfb5, b"ebdf1f5e2638eed3a65dda82b1ed9151a355f4c9"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10028
        socket(Graphics, 0x20_0004, 0x8_0000, "s92-6m.8a", 0x21e3_f87d, b"4a4961bb68c3a1ce15f9d393d9c03ecb2466cc29"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10029
        socket(Graphics, 0x20_0006, 0x8_0000, "s92-8m.10a", 0xbefc_47df, b"520390420da3a0271ba90b0a933e65143265e5cf"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10030
        socket(Graphics, 0x40_0000, 0x8_0000, "s92-10m.3c", 0x9606_87d5, b"2868c31121b1c7564e9767b9a19cdbf655c7ed1d"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10031
        socket(Graphics, 0x40_0002, 0x8_0000, "s92-12m.5c", 0x978e_cd18, b"648a59706b93c84b4206a968ecbdc3e834c476f6"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10032
        socket(Graphics, 0x40_0004, 0x8_0000, "s92-11m.4c", 0xd6ec_9a0a, b"ed6143f8737013b6ef1684e37c05e037e7a80dae"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10033
        socket(Graphics, 0x40_0006, 0x8_0000, "s92-13m.6c", 0xed2c_67f6, b"0083c0ffaf6fe7659ff0cf822be4346cd6e61329"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10034
        socket(AudioCpu, 0x0_0000, 0x1_0000, "s92_09.11a", 0x08f6_b60e, b"8258fcaca4ac419312531eec67079b97f471179c"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10037
        socket(Samples, 0x0_0000, 0x2_0000, "s92_18.11c", 0x7f16_2009, b"346bf42992b4c36c593e21901e22c87ae4a7d86d"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10041
        socket(Samples, 0x2_0000, 0x2_0000, "s92_19.12c", 0xbead_e53f, b"277c397dc12752719ec6b47d2224750bd1c07f79"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:10042
    ],
    ..RomSetDef::empty("sf2ce")
};

#[rustfmt::skip]
pub const SFZCH: RomSetDef = RomSetDef {
    regions: &regions(0x20_0000, 0x80_0000),
    entries: &[
        socket(MainCpu, 0x0_0000, 0x8_0000, "sfzch23", 0x1140_743f, b"10bcedb5cca266f2aa3ed99ede6f9a64fc877539"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14429
        socket(MainCpu, 0x8_0000, 0x8_0000, "sfza22", 0x8d9b_2480, b"405305c1572908d00eab735f28676fbbadb4fac6"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14430
        socket(MainCpu, 0x10_0000, 0x8_0000, "sfzch21", 0x5435_225d, b"6b1156fd82d0710e244ede39faaae0847c598376"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14431
        socket(MainCpu, 0x18_0000, 0x8_0000, "sfza20", 0x806e_8f38, b"b6d6912aa8f2f590335d7ff9a8214648e7131ebb"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14432
        socket(Graphics, 0x0_0000, 0x8_0000, "sfz_01.3a", 0x0dd5_3e62, b"5f3bcf5ca0fd564d115fe5075a4163d3ee3226df"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14435
        socket(Graphics, 0x0_0002, 0x8_0000, "sfz_02.4a", 0x94c3_1e3f, b"2187b3d4977514f2ae486eb33ed76c86121d5745"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14436
        socket(Graphics, 0x0_0004, 0x8_0000, "sfz_03.5a", 0x9584_ac85, b"bbd62d66b0f6909630e801ce5d6331d43f44d741"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14437
        socket(Graphics, 0x0_0006, 0x8_0000, "sfz_04.6a", 0xb983_624c, b"841106bb9453e3dfb7869c4b0e9149cc610d515a"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14438
        socket(Graphics, 0x20_0000, 0x8_0000, "sfz_05.7a", 0x2b47_b645, b"bc6426eff5df9417f32666586744626fa544f7b5"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14439
        socket(Graphics, 0x20_0002, 0x8_0000, "sfz_06.8a", 0x74fd_9fb1, b"7945472591f3c06970e96611a0363ed8f3d52c36"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14440
        socket(Graphics, 0x20_0004, 0x8_0000, "sfz_07.9a", 0xbb2c_734d, b"97a06935f86f31755d2ffdc5b56bef53944bdecd"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14441
        socket(Graphics, 0x20_0006, 0x8_0000, "sfz_08.10a", 0x454f_7868, b"eecccba7542d893bc41676246a20aa4914b79bbc"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14442
        socket(Graphics, 0x40_0000, 0x8_0000, "sfz_10.3c", 0x2a7d_675e, b"0144ba34a29fb08b41c780ce65bb06d25724e88f"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14443
        socket(Graphics, 0x40_0002, 0x8_0000, "sfz_11.4c", 0xe355_46c8, b"7b08aa3413494d12c5c550263a5f00b64b98e6ab"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14444
        socket(Graphics, 0x40_0004, 0x8_0000, "sfz_12.5c", 0xf122_693a, b"71ce901d8d30207e506b6a8d6a4e0fcf3a1b0eac"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14445
        socket(Graphics, 0x40_0006, 0x8_0000, "sfz_13.6c", 0x7cf9_42c8, b"a7109facb97a8a11ddf1b4e07de6ff3164d713a1"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14446
        socket(Graphics, 0x60_0000, 0x8_0000, "sfz_14.7c", 0x0903_8c81, b"3461d70902fbfb92ce40f804be6388276a01d153"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14447
        socket(Graphics, 0x60_0002, 0x8_0000, "sfz_15.8c", 0x1aa1_7391, b"b4d0f760a430b7fc4443b6c94da2659315c5b926"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14448
        socket(Graphics, 0x60_0004, 0x8_0000, "sfz_16.9c", 0x19a5_abd6, b"73ba1de15c883fdc69fd7dccdb58d00ca512d4ea"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14449
        socket(Graphics, 0x60_0006, 0x8_0000, "sfz_17.10c", 0x248b_3b73, b"95810a17b1caf6372b33ed3e4ee8a7e51482c70d"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14450
        socket(AudioCpu, 0x0_0000, 0x1_0000, "sfz_09.12a", 0xc772_628b, b"ebc5b7c173caf1e151f733f23c1b20abec24e16d"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14456
        socket(Samples, 0x0_0000, 0x2_0000, "sfz_18.11c", 0x6102_2b2d, b"6369d0c1d08a30ee19b94e52ab1463a7784b9de5"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14460
        socket(Samples, 0x2_0000, 0x2_0000, "sfz_19.12c", 0x3b58_86d5, b"7e1b7d40ef77b5df628dd663d45a9a13c742cf58"), // MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab:14461
    ],
    ..RomSetDef::empty("sfzch")
};

// SPDX-License-Identifier: MPL-2.0
//! Atari System 2 sets. Socket facts only, single-source, MAME
//! 7b4d4c14e943847628522d5b9ea053600ac4faf1, src/mame/atari/atarisy2.cpp:
//! 1315-1440 (sockets of Paperboy), 1529-1936 (sockets of 720 Degrees),
//! 1937-2625 (sockets of the Sprint games), 2626-3260 (sockets of APB) and
//! 3271-3330 (small program ROMs).
//! See docs/research/atari-system-2/README.md.
//!
//! The program region keeps the layout of the board: the fixed half of the
//! T-11 space from 8000 on, then 512 KiB of banked ROM from 10000 on. Each
//! pair of banked sockets covers 128 KiB, even bytes in the first socket. A
//! smaller ROM repeats in its part of the space.
//!
//! The object ROMs are kept as they read. The board inverts them.
//!
//! The prototype `paperboyp` is not listed: two of its known dumps are bad.

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, sha1};
use LoadOp::{Byte16High, Byte16Low, Raw};
use RegionId::{AudioCpu, Graphics, MainCpu, NvramDefault};

pub const SPRITES: RegionId = RegionId::Other(0);
pub const CHARACTERS: RegionId = RegionId::Other(1);

const fn region(id: RegionId, length: usize, erased: u8) -> RomRegion {
    RomRegion { id, length, erased }
}

/// The playfield ROMs of Paperboy leave half of the sockets B6 and D6 open.
const PAPERBOY_REGIONS: &[RomRegion] = &[
    region(MainCpu, 0x9_0000, 0),
    region(AudioCpu, 0x1_0000, 0),
    region(Graphics, 0x2_0000, 0),
    region(SPRITES, 0x4_0000, 0),
    region(CHARACTERS, 0x2000, 0),
    region(NvramDefault, 0x200, 0xff),
];

const fn socket(
    region: RegionId,
    offset: usize,
    length: usize,
    op: LoadOp,
    name: &'static str,
    crc32: u32,
    hash: &[u8; 40],
) -> RomEntry {
    RomEntry {
        region,
        offset,
        length,
        op,
        name,
        crc32,
        sha1: sha1(hash),
        flags: RomFlags::NONE,
    }
}

/// The same bytes once more, on the byte lane of the socket above.
const fn mirror(region: RegionId, offset: usize, length: usize) -> RomEntry {
    RomEntry {
        region,
        offset,
        length,
        op: LoadOp::Reload,
        name: "",
        crc32: 0,
        sha1: [0; 20],
        flags: RomFlags::NONE,
    }
}

/// The next bytes of the ROM above.
const fn more(region: RegionId, offset: usize, length: usize) -> RomEntry {
    RomEntry {
        op: LoadOp::Continue,
        ..mirror(region, offset, length)
    }
}

/// Super Sprint and Championship Sprint.
const SPRINT_REGIONS: &[RomRegion] = &[
    region(MainCpu, 0x9_0000, 0),
    region(AudioCpu, 0x1_0000, 0),
    region(Graphics, 0x8_0000, 0),
    region(SPRITES, 0x4_0000, 0),
    region(CHARACTERS, 0x4000, 0),
    region(NvramDefault, 0x200, 0xff),
];

#[rustfmt::skip]
pub const PAPERBOY: RomSetDef = RomSetDef {
    regions: PAPERBOY_REGIONS,
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "cpu_l07.rv3", 0x4024_bb9b, b"9030ce5a6a1a3d769c699a92b32a55013f9766aa"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "cpu_n07.rv3", 0x0260_901a, b"39d786f5c440ca1fd529ee73e2a4d2406cd1db8f"),
        socket(MainCpu, 0x1_0000, 0x4000, Byte16Low, "cpu_f06.rv2", 0x3fea_86ac, b"90722bfd0426efbfb69714151f8644b56075b4c1"),
        mirror(MainCpu, 0x1_8000, 0x4000),
        mirror(MainCpu, 0x2_0000, 0x4000),
        mirror(MainCpu, 0x2_8000, 0x4000),
        socket(MainCpu, 0x1_0000, 0x4000, Byte16High, "cpu_n06.rv2", 0x711b_17ba, b"7c9b19f754f1e3ba4d081edce2a39e81ce87f6bb"),
        mirror(MainCpu, 0x1_8000, 0x4000),
        mirror(MainCpu, 0x2_0000, 0x4000),
        mirror(MainCpu, 0x2_8000, 0x4000),
        socket(MainCpu, 0x3_0000, 0x4000, Byte16Low, "cpu_j06.rv1", 0xa754_b12d, b"7b07efe70f9696041355b72f5cded7fcbd8be460"),
        mirror(MainCpu, 0x3_8000, 0x4000),
        mirror(MainCpu, 0x4_0000, 0x4000),
        mirror(MainCpu, 0x4_8000, 0x4000),
        socket(MainCpu, 0x3_0000, 0x4000, Byte16High, "cpu_p06.rv1", 0x89a1_ff9c, b"aa947e0726bb68164b9556d57daf6547b4580ed0"),
        mirror(MainCpu, 0x3_8000, 0x4000),
        mirror(MainCpu, 0x4_0000, 0x4000),
        mirror(MainCpu, 0x4_8000, 0x4000),
        socket(MainCpu, 0x5_0000, 0x4000, Byte16Low, "cpu_k06.rv1", 0x290b_b034, b"71dfceb6a8b3b0e3be2cc907c3d4b91fe6973fec"),
        mirror(MainCpu, 0x5_8000, 0x4000),
        mirror(MainCpu, 0x6_0000, 0x4000),
        mirror(MainCpu, 0x6_8000, 0x4000),
        socket(MainCpu, 0x5_0000, 0x4000, Byte16High, "cpu_r06.rv1", 0x8269_93de, b"59c6b87bcbca80b0a6192d7bb534a0747f32b907"),
        mirror(MainCpu, 0x5_8000, 0x4000),
        mirror(MainCpu, 0x6_0000, 0x4000),
        mirror(MainCpu, 0x6_8000, 0x4000),
        socket(MainCpu, 0x7_0000, 0x4000, Byte16Low, "cpu_l06.rv2", 0x8a75_4466, b"2c4c6ca797c7f4349c2893d8c0ba7e2658fdca99"),
        mirror(MainCpu, 0x7_8000, 0x4000),
        mirror(MainCpu, 0x8_0000, 0x4000),
        mirror(MainCpu, 0x8_8000, 0x4000),
        socket(MainCpu, 0x7_0000, 0x4000, Byte16High, "cpu_s06.rv2", 0x2242_09f9, b"c41269bfadb8fff1c8ff0f6ea0b8e8b34feb49d6"),
        mirror(MainCpu, 0x7_8000, 0x4000),
        mirror(MainCpu, 0x8_0000, 0x4000),
        mirror(MainCpu, 0x8_8000, 0x4000),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "cpu_a02.rv3", 0xba25_1bc4, b"768e42608263205e412e651082ffa2a083b04644"),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "cpu_b02.rv2", 0xe4e7_a8b9, b"f11a0cf40d5c51ff180f0fa1cf676f95090a1010"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "cpu_c02.rv2", 0xd44c_2aa2, b"f1b00e36d87f6d77746cf003198c7f19aa2f4fab"),
        socket(Graphics, 0x0_0000, 0x8000, Raw, "vid_a06.rv1", 0xb32f_fddf, b"5b7619008e34ed7f5eb5e85e5f45c375e078086a"),
        socket(Graphics, 0x0_c000, 0x4000, Raw, "vid_b06.rv1", 0x301b_849d, b"d608a854027da5eb88c071df1d01f31124db89a8"),
        socket(Graphics, 0x1_0000, 0x8000, Raw, "vid_c06.rv1", 0x7bb5_9d68, b"fcaa8bd32448d8f951ae446eb425b608f2cecbef"),
        socket(Graphics, 0x1_c000, 0x4000, Raw, "vid_d06.rv1", 0x1a1d_4ba8, b"603d61fd17e312d0784d883a50ce6b03aba27d10"),
        socket(SPRITES, 0x0_0000, 0x8000, Raw, "vid_l06.rv1", 0x067e_f202, b"519f32995a32ed96086f4ed3d49530b6917ad7d3"),
        socket(SPRITES, 0x0_8000, 0x8000, Raw, "vid_k06.rv1", 0x76b9_77c4, b"09988aceaf398279556980e3a21c0dc1b619fb72"),
        socket(SPRITES, 0x1_0000, 0x8000, Raw, "vid_j06.rv1", 0x2a3c_c8d0, b"c0165286486a0844baf99c782d2fffdd6ad003b6"),
        socket(SPRITES, 0x1_8000, 0x8000, Raw, "vid_h06.rv1", 0x6763_a321, b"15ed912f0346f6b5c3ad23ff22e7493d31ad18a7"),
        socket(SPRITES, 0x2_0000, 0x8000, Raw, "vid_s06.rv1", 0x0a32_1b7b, b"681317494a0bd50569bb822783336e68551cfd5e"),
        socket(SPRITES, 0x2_8000, 0x8000, Raw, "vid_p06.rv1", 0x5bd0_89ee, b"9ac98391a6c70d3cfbe609342294668530d690b4"),
        socket(SPRITES, 0x3_0000, 0x8000, Raw, "vid_n06.rv1", 0xc34a_517d, b"f0af3db87f73c1fad00a270269ba380898ef5a4b"),
        socket(SPRITES, 0x3_8000, 0x8000, Raw, "vid_m06.rv1", 0xdf72_3956, b"613d398f30463086c0cc720a760bda652e0f3832"),
        socket(CHARACTERS, 0x0_0000, 0x2000, Raw, "vid_t06.rv1", 0x60d7_aebb, b"ad74221c4270496ebcfedd46ea16dca2cda1b4be"),
        socket(NvramDefault, 0x0_0000, 0x0200, Raw, "paperboy-eeprom.bin", 0x756b_90cc, b"b78762e354f1316087f9de4005734c343356c8ef"),
    ],
    ..RomSetDef::empty("paperboy")
};

#[rustfmt::skip]
pub const PAPERBOYR2: RomSetDef = RomSetDef {
    parent: Some("paperboy"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "cpu_l07.rv2", 0x39d0_a625, b"c4f62cecbc8a122f58f98312517feccf9429f28b"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "cpu_n07.rv2", 0x3c5d_e588, b"faad02fee1528cd52af1fac315096a46a9eb9a85"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "cpu_a02.rv2", 0x4a75_9092, b"26909df77f53ac19e205411b90558488badc82bd"),
    ],
    ..RomSetDef::empty("paperboyr2")
};

#[rustfmt::skip]
pub const PAPERBOYR1: RomSetDef = RomSetDef {
    parent: Some("paperboy"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "cpu_l07.rv1", 0xfd87_a8ee, b"f42fe59f62928bb36c00b6814e1af173d713fb2e"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "cpu_n07.rv1", 0xa997_e217, b"85d97e62bb225f6302cdad18bf1299d364614ce4"),
        socket(MainCpu, 0x1_0000, 0x4000, Byte16Low, "cpu_f06.rv1", 0xe871_248d, b"c660e21e47a958ee72857ca41e6a299ce4328076"),
        mirror(MainCpu, 0x1_8000, 0x4000),
        mirror(MainCpu, 0x2_0000, 0x4000),
        mirror(MainCpu, 0x2_8000, 0x4000),
        socket(MainCpu, 0x1_0000, 0x4000, Byte16High, "cpu_n06.rv1", 0x4d11_0e5f, b"fc6dfbce48b297f9645c74f66e9b01c3373c6b59"),
        mirror(MainCpu, 0x1_8000, 0x4000),
        mirror(MainCpu, 0x2_0000, 0x4000),
        mirror(MainCpu, 0x2_8000, 0x4000),
        socket(MainCpu, 0x7_0000, 0x4000, Byte16Low, "cpu_l06.rv1", 0xccbc_58a6, b"dd66317146c295524f83b8d40c20164e873752b5"),
        mirror(MainCpu, 0x7_8000, 0x4000),
        mirror(MainCpu, 0x8_0000, 0x4000),
        mirror(MainCpu, 0x8_8000, 0x4000),
        socket(MainCpu, 0x7_0000, 0x4000, Byte16High, "cpu_s06.rv1", 0xa7f1_4643, b"d73c8ec2493617fce2e6822e8a6cde16a2de5965"),
        mirror(MainCpu, 0x7_8000, 0x4000),
        mirror(MainCpu, 0x8_0000, 0x4000),
        mirror(MainCpu, 0x8_8000, 0x4000),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "cpu_a02.rv1", 0x5479_a788, b"4cc5145e75ac6370f54eea33531f1f96160ee82b"),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "cpu_b02.rv1", 0xde41_47c6, b"c997510b2018291924abddfe604a8f738fd8035c"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "cpu_c02.rv1", 0xb715_05fc, b"15fd156038861cb715fce10f1c56f3ded851be39"),
    ],
    ..RomSetDef::empty("paperboyr1")
};

#[rustfmt::skip]
pub const SSPRINT: RomSetDef = RomSetDef {
    regions: SPRINT_REGIONS,
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136042-330.7l", 0xee31_2027, b"7caeaf6220022ffffc7d1feefec24163bed70275"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136042-331.7n", 0x2ef1_5354, b"c8044bd2e435bdd423877b78f375f13588d1dfd1"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136042-329.6f", 0xed1d_6205, b"7b2b2fd5eb12b1b6266d2becb96c8cf23cdaed26"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136042-325.6n", 0xaeca_a2bf, b"919469912bb9e764f60ebf1e231f951a41b370ff"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x5_0000, 0x8000, Byte16Low, "136042-127.6k", 0xde6c_4db9, b"bda7a9628e1ae4bf3fdd67abb8aaa43e9bd8b72b"),
        mirror(MainCpu, 0x6_0000, 0x8000),
        socket(MainCpu, 0x5_0000, 0x8000, Byte16High, "136042-123.6r", 0xaff2_3b5a, b"20bedf8efc927ddd4d513e570bbbec7c8e849a29"),
        mirror(MainCpu, 0x6_0000, 0x8000),
        socket(MainCpu, 0x7_0000, 0x8000, Byte16Low, "136042-126.6l", 0x92f5_392c, b"064ccf24a68440caa565c0467ba4bf4246133698"),
        mirror(MainCpu, 0x8_0000, 0x8000),
        socket(MainCpu, 0x7_0000, 0x8000, Byte16High, "136042-122.6s", 0x0381_f362, b"e33b6d4949cdee33f27cedf00ef20f1ce5011e24"),
        mirror(MainCpu, 0x8_0000, 0x8000),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136042-419.2bc", 0xb277_915a, b"e0e8cd713950f45352b7c1de986b5b0b5c1703b3"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136042-420.2d", 0x170b_2c53, b"c6d5657da29cf637cea940406fcff9a7328964f8"),
        socket(Graphics, 0x2_0000, 0x8000, Raw, "136042-105.6a", 0x9114_99fe, b"d53139b3a94c4e3d2c0be9cd4be97256de6b2386"),
        more(Graphics, 0x0_0000, 0x8000),
        socket(Graphics, 0x0_8000, 0x8000, Raw, "136042-106.6b", 0xa39b_25ed, b"d91b3e5a9d1b0ff56cb8e012c349b7c3d8a9b91d"),
        socket(Graphics, 0x3_0000, 0x8000, Raw, "136042-101.7a", 0x6d01_5c72, b"0f8ada9cb65f13c88efffc5174d14a1babff699b"),
        more(Graphics, 0x1_0000, 0x8000),
        socket(Graphics, 0x1_8000, 0x8000, Raw, "136042-102.7b", 0x54e2_1f0a, b"d7e288b1d25e77afc435690f6c7362b8e256f72e"),
        socket(Graphics, 0x6_0000, 0x8000, Raw, "136042-107.6c", 0xb7de_d658, b"8827b18c577ba256822a567a034e03fc4426f34a"),
        more(Graphics, 0x4_0000, 0x8000),
        socket(Graphics, 0x4_8000, 0x8000, Raw, "136042-108.6de", 0x4a80_4a4c, b"e90354c0b6d9d7c23d86b590a30bdc8e8fcf144a"),
        socket(Graphics, 0x7_0000, 0x8000, Raw, "136042-104.7de", 0x3396_44ed, b"3fbd7bed4838f01f9d3588f02719b6fe13ac5435"),
        more(Graphics, 0x5_0000, 0x8000),
        socket(Graphics, 0x5_8000, 0x8000, Raw, "136042-103.7c", 0x64d4_73a8, b"12f4aa981d1ab2f9b5bffeda2d02fcf6b497f1e9"),
        socket(SPRITES, 0x0_0000, 0x8000, Raw, "136042-113.6l", 0xf869_b0fc, b"d8bf0df492bbe5d228748be0976d8f68254ffb3f"),
        socket(SPRITES, 0x0_8000, 0x8000, Raw, "136042-112.6k", 0xabcb_c114, b"5d11fdfd7ed968949d884f1245571aed052abe46"),
        socket(SPRITES, 0x1_0000, 0x8000, Raw, "136042-110.6jh", 0x9e91_e734, b"d9424a46dec2885fdc1ebe973f7deebfcb6ff19e"),
        socket(SPRITES, 0x1_8000, 0x8000, Raw, "136042-109.6fh", 0x3a05_1f36, b"1f74d53e1950447fd79a552d934038c4661124cf"),
        socket(SPRITES, 0x2_0000, 0x8000, Raw, "136042-117.6rs", 0xb15c_1b90, b"a3d517919fe267f30383cff4142dd0d6e1102492"),
        socket(SPRITES, 0x2_8000, 0x8000, Raw, "136042-116.6pr", 0x1dcd_d5aa, b"99eb230597132f04aa7d4d66907a14596f780365"),
        socket(SPRITES, 0x3_0000, 0x8000, Raw, "136042-115.6n", 0xfb56_77d9, b"fa3190af7eaf0ef738fd86a8280c1c0b0556415f"),
        socket(SPRITES, 0x3_8000, 0x8000, Raw, "136042-114.6m", 0x35e7_0a8d, b"953bb609143f2660e5e5ca980691b962c1e7a81e"),
        socket(CHARACTERS, 0x0_0000, 0x4000, Raw, "136042-118.6t", 0x8489_d113, b"f8ead7954d9be95792fd7e9d2487957d1e194641"),
        socket(NvramDefault, 0x0_0000, 0x0200, Raw, "ssprint-eeprom.bin", 0x9301_ed27, b"5edd9688ce36520ab79e1388d489b72525a686ff"),
    ],
    ..RomSetDef::empty("ssprint")
};

#[rustfmt::skip]
pub const SSPRINT3: RomSetDef = RomSetDef {
    parent: Some("ssprint"),
    entries: &[
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136042-319.2bc", 0xc7f3_1c16, b"cfacf22405da5e3cf95059ea6b9677a5a8471496"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136042-320.2d", 0x9815_ece9, b"95239e15fe3e3f9a66e0f4dae365f763656cb70b"),
        socket(NvramDefault, 0x0_0000, 0x0200, Raw, "ssprint1-eeprom.bin", 0xed26_3888, b"8e0545853823b2c0a820361a14acd9e3cb407173"),
    ],
    ..RomSetDef::empty("ssprint3")
};

#[rustfmt::skip]
pub const SSPRINT1: RomSetDef = RomSetDef {
    parent: Some("ssprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136042-130.7l", 0xb1ed_c688, b"2b5c4a20e54fda43b49e5f811ed144675f8e019b"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136042-131.7n", 0xdf49_dc5a, b"7cdd54cbfd0dc0428394047a057892e7f7d17b50"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136042-129.6f", 0x8be2_2fca, b"d663ef2e71bafbda5351d73e0b9a86bbfa66e225"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136042-125.6n", 0x30b9_e101, b"c0fb167ab4e889963f7538c3fbada005b0aa80a4"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136042-119.2bc", 0x0c81_0231, b"a5a637e12df7eae234fdc2d3957d122c196c65cd"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136042-120.2d", 0x647b_7481, b"51b1b09919eee3d98e65d48e3a2af8321ccf8a02"),
        socket(NvramDefault, 0x0_0000, 0x0200, Raw, "ssprint1-eeprom.bin", 0xed26_3888, b"8e0545853823b2c0a820361a14acd9e3cb407173"),
    ],
    ..RomSetDef::empty("ssprint1")
};

#[rustfmt::skip]
pub const SSPRINTG: RomSetDef = RomSetDef {
    parent: Some("ssprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136042-430.7l", 0xc21d_f5f5, b"0b79cfa0a6f3c1c59d09ff6a741abc71dc3da240"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136042-431.7n", 0x5880_fc58, b"c4e6c48d99b903f80408f0ee81672ff259f131ae"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136042-429.6f", 0x2060_f68a, b"b435a6de3e5ea5c1b5ba14f755660f747d972c38"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136042-425.6n", 0xb727_4985, b"03fde30d153906fb1f9d33bf8dd5c472052e62ae"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136042-119.2bc", 0x0c81_0231, b"a5a637e12df7eae234fdc2d3957d122c196c65cd"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136042-120.2d", 0x647b_7481, b"51b1b09919eee3d98e65d48e3a2af8321ccf8a02"),
        socket(NvramDefault, 0x0_0000, 0x0200, Raw, "ssprint1-eeprom.bin", 0xed26_3888, b"8e0545853823b2c0a820361a14acd9e3cb407173"),
    ],
    ..RomSetDef::empty("ssprintg")
};

#[rustfmt::skip]
pub const SSPRINTG1: RomSetDef = RomSetDef {
    parent: Some("ssprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136042-230.7l", 0xe5b2_da29, b"99150184a3f065e934ed6f60731fe534a75ba991"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136042-231.7n", 0xfac1_4b00, b"6e5bf1e80f3d04f670b8290195609c0ac0cacea2"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136042-229.6f", 0x78b0_1070, b"ccfa6bd1068e7bd3524a7da93a901633256f0524"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136042-225.6n", 0x0368_8b4c, b"d76de1cc2d827bdc57956a2d7a9cd03e1906483f"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136042-119.2bc", 0x0c81_0231, b"a5a637e12df7eae234fdc2d3957d122c196c65cd"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136042-120.2d", 0x647b_7481, b"51b1b09919eee3d98e65d48e3a2af8321ccf8a02"),
        socket(NvramDefault, 0x0_0000, 0x0200, Raw, "ssprint1-eeprom.bin", 0xed26_3888, b"8e0545853823b2c0a820361a14acd9e3cb407173"),
    ],
    ..RomSetDef::empty("ssprintg1")
};

#[rustfmt::skip]
pub const SSPRINTF: RomSetDef = RomSetDef {
    parent: Some("ssprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136042-134.7l", 0xb775_7b44, b"4d38addb68cb272e5cb9cfbfeb7c3a5aeb21ad26"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136042-135.7n", 0x4fc1_32ba, b"6724c59d4942bb9196918f1f83bac7bb07099076"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136042-133.6f", 0x0b9f_89da, b"025650687af247f4bb7d070d69073cf7afbf9a27"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136042-132.6n", 0xfe02_509d, b"6e18876cb6685dad431e05d5e240222bf78b0f0e"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136042-119.2bc", 0x0c81_0231, b"a5a637e12df7eae234fdc2d3957d122c196c65cd"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136042-120.2d", 0x647b_7481, b"51b1b09919eee3d98e65d48e3a2af8321ccf8a02"),
        socket(CHARACTERS, 0x0_0000, 0x4000, Raw, "136042-218.6t", 0x8e50_0be1, b"f21799bf97c8bf82328999cb912ad5f293035d55"),
        socket(NvramDefault, 0x0_0000, 0x0200, Raw, "ssprint1-eeprom.bin", 0xed26_3888, b"8e0545853823b2c0a820361a14acd9e3cb407173"),
    ],
    ..RomSetDef::empty("ssprintf")
};

#[rustfmt::skip]
pub const SSPRINTS: RomSetDef = RomSetDef {
    parent: Some("ssprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136042-138.7l", 0x234a_7c65, b"2686cb83f339e20b7168ebf22f97d11511815859"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136042-139.7n", 0x7652_a461, b"9afe5b1d8ad16906b9927e8ca7e1ce81f86352d2"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136042-137.6f", 0xfa4c_7e9d, b"88eedd7c24da591f75525d0229ff91fac8c2d4ad"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136042-136.6n", 0x7c20_a249, b"fda8011096ae0e6b525637fabb4f3616ec2145e7"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136042-119.2bc", 0x0c81_0231, b"a5a637e12df7eae234fdc2d3957d122c196c65cd"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136042-120.2d", 0x647b_7481, b"51b1b09919eee3d98e65d48e3a2af8321ccf8a02"),
        socket(CHARACTERS, 0x0_0000, 0x4000, Raw, "136042-218.6t", 0x8e50_0be1, b"f21799bf97c8bf82328999cb912ad5f293035d55"),
        socket(NvramDefault, 0x0_0000, 0x0200, Raw, "ssprint1-eeprom.bin", 0xed26_3888, b"8e0545853823b2c0a820361a14acd9e3cb407173"),
    ],
    ..RomSetDef::empty("ssprints")
};

#[rustfmt::skip]
pub const CSPRINT: RomSetDef = RomSetDef {
    regions: SPRINT_REGIONS,
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136045-3126.7l", 0x1dcf_8b98, b"6d83ea725a8448cd1fc31cdce2e24662db6b9bcf"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136045-2127.7n", 0xbdcb_e42c, b"6dce564ce53f7171f8c713185cbf8b99a421ca41"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136045-2125.6f", 0x76cc_68b9, b"651dbe8862afe2b7985a0a1cd1dabdbb1accc163"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136045-2122.6n", 0x87dd_a6e5, b"76a92d0ce9ce481661aa9235e4ce0d809b4e479d"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x5_0000, 0x8000, Byte16Low, "136045-1124.6k", 0x47ef_ca1f, b"ab2fb8479c8606d8f180657734d8d320815c5408"),
        mirror(MainCpu, 0x6_0000, 0x8000),
        socket(MainCpu, 0x5_0000, 0x8000, Byte16High, "136045-1121.6r", 0x6ca4_04bb, b"27ceda243410edcff0dc0aa08fb6466d0c6c80c7"),
        mirror(MainCpu, 0x6_0000, 0x8000),
        socket(MainCpu, 0x7_0000, 0x8000, Byte16Low, "136045-1123.6l", 0x0a4d_216a, b"53a4af7673c9dae1f6f2f13dce3c38a31ee12ee2"),
        mirror(MainCpu, 0x8_0000, 0x8000),
        socket(MainCpu, 0x7_0000, 0x8000, Byte16High, "136045-1120.6s", 0x103f_3fde, b"9a0e82c3294369858b7a6c978143d8145a8df5a2"),
        mirror(MainCpu, 0x8_0000, 0x8000),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136045-1118.2bc", 0xeba4_1b2f, b"a0d6e9f4609f2587b0fad6845e75653c10bf4249"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136045-1119.2d", 0x9e49_043a, b"ec467fe1cd59c51e43c3acd83d300f5b3309a47a"),
        socket(Graphics, 0x0_0000, 0x8000, Raw, "136045-1105.6a", 0x3773_bfbb, b"beca29d8b9296d723304aab391dd9589a830a150"),
        socket(Graphics, 0x0_8000, 0x8000, Raw, "136045-1106.6b", 0x13a2_4886, b"a1ac9ca04a60fdb38c6d81e451e5638bdb537c8f"),
        socket(Graphics, 0x3_0000, 0x8000, Raw, "136045-1101.7a", 0x5a55_f931, b"b2f8e8f3488a9d3840ca9a15fa53896ae4013e0a"),
        more(Graphics, 0x1_0000, 0x8000),
        socket(Graphics, 0x1_8000, 0x8000, Raw, "136045-1102.7b", 0x3754_8a60, b"f3395df534cdc75d4e1b2b415ee2cd6683e49204"),
        socket(Graphics, 0x4_0000, 0x8000, Raw, "136045-1107.6c", 0xe35e_354e, b"fa07737eb2ca19bf96ce15d8bbae7513c7dddd3c"),
        socket(Graphics, 0x4_8000, 0x8000, Raw, "136045-1108.6de", 0x361d_b8b7, b"fb85e63c6e9122ab3d62eb7d0f5f715d8936910b"),
        socket(Graphics, 0x7_0000, 0x8000, Raw, "136045-1104.7de", 0xd1f8_fe7b, b"2612a397fdebe6062f66d26060c36af4a9ca28dc"),
        more(Graphics, 0x5_0000, 0x8000),
        socket(Graphics, 0x5_8000, 0x8000, Raw, "136045-1103.7c", 0x8f8c_9692, b"57418c5dd3554055e5bce8c2a15f6f6fc3201d99"),
        socket(SPRITES, 0x0_0000, 0x8000, Raw, "136045-1112.6l", 0xf869_b0fc, b"d8bf0df492bbe5d228748be0976d8f68254ffb3f"),
        socket(SPRITES, 0x0_8000, 0x8000, Raw, "136045-1111.6k", 0xabcb_c114, b"5d11fdfd7ed968949d884f1245571aed052abe46"),
        socket(SPRITES, 0x1_0000, 0x8000, Raw, "136045-1110.6hj", 0x9e91_e734, b"d9424a46dec2885fdc1ebe973f7deebfcb6ff19e"),
        socket(SPRITES, 0x1_8000, 0x8000, Raw, "136045-1109.6fh", 0x3a05_1f36, b"1f74d53e1950447fd79a552d934038c4661124cf"),
        socket(SPRITES, 0x2_0000, 0x8000, Raw, "136045-1116.6rs", 0xb15c_1b90, b"a3d517919fe267f30383cff4142dd0d6e1102492"),
        socket(SPRITES, 0x2_8000, 0x8000, Raw, "136045-1115.6pr", 0x1dcd_d5aa, b"99eb230597132f04aa7d4d66907a14596f780365"),
        socket(SPRITES, 0x3_0000, 0x8000, Raw, "136045-1114.6n", 0xfb56_77d9, b"fa3190af7eaf0ef738fd86a8280c1c0b0556415f"),
        socket(SPRITES, 0x3_8000, 0x8000, Raw, "136045-1113.6m", 0x35e7_0a8d, b"953bb609143f2660e5e5ca980691b962c1e7a81e"),
        socket(CHARACTERS, 0x0_0000, 0x4000, Raw, "136045-1117.6t", 0x82da_786d, b"929cc4ebac3d4404e1a8b22b80aae975e0c9da85"),
        socket(NvramDefault, 0x0_0000, 0x0200, Raw, "csprint-eeprom.bin", 0xce1c_7319, b"a12926efd898cda2a05cf23fd9cd6674b9ffc702"),
    ],
    ..RomSetDef::empty("csprint")
};

#[rustfmt::skip]
pub const CSPRINT2: RomSetDef = RomSetDef {
    parent: Some("csprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136045-2126.7l", 0x0ff8_3de8, b"23f90b8f3ebd3d3bbd7a68aaecae5f45f1b477c0"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136045-1127.7n", 0xe3e3_7258, b"64f48c1acbb02cc8f6b76232d142382007485fb2"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136045-1125.6f", 0x6506_23d2, b"036cb441aba64d08f3b50f72cb22fed3b4766341"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136045-1122.6n", 0xca1b_1cbf, b"98674b75a1d38db32ceb24d57f6dba836bdc8566"),
        mirror(MainCpu, 0x2_0000, 0x8000),
    ],
    ..RomSetDef::empty("csprint2")
};

#[rustfmt::skip]
pub const CSPRINT1: RomSetDef = RomSetDef {
    parent: Some("csprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136045-1126.7l", 0xa04e_cbac, b"56a77c9fd8cdd963616cf25838ade2a87a87947b"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136045-1127.7n", 0xe3e3_7258, b"64f48c1acbb02cc8f6b76232d142382007485fb2"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136045-1125.6f", 0x6506_23d2, b"036cb441aba64d08f3b50f72cb22fed3b4766341"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136045-1122.6n", 0xca1b_1cbf, b"98674b75a1d38db32ceb24d57f6dba836bdc8566"),
        mirror(MainCpu, 0x2_0000, 0x8000),
    ],
    ..RomSetDef::empty("csprint1")
};

#[rustfmt::skip]
pub const CSPRINTG: RomSetDef = RomSetDef {
    parent: Some("csprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136045-2226.7l", 0x1f43_7a3f, b"f976a023124d002e922669585eb22334720c15e5"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136045-1227.7n", 0xd1dc_e1cc, b"2de07c4730e1b5e4b11466220bb350f3263d43e7"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136045-1225.6f", 0xe787_da64, b"8a5a9731b39808525a69522006801322d27d1e6b"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136045-1222.6n", 0x5656_cc40, b"7431ac6ed941b5a3157c63f6d4e65cf302f2d482"),
        mirror(MainCpu, 0x2_0000, 0x8000),
    ],
    ..RomSetDef::empty("csprintg")
};

#[rustfmt::skip]
pub const CSPRINTG1: RomSetDef = RomSetDef {
    parent: Some("csprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136045-1226.7l", 0xbecf_c276, b"cc3a6ef91fb3a47426a347ba4f6df41582e6deba"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136045-1227.7n", 0xd1dc_e1cc, b"2de07c4730e1b5e4b11466220bb350f3263d43e7"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136045-1225.6f", 0xe787_da64, b"8a5a9731b39808525a69522006801322d27d1e6b"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136045-1222.6n", 0x5656_cc40, b"7431ac6ed941b5a3157c63f6d4e65cf302f2d482"),
        mirror(MainCpu, 0x2_0000, 0x8000),
    ],
    ..RomSetDef::empty("csprintg1")
};

#[rustfmt::skip]
pub const CSPRINTF: RomSetDef = RomSetDef {
    parent: Some("csprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136045-1626.7l", 0xf9d4_fbd3, b"df8bea5190203be6157b0825af107c31404bbdf8"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136045-1627.7n", 0x637f_0afa, b"ef89300b3d8fd8c2ddba76c0cdd2589f5ae16c81"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136045-1625.6f", 0x1edc_6462, b"6e1653b71240fdc865dca7ea7916e8468245ea2f"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136045-1622.6n", 0xa1c7_8189, b"7eb1d2637167d3b9707d16580a2058afec0eca2d"),
        mirror(MainCpu, 0x2_0000, 0x8000),
    ],
    ..RomSetDef::empty("csprintf")
};

#[rustfmt::skip]
pub const CSPRINTS: RomSetDef = RomSetDef {
    parent: Some("csprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136045-2326.7l", 0xfd4e_d0d3, b"22d7a290c56975b8af82054b5fd8c9298f17f99a"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136045-2327.7n", 0x5ef2_a65a, b"3ead2b91abca5ff95bffcd1fd40d3ff635d7801f"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136045-2325.6f", 0x5725_3376, b"100901de38f8561fc29d5b135b76b24755a4b1b2"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136045-2322.6n", 0xb426_5cae, b"94d5c07b47442b513679bef7ade86b11c2c3ea8c"),
        mirror(MainCpu, 0x2_0000, 0x8000),
    ],
    ..RomSetDef::empty("csprints")
};

#[rustfmt::skip]
pub const CSPRINTS1: RomSetDef = RomSetDef {
    parent: Some("csprint"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136045-1326.7l", 0xcfa6_73a6, b"db630ce26b6b2cf9215a7810ab6b93a5485bd5ae"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136045-1327.7n", 0x16c1_dcab, b"deb3eaff35e7b3810133c7ce74a528d3a58babb2"),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16Low, "136045-1325.6f", 0x8661_f17b, b"a9271fca78eba39484b1f806f675a69e33007633"),
        mirror(MainCpu, 0x2_0000, 0x8000),
        socket(MainCpu, 0x1_0000, 0x8000, Byte16High, "136045-1322.6n", 0x7f44_0847, b"cbc21a2ed3dd27bb66fb08fcc68f2d91de314ae1"),
        mirror(MainCpu, 0x2_0000, 0x8000),
    ],
    ..RomSetDef::empty("csprints1")
};

const SKATE_REGIONS: &[RomRegion] = &[
    region(MainCpu, 0x9_0000, 0),
    region(AudioCpu, 0x1_0000, 0),
    region(Graphics, 0x4_0000, 0),
    region(SPRITES, 0x10_0000, 0),
    region(CHARACTERS, 0x4000, 0),
    region(NvramDefault, 0x200, 0xff),
];

#[rustfmt::skip]
pub const SEVEN20: RomSetDef = RomSetDef {
    regions: SKATE_REGIONS,
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136047-3126.7lm", 0x43ab_d367, b"bb58c42f25ef0ee5357782652e9e2b28df0ba82e"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136047-3127.7mn", 0x772e_1e5b, b"1ee9b6bd7b2a5e4866b7157db95ee38b53f5c4ce"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136047-3128.6fh", 0xbf6f_425b, b"22732465959c2d30383523e0354b8d3759963765"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136047-4131.6mn", 0x2ea8_a20f, b"927f464e7da540221e341524581cb7bc65e1a31e"),
        socket(MainCpu, 0x3_0000, 0x1_0000, Byte16Low, "136047-1129.6hj", 0xeabf_0b01, b"aaf5ab31b63c6ba414f0d4c95bbbebcceedd1ae4"),
        socket(MainCpu, 0x3_0000, 0x1_0000, Byte16High, "136047-1132.6p", 0xa24f_333e, b"e4bfa4c670bfb375118d5774f1dbe848e39e6460"),
        socket(MainCpu, 0x5_0000, 0x1_0000, Byte16Low, "136047-1130.6k", 0x93fb_a845, b"4de5867272af63be696855f2a4dff99476b213ad"),
        socket(MainCpu, 0x5_0000, 0x1_0000, Byte16High, "136047-1133.6r", 0x53c1_77be, b"a60c81899944e0dda9886e6697edc4d9309ca8f4"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "136047-2134.2a", 0x0db4_ca28, b"71c2e0eee0eee418bdd2f806bd6ce5ae1c72bf69"),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136047-1135.2b", 0xb1f1_57d0, b"26355324d49baa02acb777940d7f49d074a75fe5"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136047-2136.2cd", 0x00b0_6bec, b"cd771eea329e0f6ab5bff1035f931800cc5da545"),
        socket(Graphics, 0x0_0000, 0x8000, Raw, "136047-1121.6a", 0x7adb_5f9a, b"8b4dba6c7ecd9d1c03c5d87326b5971ad1cb8863"),
        socket(Graphics, 0x0_8000, 0x8000, Raw, "136047-1122.6b", 0x41b6_0141, b"a426a0a5f6d4b500571731b3ce5ce8acb5e1db92"),
        socket(Graphics, 0x1_0000, 0x8000, Raw, "136047-1123.7a", 0x5018_81d5, b"f38b13774c45eb5b48c87c4410afe4bd311cf3c7"),
        socket(Graphics, 0x1_8000, 0x8000, Raw, "136047-1124.7b", 0x096f_2574, b"6b59ff9a89a93c39c18011a0ac7043457617f336"),
        socket(Graphics, 0x2_0000, 0x8000, Raw, "136047-1117.6c", 0x5a55_f149, b"9dbee28a0bc8ec0d3936d61b7359cb63f4860fff"),
        socket(Graphics, 0x2_8000, 0x8000, Raw, "136047-1118.6d", 0x9bb2_429e, b"80655839e5f53aea19115d83bf395b4f70997edc"),
        socket(Graphics, 0x3_0000, 0x8000, Raw, "136047-1119.7d", 0x8f7b_20e5, b"9f0928a442f63c66350e66b35b1503fe4f9d8e33"),
        socket(Graphics, 0x3_8000, 0x8000, Raw, "136047-1120.7c", 0x46af_6d35, b"c3c2b131245f1231839b3649c117bf5bbace0641"),
        socket(SPRITES, 0x2_0000, 0x8000, Raw, "136047-1109.6t", 0x0a46_b693, b"77a743816663a8b8fe6bd9aa2dd0a4e570071068"),
        more(SPRITES, 0x0_0000, 0x8000),
        socket(SPRITES, 0x2_8000, 0x8000, Raw, "136047-1110.6sr", 0x457d_7e38, b"9ac8e5b49e8f61cb8ce4d739462d17049c966a5d"),
        more(SPRITES, 0x0_8000, 0x8000),
        socket(SPRITES, 0x3_0000, 0x8000, Raw, "136047-1111.6p", 0xffad_0a5b, b"127502a256e31c3fca92323544129ec8fcabacb8"),
        more(SPRITES, 0x1_0000, 0x8000),
        socket(SPRITES, 0x3_8000, 0x8000, Raw, "136047-1112.6n", 0x0666_4580, b"2173536af27d9af5b506997a5bbcfd5a40e2023a"),
        more(SPRITES, 0x1_8000, 0x8000),
        socket(SPRITES, 0x6_0000, 0x8000, Raw, "136047-1113.6m", 0x7445_dc0f, b"cfaa535a4a81a00d0cf47ca3e89625e12abde0f5"),
        more(SPRITES, 0x4_0000, 0x8000),
        socket(SPRITES, 0x6_8000, 0x8000, Raw, "136047-1114.6l", 0x23ea_ceb0, b"8206da45d09b03c51d5c41fdbe964fec0e399837"),
        more(SPRITES, 0x4_8000, 0x8000),
        socket(SPRITES, 0x7_0000, 0x8000, Raw, "136047-1115.6kj", 0x0cc8_de53, b"656fc4011e6ea362f706048a36e99ff31ecbf7cc"),
        more(SPRITES, 0x5_0000, 0x8000),
        socket(SPRITES, 0x7_8000, 0x8000, Raw, "136047-1116.6jh", 0x2d8f_1369, b"d35fc5f6733c83d59b0029eb6ee3945e22f0d13b"),
        more(SPRITES, 0x5_8000, 0x8000),
        socket(SPRITES, 0xa_0000, 0x8000, Raw, "136047-1101.5t", 0x2ac7_7b80, b"cae6de4ef8a3cf5fb370c0178f734332369e17da"),
        more(SPRITES, 0x8_0000, 0x8000),
        socket(SPRITES, 0xa_8000, 0x8000, Raw, "136047-1102.5sr", 0xf19c_3b06, b"12e2194e5cc9604f02bad03dd6f62bba7f459e73"),
        more(SPRITES, 0x8_8000, 0x8000),
        socket(SPRITES, 0xb_0000, 0x8000, Raw, "136047-1103.5p", 0x78f9_ab90, b"c531e264edaacf61abfbdc8f15b1b47e85a4cdf0"),
        more(SPRITES, 0x9_0000, 0x8000),
        socket(SPRITES, 0xb_8000, 0x8000, Raw, "136047-1104.5n", 0x77ce_4a7f, b"5c4a6fb01bd744f17cbacc3087c4bdb5e3bfe475"),
        more(SPRITES, 0x9_8000, 0x8000),
        socket(SPRITES, 0xe_0000, 0x8000, Raw, "136047-1105.5m", 0xbef5_a025, b"5cfe82f1ef2dd95cc5fa317bd59f69c4cd69fdd2"),
        more(SPRITES, 0xc_0000, 0x8000),
        socket(SPRITES, 0xe_8000, 0x8000, Raw, "136047-1106.5l", 0x92a1_59c8, b"bc4f06eb666967ac726b7f85719d2fcd74e3b573"),
        more(SPRITES, 0xc_8000, 0x8000),
        socket(SPRITES, 0xf_0000, 0x8000, Raw, "136047-1107.5kj", 0x0a94_a3ef, b"7dec8c768d0673ab3c8211f19b17674531dda308"),
        more(SPRITES, 0xd_0000, 0x8000),
        socket(SPRITES, 0xf_8000, 0x8000, Raw, "136047-1108.5jh", 0x9815_eda6, b"89a80c67f4b3426e7516cd1179d5712779ef5db7"),
        more(SPRITES, 0xd_8000, 0x8000),
        socket(CHARACTERS, 0x0_0000, 0x4000, Raw, "136047-1125.4t", 0x6b7e_2328, b"cc9a315ccafe7228951b7c32cf3b31caa89ae7d3"),
        socket(NvramDefault, 0x0_0000, 0x0200, Raw, "720-eeprom.bin", 0xcfe1_c24e, b"5f7623b0a2ff0d99ffa8e6420a5bc03e0c55250d"),
    ],
    ..RomSetDef::empty("720")
};

#[rustfmt::skip]
pub const SEVEN20R3: RomSetDef = RomSetDef {
    parent: Some("720"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136047-2126.7lm", 0xd07e_731c, b"0ea742c14702f386fdbaf9a51b3a3439c2bc2f6b"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136047-2127.7mn", 0x2d19_116c, b"6f86b735b2c685f51d43c7b290c3fd245daa032c"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136047-2128.6fh", 0xedad_0bc0, b"9e50776221e25573ef6e072e604a52323bc0cef4"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136047-3131.6mn", 0x704d_c925, b"ca0e0eb6826ca30e1ba2e67132ab7496b61abc37"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "136047-1134.2a", 0x09a4_18c2, b"017491bbcd0def695a23ab17b1e4fbd1fdf4d5d1"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136047-1136.2cd", 0xdad4_0e6d, b"a94bc1b5f0a5218e9e44cd32f2ca6268b48072c2"),
    ],
    ..RomSetDef::empty("720r3")
};

#[rustfmt::skip]
pub const SEVEN20R2: RomSetDef = RomSetDef {
    parent: Some("720"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136047-2126.7lm", 0xd07e_731c, b"0ea742c14702f386fdbaf9a51b3a3439c2bc2f6b"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136047-2127.7mn", 0x2d19_116c, b"6f86b735b2c685f51d43c7b290c3fd245daa032c"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136047-2128.6fh", 0xedad_0bc0, b"9e50776221e25573ef6e072e604a52323bc0cef4"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136047-2131.6mn", 0xbfdd_95a4, b"0d07a5401706b0df01f8797962c61866043db88c"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "136047-1134.2a", 0x09a4_18c2, b"017491bbcd0def695a23ab17b1e4fbd1fdf4d5d1"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136047-1136.2cd", 0xdad4_0e6d, b"a94bc1b5f0a5218e9e44cd32f2ca6268b48072c2"),
    ],
    ..RomSetDef::empty("720r2")
};

#[rustfmt::skip]
pub const SEVEN20R1: RomSetDef = RomSetDef {
    parent: Some("720"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136047-1126.7lm", 0xf0ef_298a, b"5bbb84666333cd81ef3c5ffe7ad75a768c2af9aa"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136047-1127.7mn", 0x57e4_9398, b"511310ff83067f62532894617c6a7de29807f265"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136047-1128.6fh", 0x2884_dcff, b"4a41a5064137673353ac6000d1435742f7b394c3"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136047-1131.6mn", 0x94c8_195e, b"93840665e7ed5ceeb4d58ae11713263791f96b6f"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "136047-1134.2a", 0x09a4_18c2, b"017491bbcd0def695a23ab17b1e4fbd1fdf4d5d1"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136047-1136.2cd", 0xdad4_0e6d, b"a94bc1b5f0a5218e9e44cd32f2ca6268b48072c2"),
    ],
    ..RomSetDef::empty("720r1")
};

#[rustfmt::skip]
pub const SEVEN20G: RomSetDef = RomSetDef {
    parent: Some("720"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136047-3226.7lm", 0x472b_e9aa, b"4635df889d4e5b798074950ebb433c3f101a414d"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136047-2227.7mn", 0xc628_fcc9, b"ed8194e10a6d66216b4977be77a197f7f9918899"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136047-3228.6fh", 0x10bb_bce7, b"cc23c606151ae7a49eef051c8e0649230902e705"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136047-4231.6mn", 0xc291_88b0, b"8f9098719fb007298571ff6430bda4b757368f1c"),
        socket(CHARACTERS, 0x0_0000, 0x4000, Raw, "136047-1225.4t", 0x264e_da88, b"f0f5fe87741e0e17117085cf45f700090a02cb94"),
    ],
    ..RomSetDef::empty("720g")
};

#[rustfmt::skip]
pub const SEVEN20GR1: RomSetDef = RomSetDef {
    parent: Some("720"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136047-2226.7lm", 0xbbe9_0b2a, b"a7310b0d71db11f1fac0724b1f9aef425f50b691"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136047-2227.7mn", 0xc628_fcc9, b"ed8194e10a6d66216b4977be77a197f7f9918899"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136047-2228.6fh", 0xa115_aa94, b"226b62d3a5caa6ada774ae79f4a92e09bacee89b"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136047-3231.6mn", 0xb704_e865, b"6e1ae13056d182c535feac625fb102601b87adf5"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "136047-1134.2a", 0x09a4_18c2, b"017491bbcd0def695a23ab17b1e4fbd1fdf4d5d1"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136047-1136.2cd", 0xdad4_0e6d, b"a94bc1b5f0a5218e9e44cd32f2ca6268b48072c2"),
        socket(CHARACTERS, 0x0_0000, 0x4000, Raw, "136047-1225.4t", 0x264e_da88, b"f0f5fe87741e0e17117085cf45f700090a02cb94"),
    ],
    ..RomSetDef::empty("720gr1")
};

/// No EEPROM image is known for APB. The chip starts erased.
const APB_REGIONS: &[RomRegion] = &[
    region(MainCpu, 0x9_0000, 0),
    region(AudioCpu, 0x1_0000, 0),
    region(Graphics, 0x8_0000, 0),
    region(SPRITES, 0x10_0000, 0),
    region(CHARACTERS, 0x4000, 0),
    region(NvramDefault, 0x200, 0xff),
];

#[rustfmt::skip]
pub const APB: RomSetDef = RomSetDef {
    regions: APB_REGIONS,
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136051-2126.7l", 0x8edf_4726, b"48ee833c84808abe0eb8b7932abf082af09066da"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136051-2127.7n", 0xe2b2_aff2, b"bded098d56d68a95333eb68bc0c9629a2257aa16"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136051-7128.6f", 0xc085_04d2, b"91762807270b6294f676efb40a2a7deb3732f358"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136051-7129.6n", 0x79ad_b57f, b"c5a3bf4e3da221ebf05b7175f975d9564f0e8c32"),
        socket(MainCpu, 0x3_0000, 0x1_0000, Byte16Low, "136051-1130.6j", 0xf64c_752e, b"a0a7a0629b228ffd2a0c92725305b8d094484ddb"),
        socket(MainCpu, 0x3_0000, 0x1_0000, Byte16High, "136051-1131.6p", 0x0a50_6e04, b"98ff0de15632397e7371d8473b0174251b1ef9a1"),
        socket(MainCpu, 0x7_0000, 0x1_0000, Byte16Low, "136051-1132.6l", 0x6d0e_7a4e, b"75aae74571c50d36639d0ae69b0614e5aedeb6e3"),
        socket(MainCpu, 0x7_0000, 0x1_0000, Byte16High, "136051-1133.6s", 0xaf88_d429, b"432720afd4179d3df871226e0eb576d2ffde44c1"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "136051-5134.2a", 0x1c8b_deed, b"bbdbbb9a4903f98842d9a697410a2e3a2069284c"),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136051-5135.2bc", 0xed6a_db91, b"b1f1f0d1bda445a53de798fb6847c605afe53e3c"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136051-5136.2d", 0x341f_8486, b"4cea39c0d8551ce7193e51de341f7297a94b8d9b"),
        socket(Graphics, 0x0_0000, 0x8000, Raw, "136051-1118.6a", 0x9375_2c49, b"6b4ed2defab85ab4d4943bfdf43c04dd42cc2ec5"),
        socket(Graphics, 0x2_8000, 0x8000, Raw, "136051-1120.6bc", 0x0430_86f8, b"8920c8aab37d7b0ecfa17381c65cc00b9b99d4da"),
        more(Graphics, 0x0_8000, 0x8000),
        socket(Graphics, 0x3_0000, 0x8000, Raw, "136051-1122.7a", 0x5ee7_9481, b"82a0eee49cdfe08aeb8619bc7b83c915a8de95c7"),
        more(Graphics, 0x1_0000, 0x8000),
        socket(Graphics, 0x3_8000, 0x8000, Raw, "136051-1124.7bc", 0x2776_0395, b"5c6201743d973389f7ed13ec4253c2034ab23c62"),
        more(Graphics, 0x1_8000, 0x8000),
        socket(Graphics, 0x4_0000, 0x8000, Raw, "136051-1117.6cd", 0xcfc3_f8a3, b"7fed2a40c2ba28444c5f5470d0b7c86198469651"),
        socket(Graphics, 0x6_8000, 0x8000, Raw, "136051-1119.6de", 0x6885_0612, b"de899a0eb0b9fdbc96ccd3987d1dc942b54f2cc6"),
        more(Graphics, 0x4_8000, 0x8000),
        socket(Graphics, 0x7_0000, 0x8000, Raw, "136051-1121.7de", 0xc797_7062, b"3a2f8da5c4cd7693575ad13246c6dbb6e2f02131"),
        more(Graphics, 0x5_0000, 0x8000),
        socket(Graphics, 0x7_8000, 0x8000, Raw, "136051-1123.7cd", 0x3c96_c848, b"a90a0c14ee5d5cdf60a1d3ecd9984b74c31b9f36"),
        more(Graphics, 0x5_8000, 0x8000),
        socket(SPRITES, 0x2_0000, 0x8000, Raw, "136051-1105.6t", 0x9b78_a88e, b"d7dff7a72041ebb7ff4f56da74cc7eb4b71bc5cc"),
        more(SPRITES, 0x0_0000, 0x8000),
        socket(SPRITES, 0x2_8000, 0x8000, Raw, "136051-1106.6rs", 0x4787_ff58, b"35b276eb1ad1ce8b143485502430335c08aa9474"),
        more(SPRITES, 0x0_8000, 0x8000),
        socket(SPRITES, 0x3_0000, 0x8000, Raw, "136051-1107.6pr", 0x0e85_f2ac, b"f78769962b4d6f6b4eaac5b6ae8e08ff90ad55ac"),
        more(SPRITES, 0x1_0000, 0x8000),
        socket(SPRITES, 0x3_8000, 0x8000, Raw, "136051-1108.6n", 0x70ff_9308, b"c1cdc428058d5a6a9706431d4aa3d2ae81815d9c"),
        more(SPRITES, 0x1_8000, 0x8000),
        socket(SPRITES, 0x6_0000, 0x8000, Raw, "136051-1113.6m", 0x4a44_5356, b"0aa995bc1234c4b84b72c2e779968b1052cfa6e5"),
        more(SPRITES, 0x4_0000, 0x8000),
        socket(SPRITES, 0x6_8000, 0x8000, Raw, "136051-1114.6kl", 0xb9b2_7f3c, b"ef3378a2569ccf34360edf6ea1630bed2b83c438"),
        more(SPRITES, 0x4_8000, 0x8000),
        socket(SPRITES, 0x7_0000, 0x8000, Raw, "136051-1115.6jk", 0xa767_1dd8, b"faaa088b43f354ad5b5bcf96ed9eab54a2ad162e"),
        more(SPRITES, 0x5_0000, 0x8000),
        socket(SPRITES, 0x7_8000, 0x8000, Raw, "136051-1116.6h", 0x879f_c7de, b"4a5994898d546fa914d5eb6e5a1a9c4c2febea5a"),
        more(SPRITES, 0x5_8000, 0x8000),
        socket(SPRITES, 0xa_0000, 0x8000, Raw, "136051-1101.5t", 0x0ef1_3513, b"ee9c1088f203c607b10c9e7927c8c4a29d727726"),
        more(SPRITES, 0x8_0000, 0x8000),
        socket(SPRITES, 0xa_8000, 0x8000, Raw, "136051-1102.5rs", 0x401e_06fd, b"a0c3a90fd400d146b7b9cc12a8dfaa5db0e4426a"),
        more(SPRITES, 0x8_8000, 0x8000),
        socket(SPRITES, 0xb_0000, 0x8000, Raw, "136051-1103.5pr", 0x50d8_20e8, b"28473949570d402754737c6d38de2a096f804676"),
        more(SPRITES, 0x9_0000, 0x8000),
        socket(SPRITES, 0xb_8000, 0x8000, Raw, "136051-1104.5n", 0x912d_878f, b"87e0eb5910ec7042628378bcfd58d9b7beca690d"),
        more(SPRITES, 0x9_8000, 0x8000),
        socket(SPRITES, 0xe_0000, 0x8000, Raw, "136051-1109.5m", 0x6716_a408, b"cb05fa401456177170c32958dbcfec95667944cd"),
        more(SPRITES, 0xc_0000, 0x8000),
        socket(SPRITES, 0xe_8000, 0x8000, Raw, "136051-1110.5kl", 0x7e18_4981, b"475b5c3224ee2e5b5330cc2b4ad018b6bcf0abd5"),
        more(SPRITES, 0xc_8000, 0x8000),
        socket(SPRITES, 0xf_0000, 0x8000, Raw, "136051-1111.5jk", 0x353a_14fd, b"6464b089395ce52f26a604357a4783fe5c673362"),
        more(SPRITES, 0xd_0000, 0x8000),
        socket(SPRITES, 0xf_8000, 0x8000, Raw, "136051-1112.5h", 0x3af7_c50f, b"e100ec8a8aee643d3175a8f54cc7e9266cf50e42"),
        more(SPRITES, 0xd_8000, 0x8000),
        socket(CHARACTERS, 0x0_0000, 0x4000, Raw, "136051-1125.4t", 0x05a0_341c, b"90b96e0645a01939c681a7a5fe5d236f3dfc71b7"),
    ],
    ..RomSetDef::empty("apb")
};

#[rustfmt::skip]
pub const APB6: RomSetDef = RomSetDef {
    parent: Some("apb"),
    entries: &[
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136051-6128.6f", 0xc852_959d, b"1bc5c3130ad5c9eae40646db25a038f93a802822"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136051-6129.6n", 0xb5d1_d8eb, b"eb53d7272dd5f18f8fa3e484f957b68901009973"),
    ],
    ..RomSetDef::empty("apb6")
};

#[rustfmt::skip]
pub const APB5: RomSetDef = RomSetDef {
    parent: Some("apb"),
    entries: &[
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136051-5128.6f", 0x4b4f_f365, b"89b203c03501a8762b24baa7dc911eaa76e259b3"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136051-5129.6n", 0x059a_b792, b"9712efc5a19b8bef6fc5f8befce284e63537a3ce"),
    ],
    ..RomSetDef::empty("apb5")
};

#[rustfmt::skip]
pub const APB4: RomSetDef = RomSetDef {
    parent: Some("apb"),
    entries: &[
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136051-4128.6f", 0x4600_9f6b, b"344cbb6cc5c1ad5c1aec26ca12cafaf73305d801"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136051-4129.6n", 0xe8ca_47e2, b"16d705e55a373d6e88792881ffa01e084faf58a9"),
    ],
    ..RomSetDef::empty("apb4")
};

#[rustfmt::skip]
pub const APB3: RomSetDef = RomSetDef {
    parent: Some("apb"),
    entries: &[
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136051-3128.6f", 0xcbdb_fb42, b"2ae94264122d20903e760225468929396a7c855c"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136051-3129.6n", 0x14d1_cc8d, b"1df1d6d3af9a8ef46ea22a0a22748ebb248361f0"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "136051-1134.2a", 0xa657_48b9, b"20d51300382543f09e47bee7273b9074e5a4618a"),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136051-1135.2bc", 0xe969_2cea, b"2b2d9638e012d326777e2e730e28cbacea6d9a72"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136051-1136.2d", 0x92fc_7657, b"cfda3a191a5f7ee4157f9d226bcf3dd601cabee1"),
    ],
    ..RomSetDef::empty("apb3")
};

#[rustfmt::skip]
pub const APB2: RomSetDef = RomSetDef {
    parent: Some("apb"),
    entries: &[
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136051-2128.6f", 0x61a8_1436, b"d4b964e4b1a801c9b4ed984d8b20a988d3a1f485"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136051-2129.6n", 0x2450_0ed6, b"3b73f4567d5b8430766df01f7ac65f1f1fb5dc1a"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "136051-1134.2a", 0xa657_48b9, b"20d51300382543f09e47bee7273b9074e5a4618a"),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136051-1135.2bc", 0xe969_2cea, b"2b2d9638e012d326777e2e730e28cbacea6d9a72"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136051-1136.2d", 0x92fc_7657, b"cfda3a191a5f7ee4157f9d226bcf3dd601cabee1"),
    ],
    ..RomSetDef::empty("apb2")
};

#[rustfmt::skip]
pub const APB1: RomSetDef = RomSetDef {
    parent: Some("apb"),
    entries: &[
        socket(MainCpu, 0x0_8000, 0x4000, Byte16Low, "136051-1126.7l", 0xd385_994c, b"647ceccc4b434fca5a58e64193a369defc3d9c49"),
        socket(MainCpu, 0x0_8000, 0x4000, Byte16High, "136051-1127.7n", 0x9b40_b0b4, b"e23885e66ce2ad437db6e02313d2db11f3498bba"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136051-1128.6f", 0x8d5d_9f4a, b"96dcbd034f431dfad424331e0854a0c418988055"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136051-1129.6n", 0x2948_cef0, b"74f06b548bdf11ce24b105e95f1ad63ece61e17f"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "136051-1134.2a", 0xa657_48b9, b"20d51300382543f09e47bee7273b9074e5a4618a"),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136051-1135.2bc", 0xe969_2cea, b"2b2d9638e012d326777e2e730e28cbacea6d9a72"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136051-1136.2d", 0x92fc_7657, b"cfda3a191a5f7ee4157f9d226bcf3dd601cabee1"),
    ],
    ..RomSetDef::empty("apb1")
};

#[rustfmt::skip]
pub const APBG: RomSetDef = RomSetDef {
    parent: Some("apb"),
    entries: &[
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136051-1228.6f", 0x4478_1913, b"46659edbbbe664a22d3dbef63a62757d87403365"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136051-1229.6n", 0xf18a_fffd, b"3f34b2a1fa738fcbc45ac7873f98c8a0f34832d3"),
        socket(AudioCpu, 0x0_4000, 0x4000, Raw, "136051-4134.2a", 0x45e0_3b0e, b"d58f5e1095fd6a7c0253fcc9f0e55812c1677387"),
        socket(AudioCpu, 0x0_8000, 0x4000, Raw, "136051-4135.2bc", 0xb4ca_24b2, b"86461da310b334f6b32c0e079de6852792284cc6"),
        socket(AudioCpu, 0x0_c000, 0x4000, Raw, "136051-4136.2d", 0x11ef_aabf, b"76446b09bf7cacd713ab88d58793460c9d1a8b9b"),
    ],
    ..RomSetDef::empty("apbg")
};

#[rustfmt::skip]
pub const APBF: RomSetDef = RomSetDef {
    parent: Some("apb"),
    entries: &[
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16Low, "136051-1628.6f", 0x075e_9a18, b"48376a51210f5967b355ea2ed83e967ac28de455"),
        socket(MainCpu, 0x1_0000, 0x1_0000, Byte16High, "136051-1629.6n", 0x8951_514a, b"d5aaf7543adba2298f1faf25e57e144829e93b5d"),
    ],
    ..RomSetDef::empty("apbf")
};

/// Original programs of this project, see the driver.
#[rustfmt::skip]
pub const DIAGNOSTIC: RomSetDef = RomSetDef {
    regions: PAPERBOY_REGIONS,
    entries: &[
        socket(MainCpu, 0x0_8000, 0x0004, Raw, "boot", 0x1316_eb15, b"bc6ec46d73ccd5ebfc2ba2d826a0630742235db7"),
        socket(MainCpu, 0x0_8180, 0x0052, Raw, "main", 0x2790_b9df, b"dd666f34a79828e5b84e28a8f7dd2d450d4e470d"),
        socket(AudioCpu, 0x0_f000, 0x0017, Raw, "sound", 0x5bbd_bdf5, b"5f562713904820727ff3670359dd81d7da111f76"),
        socket(AudioCpu, 0x0_fffa, 0x0006, Raw, "vectors", 0x4766_e7ea, b"04889c5df57b53f59a3adafd2cf6ee0ebb7871e7"),
    ],
    ..RomSetDef::empty("atarisy2_diag")
};

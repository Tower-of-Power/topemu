// SPDX-License-Identifier: MPL-2.0
//! Atari System 2 sets. Socket facts only, single-source, MAME
//! 7b4d4c14e943847628522d5b9ea053600ac4faf1, src/mame/atari/atarisy2.cpp:
//! 1315-1440 (sockets) and 3271-3330 (small program ROMs).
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

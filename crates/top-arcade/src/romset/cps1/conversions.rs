// SPDX-License-Identifier: MPL-2.0
//! S9263B program and graphics socket populations.
//!
//! ## Overview and address map
//! All sizes are physical. A 16-bit program bus feeds the 68000, four
//! parallel word lanes supply graphics and the Z80 and OKI have byte buses.
//!
//! ## Behaviour and quirks
//! 1. Hyper Fighting has three byte-swapped word sockets. Rainbow has two
//!    straight word sockets followed by the swapped CE tail. M4 and M5
//!    use a byte pair for the first MiB. M7 splits that pair at 080000.
//!    These five share the CE graphics and sound signatures. \[1]
//! 2. YYC and Xiang Long have a second, smaller pair at 100000. Only
//!    YYC repeats it at 140000. No device drives the gap on Xiang Long
//!    or M6 in this model. \[2]
//! 3. On M6 each graphics ROM drives two word lanes in succession. Four
//!    byte sockets take precedence over the first 512 KiB of the last
//!    bank, with their halves in opposite lane groups. Its two sound
//!    sockets replace the CE population. \[3]
//!
//! ## Known unknowns
//! U-5605 covers the separate M6 conversion ROM.
//!
//! ## References
//! Single-source inventory facts from MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//! src/mame/capcom/
//! - \[1] cps1.cpp:10016-10044,10523-10551,11220-11277,11319-11348,12636-12665.
//! - \[2] cps1.cpp:11483-11545.
//! - \[3] cps1.cpp:11278-11317.

use super::{
    AudioCpu, Graphics, LoadOp, MainCpu, RegionId, RomEntry, RomRegion, RomSetDef, SF2CE, Samples,
    socket,
};

use LoadOp::{Byte16High, Byte16Low, Continue, Group, Raw, Reload, Word16Swap};

const fn chip(
    region: RegionId,
    offset: usize,
    length: usize,
    op: LoadOp,
    name: &'static str,
    crc32: u32,
    sha1: &[u8; 40],
) -> RomEntry {
    RomEntry {
        offset,
        op,
        ..socket(region, offset, length, name, crc32, sha1)
    }
}

// A different number of byte lanes can span the same program range.
// Share the physical CE sockets without inheriting any displaced words.
const fn population<const N: usize>(program: &[RomEntry]) -> [RomEntry; N] {
    assert!(N == program.len() + 15);
    let mut sockets = [SF2CE.entries[0]; N];
    let mut i = 0;
    while i < N {
        sockets[i] = if i < program.len() {
            program[i]
        } else {
            SF2CE.entries[3 + i - program.len()]
        };
        i += 1;
    }
    sockets
}

const fn conversion(name: &'static str, entries: &'static [RomEntry]) -> RomSetDef {
    RomSetDef {
        archive_parent: Some("sf2ce"),
        regions: SF2CE.regions,
        entries,
        ..RomSetDef::empty(name)
    }
}

const TAIL: RomEntry = RomEntry {
    name: "s92_21a.bin",
    ..SF2CE.entries[2]
};

#[rustfmt::skip]
const HF: [RomEntry; 18] = population(&[
    chip(MainCpu, 0, 0x8_0000, Word16Swap, "s2te_23.8f", 0x2dd7_2514, b"4411353c389669299c27ac183c7e1caa3d4cec90"), // 12638
    chip(MainCpu, 0x8_0000, 0x8_0000, Word16Swap, "s2te_22.7f", 0xaea6_e035, b"ce5fe961b2c1c95d231d1235bfc03b47de489f2a"), // 12639
    chip(MainCpu, 0x10_0000, 0x8_0000, Word16Swap, "s2te_21.6f", 0xfd20_0288, b"3817b67ab77c7b3d4a573a63f18671bea6905e26"), // 12640
]);

// Hyper Fighting has its own standalone distribution. The CE archive
// is also a source for the shared sockets in a split collection.
pub const SF2HF: RomSetDef = conversion("sf2hf", &HF);

#[rustfmt::skip]
const SF2RB_SOCKETS: [RomEntry; 18] = population(&[
    chip(MainCpu, 0, 0x8_0000, Raw, "sf2d__23.rom", 0x4505_32b0, b"14d5ff44ce97247ef4c42147157856d16c5fb4b8"), // 10525
    chip(MainCpu, 0x8_0000, 0x8_0000, Raw, "sf2d__22.rom", 0xfe9d_9cf5, b"91afb25d8c0fd1a721f982cebf8fdf563fe11760"), // 10526
    TAIL,
]);
pub const SF2RB: RomSetDef = conversion("sf2rb", &SF2RB_SOCKETS);

#[rustfmt::skip]
const SF2M4_SOCKETS: [RomEntry; 18] = population(&[
    chip(MainCpu, 0, 0x8_0000, Byte16Low, "u222ne", 0x7133_489e, b"036ef100c64c6e912c911340b32eea0da0b6f6d9"), // 11222
    chip(MainCpu, 0, 0x8_0000, Byte16High, "u196ne", 0xb07a_4f90, b"7a4a800bddc43cfa60f9097723b44a05c9d290ae"), // 11223
    TAIL,
]);
pub const SF2M4: RomSetDef = conversion("sf2m4", &SF2M4_SOCKETS);

#[rustfmt::skip]
const SF2M5_SOCKETS: [RomEntry; 18] = population(&[
    chip(MainCpu, 0, 0x8_0000, Byte16Low, "u222", 0x0399_1fba, b"6c42bf15248640fdb3e98fb01b0a870649deb410"), // 11251
    chip(MainCpu, 0, 0x8_0000, Byte16High, "u196", 0x39f1_5a1e, b"901c4fea76bf5bff7330ed07ffde54cdccdaa680"), // 11252
    TAIL,
]);
pub const SF2M5: RomSetDef = conversion("sf2m5", &SF2M5_SOCKETS);

#[rustfmt::skip]
const SF2M7_SOCKETS: [RomEntry; 20] = population(&[
    chip(MainCpu, 0, 0x4_0000, Byte16Low, "u222-2i", 0x1ca7_adbd, b"45e9dc05766ad156edcfc9e59a9804f74f90dc68"), // 11321
    chip(MainCpu, 0, 0x4_0000, Byte16High, "u196-2i", 0xf758_408c, b"aac44a7287bb3b7ba35d68aff279e265dbd3f6d3"), // 11322
    chip(MainCpu, 0x8_0000, 0x4_0000, Byte16Low, "u222-2s", 0x720c_ea3e, b"ec4f22159d44a8abc40643b986b88a4f947d6aea"), // 11323
    chip(MainCpu, 0x8_0000, 0x4_0000, Byte16High, "u196-2s", 0x9932_832c, b"0da0f5ebab91b0759c5fc00902cfe4b12a856466"), // 11324
    TAIL,
]);
pub const SF2M7: RomSetDef = conversion("sf2m7", &SF2M7_SOCKETS);

#[rustfmt::skip]
const SF2KORYU_SOCKETS: [RomEntry; 19] = population(&[
    chip(MainCpu, 0, 0x8_0000, Byte16Low, "u222.rom", 0x9236_a79a, b"39c47b0b0ca2f5f569ff07ebb91040b95d0cb43b"), // 11517
    chip(MainCpu, 0, 0x8_0000, Byte16High, "u196.rom", 0xb23a_869d, b"24247d412f20d069919cc8a7fff208af3f7aa1d2"), // 11518
    chip(MainCpu, 0x10_0000, 0x2_0000, Byte16Low, "u221.rom", 0x64e6_e091, b"32ec05db955e538d4ada26d19ee50926f74b684f"), // 11519
    chip(MainCpu, 0x10_0000, 0x2_0000, Byte16High, "u195.rom", 0xc95e_4443, b"28417dee9ccdfa65b0f4a92aa29b90279fe8cd85"), // 11520
]);
pub const SF2KORYU: RomSetDef = conversion("sf2koryu", &SF2KORYU_SOCKETS);

const fn segment(offset: usize, op: LoadOp, length: usize, region: RegionId) -> RomEntry {
    RomEntry {
        offset,
        region,
        length,
        name: "",
        crc32: 0,
        sha1: [0; 20],
        op,
        flags: super::RomFlags::NONE,
    }
}

const MIRROR: RomEntry = segment(0x14_0000, Reload, 0x2_0000, MainCpu);

#[rustfmt::skip]
const SF2YYC_SOCKETS: [RomEntry; 21] = population(&[
    chip(MainCpu, 0, 0x8_0000, Byte16Low, "b12.rom", 0x8f74_2fd5, b"a78a00e686856481011d8b5f5e60ed18197a5225"), // 11485
    chip(MainCpu, 0, 0x8_0000, Byte16High, "b14.rom", 0x8831_ec7f, b"0293ff189cbacf90098e734fb31fcbf3c3165e6b"), // 11486
    chip(MainCpu, 0x10_0000, 0x2_0000, Byte16Low, "b11.rom", 0x94a4_6525, b"2712b979ce2bfd87e74da3369e0fceaae2a0654c"), // 11487
    MIRROR,
    chip(MainCpu, 0x10_0000, 0x2_0000, Byte16High, "b13.rom", 0x8fb3_dd47, b"ebf30ad7ae60eeda446e23bd74f6e2d98dde4158"), // 11489
    MIRROR,
]);
pub const SF2YYC: RomSetDef = conversion("sf2yyc", &SF2YYC_SOCKETS);

const WORD: LoadOp = Group { width: 2, skip: 6 };
const BYTE: LoadOp = Group { width: 1, skip: 7 };
const CONVERTER: RegionId = RegionId::Other(133);

#[rustfmt::skip]
const M6: &[RomEntry] = &[
    chip(MainCpu, 0, 0x8_0000, Byte16Low, "27c040.u222", 0x0a36_92be, b"7b937b7b0130e460b5f12188b19f464c55b507c9"), // 11280
    chip(MainCpu, 0, 0x8_0000, Byte16High, "27c040.u196", 0x8045_4da7, b"64f6dba14d342c9933ce632aa7ca126b34b4ee8b"), // 11281
    chip(MainCpu, 0x10_0000, 0x2_0000, Byte16Low, "27c010.u221", 0x8226_c11c, b"9588bd64e338901394805aca8a234f880674dc60"), // 11282
    chip(MainCpu, 0x10_0000, 0x2_0000, Byte16High, "27c010.u195", 0x924c_6ce2, b"676a912652bd75da5087f0c7eae047b7681a993c"), // 11283
    chip(AudioCpu, 0, 0x1_0000, Raw, "sound.u191", 0xa482_3a1b, b"7b6bf59dfd578bfbbdb64c27988796783442d659"), // 11312
    chip(Samples, 0, 0x4_0000, Raw, "voice.u210", 0x6cff_fb11, b"995526183ffd35f92e9096500a3fe6237faaa2dd"), // 11316
    chip(CONVERTER, 0, 0x1_0000, Raw, "conv.u133", 0x13ea_1c44, b"5b05fe4c3920e33d94fac5f59e09ff14b3e427fe"), // 11309
    chip(Graphics, 0, 0x8_0000, WORD, "ycecmkr001.u70", 0xa258_de13, b"2e477948c4c8a2fb7cfdc4a739766bc4a4e01c49"), // 11286
    segment(4, Continue, 0x8_0000, Graphics),
    chip(Graphics, 2, 0x8_0000, WORD, "ycecmkr003.u69", 0xc781_bf87, b"034baa9807c2ce8dc800200963a38cd9262b21fb"), // 11288
    segment(6, Continue, 0x8_0000, Graphics),
    chip(Graphics, 0x20_0000, 0x8_0000, WORD, "ycecmkr002.u68", 0x5726_cab8, b"0b2243a9a7184d53d42ddab7a8c51b63001c2f56"), // 11290
    segment(0x20_0004, Continue, 0x8_0000, Graphics),
    chip(Graphics, 0x20_0002, 0x8_0000, WORD, "ycecdwc011.u64", 0xbc90_c12f, b"ecdb776239b22bd56b7c3a87c9e561f650a4dfea"), // 11292
    segment(0x20_0006, Continue, 0x8_0000, Graphics),
    chip(Graphics, 0x40_0000, 0x8_0000, WORD, "ycecdwc012.u19", 0x1876_67cc, b"fae65bf23f49a32903fda8080659ccf8d42b911f"), // 11294
    segment(0x40_0004, Continue, 0x8_0000, Graphics),
    chip(Graphics, 0x40_0002, 0x8_0000, WORD, "ycecdwc013.u18", 0x5b58_5071, b"ad3371b1ba0441c67d9fcbb23b09464710e4e28a"), // 11296
    segment(0x40_0006, Continue, 0x8_0000, Graphics),
    chip(Graphics, 0x40_0004, 0x1_0000, BYTE, "grp1.u31", 0x6de4_4671, b"dc6abba639e0c27033e391c7438d88dc89a93351"), // 11299
    segment(0x40_0000, Continue, 0x1_0000, Graphics),
    chip(Graphics, 0x40_0005, 0x1_0000, BYTE, "grp2.u30", 0xbf0c_d819, b"f04a098fce07949277268327871c5e5520e3bb3c"), // 11303
    segment(0x40_0001, Continue, 0x1_0000, Graphics),
    chip(Graphics, 0x40_0006, 0x1_0000, BYTE, "grp3.u29", 0xe8f1_4362, b"a20eb75e322011e2a8d8bf2acebe713bef3d3941"), // 11301
    segment(0x40_0002, Continue, 0x1_0000, Graphics),
    chip(Graphics, 0x40_0007, 0x1_0000, BYTE, "grp4.u28", 0x76f9_f91f, b"58a34062d2c8378558a7f1629140330279af9a43"), // 11305
    segment(0x40_0003, Continue, 0x1_0000, Graphics),
];

pub const SF2M6: RomSetDef = RomSetDef {
    regions: &[
        SF2CE.regions[0],
        SF2CE.regions[1],
        SF2CE.regions[2],
        SF2CE.regions[3],
        RomRegion {
            id: CONVERTER,
            length: 0x1_0000,
            erased: 0xff,
        },
    ],
    ..conversion("sf2m6", M6)
};

// SPDX-License-Identifier: MPL-2.0
//! Psikyo SH-2 cabinets. Socket facts only, single-source, MAME mame0289,
//! src/mame/psikyo/psikyosh.cpp, the `s1945ii` definition. See
//! docs/research/psikyo-sh2/README.md.
//!
//! The program sockets U17 and U18 supply the high and low halfword of each
//! long and hold their bytes swapped. Each pair of graphics sockets supplies
//! alternate halfwords. The factory EEPROM image is part of the set.

use alloc::vec::Vec;

use super::{LoadOp, RegionId, RomEntry, RomFlags, RomRegion, RomSetDef, sha1};
use RegionId::{Graphics, MainCpu, NvramDefault, Samples};

const fn region(id: RegionId, length: usize, erased: u8) -> RomRegion {
    RomRegion { id, length, erased }
}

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

const PAIR: LoadOp = LoadOp::Group { width: 2, skip: 2 };

/// Strikers 1945 II on PS3-V1.
#[rustfmt::skip]
pub const S1945II: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 0x200_0000, 0xff),
        region(Samples, 0x40_0000, 0xff),
        region(NvramDefault, 0x100, 0xff),
    ],
    entries: &[
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(0), "1_prog_h.u17", 0x4c0f_e85e, b"74f810a1c3e9d629c8b190f68d73ce07b11f77b7"),
        socket(MainCpu, 0, 0x8_0000, LoadOp::Word32Swap(2), "2_prog_l.u18", 0x20a9_11b8, b"82ba7b93bd621fc45a4dc2722752077b59a0a233"),
        socket(Graphics, 0x000_0000, 0x40_0000, PAIR, "0l.u4", 0xbfac_f98d, b"19954f12881e6e95e808bd1f2c2f5a425786727f"),
        socket(Graphics, 0x000_0002, 0x40_0000, PAIR, "0h.u13", 0x1266_f67c, b"cf93423a827aa92aa54afbbecf8509d2590edc9b"),
        socket(Graphics, 0x080_0000, 0x40_0000, PAIR, "1l.u3", 0x2d33_32c9, b"f2e54100a48061bfd589e8765f59ca051176a38b"),
        socket(Graphics, 0x080_0002, 0x40_0000, PAIR, "1h.u12", 0x27b3_2c3e, b"17a80b3c919d8a282169c019ede8a22d2079c018"),
        socket(Graphics, 0x100_0000, 0x40_0000, PAIR, "2l.u2", 0x91ba_6d23, b"fd016a90204b2de43bb709971f7cd891f839de1a"),
        socket(Graphics, 0x100_0002, 0x40_0000, PAIR, "2h.u20", 0xfabf_4334, b"f8ec43e083b674700f532575f0d067bd49c5aaf7"),
        socket(Graphics, 0x180_0000, 0x40_0000, PAIR, "3l.u1", 0xa6c3_704e, b"cb9881e4235cc8e4bcca4c6ccbd8d8d8634e3624"),
        socket(Graphics, 0x180_0002, 0x40_0000, PAIR, "3h.u19", 0x4cd3_ca70, b"5b0a6ea4fe0e821cebe6e840596f648e24dded51"),
        socket(Samples, 0, 0x40_0000, LoadOp::Raw, "sound.u32", 0xba68_0ca7, b"b645896e297aad426784aa656bff738e1b33c2a2"),
        socket(NvramDefault, 0, 0x100, LoadOp::Raw, "eeprom-s1945ii.bin", 0x7ac3_8846, b"c5f4b05a94211f3c96b8c472adbe634f2e77d753"),
    ],
    ..RomSetDef::empty("s1945ii")
};

/// A synthetic set for tests without media. Its only member is
/// [`diagnostic_program`]. The one tile has pen 1 on each dot.
pub const DIAGNOSTIC: RomSetDef = RomSetDef {
    regions: &[
        region(MainCpu, 0x10_0000, 0xff),
        region(Graphics, 128, 0x11),
        region(Samples, 4, 0),
        region(NvramDefault, 0x100, 0xa5),
    ],
    entries: &[socket(
        MainCpu,
        0,
        DIAGNOSTIC_LEN,
        LoadOp::Raw,
        "program",
        0x3aab_538a,
        b"5bdadc4609d97c4c621bb9a68dd9a16a01b414d7",
    )],
    ..RomSetDef::empty("psikyo_sh2_diag")
};

const DIAGNOSTIC_LEN: usize = 0x500;

/// Build the program of [`DIAGNOSTIC`].
///
/// It shows a square of 16 dots at the corner where the scan starts and
/// writes 5A to cell 5 of the EEPROM. After that it copies both longs of
/// the input port to the start of work RAM over and over. The first one is
/// also the colour of the square: red is player 1, green is player 2.
#[must_use]
pub fn diagnostic_program() -> Vec<u8> {
    const SERIAL: u32 = 0x0580_0004;
    let mut image = Vec::new();
    for long in [0x100_u32, 0x0610_0000, 0x100, 0x0610_0000] {
        image.extend(long.to_be_bytes());
    }
    image.resize(0x100, 0);
    let code: [u16; 31] = [
        // R8 to R11: table, input port, work RAM and colour of pen 1.
        0xd803, 0xd904, 0xda04, 0xdb05, 0xa00a, 9, 9, 9, // constants follow
        0, 0x200, 0x0580, 0, 0x0600, 0, 0x0304, 4, //
        // Store the longs of the table until an address is 0.
        0x6186, 0x2118, 0x8904, 0x6086, 0x2102, 0xaff9, 9, 9, //
        // Copy the port.
        0x6292, 0x2a22, 0x2b22, 0x5391, 0x1a31, 0xaff9, 9,
    ];
    image.extend(code.into_iter().flat_map(u16::to_be_bytes));
    image.resize(0x200, 0);

    let mut store = |address: u32, value: u32| {
        image.extend(address.to_be_bytes());
        image.extend(value.to_be_bytes());
    };
    for (address, value) in [
        // Widths and waits of the bus.
        (0xffff_ffe0, 0xa55a_0362),
        (0xffff_ffe4, 0xa55a_00d8),
        (0xffff_ffe8, 0xa55a_157f),
        (0xffff_ffec, 0xa55a_8458),
        // Object 0 at 0, 0 is the whole list and has its full size.
        (0x0300_0000, 0),
        (0x0300_0004, 0),
        (0x0300_0008, 0),
        (0x0300_3800, 0x4000_0000),
        (0x0305_0000, 0x0400_0400),
        (0x0305_ffe8, 0x0246_0007),
        (0x0305_fffc, 0x0800_0000),
    ] {
        store(address, value);
    }
    // Enable writes, then write the cell. Pins are select, clock and data.
    for (bits, count) in [(1 << 11 | 0x180, 12), (5 << 17 | 5 << 8 | 0x5a, 20)] {
        store(SERIAL, 0);
        for bit in (0..count).rev() {
            let pins: u32 = 0x80 | ((bits >> bit) & 1) << 5;
            store(SERIAL, pins << 24);
            store(SERIAL, (pins | 0x40) << 24);
        }
        store(SERIAL, 0x80 << 24);
        store(SERIAL, 0);
    }
    store(SERIAL, 0x80 << 24);
    image.resize(DIAGNOSTIC_LEN, 0);
    image
}

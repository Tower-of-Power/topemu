// SPDX-License-Identifier: MPL-2.0
//! CP System II socket inventories. The diagnostic has its own program,
//! device and sample identities. It cannot supply any production socket.
//!
//! ## Socket map and quirks
//! 1. Program and samples use swapped words. The Z80 socket skips a
//!    32 KiB window before the banked area. The hole reads high.
//! 2. A small Scroll 1 pattern uses both word and byte lanes. Fill the
//!    unused lower graphics banks before loading the tile.
//! 3. The whole sound device participates in identity, including padding.
//!
//! ## Known unknowns
//! U-5641 covers unmapped reads on production boards.
//!
//! ## References
//! - docs/research/cps2/README.md:465-505 and plan.md:94-133.
//! - Single-source socket geometry, MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps2.cpp:6488-6515,7115-7140,8632-8666.

mod inventory;
pub use inventory::*;

use super::{
    LoadOp, LoadedRegions, RegionId, RomEntry, RomError, RomFlags, RomRegion, RomSetDef,
    assemble_regions, region_digest,
};
use crate::DriverRegistry;
use RegionId::{AudioCpu, Graphics, MainCpu, Samples};
use alloc::{vec, vec::Vec};

pub const DEVICE: RegionId = RegionId::Other(1);
const TILE: usize = 0x80_0000;
const DEVICE_LEN: usize = 0x6000;
const DIGEST: [u8; 32] = [
    0xea, 0xc3, 0x96, 0x55, 0x2d, 0x39, 0xdd, 0x89, 0x7b, 0x8d, 0xb3, 0x7b, 0x1c, 0xbf, 0xad, 0x1b,
    0x8a, 0x6e, 0x87, 0x2b, 0x86, 0x30, 0xf8, 0x8a, 0xe2, 0xfa, 0xd4, 0x5c, 0xc7, 0x81, 0xed, 0x23,
];

/// Only the exact project diagnostic can select the synthetic board.
/// Check the assembled bytes too, as callers can edit the public digest.
#[must_use]
pub fn is_diagnostic(regions: &LoadedRegions) -> bool {
    regions.digest == DIGEST && region_digest(&regions.regions, &[]) == DIGEST
}

const EMPTY: RomEntry = RomEntry {
    name: "",
    region: Graphics,
    offset: 0,
    length: 0,
    op: LoadOp::Raw,
    flags: RomFlags::NONE,
    sha1: [0; 20],
    crc32: 0,
};

pub const TEST_DEVICE: RomSetDef = RomSetDef {
    regions: &[RomRegion {
        id: DEVICE,
        length: DEVICE_LEN,
        erased: 0,
    }],
    entries: &[RomEntry {
        name: "dsp",
        region: DEVICE,
        length: DEVICE_LEN,
        sha1: [
            0x74, 0xe4, 0x65, 0xe6, 0x65, 0x7a, 0x96, 0x7b, 0x8a, 0x77, 0x52, 0x70, 0x82, 0x0b,
            0xe5, 0x58, 0xaa, 0x24, 0xf0, 0xda,
        ],
        crc32: 0xb0cb_4a7e,
        ..EMPTY
    }],
    ..RomSetDef::empty("cps2_test_dsp")
};

const BANKS: RomEntry = RomEntry {
    region: AudioCpu,
    offset: 0x1_0000,
    length: 0x1_8000,
    op: LoadOp::Continue,
    ..EMPTY
};
const WORD: RomEntry = RomEntry {
    length: 64,
    op: LoadOp::Group { width: 2, skip: 6 },
    ..EMPTY
};
const BYTE: RomEntry = RomEntry {
    length: 32,
    op: LoadOp::Group { width: 1, skip: 7 },
    ..EMPTY
};

pub static DIAGNOSTIC: RomSetDef = RomSetDef {
    device_sets: &[TEST_DEVICE.set_name],
    regions: &[
        RomRegion {
            id: MainCpu,
            length: 0x400,
            erased: 0xff,
        },
        RomRegion {
            id: Graphics,
            length: 0xa0_0000,
            erased: 0xff,
        },
        RomRegion {
            id: AudioCpu,
            length: 0x5_0000,
            erased: 0xff,
        },
        RomRegion {
            id: Samples,
            length: 0x2_0000,
            erased: 0xff,
        },
    ],
    entries: &[
        RomEntry {
            name: "main",
            region: MainCpu,
            length: 0x400,
            op: LoadOp::Word16Swap,
            sha1: [
                0x7c, 0x10, 0x45, 0x3d, 0x6d, 0x2a, 0x4b, 0x58, 0x4b, 0x24, 0xcc, 0x70, 0xaa, 0x52,
                0x9b, 0xd0, 0x9f, 0xdd, 0x7e, 0xd4,
            ],
            crc32: 0x45f0_33a7,
            ..EMPTY
        },
        RomEntry {
            name: "z80",
            region: AudioCpu,
            length: 0x8000,
            sha1: [
                0x63, 0xa3, 0x8e, 0x79, 0x51, 0x1f, 0x83, 0x78, 0xdf, 0xe2, 0xa3, 0x66, 0x26, 0x3e,
                0xe6, 0xb0, 0xc7, 0x52, 0xbd, 0xce,
            ],
            crc32: 0x0b3a_5b9d,
            ..EMPTY
        },
        BANKS,
        RomEntry {
            name: "pcm",
            region: Samples,
            length: 0x2_0000,
            op: LoadOp::Word16Swap,
            sha1: [
                0x2b, 0x8f, 0x57, 0x7a, 0x37, 0x71, 0x70, 0x5c, 0x3b, 0xdd, 0xef, 0xfd, 0x1d, 0x2f,
                0x8b, 0x83, 0xa1, 0x0e, 0x01, 0xa0,
            ],
            crc32: 0x00ac_2885,
            ..EMPTY
        },
        RomEntry {
            length: TILE,
            op: LoadOp::Fill(0),
            ..EMPTY
        },
        RomEntry {
            offset: TILE + 256,
            length: 0x20_0000 - 256,
            op: LoadOp::Fill(0),
            ..EMPTY
        },
        RomEntry {
            name: "g0",
            offset: TILE,
            sha1: [
                0x3e, 0x7b, 0x93, 0x28, 0xb1, 0x14, 0xe5, 0xa0, 0x6c, 0xbf, 0xc5, 0x7c, 0x72, 0x8f,
                0xb8, 0xef, 0xd9, 0x72, 0xf6, 0x78,
            ],
            crc32: 0xc027_2d04,
            ..WORD
        },
        RomEntry {
            name: "g2",
            offset: TILE + 2,
            sha1: [
                0xbe, 0xe9, 0xde, 0x33, 0x14, 0xeb, 0x4d, 0xe7, 0x90, 0x62, 0xcd, 0x13, 0x15, 0x67,
                0x45, 0x45, 0x3b, 0x2c, 0x52, 0x5b,
            ],
            crc32: 0x48be_9529,
            ..WORD
        },
        RomEntry {
            name: "g4",
            offset: TILE + 4,
            sha1: [
                0x92, 0x0e, 0x12, 0xc7, 0xb8, 0x50, 0xdb, 0xf8, 0x19, 0xbd, 0xb4, 0x18, 0x07, 0xe2,
                0xaa, 0x07, 0x36, 0x5a, 0xc6, 0xdf,
            ],
            crc32: 0xb76a_337b,
            ..WORD
        },
        RomEntry {
            name: "g6",
            offset: TILE + 6,
            sha1: [
                0x89, 0xd3, 0xac, 0x3f, 0x92, 0x9b, 0x20, 0x15, 0xe5, 0xce, 0xd0, 0x4d, 0xcd, 0xde,
                0xf7, 0xc5, 0x29, 0x92, 0xcf, 0x7d,
            ],
            crc32: 0x9f0c_01d0,
            ..BYTE
        },
        RomEntry {
            name: "g7",
            offset: TILE + 7,
            sha1: [
                0xb5, 0x72, 0x13, 0xf8, 0x77, 0x2b, 0x15, 0x61, 0xc3, 0x70, 0x83, 0xf8, 0xcf, 0x20,
                0x95, 0x30, 0x7e, 0x42, 0x10, 0xe5,
            ],
            crc32: 0x0264_bd38,
            ..BYTE
        },
    ],
    ..RomSetDef::empty("cps2_test")
};

fn words(bytes: &mut [u8], at: usize, code: &[u16]) {
    for (out, word) in bytes[at..].chunks_exact_mut(2).zip(code) {
        out.copy_from_slice(&word.to_le_bytes());
    }
}

fn members() -> Vec<(&'static str, Vec<u8>)> {
    let mut main = vec![0; 0x400];
    words(&mut main, 0, &[0xff, 0xfffc, 0, 0x100]);
    words(&mut main, 0x68, &[0, 0x180]);
    words(&mut main, 0x70, &[0, 0x190]);
    words(
        &mut main,
        0x100,
        &[
            0x46fc, 0x2000, // unmask interrupts
            0x13fc, 0x41, 0x61, 0x8001, // publish sequence
            0x0c39, 0x42, 0x61, 0x8003, 0x66f6, // wait for Z80
            0x33fc, 0x600d, 0xff, 0, // completion marker
            0x33fc, 0xf123, 0x91, 0, 0x33fc, 0xf456, 0x91, 2, // two pens
            0x33fc, 2, 0x80, 0x4170, 0x33fc, 0x9100, 0x80, 0x010a, // palette DMA
            0x33fc, 0x42, 0x80, 0x4166, // Scroll 1
            0x33fc, 0x60fe, 0xff, 0x100, 0x4ef9, 0xff, 0x100, // branch in work RAM
        ],
    );
    words(&mut main, 0x180, &[0x5279, 0xff, 2, 0x4e73]);
    words(&mut main, 0x190, &[0x5279, 0xff, 4, 0x4e73]);

    let mut z80 = vec![0xff; 0x2_0000];
    let routine = [
        0x31, 0xff, 0xff, 0xed, 0x56, // stack, interrupt mode 1
        0x3a, 0, 0xc0, 0xb7, 0x28, 0xfa, 0x3c, 0x32, 1, 0xc0, // reply
        0x3a, 0, 0x80, 0x32, 2, 0xc0, // bank 0
        0x3e, 0xf1, 0x32, 3, 0xd0, 0x3a, 0, 0x80, 0x32, 3, 0xc0, // bank 1
        0xfb, 0, 0x18, 0xfe,
    ];
    z80[..routine.len()].copy_from_slice(&routine);
    z80[0x38..0x3f].copy_from_slice(&[0x21, 4, 0xc0, 0x34, 0xfb, 0xed, 0x4d]);
    z80[0x8000] = 0x11;
    z80[0xc000] = 0x77;

    // DSP16A PIOC/SIOC active output. Change PSEL between serial writes.
    let mut dsp = vec![0; DEVICE_LEN];
    words(&mut dsp, 0, &[0x30c0; 96]);
    words(
        &mut dsp,
        0,
        &[0x51c0, 0x1000, 0x51d0, 4, 0x5180, 0x02e8, 0x51a0, 0x1234],
    );
    words(&mut dsp, 176, &[0x51e0, 7, 0x51a0, 0xfedc, 92]);

    let pcm = (0_u32..0x2_0000).map(|i| i.to_le_bytes()[0] ^ 1).collect();
    let mut files = vec![("main", main), ("z80", z80), ("pcm", pcm), ("dsp", dsp)];
    // First tile has alternating pens. Distinct second-tile bytes expose
    // misplaced or missing lanes even when the picture is unchanged.
    for (name, lane) in [("g0", 0_u8), ("g2", 2), ("g4", 4), ("g6", 6), ("g7", 7)] {
        let half = if lane < 6 { 32 } else { 16 };
        let mut bytes = vec![0; half * 2];
        if matches!(lane, 0 | 4) {
            for group in bytes[..half].chunks_exact_mut(4) {
                group[0] = 0x55;
            }
        }
        for (i, byte) in bytes.iter_mut().enumerate().skip(half) {
            *byte = 0x80 + lane + i.to_le_bytes()[0];
        }
        files.push((name, bytes));
    }
    files
}

fn assemble(
    registry: &DriverRegistry,
    set: &'static RomSetDef,
    files: &[(&str, Vec<u8>)],
) -> Result<LoadedRegions, RomError> {
    let source = files
        .iter()
        .map(|(name, bytes)| (*name, bytes.as_slice()))
        .collect::<Vec<_>>();
    assemble_regions(&registry.resolve(set)?, &source[..])
}

/// Build the original cabinet diagnostic with the ordinary socket loader.
///
/// # Errors
/// Returns a loader error if the registry lacks the test device or a
/// generated member no longer matches the declared recipe.
pub fn diagnostic_regions(registry: &DriverRegistry) -> Result<LoadedRegions, RomError> {
    assemble(registry, &DIAGNOSTIC, &members())
}

#[cfg(test)]
mod tests;

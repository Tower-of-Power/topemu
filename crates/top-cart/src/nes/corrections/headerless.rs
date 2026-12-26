// SPDX-License-Identifier: MPL-2.0
//! Raw NES cartridge layouts for #4488, in SHA-256 order.
//!
//! Source: paired members of the project's No-Intro NES Headered and
//! Headerless sets, measured 2026-12-26. Each raw file equalled the entire
//! declared PRG + CHR of its regular NES 2.0 counterpart, with no trainer
//! or trailing data. Identity and chip lengths are measured. Board fields
//! are single-source envelope claims, used only when the envelope is absent.
//! This sample covers standard controllers and the memory layouts below.
//! It is not a release census. Never identify by size or filename.
//!
//! Columns after the digest are mapper/submapper, PRG/CHR ROM KiB,
//! PRG RAM/NVRAM KiB, CHR RAM KiB, mirroring and timing. These rows have
//! no CHR NVRAM and the battery flag agrees with PRG NVRAM presence.
//! See `nes/container.rs:227-258,338-353` for the NES 2.0 field meanings.

use super::{Correction, Evidence, HardwareFields, HeaderlessLayout};
use crate::nes::{
    board::Mirroring::{self, Horizontal, Vertical},
    container::{
        Nametables,
        Timing::{self, MultiRegion, Ntsc, Pal},
    },
};

const fn digest(hex: &[u8; 64]) -> [u8; 32] {
    const fn digit(byte: u8) -> u8 {
        match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            _ => panic!("invalid SHA-256"),
        }
    }
    let mut bytes = [0; 32];
    let mut i = 0;
    while i < bytes.len() {
        bytes[i] = digit(hex[2 * i]) << 4 | digit(hex[2 * i + 1]);
        i += 1;
    }
    bytes
}

const fn layout(
    hash: &[u8; 64],
    (mapper, submapper): (u16, u8),
    (prg, chr): (usize, usize),
    (ram, nvram, chr_ram): (usize, usize, usize),
    mirroring: Mirroring,
    timing: Timing,
) -> Correction {
    Correction {
        payload_sha256: digest(hash),
        evidence: Evidence::BoardEvidence,
        tracking_issue: 4488,
        source: "Paired No-Intro NES 2.0 and raw payloads",
        reason: "Recover the missing envelope's board and chip split",
        fields: HardwareFields {
            timing: Some(timing),
            console: None,
            mapper: Some(mapper),
            submapper: Some(submapper),
            mirroring: Some(Nametables::Fixed(mirroring)),
            prg_ram_bytes: Some(ram * 1024),
            prg_nvram_bytes: Some(nvram * 1024),
            chr_ram_bytes: Some(chr_ram * 1024),
            chr_nvram_bytes: Some(0),
            battery: Some(nvram != 0),
            bus_conflicts: None,
            expansion_audio: None,
            default_expansion_device: Some(1),
        },
        headerless: Some(HeaderlessLayout {
            prg_bytes: prg * 1024,
            chr_bytes: chr * 1024,
        }),
    }
}

/// Layouts for raw images only. No row corrects a supplied header.
#[rustfmt::skip]
pub static HEADERLESS: &[Correction] = &[
    layout(b"07dd16464d769429c651bd203ac2e74c7aa5852824482ca8877959d643bc8689", (0, 0), ( 16,   8), (0, 0, 0), Vertical,   MultiRegion),
    layout(b"0a3459d0b8955bed9e9082ddad5cef63231599febfabafd59182c96174d5be1b", (1, 0), (128, 128), (0, 0, 0), Horizontal, Ntsc),
    layout(b"19d9d3691b62763b30582a33695728a354b2cdef1f2475d86807813597a66b5d", (0, 0), ( 32,   8), (0, 0, 0), Vertical,   Pal),
    layout(b"1aaacd13f3b4e39a1e44f898770f94234bf25472468fec96804459d97858d90f", (1, 0), (128, 128), (0, 0, 0), Horizontal, Ntsc),
    layout(b"1c11c09519822855b512dbbf69571c96a25cae95d55a0732b1e17a06eb31521a", (1, 0), (256,   0), (0, 8, 8), Horizontal, Ntsc),
    layout(b"1e68343fe73ee8b117b0323c061d6b4abe9dfb7592d56b263b737d2d03b9f807", (0, 0), ( 16,   8), (0, 0, 0), Horizontal, Pal),
    layout(b"2137d1621d29df50100f4d0fba3bafa0be56ccd0c832e44cd29dd7f0d75b374e", (2, 2), (128,   0), (0, 0, 8), Vertical,   Ntsc),
    layout(b"2508e4eada73f233b2df86af2248a370b2d40ec2de590c8886a8750ddfb5b79c", (1, 0), (128, 128), (0, 0, 0), Horizontal, Ntsc),
    layout(b"2e312fc327c1e569eccf14eee5a00c41f676c1492035d99af0873681da0f034d", (0, 0), ( 32,   8), (0, 0, 0), Vertical,   MultiRegion),
    layout(b"317094f03513a26a89dd8e5edd21b8bcbaacafe06d05c1415c914536cbf96f29", (0, 0), ( 16,   8), (0, 0, 0), Horizontal, Pal),
    layout(b"3493f7621d964af7a56c407718ef1d056c6c46d4e4c6b3c48364d58a1b97a06a", (4, 0), (128, 128), (0, 0, 0), Horizontal, Ntsc),
    layout(b"3f53c4ca4eac76bab217efac999888f085e79cf03df11b82ef2adf08f8048e3d", (0, 0), ( 32,   8), (0, 0, 0), Vertical,   Pal),
    layout(b"47dfae941b3c660be476bc28f199474b6c418431e3d493da4384a6aef3cc5016", (7, 2), (128,   0), (0, 0, 8), Horizontal, Ntsc),
    layout(b"56a169bb3a6101057fb278f2febd58cb1dbf056e5aaeb709c51a55ce4cfac20d", (1, 0), (128,  32), (0, 0, 0), Horizontal, Ntsc),
    layout(b"60e66e87098e68d466f554597cc81a05533e5e1d3b83b47de32995bc0d71660a", (0, 0), ( 32,   8), (0, 0, 0), Horizontal, Pal),
    layout(b"687963e7fd12834543da99c60a533fcdfedacd27f8a67c0c9c4007c1263a79b3", (0, 0), ( 32,   8), (0, 0, 0), Vertical,   Ntsc),
    layout(b"6b2004f30e7de67dfb86db7446f2204695a3a9b9b367bacf401dbf14bb1a74f2", (2, 2), (128,   0), (0, 0, 8), Vertical,   Ntsc),
    layout(b"745050dec23a692e1e759eb3e291f58ad7739fadb3a1308ec8d60085fefaec69", (1, 0), (128,   0), (8, 0, 8), Horizontal, Ntsc),
    layout(b"751d3bf4722ce117d8ab7ff78059f42206ead5299716d91d5ff27d3900d555ad", (2, 2), (128,   0), (0, 0, 8), Vertical,   Ntsc),
    layout(b"8471a6b7c7c7d6c7be0ee278778e2d25dc91462db22643395787eaaeb6e320c1", (3, 2), ( 16,  16), (0, 0, 0), Horizontal, Ntsc),
    layout(b"8ae9b624c08b86f6af41b5d58c328188c6df9c35868ae0763d75a22fbfb6c712", (2, 2), (128,   0), (0, 0, 8), Horizontal, Ntsc),
    layout(b"8d701bb3b3b714245182ebf5f889fbaa5a43eb04e2e070c33f7e1903656ef442", (0, 0), ( 32,   8), (0, 0, 0), Vertical,   Pal),
    layout(b"8db2cb94dc9caec681b13b66f26590e88229245fa592e5292d097e8599ee79e0", (3, 2), ( 32,  32), (0, 0, 0), Horizontal, Ntsc),
    layout(b"8e844d77da01f86ace52823f1f974c9230f09e6a6cbf33a07abfe9beeff00292", (0, 0), ( 32,   8), (0, 0, 0), Horizontal, MultiRegion),
    layout(b"94e0d73bfaa7dca6d117d8d6f92637ace17816bb37807152baa8978396fe8d46", (2, 2), (128,   0), (0, 0, 8), Vertical,   Ntsc),
    layout(b"a978de5d5f343eacb0a6f12427327ecbe9b2e9cf881569aec7b838bd44237d84", (2, 2), (128,   0), (0, 0, 8), Vertical,   Ntsc),
    layout(b"aa0f7f60a6cff1464375ccfda4ba3ca38ddb1ee44cdefee012873c0be9f06728", (2, 2), (128,   0), (0, 0, 8), Vertical,   Ntsc),
    layout(b"ad4abf18ea9cf3dcb1dd639cbb2a056615e1dc01bef5a42adb4ce0ccf281dc5d", (3, 2), ( 32,  32), (0, 0, 0), Horizontal, Pal),
    layout(b"b0e3b04d1281c6bf2fc0c17e3bc30ef18a5118345498470ce17d3d993f9470ae", (3, 2), ( 32,  32), (0, 0, 0), Vertical,   Pal),
    layout(b"bf22e6aff97bb44210987f5631c1667d4fa75ef79522e8c46dbb3b0f4877896b", (1, 0), (256, 128), (0, 0, 0), Horizontal, Ntsc),
    layout(b"d4bd5f9e2bbfafb624d67a77f4292b92bad183c9aa4728620aedf3201591f6d8", (0, 0), ( 16,   8), (0, 0, 0), Horizontal, Pal),
    layout(b"dae646e7b91a55bb9d7fc6a7cfe4890d81ae89e68f9ccf44438dca67d83cb1de", (0, 0), ( 32,   8), (0, 0, 0), Horizontal, Pal),
    layout(b"dc71dadc3f4eae03f26ac4afec8ef044e7874ad8fdee1567a9b9b9e2c112669e", (7, 2), (128,   0), (0, 0, 8), Horizontal, Ntsc),
    layout(b"e3a7e0b559b18e8e2fd6f2bf0fdadbf9094be63a01bac50e5505413e1d7697a4", (2, 2), (128,   0), (0, 0, 8), Vertical,   Ntsc),
    layout(b"e580f51b06217b102e56ec98fff7c4ebad5b925fa3a28042d67433cffa8c5cdc", (4, 0), (128, 256), (0, 0, 0), Horizontal, Ntsc),
    layout(b"f22944452be3259aac853258759f469e7d2e2447c6178f26cc7bd0e89945bc04", (0, 0), ( 16,   8), (0, 0, 0), Horizontal, MultiRegion),
    layout(b"f3ff0c50c05aa5d461c293e306e553152e63564cd09e80ae0b6dcfa97b07d073", (1, 0), (128, 128), (0, 0, 0), Horizontal, Ntsc),
    layout(b"f6c64a384f7b11ab72b862a5fc237ead5c15c72102fa13b62f50408259ad4bbe", (1, 5), ( 32,  16), (0, 0, 0), Horizontal, Pal),
    layout(b"fbf9426155adf3b8a57b9123760c88f2c61f33fb2f6c5b21c894d5d83dd19138", (2, 2), (128,   0), (0, 0, 8), Vertical,   Ntsc),
    #[cfg(test)]
    Correction {
        source: "Synthetic split PRG and CHR fixture",
        ..layout(b"54208edb360b012df7f51a72f9804a39364af107669b29150191a0e3087a26ba", (0, 0), (32, 8), (0, 0, 0), Vertical, Pal)
    },
];

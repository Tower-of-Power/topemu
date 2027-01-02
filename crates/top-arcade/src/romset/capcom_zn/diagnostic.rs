// SPDX-License-Identifier: MPL-2.0
//! A cabinet with programs of our own, for tests without media.
//!
//! # Overview
//! Four small programs take the places of the ROMs: the BIOS, the code of the
//! game board behind its vector, the Z80 and the DSP. In each field the main
//! program fills the picture, reads the cabinet and the input controller,
//! sends the number of the field to the sound section and writes it to the
//! EEPROM. The DSP gives each command to the left speaker.
//!
//! # Register / port map
//! What the main program leaves in RAM:
//!
//! ```text
//! 200  5A42, stored by the code on the game board
//! 204  byte 11 of the country program
//! 208  two answers of the motherboard's security chip, to 00 and A5
//! 20A  the same from the chip of the game board
//! 210  fields
//! 214  fields whose work is done
//! 220  ports 1FA00000, 100, 200, 300, then the kicks of both players
//! 228  the two bytes of the input controller
//! 22C  the word at the sound latch, read after the command
//! ```

use super::{
    super::cps2::DEVICE, COUNTRY, DATA, GAME_KEY, MOTHERBOARD_KEY, PROGRAM, RegionId, RomRegion,
    RomSetDef, SOUND_PROGRAM, rom,
};
use alloc::{vec, vec::Vec};

const fn region(id: RegionId, length: usize, erased: u8) -> RomRegion {
    RomRegion { id, length, erased }
}

/// The sockets of [`members`]. Each chip has a key of one value.
#[rustfmt::skip]
pub const DIAGNOSTIC: RomSetDef = RomSetDef {
    regions: &[
        region(RegionId::MainCpu, PROGRAM, 0),
        region(MOTHERBOARD_KEY, 8, 0x5a),
        region(COUNTRY, PROGRAM, 0xc7),
        region(DATA, 0x1000, 0xff),
        region(RegionId::AudioCpu, 2 * SOUND_PROGRAM, 0xff),
        region(RegionId::Samples, 0x2_0000, 0),
        region(GAME_KEY, 8, 0x3c),
        region(DEVICE, 0x6000, 0),
    ],
    entries: &[
        rom((RegionId::MainCpu, 0, 0x468), "bios", 0xa98b_c43d, b"437eafb71d26f85c3dcac46dacd99e91c0aa6fb3"),
        rom((DATA, 0, 0x9c), "data", 0x1f09_df74, b"1555bf518ef61422681b7b44a8b8fcf5cd995a89"),
        rom((RegionId::AudioCpu, 0, 0x7c), "z80", 0x31d8_8844, b"f0ca42c9491ee9aa9f3e4f9e3a4d440461f00370"),
        rom((DEVICE, 0, 0x18), "dsp", 0x17f7_5f44, b"f431afe69d01fa6deec6c1d366ad1960d39bcb16"),
    ],
    ..RomSetDef::empty("zn1_capcom_diag")
};

/// A jump to the main program.
const START: [u32; 1] = [0x0bf0_0080];

/// At `BFC00180`.
#[rustfmt::skip]
const HANDLER: &[u32] = &[
    // Exception vector: counts the fields.
    0x3c1a_1f80, 0x341b_fffe, 0xaf5b_1070, 0x3c1a_a000, 0x8f5b_0210, 0x0000_0000,
    0x277b_0001, 0xaf5b_0210, 0x401b_7000, 0x0000_0000, 0x0360_0008, 0x4200_0010,
];

/// At `BFC00200`.
#[rustfmt::skip]
const MAIN: &[u32] = &[
    // S0 to S6: devices, RAM, cabinet, routing, sound, EEPROM, country.
    0x3c10_1f80, 0x3c11_a000, 0x3c12_1fa0, 0x3c13_1fa1, 0x3c14_1fb6, 0x3c15_1faf,
    0x3c16_1fb8,
    // Windows of 8 MiB and 2 MiB, and the RAM size.
    0x3c08_0017, 0x3508_343f, 0xae08_1008, 0x3c08_0015, 0x3508_3022, 0xae08_100c,
    0x3408_0b88, 0xae08_1060,
    // Through the vector of the game board.
    0x3c08_bf00, 0x8d09_0080, 0x0000_0000, 0x0120_f809, 0x0000_0000,
    // The program of the country.
    0x92c8_0011, 0x0000_0000, 0xae28_0204,
    // Serial interface: 8 bits, usual speed, interrupt on acknowledge.
    0x3408_000d, 0xa608_1048, 0x3408_0088, 0xa608_104e, 0x3408_1003, 0xa608_104a,
    // Two bytes to the chip of the motherboard, then to the other one.
    0x3408_0008, 0xa268_0300, 0x0ff0_0101, 0x3404_0000, 0xa222_0208, 0x0ff0_0101,
    0x3404_00a5, 0xa222_0209, 0x3408_0004, 0xa268_0300, 0x0ff0_0101, 0x3404_0000,
    0xa222_020a, 0x0ff0_0101, 0x3404_00a5, 0xa222_020b, 0x3408_000c, 0xa268_0300,
    // Picture of 320 by 240.
    0x3c08_0000, 0x3508_0000, 0xae08_1814, 0x3c08_0800, 0x3508_0001, 0xae08_1814,
    0x3c08_06c6, 0x3508_0260, 0xae08_1814, 0x3c08_0704, 0x3508_0010, 0xae08_1814,
    0x3c08_0300, 0x3508_0000, 0xae08_1814,
    // Interrupts of the vertical blank only. T7 is the last one seen.
    0xae00_1070, 0x3408_0001, 0xae08_1074, 0x3c08_0040, 0x3508_0401, 0x4088_6000,
    0x0000_7825,
    // Wait for the next field.
    0x8e28_0210, 0x0000_0000, 0x110f_fffd, 0x0000_0000, 0x0100_7825,
    // A fill of the picture. Red counts the fields.
    0x31e8_001f, 0x0008_40c0, 0x3c09_0200, 0x0109_4025, 0xae08_1810, 0xae00_1810,
    0x3c08_00f0, 0x3508_0140, 0xae08_1810,
    // The cabinet ports and the kicks.
    0x9248_0000, 0x0000_0000, 0xa228_0220, 0x9248_0100, 0x0000_0000, 0xa228_0221,
    0x9248_0200, 0x0000_0000, 0xa228_0222, 0x9248_0300, 0x0000_0000, 0xa228_0223,
    0x3c09_1fb4, 0x9128_0010, 0x0000_0000, 0xa228_0224, 0x9128_0020, 0x0000_0000,
    0xa228_0225,
    // The report of the input controller.
    0x3408_008c, 0xa268_0300, 0x0ff0_010a, 0x0000_0000, 0x0ff0_0101, 0x0000_2025,
    0xa222_0228, 0x0ff0_010a, 0x0000_0000, 0x0ff0_0101, 0x0000_2025, 0xa222_0229,
    0x3408_000c, 0xa268_0300,
    // The number of the field as a command, and a look back.
    0xa28f_0000, 0x8e88_0000, 0x0000_0000, 0xae28_022c,
    // The same into the EEPROM, until it reads back.
    0x31e9_00ff, 0xa2a9_0005, 0x92a8_0005, 0x0000_0000, 0x1509_fffd, 0x0000_0000,
    // All of it is done for this field.
    0xae2f_0214, 0x1000_ffc5, 0x0000_0000,
    // Sends A0 and takes the answer to V0.
    0xa204_1040, 0x8e18_1044, 0x0000_0000, 0x3318_0002, 0x1300_fffc, 0x0000_0000,
    0x9202_1040, 0x03e0_0008, 0x0000_0000,
    // Waits for interrupt 7 and for the end of the pulse, then clears both.
    0x8e18_1070, 0x0000_0000, 0x3318_0080, 0x1300_fffc, 0x0000_0000, 0x8e18_1044,
    0x0000_0000, 0x3318_0080, 0x1700_fffc, 0x0000_0000, 0x3418_1013, 0xa618_104a,
    0x3418_ff7f, 0xae18_1070, 0x03e0_0008, 0x0000_0000,
];

/// At `BF000090`. The vector at `BF000080` points to it.
#[rustfmt::skip]
const GAME: &[u32] = &[
    // Leaves a mark and returns to the BIOS.
    0x340a_5a42, 0x03e0_0008, 0xae2a_0200,
];

/// Mode 1, stack at the end of RAM, interrupts on. Then `LD IX,0` for ever,
/// an instruction of 14 clocks.
const Z80_MAIN: [u8; 12] = [0xed, 0x56, 0x31, 0, 0, 0xfb, 0xdd, 0x21, 0, 0, 0x18, 0xfa];
/// At 38, `EI` and `RETI`.
const Z80_INTERRUPT: [u8; 3] = [0xfb, 0xed, 0x4d];
/// At 66: the command to `F000` and, as both halves of a value, to address 29
/// of the DSP. `F001` counts.
#[rustfmt::skip]
const Z80_COMMAND: [u8; 22] = [
    0xdb, 0, 0x32, 0, 0xf0, 0x21, 1, 0xf0, 0x34, 0x32, 0, 0xd0, 0x32, 1, 0xd0, 0x3e, 0x29, 0x32,
    2, 0xd0, 0xed, 0x45,
];

/// The interrupt at 1 takes the address and the value, and shifts the value
/// out with PSEL low. The rest starts the pins and waits.
#[rustfmt::skip]
const DSP: [u16; 12] = [
    0x0006, 0x61d0, 0x61d0, 0x61d0, 0x79a0, 0xc100, 0x51c0, 0x0820, 0x5180, 0x02e8, 0x30c0, 0x000a,
];

fn put(image: &mut Vec<u8>, at: usize, words: &[u32]) {
    image.resize(at, 0);
    image.extend(words.iter().flat_map(|word| word.to_le_bytes()));
}

/// The files of [`DIAGNOSTIC`], by name.
#[must_use]
pub fn members() -> Vec<(&'static str, Vec<u8>)> {
    let (mut bios, mut data, mut z80) = (vec![], vec![], Z80_MAIN.to_vec());
    put(&mut bios, 0, &START);
    put(&mut bios, 0x180, HANDLER);
    put(&mut bios, 0x200, MAIN);
    put(&mut data, 0x80, &[0xbf00_0090]);
    put(&mut data, 0x90, GAME);
    z80.resize(0x38, 0);
    z80.extend(Z80_INTERRUPT);
    z80.resize(0x66, 0);
    z80.extend(Z80_COMMAND);
    let dsp = DSP.into_iter().flat_map(u16::to_le_bytes).collect();
    vec![("bios", bios), ("data", data), ("z80", z80), ("dsp", dsp)]
}

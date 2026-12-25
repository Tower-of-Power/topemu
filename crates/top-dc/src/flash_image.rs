// SPDX-License-Identifier: MPL-2.0
//! # Generated flash ROM contents
//!
//! ## Overview
//!
//! The console keeps its region and the player's settings in the flash ROM.
//! [`write_image`] fills the visible 128 KiB for a console profile, so that no
//! copy of a console's flash is needed. [`crate::flash`] is the chip itself.
//!
//! ## Layout
//!
//! | Offset | Partition | Contents here |
//! |---|---|---|
//! | `0_0000` | 4 | header only |
//! | `1_0000` | 3 | header only |
//! | `1_8000` | 1 | zeros |
//! | `1_A000` | 0 | two factory records |
//! | `1_C000` | 2 | header, console block, settings block |
//!
//! (partitions: \[1], confidence high; the zeros: \[1], confidence medium)
//!
//! ### Factory record
//!
//! 160 bytes, stored twice. (\[2], from dumps, confidence medium; the first five
//! characters also in \[1], confidence high)
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | 0 | 2 | machine code, `00` |
//! | 2 | 3 | region, language, broadcast standard, a digit each |
//! | 5 | 32 | machine name, filled with spaces |
//! | 37 | 8 | number, version and type of the factory tool |
//! | 45 | 12 | year, month, day, hour, minute |
//! | 57 | 28 | serial number (8), factory code (4), running number (16) |
//! | 85 | 1 | sum of the bytes 0 to 84 |
//! | 86 | 2 | inverted and plain sum of the machine identifier |
//! | 88 | 6 | machine identifier |
//! | 94 | 2 | machine type and version, `FF` for the first board |
//! | 96 | 64 | `FF` |
//!
//! ### Partitions with blocks
//!
//! Blocks have 64 bytes. Block 0 starts with a 16-character mark and the number
//! of the partition. The last blocks are a bitmap: from its highest bit on, a
//! clear bit is a used block, beginning with block 1. A used block has its
//! logical number in bytes 0 and 1 and a check value in bytes 62 and 63. The
//! newest block with a logical number counts. (\[1], confidence high)
//!
//! - Logical block 0 has two copies of the console's date and serial number.
//!   (\[2], confidence medium)
//! - Logical block 5 has the settings: bytes 2 to 5 the time at which the clock
//!   was set, in seconds from 1950, 7 the language, 8 is 1 for mono, 9 is 1 for
//!   no automatic start. (\[1], confidence high)
//!
//! The check value is a 16-bit CRC with polynomial `1021`, start `FFFF`, high
//! bit first, inverted at the end. (\[1], confidence high)
//!
//! ## Behaviour and quirks
//!
//! 1. The serial number, the machine identifier and all fields of the factory
//!    tool are zeros here. No real console's data is copied.
//! 2. Consoles also have a list of names and filler bytes in the factory
//!    partition. They are `FF` here. (U-5282)
//!
//! ## Known unknowns
//!
//! U-5282: which of these fields the boot ROM checks.
//!
//! ## References
//!
//! 1. `KallistiOS`, the homebrew system library: `hardware/flashrom.c`,
//!    `include/dc/flashrom.h` and `net/net_crc.c`.
//!    <https://github.com/KallistiOS/KallistiOS>
//! 2. MAME, `src/mame/sega/dccons.cpp`, notes on the flash ROM.

use crate::profile::ConsoleProfile;

/// Bytes of the visible flash ROM.
pub const SIZE: usize = 0x2_0000;
/// Bytes of a block.
pub const BLOCK: usize = 64;

/// First offset of the reserved partition and of the factory partition.
const RESERVED: usize = 0x1_8000;
const FACTORY: usize = 0x1_A000;
/// First offset of the settings partition.
const SETTINGS: usize = 0x1_C000;
/// Offset, size and number of the partitions with blocks.
const PARTITIONS: [(usize, usize, u8); 3] = [
    (0, 0x1_0000, 4),
    (0x1_0000, 0x8000, 3),
    (SETTINGS, 0x4000, 2),
];
const MARK: &[u8; 16] = b"KATANA_FLASH____";

const RECORD: usize = 160;
/// Offset of the board version byte after the two factory records.
const BOARD_VERSION: usize = 0x176;
/// Logical number of the settings block.
const SETTINGS_BLOCK: u8 = 5;

/// What the player sets in the menu of the boot ROM.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Settings {
    /// Time at which the clock was last set, in seconds from 1950.
    pub clock_set: u32,
    pub mono: bool,
    /// A disc does not start by itself.
    pub manual_start: bool,
}

/// Fills `image` for `profile` and `settings`.
pub fn write_image(profile: ConsoleProfile, settings: Settings, image: &mut [u8; SIZE]) {
    image.fill(0xFF);
    for (start, _, number) in PARTITIONS {
        image[start..start + 16].copy_from_slice(MARK);
        image[start + 16..start + 18].copy_from_slice(&[number, 0]);
    }
    image[RESERVED..FACTORY].fill(0);

    let record = factory_record(profile);
    for copy in image[FACTORY..].chunks_exact_mut(RECORD).take(2) {
        copy.copy_from_slice(&record);
    }
    image[FACTORY + BOARD_VERSION] = 0xA0;

    let console = console_block();
    let settings = settings_block(profile, settings);
    image[SETTINGS + BLOCK..SETTINGS + 2 * BLOCK].copy_from_slice(&console);
    image[SETTINGS + 2 * BLOCK..SETTINGS + 3 * BLOCK].copy_from_slice(&settings);
    // Two blocks in use. The bitmap of 16 KiB takes one block.
    image[SIZE - BLOCK] = 0x3F;
}

fn factory_record(profile: ConsoleProfile) -> [u8; RECORD] {
    let mut record = [0xFF; RECORD];
    record[..85].fill(b'0');
    record[2] = profile.region.flash_digit();
    record[3] = profile.language.flash_digit();
    record[4] = profile.broadcast.flash_digit();
    record[5..37].fill(b' ');
    record[5..14].copy_from_slice(b"Dreamcast");
    record[85] = record[..85]
        .iter()
        .fold(0, |sum: u8, &byte| sum.wrapping_add(byte));
    // The identifier is zero, so its sum is too.
    record[86..94].copy_from_slice(&[0xFF, 0, 0, 0, 0, 0, 0, 0]);
    record
}

/// Logical block 0: twice a date of 4 bytes, 12 characters of repair codes, the
/// serial number, and 6 bytes of factory code and order number.
fn console_block() -> [u8; BLOCK] {
    let mut block = [0; BLOCK];
    for copy in block[2..62].chunks_exact_mut(30) {
        copy[4..24].fill(b'0');
    }
    seal(block)
}

fn settings_block(profile: ConsoleProfile, settings: Settings) -> [u8; BLOCK] {
    let mut block = [0xFF; BLOCK];
    block[..2].copy_from_slice(&[SETTINGS_BLOCK, 0]);
    block[2..6].copy_from_slice(&settings.clock_set.to_le_bytes());
    block[7] = profile.language.flash_digit() - b'0';
    block[8] = settings.mono.into();
    block[9] = settings.manual_start.into();
    seal(block)
}

/// Puts the check value into a block.
fn seal(mut block: [u8; BLOCK]) -> [u8; BLOCK] {
    let value = check_value(&block[..BLOCK - 2]);
    block[BLOCK - 2..].copy_from_slice(&value.to_le_bytes());
    block
}

/// The check value of a block's first 62 bytes.
#[must_use]
pub fn check_value(bytes: &[u8]) -> u16 {
    let rest = bytes.iter().fold(0xFFFF, |rest: u16, &byte| {
        (0..8).fold(rest ^ (u16::from(byte) << 8), |rest, _| {
            let next = rest << 1;
            if rest & 0x8000 == 0 {
                next
            } else {
                next ^ 0x1021
            }
        })
    });
    !rest
}

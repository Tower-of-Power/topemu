// SPDX-License-Identifier: MPL-2.0
//! Commodore "Akiko" (part 391563-01): the CD32 gate array.
//!
//! # Used in
//!
//! Commodore Amiga CD32 only.
//!
//! # Overview
//!
//! Akiko gives the console what an Amiga 1200 does not have: the host
//! interface of the CD-ROM drive (a command channel, sector data moved
//! into Chip RAM by DMA, subcode), a chunky-to-planar converter, the two
//! I²C lines of the 1 KiB save EEPROM, and board glue. It sits on the
//! processor bus at `$B80000`. (Consensus \[2]\[3].)
//!
//! No manufacturer register specification is public. The converter's
//! software contract is official \[1]; everything else in the register
//! table comes from the author's recollection of secondary documentation
//! and is recorded as unknown `U-4910` until a research pass confirms it
//! (plan decision D8). Code in this crate that depends on such a row says
//! so.
//!
//! # Register map
//!
//! Offsets from `$B80000`.
//!
//! ```text
//! $00  long  R    identification, $C0CACAFE            consensus [2]
//! $04  long  R/W  CD interrupt request                 recalled, U-4910
//! $08  long  R/W  CD interrupt enable                  recalled, U-4910
//! $10  long  R/W  sector buffer address in Chip RAM    recalled, U-4910
//! $14  long  R/W  command / response / subcode page    recalled, U-4910
//! $18-1F byte     command channel ring indices         recalled, U-4910
//! $20  word  R/W  sector buffer slot mask (16 slots)   recalled, U-4910
//! $24  long  R/W  CD control flags                     recalled, U-4910
//! $30  byte  R/W  I2C data (clock and data lines)      recalled, U-4910
//! $32  byte  R/W  I2C direction                        recalled, U-4910
//! $38  long  R/W  chunky-to-planar converter           contract official [1]
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Converter. Software writes exactly eight long words, 32 chunky
//!    pixels of 8 bits, then reads up to eight long words: bit plane 0
//!    first, each holding one bit of all 32 pixels. The operating system
//!    hands out the register address through `GfxBase->ChunkyToPlanarPtr`
//!    and requires the caller to own the Blitter while using it.
//!    (Official \[1].)
//! 2. Converter bit order. The first byte written is taken as the
//!    leftmost pixel and lands in bit 31 of each plane word, as a planar
//!    display expects. (Inferred from the contract in \[1], which makes
//!    the result directly displayable; not stated bit by bit: `U-4911`.)
//! 3. What the converter does with fewer or more than eight writes, with
//!    reads before a complete write, or with byte and word accesses is
//!    not documented (`U-4911`). [`ChunkyToPlanar`] states its choices.
//! 4. The save memory is a 24C08-class I²C serial EEPROM: 1024 bytes in
//!    four 256-byte blocks selected by two bits of the device address,
//!    with a 16-byte page write buffer. (Official \[4] for the part
//!    class; the fitted part number is secondary.)
//! 5. The Akiko interrupt reaches the processor through Paula; which
//!    request bit it uses is `U-4903`.
//!
//! # Known unknowns
//!
//! - `U-4903`: the interrupt line of Akiko.
//! - `U-4910`: the register map outside the converter, and the CD buffer
//!   and command protocol behind it.
//! - `U-4911`: converter edge cases and bit order.
//!
//! # References
//!
//! - \[1] Commodore, *Amiga Developer CD 2.1*,
//!   `CD32/CD32_Support/doc/WriteChunkyPixels.doc`.
//! - \[2] Wikipedia, "Amiga custom chips" (Akiko section) and "Amiga
//!   CD32".
//! - \[3] The Big Book of Amiga Hardware, CD32 entry.
//! - \[4] Atmel, AT24C08 two-wire serial EEPROM datasheet.
//!
//! Research provenance: documentation only; no emulator source, vendor
//! source or firmware disassembly was consulted for this crate.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

/// Address of the chip on the processor bus.
pub const BASE: u32 = 0x00B8_0000;
/// The value of the identification register.
pub const IDENTIFICATION: u32 = 0xC0CA_CAFE;
/// Offset of the identification register.
pub const OFFSET_IDENTIFICATION: u8 = 0x00;
/// Offset of the chunky-to-planar register. The contract is official; the
/// offset itself is recalled (`U-4910`).
pub const OFFSET_CHUNKY_TO_PLANAR: u8 = 0x38;

/// Bytes of the save EEPROM (quirk 4).
pub const EEPROM_BYTES: usize = 1024;
/// Bytes of the EEPROM page write buffer.
pub const EEPROM_PAGE_BYTES: usize = 16;
/// The four fixed high bits of the EEPROM device address byte.
pub const EEPROM_DEVICE_TYPE: u8 = 0b1010;

/// Chunky pixels per conversion.
pub const CHUNKY_PIXELS: usize = 32;

/// The chunky-to-planar converter (quirks 1 to 3).
///
/// Choices where the hardware behaviour is `U-4911`: a write stores four
/// pixels at the write position, advances it modulo eight long words and
/// restarts reading at plane 0; a read returns the current plane and
/// advances modulo eight. Pixels never written read as zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkyToPlanar {
    /// The 32 chunky pixels, leftmost first.
    pub chunky: [u8; CHUNKY_PIXELS],
    /// Next long word to be written, 0 to 7.
    pub write_index: u8,
    /// Next bit plane to be read, 0 to 7.
    pub read_index: u8,
}

pod_struct!(ChunkyToPlanar {
    1 => chunky: [u8; CHUNKY_PIXELS],
    2 => write_index: u8 => 0..8,
    3 => read_index: u8 => 0..8,
});

impl ChunkyToPlanar {
    /// An empty converter.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            chunky: [0; CHUNKY_PIXELS],
            write_index: 0,
            read_index: 0,
        }
    }

    /// A long-word write of four chunky pixels.
    pub fn write(&mut self, value: u32) {
        let start = usize::from(self.write_index & 7) * 4;
        self.chunky[start..start + 4].copy_from_slice(&value.to_be_bytes());
        self.write_index = (self.write_index + 1) & 7;
        self.read_index = 0;
    }

    /// A long-word read of the next bit plane.
    pub fn read(&mut self) -> u32 {
        let plane = self.read_index & 7;
        self.read_index = (plane + 1) & 7;
        self.plane(plane)
    }

    /// Bit plane `plane` (0 to 7) of the stored pixels: pixel 0 in bit
    /// 31.
    #[must_use]
    pub fn plane(&self, plane: u8) -> u32 {
        self.chunky.iter().fold(0, |word, &pixel| {
            (word << 1) | u32::from((pixel >> (plane & 7)) & 1)
        })
    }
}

impl Default for ChunkyToPlanar {
    fn default() -> Self {
        Self::new()
    }
}

/// Bit of the clock line in the two I²C registers (recalled, `U-4910`).
pub const I2C_CLOCK: u8 = 0x80;
/// Bit of the data line in the two I²C registers (recalled, `U-4910`).
pub const I2C_DATA: u8 = 0x40;

/// The two I²C lines Akiko drives toward the EEPROM. A line is an
/// open-drain output: it reads low when either side pulls it low.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct I2cLines {
    /// Levels Akiko drives on the lines it has set as outputs.
    pub output: u8,
    /// A set bit makes Akiko drive that line.
    pub direction: u8,
}

pod_struct!(I2cLines {
    1 => output: u8,
    2 => direction: u8,
});

impl I2cLines {
    /// Both lines released, as after reset.
    #[must_use]
    pub const fn released() -> Self {
        Self {
            output: 0,
            direction: 0,
        }
    }

    /// The level on the clock line, with the pull-up.
    #[must_use]
    pub const fn clock_level(&self) -> bool {
        self.direction & I2C_CLOCK == 0 || self.output & I2C_CLOCK != 0
    }

    /// The level on the data line, given whether the EEPROM is pulling it
    /// low.
    #[must_use]
    pub const fn data_level(&self, device_pulls_low: bool) -> bool {
        (self.direction & I2C_DATA == 0 || self.output & I2C_DATA != 0) && !device_pulls_low
    }
}

#[cfg(test)]
mod tests;

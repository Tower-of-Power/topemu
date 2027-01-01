// SPDX-License-Identifier: MPL-2.0
//! SH7750 cache control, as far as a program can see it in memory.
//!
//! # Overview
//!
//! **Official · \[2] chapter 4; high unless stated.** The part has an
//! instruction cache of 8 KB and an operand cache of 16 KB, both direct mapped
//! with lines of 32 bytes. This model has no lines: every write is in memory at
//! once, as if each line were written back and dropped after its use (plan
//! decision D3). What stays is the control register, the half of the operand
//! cache that can be RAM, and the memory-mapped arrays.
//!
//! The owner sends an address here before its memory: [`Cache::ram_offset`]
//! says whether RAM answers. Instructions cannot be fetched from it.
//!
//! # Register map
//!
//! | Address | Bits | Meaning |
//! |---|---|---|
//! | CCR (`FF00001C`) | 15, 11, 8 | instruction cache: IIX index mode, ICI invalidate, ICE enable |
//! | | 7, 5, 3 | operand cache: OIX index mode, ORA RAM mode, OCI invalidate |
//! | | 2, 1, 0 | CB copy back in P1, WT write through elsewhere, OCE enable |
//! | `7C000000`–`7FFFFFFF` | | the RAM, 8 KB repeated, with OCE and ORA set |
//! | `F0xxxxxx`, `F1xxxxxx` | 12:5 line | tags and data of the instruction cache |
//! | `F4xxxxxx`, `F5xxxxxx` | 13:5 line | tags and data of the operand cache |
//!
//! # Behaviour and quirks
//!
//! 1. **ICI and OCI** read zero. They clear valid bits and leave the data, so
//!    the RAM keeps its content.
//! 2. **RAM lines.** The lines 128 to 255 and 384 to 511 are the RAM. Address
//!    bits 11:0 select in one half of it, and bit 13, or bit 25 with OIX set,
//!    selects the half. Bit 12 does nothing: without OIX the 8 KB in one piece
//!    start at `7C001000`, not at `7C000000`.
//! 3. **The arrays** ignore the mode bits. The operand data array shows the RAM
//!    in its lines. The tag arrays read zero, a line that is not valid; a write
//!    to them finds nothing to write back.
//! 4. **The block instructions** need nothing from this module. OCBP and OCBWB
//!    write back what is in memory already. MOVCA.L is a store.
//! 5. **Byte order.** The RAM is little endian, the mode of the console.
//! 6. **Resets** of both kinds clear CCR. The RAM keeps its content.
//! 7. **A program in a memory that stops answering.** With ICE set, a loop that
//!    fits in lines already read runs without the bus, and with OCE set so do
//!    its constants. A program in ROM can thus wait for a device that keeps the
//!    ROM away, and a program in flash can erase a part of that flash. The chip
//!    has no lines to serve them from, so it marks such an access and the board
//!    answers with the content of the memory ([`Cache::covers_fetch`],
//!    [`Cache::covers_read`], [`crate::chip::External::fetch_cached16`]).
//!
//! # Known unknowns
//!
//! - U-5204 — the time that misses and write-backs take.
//! - OCBI, OCI and a cleared V bit drop writes that are not in memory yet. Here
//!   they are, so a program that throws data away finds it in memory. The same
//!   holds for a chip that reads memory before the program writes it back.
//! - An access marked as cached may be of a line that the program never read. On
//!   the chip it would go out on the bus; here it finds the content (quirk 7).
//! - Data written into the arrays outside the RAM lines is lost here.
//! - The content of the RAM at power-on is undefined; zero here.
//!
//! # References
//!
//! See the crate root header: \[2] chapter 4.
use top_state::pod_struct;

use crate::peripherals::ccn::{CCR, CCR_ICE, CCR_ICI, CCR_OCE, CCR_OCI, CCR_OIX, CCR_ORA};

/// Bytes of the operand cache that can be RAM.
pub const RAM_SIZE: usize = 0x2000;

const CCR_WRITABLE: u32 = 0x89AF & !(CCR_ICI | CCR_OCI);
/// Bytes in half of the RAM.
const HALF: u32 = 0x1000;

const TAGS_I: u32 = 0xF0;
const DATA_I: u32 = 0xF1;
const TAGS_O: u32 = 0xF4;
const DATA_O: u32 = 0xF5;

/// The cache control register and the RAM of the operand cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cache {
    ccr: u32,
    ram: [u8; RAM_SIZE],
}
pod_struct!(Cache {
    1 => ccr: u32,
    2 => ram: [u8; RAM_SIZE],
});

impl Cache {
    /// State after a power-on reset.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            ccr: 0,
            ram: [0; RAM_SIZE],
        }
    }

    /// Either kind of reset.
    pub const fn reset(&mut self) {
        self.ccr = 0;
    }

    /// Reads CCR or a longword of an array; `None` when the address is neither.
    #[must_use]
    pub fn read(&self, address: u32) -> Option<u32> {
        if address == CCR {
            return Some(self.ccr);
        }
        match address >> 24 {
            TAGS_I | DATA_I | TAGS_O => Some(0),
            DATA_O => Some(array_offset(address).map_or(0, |at| self.ram_read32(at))),
            _ => None,
        }
    }

    /// Writes CCR or a longword of an array. False when the address is neither.
    pub fn write(&mut self, address: u32, value: u32) -> bool {
        if address == CCR {
            self.ccr = value & CCR_WRITABLE;
            return true;
        }
        match address >> 24 {
            TAGS_I | DATA_I | TAGS_O => {}
            DATA_O => {
                if let Some(at) = array_offset(address) {
                    self.ram_write32(at, value);
                }
            }
            _ => return false,
        }
        true
    }

    /// Whether the instruction cache takes part in a fetch from `address`,
    /// an address of the program. P2 and P4 never use it. With the MMU on, the
    /// page decides for the other areas; the caller leaves those out.
    #[must_use]
    pub const fn covers_fetch(&self, address: u32) -> bool {
        self.ccr & CCR_ICE != 0 && !matches!(address >> 29, 5 | 7)
    }

    /// Whether a data read from `address` goes through the operand cache. The
    /// rules are those of [`Self::covers_fetch`].
    #[must_use]
    pub const fn covers_read(&self, address: u32) -> bool {
        self.ccr & CCR_OCE != 0 && !matches!(address >> 29, 5 | 7)
    }

    /// The place in the RAM that a data address of the program names, or
    /// `None` when the RAM is off or the address is elsewhere.
    #[must_use]
    pub const fn ram_offset(&self, address: u32) -> Option<usize> {
        let on = CCR_OCE | CCR_ORA;
        if address >> 26 != 0x7C00_0000 >> 26 || self.ccr & on != on {
            return None;
        }
        let half = if self.ccr & CCR_OIX == 0 { 13 } else { 25 };
        Some((((address >> half) & 1) * HALF + address % HALF) as usize)
    }

    /// Reads a byte of the RAM.
    #[must_use]
    pub const fn ram_read8(&self, offset: usize) -> u8 {
        self.ram[offset % RAM_SIZE]
    }

    /// Reads a word of the RAM; the offset is even.
    #[must_use]
    pub const fn ram_read16(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.ram_read8(offset), self.ram_read8(offset + 1)])
    }

    /// Reads a longword of the RAM; the offset is a multiple of four.
    #[must_use]
    pub const fn ram_read32(&self, offset: usize) -> u32 {
        u32::from_le_bytes([
            self.ram_read8(offset),
            self.ram_read8(offset + 1),
            self.ram_read8(offset + 2),
            self.ram_read8(offset + 3),
        ])
    }

    /// Writes a byte of the RAM.
    pub const fn ram_write8(&mut self, offset: usize, value: u8) {
        self.ram[offset % RAM_SIZE] = value;
    }

    /// Writes a word of the RAM; the offset is even.
    pub fn ram_write16(&mut self, offset: usize, value: u16) {
        for (at, byte) in (offset..).zip(value.to_le_bytes()) {
            self.ram_write8(at, byte);
        }
    }

    /// Writes a longword of the RAM; the offset is a multiple of four.
    pub fn ram_write32(&mut self, offset: usize, value: u32) {
        for (at, byte) in (offset..).zip(value.to_le_bytes()) {
            self.ram_write8(at, byte);
        }
    }
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

/// The place in the RAM of a longword of the operand data array, whose lines
/// 128 to 255 and 384 to 511 are the RAM.
const fn array_offset(address: u32) -> Option<usize> {
    if address & 0x1000 == 0 {
        return None;
    }
    Some((((address >> 13) & 1) * HALF + ((address % HALF) & !3)) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accesses_use_a_cache_only_when_it_is_on_and_outside_p2_and_p4() {
        let mut code = Cache::new();
        let mut data = Cache::new();
        assert!(!code.covers_fetch(0x8000_0000));
        assert!(!data.covers_read(0x8000_0000));
        assert!(code.write(CCR, CCR_ICE));
        assert!(data.write(CCR, CCR_OCE));
        assert!(!code.covers_read(0x8000_0000));
        assert!(!data.covers_fetch(0x8000_0000));
        for (address, covered) in [
            (0x0000_0000, true),
            (0x8000_0000, true),
            (0xA000_0000, false),
            (0xC000_0000, true),
            (0xE000_0000, false),
        ] {
            assert_eq!(code.covers_fetch(address), covered, "{address:08X}");
            assert_eq!(data.covers_read(address), covered, "{address:08X}");
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Internal character ROM container and external extended character memory
//! interface for the EF9340/EF9341 pair.

/// Number of characters in the internal ROM (128 alphanumeric + 128 semigraphic).
pub const CHARACTER_COUNT: usize = 256;
/// Width of one character cell in pixels.
pub const CHAR_WIDTH: usize = 8;
/// Height of one character cell in slices/scanlines.
pub const CHAR_HEIGHT: usize = 10;
/// Total size in bytes of the internal character ROM (`256 × 10`).
pub const CHARACTER_ROM_LEN: usize = CHARACTER_COUNT * CHAR_HEIGHT;
/// SHA-1 of the datasheet-derived character ROM dump recorded in the pinned
/// reference (`BAD_DUMP`, CRC-32 `8de85988`; see crate note 5 and U-4207).
/// No ROM bytes are bundled in this crate.
pub const CHARACTER_ROM_SHA1: &str = "f8e3892234da6626eb4302e171179ada5a51fca8";

/// Contents of the 2,560-byte internal character generator ROM, supplied by
/// the owner of the chip (U-4207). Bit 0 of each byte is the leftmost pixel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CharacterRom(pub [u8; CHARACTER_ROM_LEN]);

impl CharacterRom {
    /// An all-zero blank character ROM, useful for tests or power-on defaults
    /// before loading real font data.
    pub const EMPTY: Self = Self([0; CHARACTER_ROM_LEN]);

    /// Returns one 8-pixel slice row for `character` (`0..=255`) and `slice`
    /// (`0..10`). Returns `0` when `slice >= CHAR_HEIGHT`.
    #[must_use]
    pub const fn slice(&self, character: u8, slice: u8) -> u8 {
        if slice >= 10 {
            return 0;
        }
        let index = (character as usize) * CHAR_HEIGHT + (slice as usize);
        self.0[index]
    }
}

/// Optional external character generator memory (RAM or ROM) attached to the
/// EF9340/EF9341 multiplexed address bus (`ADR0..ADR3`, `B0..B7`, `A0..A7`).
///
/// The 20-bit address passed to `read` and `write` is produced by
/// [`crate::exram_addr`].
pub trait ExtendedMemory {
    /// Reads one 8-pixel slice byte at the 20-bit address `addr`.
    fn read(&self, addr: u32) -> u8;
    /// Writes one 8-pixel slice byte at the 20-bit address `addr`.
    fn write(&mut self, addr: u32, data: u8);
}

/// Stub extended memory representing an unpopulated bus (reads `$FF`, ignores
/// writes).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NoExtendedMemory;

impl ExtendedMemory for NoExtendedMemory {
    fn read(&self, _addr: u32) -> u8 {
        0xff
    }

    fn write(&mut self, _addr: u32, _data: u8) {}
}

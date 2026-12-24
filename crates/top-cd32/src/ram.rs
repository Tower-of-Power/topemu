// SPDX-License-Identifier: MPL-2.0
//! Access to the 2 MiB of Chip RAM.
//!
//! The memory is 32 bits wide and big-endian: the byte at the lowest address
//! is on data lines 31 to 24. The custom chips and the processor use the same
//! memory. A write by the processor can change any of the four bytes, one bit
//! of the lane mask for each. (Consensus \[6]\[7], crate header.)
//!
//! The functions work on the bytes the machine keeps. An address above the end
//! continues at the start, as the chips have 21 address lines; the address
//! decode of the processor never gives such an address.

use crate::CHIP_RAM_BYTES;

/// All four bytes of a long word. Bit 3 is the byte at the lowest address.
pub const ALL_LANES: u8 = 0x0F;

/// The long word that contains `address`.
///
/// # Panics
///
/// When `ram` is shorter than [`CHIP_RAM_BYTES`].
#[must_use]
pub fn read_long(ram: &[u8], address: u32) -> u32 {
    let start = offset(address, 4);
    let mut bytes = [0; 4];
    bytes.copy_from_slice(&ram[start..start + 4]);
    u32::from_be_bytes(bytes)
}

/// The word that contains `address`.
///
/// # Panics
///
/// As [`read_long`].
#[must_use]
pub fn read_word(ram: &[u8], address: u32) -> u16 {
    let start = offset(address, 2);
    u16::from_be_bytes([ram[start], ram[start + 1]])
}

/// Writes the bytes of `value` that `lanes` selects to the long word that
/// contains `address`.
///
/// # Panics
///
/// As [`read_long`].
pub fn write_long(ram: &mut [u8], address: u32, value: u32, lanes: u8) {
    let start = offset(address, 4);
    for (index, byte) in value.to_be_bytes().into_iter().enumerate() {
        if lanes & (0x08 >> index) != 0 {
            ram[start + index] = byte;
        }
    }
}

/// Writes the word that contains `address`.
///
/// # Panics
///
/// As [`read_long`].
pub fn write_word(ram: &mut [u8], address: u32, value: u16) {
    let start = offset(address, 2);
    ram[start..start + 2].copy_from_slice(&value.to_be_bytes());
}

/// Offset of the aligned unit of `size` bytes that contains `address`.
fn offset(address: u32, size: usize) -> usize {
    address as usize & (CHIP_RAM_BYTES - size)
}

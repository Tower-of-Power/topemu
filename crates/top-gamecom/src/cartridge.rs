// SPDX-License-Identifier: MPL-2.0
//! A cartridge: plain ROM on a 21-line address bus (crate header, quirk 2).

use alloc::boxed::Box;

/// The cartridge edge carries 21 address lines \[7].
pub const ADDRESS_LINES: u32 = 21;
/// The largest ROM a slot can address.
pub const MAX_ROM_LEN: usize = 1 << ADDRESS_LINES;
/// Where one flash-cartridge author saw the system look for the header
/// \[7]. The author calls it a guess. The header fields, the icon and the
/// check the firmware makes are U-4450; nothing in this crate reads a
/// header yet.
pub const HEADER_OFFSET_OBSERVED: usize = 0x4_0000;

/// Why a ROM image is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum CartridgeError {
    /// The image has no bytes.
    Empty,
    /// The image is larger than the slot can address.
    TooLarge(usize),
    /// The length is not a power of two, so the wiring of the upper
    /// address lines cannot be derived from it.
    NotPowerOfTwo(usize),
}

/// The ROM of one cartridge. It is media, not machine state.
#[derive(Clone, Debug)]
pub struct Cartridge {
    rom: Box<[u8]>,
    mask: usize,
}

impl Cartridge {
    /// Wrap a ROM image.
    ///
    /// # Errors
    /// Refuses an empty image, one above 2 MiB and a length that is not a
    /// power of two.
    pub fn new(rom: Box<[u8]>) -> Result<Self, CartridgeError> {
        let len = rom.len();
        if len == 0 {
            return Err(CartridgeError::Empty);
        }
        if len > MAX_ROM_LEN {
            return Err(CartridgeError::TooLarge(len));
        }
        if !len.is_power_of_two() {
            return Err(CartridgeError::NotPowerOfTwo(len));
        }
        Ok(Self { rom, mask: len - 1 })
    }

    /// The length of the ROM in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rom.len()
    }

    /// Always false: [`Cartridge::new`] refuses an empty image.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rom.is_empty()
    }

    /// The byte at a cartridge address.
    ///
    /// A ROM smaller than the address space leaves its upper address
    /// lines unconnected, so its content repeats \[7].
    #[must_use]
    pub fn read(&self, address: usize) -> u8 {
        self.rom[address & self.mask]
    }
}

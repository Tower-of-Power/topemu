// SPDX-License-Identifier: MPL-2.0
//! A cartridge: plain ROM on a 21-line address bus (crate header, quirk 2).

use alloc::boxed::Box;

/// The cartridge edge carries 21 address lines \[7].
pub const ADDRESS_LINES: u32 = 21;
/// The largest ROM a slot can address.
pub const MAX_ROM_LEN: usize = 1 << ADDRESS_LINES;
/// The one accepted length that is no power of two: 1.75 MiB \[11].
pub const PARTIAL_ROM_LEN: usize = 0x1c_0000;
/// Where a ROM of [`PARTIAL_ROM_LEN`] starts \[11]. The bank registers
/// select the system ROM for the addresses below it.
pub const PARTIAL_ROM_START: usize = MAX_ROM_LEN - PARTIAL_ROM_LEN;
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
    /// The length is neither a power of two nor [`PARTIAL_ROM_LEN`], so the wiring of the upper
    /// address lines cannot be derived from it.
    NotPowerOfTwo(usize),
}

/// The ROM of one cartridge. It is media, not machine state.
#[derive(Clone, Debug)]
pub struct Cartridge {
    rom: Box<[u8]>,
}

impl Cartridge {
    /// Wrap a ROM image.
    ///
    /// # Errors
    /// Refuses an empty image, one above 2 MiB and a length that is
    /// neither a power of two nor [`PARTIAL_ROM_LEN`].
    pub fn new(rom: Box<[u8]>) -> Result<Self, CartridgeError> {
        let len = rom.len();
        if len == 0 {
            return Err(CartridgeError::Empty);
        }
        if len > MAX_ROM_LEN {
            return Err(CartridgeError::TooLarge(len));
        }
        if !len.is_power_of_two() && len != PARTIAL_ROM_LEN {
            return Err(CartridgeError::NotPowerOfTwo(len));
        }
        Ok(Self { rom })
    }

    /// The ROM image.
    #[must_use]
    pub fn rom(&self) -> &[u8] {
        &self.rom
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
    /// lines unconnected, so its content repeats \[7]. Below a ROM of
    /// [`PARTIAL_ROM_LEN`] nothing answers; `FFh` is `inferred`.
    #[must_use]
    pub fn read(&self, address: usize) -> u8 {
        let address = address % MAX_ROM_LEN;
        if self.rom.len() == PARTIAL_ROM_LEN {
            address
                .checked_sub(PARTIAL_ROM_START)
                .map_or(0xff, |offset| self.rom[offset])
        } else {
            self.rom[address % self.rom.len()]
        }
    }
}

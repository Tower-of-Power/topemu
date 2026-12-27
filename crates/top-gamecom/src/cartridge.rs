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
/// The cartridge address of the header (crate header, quirk 12).
pub const HEADER_ADDRESS: usize = 0x4_0000;
/// The length of the header in bytes.
pub const HEADER_LEN: usize = 32;
/// The mark at byte 5 of a header.
pub const HEADER_MARK: [u8; 9] = *b"TigerDMGC";
/// Width and height of a cartridge icon in pixels (crate header, quirk 14).
pub const ICON_SIDE: usize = 64;
/// A ROM bank holds a square picture, four vertical pixels to a byte.
const BANK_SIDE: usize = 256;
const COLUMN_BYTES: usize = BANK_SIDE / 4;
const BANK_BYTES: usize = BANK_SIDE * COLUMN_BYTES;

/// The fields of a cartridge header (crate header, quirk 12).
///
/// The hardware does not use it: the firmware reads it through the banked
/// windows. It is here for a program that lists or checks cartridges.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Header {
    /// The address the firmware calls, in a banked window.
    pub entry: u16,
    /// The 16 KiB bank of the ROM that holds the icon.
    pub icon_bank: u8,
    /// The left column of the 64 x 64 icon in that bank's picture.
    pub icon_x: u8,
    /// The top row of the icon.
    pub icon_y: u8,
    /// The title, nine characters.
    pub title: [u8; 9],
    /// The number that tells one program from another.
    pub id: u16,
}

impl Header {
    /// Read the fields, or `None` without the mark. The other fixed bytes
    /// are not checked: which of them the firmware needs is U-4450.
    #[must_use]
    pub fn parse(bytes: &[u8; HEADER_LEN]) -> Option<Self> {
        if bytes[5..14] != HEADER_MARK {
            return None;
        }
        let mut title = [0; 9];
        title.copy_from_slice(&bytes[17..26]);
        Some(Self {
            entry: u16::from_be_bytes([bytes[2], bytes[3]]),
            icon_bank: bytes[14],
            icon_x: bytes[15],
            icon_y: bytes[16],
            title,
            id: u16::from_be_bytes([bytes[26], bytes[27]]),
        })
    }
}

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
        Self::check_len(rom.len())?;
        Ok(Self { rom })
    }

    /// Check the slot wiring before copying an image into the machine.
    ///
    /// # Errors
    /// The same length errors as [`Self::new`].
    pub fn check_len(len: usize) -> Result<(), CartridgeError> {
        if len == 0 {
            return Err(CartridgeError::Empty);
        }
        if len > MAX_ROM_LEN {
            return Err(CartridgeError::TooLarge(len));
        }
        if !len.is_power_of_two() && len != PARTIAL_ROM_LEN {
            return Err(CartridgeError::NotPowerOfTwo(len));
        }
        Ok(())
    }

    /// Bytes through the end of the header in an image of this length.
    /// Small and partial images start with it (crate header, quirk 12).
    /// A file that cannot contain a complete header needs no probe.
    #[must_use]
    pub fn header_prefix_len(len: usize) -> usize {
        if len < HEADER_LEN || Self::check_len(len).is_err() {
            return 0;
        }
        if len == PARTIAL_ROM_LEN {
            HEADER_LEN
        } else {
            HEADER_ADDRESS % len + HEADER_LEN
        }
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

    /// The header, or `None` when the ROM has no marked header at
    /// [`HEADER_ADDRESS`]. A ROM of 256 KiB or less repeats, so its first
    /// bytes answer there.
    #[must_use]
    pub fn header(&self) -> Option<Header> {
        Header::parse(&core::array::from_fn(|offset| {
            self.read(HEADER_ADDRESS + offset)
        }))
    }

    /// Preview the marked header's icon as rows of two-bit pixel indices.
    ///
    /// Like the homebrew kit, count banks from the start of the image
    /// (crate header, quirk 14). The launcher's bank mapping is unknown
    /// (U-4453). Return `None` if the mark or a full bank
    /// is missing, or the square extends beyond the bank. This says
    /// nothing about firmware validation or slot selection.
    #[must_use]
    pub fn icon(&self) -> Option<[[u8; ICON_SIDE]; ICON_SIDE]> {
        let header = self.header()?;
        let left = usize::from(header.icon_x);
        let top = usize::from(header.icon_y);
        if left + ICON_SIDE > BANK_SIDE || top + ICON_SIDE > BANK_SIDE {
            return None;
        }
        let start = usize::from(header.icon_bank) * BANK_BYTES;
        let bank = self.rom.get(start..start + BANK_BYTES)?;
        Some(core::array::from_fn(|row| {
            let y = top + row;
            core::array::from_fn(|column| {
                let byte = bank[(left + column) * COLUMN_BYTES + y / 4];
                (byte >> (6 - 2 * (y % 4))) & 3
            })
        }))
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

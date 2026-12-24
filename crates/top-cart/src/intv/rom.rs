// SPDX-License-Identifier: MPL-2.0
//! The Intellicart `.rom` container and the memory it describes.
//!
//! ```text
//! 1 byte   $A8; $41 and $61 mark later cartridges with the same layout
//! 1 byte   number of segments, 1..=32
//! 1 byte   its one's complement
//! segment  first page, last page (256 words each), the words, high byte
//!          first, and a checksum over all of it
//! 16 bytes attributes, one nibble per 2K words, low nibble first
//! 32 bytes the pages of each 2K range that answer, first page in bits 6:4
//!          and last page in bits 2:0; even ranges first, then odd ones
//! 2 bytes  checksum over the 48 bytes
//! rest     optional metadata tags, not read
//! ```
//!
//! The checksum is a CRC-16 with polynomial `$1021` and start value `$FFFF`,
//! high byte first.
//!
//! A write to `$40 + n` (even 2K ranges) or `$50 + n` (odd ones) selects the
//! 256-word page of the store where a bank-switched range starts. The
//! registers are undefined at power-on; here they start with the range
//! mapped to itself.

use alloc::{boxed::Box, vec};

/// Words in the store, one per processor address.
pub const STORE_WORDS: usize = 1 << 16;
const PAGES: usize = 256;
const RANGES: usize = 32;
const TABLE_BYTES: usize = 48;
const MAX_SEGMENTS: u8 = 32;

/// Attribute bit: answers reads.
pub const READ: u8 = 1;
/// Attribute bit: stores writes.
pub const WRITE: u8 = 2;
/// Attribute bit: stores only the low byte.
pub const NARROW: u8 = 4;
/// Attribute bit: follows the bank select of its 2K range.
pub const BANKED: u8 = 8;

/// Why a container is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum RomError {
    /// The first bytes are not those of this container.
    NotThisFormat,
    /// The file ends inside a segment or table.
    Truncated,
    /// A segment's last page is before its first.
    BadSegment { segment: u8 },
    /// The checksum of a segment does not match.
    SegmentChecksum { segment: u8 },
    /// The checksum of the tables does not match.
    TableChecksum,
}

/// A 64K-word memory with a window for every 256-word page of the processor's
/// address space.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Intellicart {
    store: Box<[u16]>,
    attributes: [u8; PAGES],
    /// Page of the store where each 2K range starts when it is banked.
    banks: [u8; RANGES],
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], RomError> {
        let (taken, rest) = self
            .rest
            .split_at_checked(count)
            .ok_or(RomError::Truncated)?;
        self.rest = rest;
        Ok(taken)
    }

    /// Takes `count` bytes and the checksum after them. The second value
    /// tells whether it matches.
    fn checked(&mut self, count: usize) -> Result<(&'a [u8], bool), RomError> {
        let bytes = self.take(count)?;
        let stored = self.take(2)?;
        Ok((bytes, checksum(bytes).to_be_bytes() == stored))
    }
}

/// CRC-16, polynomial `$1021`, start value `$FFFF`.
#[must_use]
pub fn checksum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xffff, |crc, byte| {
        (0..8).fold(crc ^ (u16::from(*byte) << 8), |crc, _| {
            let shifted = crc << 1;
            if crc & 0x8000 == 0 {
                shifted
            } else {
                shifted ^ 0x1021
            }
        })
    })
}

impl Intellicart {
    /// Reads a container.
    ///
    /// # Errors
    /// Returns the first [`RomError`] found.
    pub fn parse(bytes: &[u8]) -> Result<Self, RomError> {
        let [0xa8 | 0x41 | 0x61, segments, complement, rest @ ..] = bytes else {
            return Err(RomError::NotThisFormat);
        };
        if *segments != !*complement || !(1..=MAX_SEGMENTS).contains(segments) {
            return Err(RomError::NotThisFormat);
        }
        let mut reader = Reader { rest };
        let mut store = vec![0u16; STORE_WORDS].into_boxed_slice();
        for segment in 0..*segments {
            let [first, last, ..] = *reader.rest else {
                return Err(RomError::Truncated);
            };
            if last < first {
                return Err(RomError::BadSegment { segment });
            }
            let pages = usize::from(last - first) + 1;
            let (block, valid) = reader.checked(2 + pages * 512)?;
            if !valid {
                return Err(RomError::SegmentChecksum { segment });
            }
            let words = block[2..].chunks_exact(2);
            for (slot, word) in store.iter_mut().skip(usize::from(first) * 256).zip(words) {
                *slot = u16::from_be_bytes([word[0], word[1]]);
            }
        }
        let (tables, valid) = reader.checked(TABLE_BYTES)?;
        if !valid {
            return Err(RomError::TableChecksum);
        }
        let (nibbles, fine) = tables.split_at(16);
        let (even, odd) = fine.split_at(16);
        let mut attributes = [0; PAGES];
        for (range, pages) in attributes.chunks_exact_mut(8).enumerate() {
            let pair = range / 2;
            let (attribute, limits) = if range % 2 == 0 {
                (nibbles[pair] & 0x0f, even[pair])
            } else {
                (nibbles[pair] >> 4, odd[pair])
            };
            let first = usize::from((limits >> 4) & 7);
            let last = usize::from(limits & 7);
            for (page, slot) in pages.iter_mut().enumerate() {
                if (first..=last).contains(&page) {
                    *slot = attribute;
                }
            }
        }
        let mut banks = [0; RANGES];
        for (bank, page) in banks.iter_mut().zip((0u8..=0xff).step_by(8)) {
            *bank = page;
        }
        Ok(Self {
            store,
            attributes,
            banks,
        })
    }

    fn attribute(&self, address: u16) -> u8 {
        self.attributes[usize::from(address >> 8)]
    }

    /// The word of the store a processor address opens on.
    fn slot(&self, address: u16) -> usize {
        let slot = if self.attribute(address) & BANKED == 0 {
            address
        } else {
            let bank = self.banks[usize::from(address >> 11)];
            (u16::from(bank) << 8).wrapping_add(address & 0x07ff)
        };
        usize::from(slot)
    }

    /// The value the cartridge drives at `address`, if it answers.
    #[must_use]
    pub fn read(&self, address: u16) -> Option<u16> {
        (self.attribute(address) & READ != 0).then(|| self.store[self.slot(address)])
    }

    /// A processor write, which can also be a bank select.
    pub fn write(&mut self, address: u16, data: u16) {
        if let 0x0040..=0x005f = address {
            let range = usize::from((address & 0x0f) << 1 | (address >> 4) & 1);
            [self.banks[range], _] = data.to_le_bytes();
        }
        let attribute = self.attribute(address);
        if attribute & WRITE != 0 {
            let mask = if attribute & NARROW == 0 {
                0xffff
            } else {
                0x00ff
            };
            let slot = self.slot(address);
            self.store[slot] = data & mask;
        }
    }
}

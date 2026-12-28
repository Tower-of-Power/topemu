// SPDX-License-Identifier: MPL-2.0
//! File information in the CD block.
//!
//! 1. File IDs count directory records in disc order. Entries 0 and 1
//!    describe self and parent. A change of directory holds those two
//!    and up to 254 following records. A bulk query skips the first two.
//!    Official \[1] pp. 51–53 and §8.4.
//! 2. A file record exposes a 32-bit start FAD, byte count, unit size,
//!    gap size, file number and attributes. Use the big-endian halves of
//!    the ISO numbers and the directory bit. A 14-byte XA system-use
//!    field adds the file number and high five attribute bits. Official
//!    \[1] §6.8 and \[2] §9.1 for fields, single-source \[3] for decoding.
//! 3. Get File Info (73h) takes a 24-bit ID in CR3 low and CR4. `FFFFFFh`
//!    selects all ordinary entries. Transfer six words per record. Read
//!    File (74h) uses the same ID, CR3 high as selector and CR1 low with
//!    CR2 as sector offset. Clear the destination, connect it to the
//!    drive, select by FAD range and file number, and signal EFLS at
//!    end. Official \[1] pp. 52–53, §§8.4–8.5, single-source \[3] for
//!    register encoding and timing. See U-4860 and U-4862.
//!
//! ## References
//!
//! 1. Sega ST-162-062094, part 3, CD Communication Interface User's Manual.
//! 2. ECMA-119, directory record.
//! 3. Mednafen 1.32.1 at `f0ee9d595db68ad5247ba5ac6a8367fdced9c3fc`,
//!    `src/ss/cdb.cpp:1033–1059,1184–1241,3805–3906`.

use crate::FAD_OFFSET;

pub(super) const SLOTS: u16 = 256;
pub(super) const WORDS: usize = 6;

/// A zero-length record pads the rest of the logical block. Enumeration
/// and lookup must assign the same ID even if the identifier is malformed.
pub(super) fn records(mut block: &[u8]) -> impl Iterator<Item = &[u8]> {
    core::iter::from_fn(move || {
        let size = usize::from(*block.first()?);
        if !(34..=block.len()).contains(&size) {
            return None;
        }
        let (record, rest) = block.split_at(size);
        block = rest;
        Some(record)
    })
}

/// The exact twelve bytes returned by Get File Info in transfer order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Entry {
    pub fad: u32,
    pub size: u32,
    unit: u8,
    gap: u8,
    pub number: u8,
    attributes: u8,
}

impl Entry {
    pub(super) fn from_record(record: &[u8]) -> Option<Self> {
        let bytes = record.get(..usize::from(*record.first()?))?;
        let name_len = usize::from(*bytes.get(32)?);
        let system_use = (33 + name_len).next_multiple_of(2);
        let extra = bytes.get(system_use..)?;
        let mut entry = Self {
            fad: u32::from_be_bytes(bytes[6..10].try_into().ok()?).checked_add(FAD_OFFSET)?,
            size: u32::from_be_bytes(bytes[14..18].try_into().ok()?),
            unit: bytes[26],
            gap: bytes[27],
            attributes: bytes[25] & 2,
            number: 0,
        };
        if extra.len() >= 14 && &extra[6..8] == b"XA" {
            entry.number = extra[8];
            entry.attributes |= extra[4] & 0xf8;
        }
        Some(entry)
    }

    pub(super) const fn words(self) -> [u16; WORDS] {
        let fad = self.fad.to_be_bytes();
        let size = self.size.to_be_bytes();
        [
            u16::from_be_bytes([fad[0], fad[1]]),
            u16::from_be_bytes([fad[2], fad[3]]),
            u16::from_be_bytes([size[0], size[1]]),
            u16::from_be_bytes([size[2], size[3]]),
            u16::from_be_bytes([self.unit, self.gap]),
            u16::from_be_bytes([self.number, self.attributes]),
        ]
    }

    pub(super) fn range(self, offset: u32, limit: u32) -> Option<core::ops::Range<u32>> {
        let sectors = self.size.div_ceil(2048);
        let end = self.fad.checked_add(sectors)?;
        (self.fad >= FAD_OFFSET && offset < sectors && end <= limit).then(|| self.fad + offset..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xa_data_starts_after_the_padded_identifier() {
        let mut record = [0; 50];
        record[0] = 50;
        record[6..10].copy_from_slice(&0x10000u32.to_be_bytes());
        record[14..18].copy_from_slice(&2049u32.to_be_bytes());
        record[25..28].copy_from_slice(&[0x03, 3, 4]);
        record[32] = 2;
        record[40] = 0xff;
        record[42..45].copy_from_slice(b"XA\x07");
        let entry = Entry::from_record(&record).unwrap();
        assert_eq!(entry.words(), [1, 150, 0, 2049, 0x0304, 0x07fa]);
        let last = entry.fad + 2;
        assert_eq!(entry.range(1, last), Some(last - 1..last));
        assert_eq!(entry.range(2, last), None);
        assert_eq!(entry.range(0, last - 1), None);
        record[0] = 49;
        assert_eq!(Entry::from_record(&record).unwrap().words()[5], 2);
        record[32] = 30;
        assert!(Entry::from_record(&record).is_none());
    }
}

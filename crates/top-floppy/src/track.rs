// SPDX-License-Identifier: MPL-2.0
//! Fields, marks and gaps of a track in the IBM formats.

use super::{ID_BYTES, Sector};

/// Bytes that go before a mark at double density, with a missing clock.
pub(crate) const SYNC: u8 = 0xa1;
const CRC_BYTES: usize = 2;

/// The time of one byte on a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Decoded byte.
    pub value: u8,
    /// The byte has the special clock pattern of a mark: the mark itself at
    /// single density, the sync bytes before it at double density.
    pub missing_clock: bool,
}

pub(crate) const fn plain(value: u8) -> Cell {
    Cell {
        value,
        missing_clock: false,
    }
}

/// Cells that are left to skip on the way to the wanted one.
pub(crate) struct Cells(pub(crate) usize);

impl Cells {
    /// Place of the wanted cell in the next `length` cells, or skip them.
    pub(crate) fn within(&mut self, length: usize) -> Option<usize> {
        if self.0 < length {
            Some(self.0)
        } else {
            self.0 -= length;
            None
        }
    }
}

/// Lengths of the parts of a track, in cells.
pub(crate) struct Format {
    pub(crate) gap: u8,
    pub(crate) gap_before_index: usize,
    pub(crate) gap_after_index: usize,
    pub(crate) gap_after_id: usize,
    /// By length code.
    gap_after_data: [usize; 4],
    /// Zeros before each mark.
    pub(crate) zeros: usize,
    /// Sync bytes with a missing clock before each mark. Without them the
    /// mark itself has it.
    syncs: usize,
}

pub(crate) const FM: Format = Format {
    gap: 0xff,
    gap_before_index: 40,
    gap_after_index: 26,
    gap_after_id: 11,
    gap_after_data: [27, 42, 58, 138],
    zeros: 6,
    syncs: 0,
};
pub(crate) const MFM: Format = Format {
    gap: 0x4e,
    gap_before_index: 80,
    gap_after_index: 50,
    gap_after_id: 22,
    gap_after_data: [27, 54, 84, 116],
    zeros: 12,
    syncs: 3,
};

impl Format {
    /// Cells up to the first sector.
    pub(crate) const fn preamble(&self) -> usize {
        self.gap_before_index + self.mark_length() + self.gap_after_index
    }

    /// Cells of a mark with its zeros and sync bytes.
    const fn mark_length(&self) -> usize {
        self.zeros + self.syncs + 1
    }

    /// Cells of a sector with `data` bytes, without the gap after it.
    pub(crate) const fn span(&self, data: usize) -> usize {
        let fields = ID_BYTES + data + 2 * CRC_BYTES;
        2 * self.mark_length() + self.gap_after_id + fields
    }

    pub(crate) fn gap_after(&self, sector: &Sector) -> usize {
        self.gap_after_data[usize::from(sector.id[3] & 3)]
    }

    /// Sync bytes and a mark.
    pub(crate) fn mark(&self, left: &mut Cells, sync: u8, mark: u8) -> Option<Cell> {
        let cell = left.within(self.syncs + 1)?;
        Some(if cell < self.syncs {
            Cell {
                value: sync,
                missing_clock: true,
            }
        } else {
            Cell {
                value: mark,
                missing_clock: self.syncs == 0,
            }
        })
    }

    /// Bytes after a mark and their checksum, which is wrong if `bad`.
    pub(crate) fn field(
        &self,
        left: &mut Cells,
        mark: u8,
        bytes: &[u8],
        bad: bool,
    ) -> Option<Cell> {
        let cell = left.within(bytes.len() + CRC_BYTES)?;
        Some(plain(match cell.checked_sub(bytes.len()) {
            None => bytes[cell],
            Some(half) => {
                let seed = [SYNC; 3][..self.syncs].iter().chain([&mark]);
                let crc = seed
                    .chain(bytes)
                    .fold(0xffff, |crc, byte| crc16(crc, *byte));
                let crc = if bad { !crc } else { crc };
                crc.to_be_bytes()[half]
            }
        }))
    }
}

/// CRC of the marks and fields, polynomial `1021h`, high bit first.
fn crc16(crc: u16, byte: u8) -> u16 {
    (0..8).fold(crc ^ u16::from(byte) << 8, |crc, _| {
        crc << 1 ^ if crc & 0x8000 == 0 { 0 } else { 0x1021 }
    })
}

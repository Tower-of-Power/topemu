// SPDX-License-Identifier: MPL-2.0
//! A disk in a drive: an image that never changes, and what was written.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use super::track::plain;
use super::{Cell, FloppyImage, ImageError, Kind};

/// First byte of the exported writes.
const VERSION: u8 = 1;
/// Bytes before the cells of an exported track.
const TRACK_HEADER: usize = 5;
/// Bits of the third one.
const DOUBLE_DENSITY: u8 = 0x01;
const HIGH_RATE: u8 = 0x02;

/// Place and settings of the head of an 80-cylinder drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    /// Cylinder of the drive.
    pub cylinder: u8,
    /// Side of the disk, 0 or 1.
    pub side: u8,
    /// MFM, not FM.
    pub double_density: bool,
    /// The bit rate of 2HD, not that of 2DD.
    pub high_rate: bool,
    /// Turns per minute, not 0.
    pub rpm: u16,
}

impl Head {
    /// Whole bytes in one turn.
    #[must_use]
    pub const fn cells(self) -> usize {
        let per_minute = 937_500 << (self.double_density as u8 + self.high_rate as u8);
        per_minute / self.rpm as usize
    }

    /// The coating takes the bit rate at this speed.
    const fn fits(self, kind: Kind) -> bool {
        match kind {
            Kind::DoubleDensity => !self.high_rate && self.rpm == 300,
            Kind::HighDensity => self.high_rate,
        }
    }
}

/// A track that was written, from the index on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Track {
    /// Settings of the last write.
    head: Head,
    /// Empty if the coating did not take the bit rate.
    cells: Vec<Cell>,
}

/// An image and the tracks that were written since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloppyDisk {
    image: FloppyImage,
    /// By cylinder of the drive and side.
    written: BTreeMap<(u8, u8), Track>,
}

impl FloppyDisk {
    /// The disk as the image has it.
    #[must_use]
    pub const fn new(image: FloppyImage) -> Self {
        Self {
            image,
            written: BTreeMap::new(),
        }
    }

    /// The image without the writes.
    #[must_use]
    pub const fn image(&self) -> &FloppyImage {
        &self.image
    }

    /// Something was written.
    #[must_use]
    pub fn changed(&self) -> bool {
        !self.written.is_empty()
    }

    /// The writes as bytes, the same for the same writes. Rule 10 of the crate
    /// has the layout.
    #[must_use]
    pub fn export(&self) -> Vec<u8> {
        let mut bytes = Vec::from([VERSION]);
        for Track { head, cells } in self.written.values() {
            let density = if head.double_density {
                DOUBLE_DENSITY
            } else {
                0
            };
            let rate = if head.high_rate { HIGH_RATE } else { 0 };
            bytes.extend([head.cylinder, head.side, density | rate]);
            bytes.extend(head.rpm.to_le_bytes());
            bytes.extend(cells.iter().map(|cell| cell.value));
            bytes.extend(cells.chunks(8).map(|cells| {
                let bits = cells.iter().rev();
                bits.fold(0, |all, cell| all << 1 | u8::from(cell.missing_clock))
            }));
        }
        bytes
    }

    /// Replace all writes by those that [`Self::export`] gave for a disk with
    /// this image. The owner checks that the image is the same.
    ///
    /// # Errors
    /// The bytes are no writes to a disk of this kind. Nothing changes then.
    pub fn import(&mut self, bytes: &[u8]) -> Result<(), ImageError> {
        let (&version, mut rest) = bytes.split_first().ok_or(ImageError::Unknown)?;
        if version != VERSION {
            return Err(ImageError::Unknown);
        }
        let mut written = BTreeMap::new();
        while !rest.is_empty() {
            let (track, after) = read_track(rest, self.image.kind())?;
            let place = (track.head.cylinder, track.head.side);
            // In the order of the export, each once.
            if written
                .last_key_value()
                .is_some_and(|(last, _)| *last >= place)
            {
                return Err(ImageError::Inconsistent);
            }
            written.insert(place, track);
            rest = after;
        }
        self.written = written;
        Ok(())
    }

    /// Byte number `at` after the index.
    #[must_use]
    pub fn cell(&self, head: Head, at: usize) -> Cell {
        if let Some(track) = self.written.get(&(head.cylinder, head.side)) {
            let cells = if track.head == head {
                &track.cells[..]
            } else {
                &[]
            };
            let gap = plain(super::gap(head.double_density));
            return cells.get(at).copied().unwrap_or(gap);
        }
        let readable = head.fits(self.image.kind()) && head.rpm == self.image.rpm();
        let place = readable.then_some((head.cylinder, head.side));
        self.image
            .cell(place, head.double_density, head.cells(), at)
    }

    /// Replace byte number `at` after the index. One after the last whole
    /// byte of the turn is lost.
    pub fn write(&mut self, head: Head, at: usize, cell: Cell) {
        let place = (head.cylinder, head.side);
        if self.written.get(&place).is_none_or(|t| t.head != head) {
            let cells = if head.fits(self.image.kind()) {
                (0..head.cells()).map(|at| self.cell(head, at)).collect()
            } else {
                Vec::new()
            };
            let track = Track { head, cells };
            self.written.insert(place, track);
        }
        let track = self.written.get_mut(&place);
        if let Some(old) = track.and_then(|track| track.cells.get_mut(at)) {
            *old = cell;
        }
    }
}

/// One exported track and the bytes after it.
fn read_track(bytes: &[u8], kind: Kind) -> Result<(Track, &[u8]), ImageError> {
    let (header, rest) = super::cut(bytes, TRACK_HEADER)?;
    let head = Head {
        cylinder: header[0],
        side: header[1],
        double_density: header[2] & DOUBLE_DENSITY != 0,
        high_rate: header[2] & HIGH_RATE != 0,
        rpm: u16::from_le_bytes([header[3], header[4]]),
    };
    if head.side > 1 || header[2] > DOUBLE_DENSITY | HIGH_RATE || head.rpm == 0 {
        return Err(ImageError::Inconsistent);
    }
    let count = if head.fits(kind) { head.cells() } else { 0 };
    let (values, rest) = super::cut(rest, count)?;
    let (clocks, rest) = super::cut(rest, count.div_ceil(8))?;
    // The bits after the last byte.
    if count % 8 != 0 && clocks.last().is_some_and(|last| last >> (count % 8) != 0) {
        return Err(ImageError::Inconsistent);
    }
    let cell = |(at, value): (usize, &u8)| Cell {
        value: *value,
        missing_clock: clocks[at / 8] >> (at % 8) & 1 != 0,
    };
    let cells = values.iter().enumerate().map(cell).collect();
    Ok((Track { head, cells }, rest))
}

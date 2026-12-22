// SPDX-License-Identifier: MPL-2.0
//! The working state of a mounted disk: an immutable [`DiskImage`] and the
//! [`DiskDelta`] of everything written over it (crate header, quirk 35).
//!
//! # Delta bytes, version 1
//!
//! All integers are little-endian.
//!
//! ```text
//! 0   4   'A8DD'
//! 4   2   version (1)
//! 6   32  identity of the original image, chosen by the caller
//! 38  11  geometry of the original image
//! 49  1   1 when the disk was formatted
//! 50  11  geometry after the format, only when formatted
//! ..  8   revision
//! ..  4   number of changed sector copies
//! each    sector u16, copy u16, status u8, length u16, data
//! ```
//!
//! A geometry is sector size u16, sectors u16, sectors per track u16, sides
//! u8, tracks u16, MFM u8 and boot sector count u8. Changed copies are stored
//! in increasing (sector, copy) order.

use alloc::{collections::BTreeMap, vec::Vec};
use core::fmt;

use crate::media::{DiskImage, Geometry, STATUS_GOOD, SectorCopy};

const MAGIC: [u8; 4] = *b"A8DD";
const VERSION: u16 = 1;

/// Why saved delta bytes cannot be used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeltaError {
    Malformed,
    Version(u16),
    /// The delta belongs to another image or geometry.
    IdentityMismatch,
}

impl fmt::Display for DeltaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "disk delta: {self:?}")
    }
}

impl core::error::Error for DeltaError {}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Change {
    status: u8,
    data: Vec<u8>,
}

/// Every change to one mounted disk, in stable (sector, copy) order. A format
/// replaces the whole base with a zero-filled disk of its own geometry.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DiskDelta {
    format: Option<Geometry>,
    changes: BTreeMap<(u16, u16), Change>,
    revision: u64,
}

impl DiskDelta {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.format.is_none() && self.changes.is_empty()
    }

    /// Counts device effects, so a session can tell a dirty generation.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// The geometry of a formatted disk.
    #[must_use]
    pub const fn format(&self) -> Option<Geometry> {
        self.format
    }

    /// Serializes the delta, bound to `identity` and the original geometry.
    #[must_use]
    pub fn encode(&self, identity: &[u8; 32], base: Geometry) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(identity);
        put_geometry(&mut out, base);
        out.push(u8::from(self.format.is_some()));
        if let Some(format) = self.format {
            put_geometry(&mut out, format);
        }
        out.extend_from_slice(&self.revision.to_le_bytes());
        let count = u32::try_from(self.changes.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&count.to_le_bytes());
        for (&(sector, copy), change) in &self.changes {
            out.extend_from_slice(&sector.to_le_bytes());
            out.extend_from_slice(&copy.to_le_bytes());
            out.push(change.status);
            let len = u16::try_from(change.data.len()).unwrap_or(u16::MAX);
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&change.data);
        }
        out
    }

    fn decode(bytes: &[u8], identity: &[u8; 32], base: Geometry) -> Result<Self, DeltaError> {
        let mut input = Input(bytes);
        if input.array()? != MAGIC {
            return Err(DeltaError::Malformed);
        }
        let version = input.u16()?;
        if version != VERSION {
            return Err(DeltaError::Version(version));
        }
        if input.array()? != *identity || input.geometry()? != base {
            return Err(DeltaError::IdentityMismatch);
        }
        let format = match input.u8()? {
            0 => None,
            1 => Some(input.geometry()?),
            _ => return Err(DeltaError::Malformed),
        };
        let revision = u64::from_le_bytes(input.array()?);
        let count = u32::from_le_bytes(input.array()?);
        let mut changes = BTreeMap::new();
        let mut previous = None;
        for _ in 0..count {
            let key = (input.u16()?, input.u16()?);
            if previous >= Some(key) {
                return Err(DeltaError::Malformed);
            }
            previous = Some(key);
            let status = input.u8()?;
            let len = usize::from(input.u16()?);
            let data = input.take(len)?.to_vec();
            changes.insert(key, Change { status, data });
        }
        if !input.0.is_empty() {
            return Err(DeltaError::Malformed);
        }
        Ok(Self {
            format,
            changes,
            revision,
        })
    }
}

fn put_geometry(out: &mut Vec<u8>, geometry: Geometry) {
    out.extend_from_slice(&geometry.sector_size.to_le_bytes());
    out.extend_from_slice(&geometry.sectors.to_le_bytes());
    out.extend_from_slice(&geometry.sectors_per_track.to_le_bytes());
    out.push(geometry.sides);
    out.extend_from_slice(&geometry.tracks.to_le_bytes());
    out.push(u8::from(geometry.mfm));
    out.push(geometry.boot_sectors);
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], DeltaError> {
        let (head, tail) = self.0.split_at_checked(len).ok_or(DeltaError::Malformed)?;
        self.0 = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], DeltaError> {
        let (head, tail) = self.0.split_first_chunk().ok_or(DeltaError::Malformed)?;
        self.0 = tail;
        Ok(*head)
    }

    fn u8(&mut self) -> Result<u8, DeltaError> {
        self.array().map(|[byte]| byte)
    }

    fn u16(&mut self) -> Result<u16, DeltaError> {
        self.array().map(u16::from_le_bytes)
    }

    fn geometry(&mut self) -> Result<Geometry, DeltaError> {
        Ok(Geometry {
            sector_size: self.u16()?,
            sectors: self.u16()?,
            sectors_per_track: self.u16()?,
            sides: self.u8()?,
            tracks: self.u16()?,
            mfm: self.u8()? != 0,
            boot_sectors: self.u8()?,
        })
    }
}

/// A mounted disk: the original image, never modified, and its delta.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Disk {
    image: DiskImage,
    delta: DiskDelta,
}

impl Disk {
    #[must_use]
    pub fn new(image: DiskImage) -> Self {
        Self {
            image,
            delta: DiskDelta::default(),
        }
    }

    /// Mounts `image` with saved delta bytes.
    ///
    /// # Errors
    /// Rejects malformed bytes, a delta of another image, and a change that
    /// names a sector copy the disk does not have.
    pub fn restore(
        image: DiskImage,
        identity: &[u8; 32],
        bytes: &[u8],
    ) -> Result<Self, DeltaError> {
        let delta = DiskDelta::decode(bytes, identity, image.geometry())?;
        let disk = Self { image, delta };
        let geometry = disk.geometry();
        let formattable = disk
            .delta
            .format
            .is_none_or(|format| matches!(format.sector_size, 128 | 256 | 512 | 8192));
        let fits = disk.delta.changes.iter().all(|(&(sector, copy), change)| {
            sector >= 1
                && sector <= geometry.sectors
                && change.data.len() == usize::from(geometry.sector_len(sector))
                && usize::from(copy) < disk.copy_count(sector)
        });
        if formattable && fits {
            Ok(disk)
        } else {
            Err(DeltaError::Malformed)
        }
    }

    #[must_use]
    pub const fn image(&self) -> &DiskImage {
        &self.image
    }

    #[must_use]
    pub const fn delta(&self) -> &DiskDelta {
        &self.delta
    }

    /// The current geometry, which a format replaces.
    #[must_use]
    pub fn geometry(&self) -> Geometry {
        self.delta.format.unwrap_or_else(|| self.image.geometry())
    }

    fn copy_count(&self, sector: u16) -> usize {
        if self.delta.format.is_some() {
            1
        } else {
            self.image.copies(sector).count()
        }
    }

    /// The physical copies of `sector` as they are now, in copy order.
    pub fn copies(&self, sector: u16) -> impl Iterator<Item = SectorCopy<'_>> {
        static ZERO: [u8; 8192] = [0; 8192];
        let formatted = self.delta.format.and_then(|geometry| {
            let len = geometry.sector_len(sector);
            (1..=geometry.sectors)
                .contains(&sector)
                .then(|| SectorCopy {
                    angle: None,
                    mfm: geometry.mfm,
                    size: len,
                    status: STATUS_GOOD,
                    weak: None,
                    data: &ZERO[..usize::from(len).min(ZERO.len())],
                })
        });
        let base = self
            .delta
            .format
            .is_none()
            .then(|| self.image.copies(sector))
            .into_iter()
            .flatten();
        formatted
            .into_iter()
            .chain(base)
            .zip(0u16..)
            .map(move |(mut copy, index)| {
                if let Some(change) = self.delta.changes.get(&(sector, index)) {
                    copy.size = u16::try_from(change.data.len()).unwrap_or(u16::MAX);
                    copy.status = change.status;
                    copy.weak = None;
                    copy.data = &change.data;
                }
                copy
            })
    }

    /// Stores `data` over copy `copy` of `sector`, which becomes a good
    /// sector of that length.
    pub fn write(&mut self, sector: u16, copy: u16, data: &[u8]) {
        self.delta.changes.insert(
            (sector, copy),
            Change {
                status: STATUS_GOOD,
                data: data.to_vec(),
            },
        );
        self.delta.revision += 1;
    }

    /// Replaces the disk with a zero-filled one of `geometry`.
    pub fn format(&mut self, geometry: Geometry) {
        self.delta.format = Some(geometry);
        self.delta.changes.clear();
        self.delta.revision += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::parse_disk;
    use alloc::vec;

    fn image() -> DiskImage {
        let bytes = vec![0x5a; 720 * 128];
        parse_disk(&bytes, Some("xfd")).unwrap()
    }

    #[test]
    fn writes_leave_the_image_untouched() {
        let mut disk = Disk::new(image());
        disk.write(5, 0, &[1; 128]);
        assert_eq!(disk.copies(5).next().unwrap().data, [1; 128]);
        assert_eq!(disk.image().copies(5).next().unwrap().data, [0x5a; 128]);
        assert_eq!(*disk.image(), image());
        assert_eq!(disk.delta().revision(), 1);
    }

    #[test]
    fn delta_round_trips_and_is_bound_to_its_image() {
        let mut disk = Disk::new(image());
        disk.write(720, 0, &[7; 128]);
        disk.write(1, 0, &[9; 128]);
        let identity = [3; 32];
        let bytes = disk.delta().encode(&identity, image().geometry());
        assert_eq!(Disk::restore(image(), &identity, &bytes), Ok(disk.clone()));
        assert_eq!(
            Disk::restore(image(), &[4; 32], &bytes),
            Err(DeltaError::IdentityMismatch)
        );
        assert_eq!(
            Disk::restore(image(), &identity, &bytes[..bytes.len() - 1]),
            Err(DeltaError::Malformed)
        );
    }

    #[test]
    fn format_replaces_the_base_with_zeros() {
        let mut disk = Disk::new(image());
        disk.write(5, 0, &[1; 128]);
        disk.format(Geometry {
            sector_size: 128,
            sectors: 1040,
            sectors_per_track: 26,
            sides: 1,
            tracks: 40,
            mfm: true,
            boot_sectors: 3,
        });
        assert_eq!(disk.copies(5).next().unwrap().data, [0; 128]);
        assert_eq!(disk.copies(1040).count(), 1);
        assert_eq!(disk.copies(1041).count(), 0);
        let identity = [3; 32];
        let bytes = disk.delta().encode(&identity, image().geometry());
        assert_eq!(Disk::restore(image(), &identity, &bytes), Ok(disk));
    }
}

// SPDX-License-Identifier: MPL-2.0
//! A mounted disk: an immutable [`DiskImage`], the fixed working block that
//! holds what is written over it, and the [`DiskDelta`] host form of those
//! writes (crate header, quirk 35).
//!
//! A disk is its own physical unit. Its contents stay with it while it is out
//! of a drive, and a savestate carries its [`DiskState`] and its block, never
//! delta bytes.
//!
//! # Admission
//!
//! A disk whose payload is over [`FLOPPY_BYTES`], the largest floppy geometry
//! of the media module (rule 8), is mounted read-only, as is a write-protected
//! one. A read-only disk has no block and is read from its image. Large
//! "hard disk" images are therefore not writable.
//!
//! # Working block
//!
//! The block is media backed and its length is fixed at launch. `N` is the
//! larger of the image payload and the largest disk that the configured
//! drives can format, in bytes:
//!
//! ```text
//! 0          N            sector contents, sector 1 first, one slot each
//! N          (N+127)/128  one byte per sector: 1 once it has been written
//!                         (at least one per sector of the image)
//! ```
//!
//! A slot is the sector size of the current geometry, or 128 bytes if that is
//! larger and the disk has boot sectors; those use the first 128 bytes. Only
//! the first copy of a sector number is ever written (`top_a8::drive`, quirk
//! 33), so the block holds that copy's bytes and the other copies of a
//! protected disk are read from the image. A format zeroes the block and the
//! image is not read again. The base of the block is the image payload padded
//! with zeros.
//!
//! # Delta bytes, version 1
//!
//! The persisted and exported form, computed from the block when the session
//! flushes. All integers are little-endian.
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
//! each    sector u16, copy u16 (0), status u8 ($FF), length u16, data
//! ```
//!
//! A geometry is sector size u16, sectors u16, sectors per track u16, sides
//! u8, tracks u16, MFM u8 and boot sector count u8. Changed sectors are stored
//! in increasing order.

use alloc::{boxed::Box, vec, vec::Vec};
use core::fmt;

use top_state::{MemBlock, MemId, StateError, pod_struct};

use crate::media::{DiskImage, Geometry, STATUS_GOOD, SectorCopy};

const MAGIC: [u8; 4] = *b"A8DD";
const VERSION: u16 = 1;

/// The largest payload of a writable disk, in bytes.
pub const FLOPPY_BYTES: usize = 1_474_560;

/// The smallest slot of a disk with boot sectors, and the unit of one written
/// flag.
const MIN_SLOT: usize = 128;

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
        write!(f, "saved media contents: {self:?}")
    }
}

impl core::error::Error for DeltaError {}

/// One written sector.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Change {
    pub sector: u16,
    pub data: Vec<u8>,
}

/// Every change to one disk, in sector order. A format replaces the whole
/// base with a zero-filled disk of its own geometry.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DiskDelta {
    format: Option<Geometry>,
    changes: Vec<Change>,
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

    #[must_use]
    pub fn changes(&self) -> &[Change] {
        &self.changes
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
        for change in &self.changes {
            out.extend_from_slice(&change.sector.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.push(STATUS_GOOD);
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
        let mut changes = Vec::new();
        let mut previous = 0;
        for _ in 0..count {
            let sector = input.u16()?;
            let (copy, status) = (input.u16()?, input.u8()?);
            if sector <= previous || copy != 0 || status != STATUS_GOOD {
                return Err(DeltaError::Malformed);
            }
            previous = sector;
            let len = usize::from(input.u16()?);
            let data = input.take(len)?.to_vec();
            changes.push(Change { sector, data });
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

/// Bytes one sector takes in the block.
fn slot(geometry: Geometry) -> usize {
    let size = usize::from(geometry.sector_size);
    if geometry.boot_sectors > 0 {
        size.max(MIN_SLOT)
    } else {
        size
    }
}

/// Bytes the sectors of `geometry` take in the block.
#[must_use]
pub fn payload(geometry: Geometry) -> usize {
    usize::from(geometry.sectors) * slot(geometry)
}

/// The scalar state of one disk, saved beside its block.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DiskState {
    /// The geometry of the disk as it is now.
    geometry: Geometry,
    /// How often the disk was formatted. Once it was, the track structure of
    /// the image is gone.
    formats: u32,
    /// Device effects since the image was mounted.
    revision: u64,
    write_protected: bool,
}

pod_struct!(DiskState {
    1 => geometry: Geometry,
    2 => formats: u32,
    3 => revision: u64,
    4 => write_protected: bool,
});

/// A disk of the session manifest.
pub struct Disk {
    image: DiskImage,
    /// Absent on a read-only disk.
    block: Option<MemBlock>,
    /// Length of the sector area of the block.
    room: usize,
    state: DiskState,
}

impl Disk {
    /// Mounts `image`. `formattable` is the size of the largest disk the
    /// configured drives can format, and `id` names the block, whose key the
    /// machine takes from the manifest position of the disk. The disk is
    /// read-only when `write_protected` or larger than [`FLOPPY_BYTES`].
    #[must_use]
    pub fn new(image: DiskImage, id: MemId, formattable: usize, write_protected: bool) -> Self {
        let geometry = image.geometry();
        let size = payload(geometry);
        let write_protected = write_protected || size > FLOPPY_BYTES;
        let room = size.max(formattable);
        let block = (!write_protected).then(|| {
            // One flag per sector; no format can have more than `room / 128`.
            let flags = room.div_ceil(MIN_SLOT).max(usize::from(geometry.sectors));
            let mut base = vec![0; room + flags];
            let slot = slot(geometry);
            for sector in 1..=geometry.sectors {
                if let Some(copy) = image.copies(sector).next() {
                    let at = usize::from(sector - 1) * slot;
                    let len = usize::from(geometry.sector_len(sector));
                    let stored = copy.data.len().min(len);
                    base[at..at + stored].copy_from_slice(&copy.data[..stored]);
                }
            }
            MemBlock::media_backed(id, Box::from(base))
        });
        Self {
            image,
            block,
            room,
            state: DiskState {
                geometry,
                formats: 0,
                revision: 0,
                write_protected,
            },
        }
    }

    #[must_use]
    pub const fn image(&self) -> &DiskImage {
        &self.image
    }

    #[must_use]
    pub const fn write_protected(&self) -> bool {
        self.state.write_protected
    }

    /// The current geometry, which a format replaces.
    #[must_use]
    pub const fn geometry(&self) -> Geometry {
        self.state.geometry
    }

    /// Whether a format can produce `geometry` on this disk.
    #[must_use]
    pub fn fits(&self, geometry: Geometry) -> bool {
        matches!(geometry.sector_size, 128 | 256 | 512 | 8192) && payload(geometry) <= self.room
    }

    #[must_use]
    pub const fn block(&self) -> Option<&MemBlock> {
        self.block.as_ref()
    }

    pub const fn block_mut(&mut self) -> Option<&mut MemBlock> {
        self.block.as_mut()
    }

    #[must_use]
    pub const fn state(&self) -> DiskState {
        self.state
    }

    /// Restores the scalars saved from this disk.
    ///
    /// # Errors
    /// Rejects a state of a disk this one cannot be, and leaves it unchanged.
    pub fn restore_state(&mut self, state: DiskState) -> Result<(), StateError> {
        let base = self.image.geometry();
        let possible = if state.formats == 0 {
            state.geometry == base
        } else {
            !state.write_protected && self.fits(state.geometry)
        };
        if !possible || state.write_protected != self.state.write_protected {
            return Err(StateError::InvalidScalar);
        }
        self.state = state;
        Ok(())
    }

    fn written(&self, sector: u16) -> bool {
        let at = self.room + usize::from(sector.saturating_sub(1));
        sector >= 1
            && self
                .block
                .as_ref()
                .is_some_and(|block| block.get(at).is_some_and(|flag| flag != 0))
    }

    /// The bytes of the first copy of `sector` in the block.
    fn held(&self, sector: u16) -> Option<&[u8]> {
        let geometry = self.state.geometry;
        if !(1..=geometry.sectors).contains(&sector) {
            return None;
        }
        let at = usize::from(sector - 1) * slot(geometry);
        let len = usize::from(geometry.sector_len(sector));
        self.block.as_ref()?.bytes().get(at..at + len)
    }

    /// The physical copies of `sector` as they are now, in copy order.
    pub fn copies(&self, sector: u16) -> impl Iterator<Item = SectorCopy<'_>> {
        let geometry = self.state.geometry;
        let formatted = (self.state.formats > 0)
            .then(|| self.held(sector))
            .flatten()
            .map(|data| SectorCopy {
                angle: None,
                mfm: geometry.mfm,
                size: geometry.sector_len(sector),
                status: STATUS_GOOD,
                weak: None,
                data,
            });
        let base = (self.state.formats == 0)
            .then(|| self.image.copies(sector))
            .into_iter()
            .flatten();
        formatted
            .into_iter()
            .chain(base)
            .enumerate()
            .map(move |(index, mut copy)| {
                if index == 0
                    && let Some(data) = self.held(sector)
                {
                    copy.data = data;
                    if self.written(sector) {
                        copy.size = geometry.sector_len(sector);
                        copy.status = STATUS_GOOD;
                        copy.weak = None;
                    }
                }
                copy
            })
    }

    /// Stores `data` over the first copy of `sector`, which becomes a good
    /// sector. Returns `false`, changing nothing, for a read-only disk, a
    /// sector the disk does not have or data of another length.
    #[must_use]
    pub fn write(&mut self, sector: u16, data: &[u8]) -> bool {
        let geometry = self.state.geometry;
        if !(1..=geometry.sectors).contains(&sector)
            || data.len() != usize::from(geometry.sector_len(sector))
            || self.copies(sector).next().is_none()
        {
            return false;
        }
        let at = usize::from(sector - 1) * slot(geometry);
        let flag = self.room + usize::from(sector - 1);
        let Some(block) = &mut self.block else {
            return false;
        };
        let stored = block.write(at, data) && block.set(flag, 1);
        if stored {
            self.state.revision += 1;
        }
        stored
    }

    /// Replaces the disk with a zero-filled one of `geometry`. Returns
    /// `false`, changing nothing, for a read-only disk or a geometry that
    /// does not fit.
    #[must_use]
    pub fn format(&mut self, geometry: Geometry) -> bool {
        if !self.fits(geometry) {
            return false;
        }
        let Some(block) = &mut self.block else {
            return false;
        };
        if !block.fill(0, block.len(), 0) {
            return false;
        }
        self.state.geometry = geometry;
        self.state.formats = self.state.formats.saturating_add(1);
        self.state.revision += 1;
        true
    }

    /// Everything written over the image, as the host persists it.
    #[must_use]
    pub fn delta(&self) -> DiskDelta {
        let geometry = self.state.geometry;
        let changes = (1..=geometry.sectors)
            .filter(|&sector| self.written(sector))
            .filter_map(|sector| {
                self.held(sector).map(|data| Change {
                    sector,
                    data: data.to_vec(),
                })
            })
            .collect();
        DiskDelta {
            format: (self.state.formats > 0).then_some(geometry),
            changes,
            revision: self.state.revision,
        }
    }

    /// Applies saved delta bytes to a disk just mounted.
    ///
    /// # Errors
    /// Rejects malformed bytes, a delta of another image, and a change this
    /// disk cannot hold. The disk is then unusable and must be mounted again.
    pub fn load_delta(&mut self, identity: &[u8; 32], bytes: &[u8]) -> Result<(), DeltaError> {
        let delta = DiskDelta::decode(bytes, identity, self.image.geometry())?;
        if let Some(format) = delta.format
            && !self.format(format)
        {
            return Err(DeltaError::Malformed);
        }
        for change in &delta.changes {
            if !self.write(change.sector, &change.data) {
                return Err(DeltaError::Malformed);
            }
        }
        self.state.revision = delta.revision;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::parse_disk;

    const ID: MemId = MemId {
        path: *b"DISK",
        key: 1,
    };
    const ROOM: usize = 1040 * 128;

    fn image() -> DiskImage {
        let bytes = vec![0x5a; 720 * 128];
        parse_disk(&bytes, Some("xfd")).unwrap()
    }

    fn disk() -> Disk {
        Disk::new(image(), ID, ROOM, false)
    }

    fn first(disk: &Disk, sector: u16) -> Vec<u8> {
        disk.copies(sector).next().unwrap().data.to_vec()
    }

    const ENHANCED: Geometry = Geometry {
        sector_size: 128,
        sectors: 1040,
        sectors_per_track: 26,
        sides: 1,
        tracks: 40,
        mfm: true,
        boot_sectors: 3,
    };

    #[test]
    fn writes_leave_the_image_untouched() {
        let mut disk = disk();
        assert!(disk.write(5, &[1; 128]));
        assert_eq!(first(&disk, 5), [1; 128]);
        assert_eq!(disk.image().copies(5).next().unwrap().data, [0x5a; 128]);
        assert_eq!(*disk.image(), image());
        assert_eq!(disk.delta().revision(), 1);
        assert!(!disk.write(721, &[1; 128]));
        assert!(!disk.write(5, &[1; 256]));
    }

    #[test]
    fn a_read_only_disk_has_no_block() {
        let mut protected = Disk::new(image(), ID, ROOM, true);
        assert!(protected.block().is_none());
        assert!(!protected.write(1, &[0; 128]));
        assert!(!protected.format(ENHANCED));
        assert_eq!(first(&protected, 1), [0x5a; 128]);

        let large = parse_disk(&vec![0; FLOPPY_BYTES + 256], Some("xfd")).unwrap();
        let large = Disk::new(large, ID, ROOM, false);
        assert!(large.write_protected() && large.block().is_none());
    }

    #[test]
    fn delta_round_trips_and_is_bound_to_its_image() {
        let mut written = disk();
        assert!(written.write(720, &[7; 128]));
        assert!(written.write(1, &[9; 128]));
        let identity = [3; 32];
        let bytes = written.delta().encode(&identity, image().geometry());

        let mut loaded = disk();
        loaded.load_delta(&identity, &bytes).unwrap();
        assert_eq!(loaded.state(), written.state());
        assert_eq!(loaded.delta(), written.delta());
        assert_eq!(first(&loaded, 720), [7; 128]);
        assert_eq!(
            disk().load_delta(&[4; 32], &bytes),
            Err(DeltaError::IdentityMismatch)
        );
        assert_eq!(
            disk().load_delta(&identity, &bytes[..bytes.len() - 1]),
            Err(DeltaError::Malformed)
        );
    }

    #[test]
    fn format_replaces_the_base_with_zeros() {
        let mut formatted = disk();
        assert!(formatted.write(5, &[1; 128]));
        assert!(formatted.format(ENHANCED));
        assert_eq!(first(&formatted, 5), [0; 128]);
        assert_eq!(formatted.copies(1040).count(), 1);
        assert_eq!(formatted.copies(1041).count(), 0);
        assert!(formatted.delta().changes().is_empty());
        let identity = [3; 32];
        let bytes = formatted.delta().encode(&identity, image().geometry());
        let mut loaded = disk();
        loaded.load_delta(&identity, &bytes).unwrap();
        assert_eq!(loaded.delta(), formatted.delta());

        let too_large = Geometry {
            sector_size: 256,
            ..ENHANCED
        };
        assert!(!disk().format(too_large));
    }

    #[test]
    fn restore_rejects_a_geometry_the_disk_cannot_have() {
        let mut target = disk();
        let mut state = target.state();
        state.geometry = ENHANCED;
        assert!(target.restore_state(state).is_err());
        state.formats = 1;
        assert!(target.restore_state(state).is_ok());
        state.write_protected = true;
        assert!(target.restore_state(state).is_err());
    }
}

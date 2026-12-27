// SPDX-License-Identifier: MPL-2.0
//! The disk in a drive: an image that never changes, and what was written.

use alloc::vec::Vec;

use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use super::track::plain;
use super::{Cell, FloppyImage, ImageError, Kind};

/// First byte of the exported writes.
const VERSION: u8 = 1;
/// Bytes before the cells of an exported track.
const TRACK_HEADER: usize = 5;
/// Bits of the third one.
const DOUBLE_DENSITY: u8 = 0x01;
const HIGH_RATE: u8 = 0x02;

/// Places of the head: 83 cylinders with two sides.
const PLACES: usize = 83 * 2;
/// Bytes in the longest turn, that of 2HD at 300 rpm.
const LONGEST: usize = 12_500;
/// Bytes of the block for a place: those of a turn, then a bit for each.
const STRIDE: usize = LONGEST + LONGEST.div_ceil(8);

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
            Kind::HighDensity => self.high_rate && self.rpm >= 300,
        }
    }

    /// Bytes that a written track keeps.
    const fn kept(self, kind: Kind) -> usize {
        if self.fits(kind) { self.cells() } else { 0 }
    }

    /// Number of the place, in the order of cylinder and side.
    fn place(self) -> Option<usize> {
        let place = usize::from(self.cylinder) * 2 + usize::from(self.side);
        (self.side < 2 && self.rpm != 0 && place < PLACES).then_some(place)
    }
}

/// How a track was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Track {
    /// 0 if nothing was written since the image.
    #[id(1)]
    rpm: u16,
    #[id(2)]
    double_density: bool,
    #[id(3)]
    high_rate: bool,
}

impl Track {
    const UNTOUCHED: Self = Self {
        rpm: 0,
        double_density: false,
        high_rate: false,
    };

    const fn of(head: Head) -> Self {
        Self {
            rpm: head.rpm,
            double_density: head.double_density,
            high_rate: head.high_rate,
        }
    }

    fn head(self, place: usize) -> Head {
        // There are 166 places.
        let place = u8::try_from(place).unwrap_or(u8::MAX);
        Head {
            cylinder: place / 2,
            side: place % 2,
            double_density: self.double_density,
            high_rate: self.high_rate,
            rpm: self.rpm,
        }
    }
}

/// How each track was written: the part of a [`FloppyDisk`] that a state has
/// beside its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Tracks {
    /// By cylinder of the drive, then side.
    #[id(1)]
    tracks: [Track; PLACES],
}

impl Tracks {
    /// Nothing was written.
    pub const UNTOUCHED: Self = Self {
        tracks: [Track::UNTOUCHED; PLACES],
    };

    /// Check a loaded state.
    ///
    /// # Errors
    /// No sequence of writes leads to it.
    pub fn validate(&self) -> Result<(), StateError> {
        let valid = |track: &Track| track.rpm != 0 || *track == Track::UNTOUCHED;
        if self.tracks.iter().all(valid) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// The place for a disk in a drive: an image, or none, and the tracks that were
/// written since. A state has [`Self::tracks`] and [`Self::block`].
pub struct FloppyDisk {
    image: Option<FloppyImage>,
    tracks: Tracks,
    /// The written tracks, as the difference (XOR) to what the image gives at
    /// the settings of the write. Zero for a track that was not written.
    patch: MemBlock,
    /// Host bookkeeping only. A restore invalidates the last export too.
    revision: u64,
}

impl FloppyDisk {
    /// Maximum length of a rule 12 patch, including the version byte.
    pub const MAX_PATCH: usize = 1 + PLACES * (TRACK_HEADER + STRIDE);

    /// The disk as the image has it, or an empty drive. The block of the writes
    /// gets the name `id`.
    #[must_use]
    pub fn new(id: MemId, image: Option<FloppyImage>) -> Self {
        Self {
            image,
            tracks: Tracks::UNTOUCHED,
            patch: MemBlock::new(id, MemClass::Durable, PLACES * STRIDE),
            revision: 0,
        }
    }

    /// The image without the writes.
    #[must_use]
    pub const fn image(&self) -> Option<&FloppyImage> {
        self.image.as_ref()
    }

    /// How the tracks were written.
    #[must_use]
    pub const fn tracks(&self) -> &Tracks {
        &self.tracks
    }

    /// Take the tracks of a state. The owner checked them, and that the state
    /// is for this image. The bytes come with [`Self::block_mut`].
    pub const fn restore(&mut self, tracks: Tracks) {
        self.tracks = tracks;
        self.revision = self.revision.wrapping_add(1);
    }

    /// What was written, without a byte of the image.
    #[must_use]
    pub const fn block(&self) -> &MemBlock {
        &self.patch
    }

    /// For a load of a state, paired with [`Self::restore`]. The kernel also
    /// visits this block to change page stamps at every cut. Only restoring
    /// the tracks invalidates an export during a load.
    pub const fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.patch
    }

    /// Changes on writes or restores, local to this instance of the drive.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Something was written.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.tracks != Tracks::UNTOUCHED
    }

    /// The writes as bytes, the same for the same writes. Rule 10 of the crate
    /// has the layout.
    #[must_use]
    pub fn export(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        self.append_tracks(&mut bytes, false);
        bytes
    }

    /// Append the canonical differences for a save overlay (rule 12).
    pub fn append_patch(&self, bytes: &mut Vec<u8>) {
        self.append_tracks(bytes, true);
    }

    fn append_tracks(&self, bytes: &mut Vec<u8>, differences: bool) {
        bytes.push(VERSION);
        let Some(image) = &self.image else {
            return;
        };
        for (place, track) in self.tracks.tracks.iter().enumerate() {
            if *track == Track::UNTOUCHED {
                continue;
            }
            let head = track.head(place);
            let density = if head.double_density {
                DOUBLE_DENSITY
            } else {
                0
            };
            let rate = if head.high_rate { HIGH_RATE } else { 0 };
            bytes.extend([head.cylinder, head.side, density | rate]);
            bytes.extend(head.rpm.to_le_bytes());
            let count = head.kept(image.kind());
            if differences {
                let track = &self.patch.bytes()[place * STRIDE..][..STRIDE];
                bytes.extend_from_slice(&track[..count]);
                bytes.extend_from_slice(&track[LONGEST..][..count.div_ceil(8)]);
                // Ignore unused bits even if the block came from a state file.
                if count % 8 != 0
                    && let Some(last) = bytes.last_mut()
                {
                    *last &= (1 << (count % 8)) - 1;
                }
                continue;
            }
            let cells: Vec<_> = (0..count).map(|at| self.cell(head, at)).collect();
            bytes.extend(cells.iter().map(|cell| cell.value));
            bytes.extend(cells.chunks(8).map(|cells| {
                let bits = cells.iter().rev();
                bits.fold(0, |all, cell| all << 1 | u8::from(cell.missing_clock))
            }));
        }
    }

    /// Replace all writes by those that [`Self::export`] gave for a disk with
    /// this image. The owner checks that the image is the same.
    ///
    /// # Errors
    /// The bytes are no writes to a disk of this kind, or the drive is empty.
    /// Nothing changes then.
    pub fn import(&mut self, bytes: &[u8]) -> Result<(), ImageError> {
        self.replace_tracks(bytes, false)
    }

    /// Apply a rule 12 patch after the owner has checked the base image.
    ///
    /// # Errors
    /// Refuses a malformed patch or an empty drive without changing the disk.
    pub fn import_patch(&mut self, bytes: &[u8]) -> Result<(), ImageError> {
        self.replace_tracks(bytes, true)
    }

    fn replace_tracks(&mut self, bytes: &[u8], differences: bool) -> Result<(), ImageError> {
        let (&version, mut rest) = bytes.split_first().ok_or(ImageError::Unknown)?;
        if version != VERSION {
            return Err(ImageError::Unknown);
        }
        let kind = self.image.as_ref().ok_or(ImageError::Inconsistent)?.kind();
        let mut written: Vec<(usize, TrackBytes<'_>)> = Vec::new();
        while !rest.is_empty() {
            let (track, after) = read_track(rest, kind)?;
            let place = track.head.place().ok_or(ImageError::Inconsistent)?;
            // In the order of the export, each once.
            if written.last().is_some_and(|(last, ..)| *last >= place) {
                return Err(ImageError::Inconsistent);
            }
            written.push((place, track));
            rest = after;
        }
        self.restore(Tracks::UNTOUCHED);
        let cleared = self.patch.fill(0, PLACES * STRIDE, 0);
        debug_assert!(cleared, "the whole block");
        for (place, track) in written {
            let TrackBytes {
                head,
                values,
                clocks,
            } = track;
            self.tracks.tracks[place] = Track::of(head);
            if differences {
                let start = place * STRIDE;
                let stored =
                    self.patch.write(start, values) && self.patch.write(start + LONGEST, clocks);
                debug_assert!(stored, "a validated track");
            } else {
                for (at, &value) in values.iter().enumerate() {
                    let cell = Cell {
                        value,
                        missing_clock: clocks[at / 8] >> (at % 8) & 1 != 0,
                    };
                    self.patch(place, head, at, cell);
                }
            }
        }
        Ok(())
    }

    /// Byte number `at` after the index.
    #[must_use]
    pub fn cell(&self, head: Head, at: usize) -> Cell {
        let gap = plain(super::gap(head.double_density));
        let Some(image) = &self.image else {
            return gap;
        };
        let written = head
            .place()
            .map(|place| (place, self.tracks.tracks[place]))
            .filter(|(_, track)| *track != Track::UNTOUCHED);
        let Some((place, track)) = written else {
            return original(image, head, at);
        };
        if track != Track::of(head) || at >= head.kept(image.kind()) {
            return gap;
        }
        let Cell {
            value,
            missing_clock,
        } = original(image, head, at);
        let (byte, bit) = self.difference(place, at);
        Cell {
            value: value ^ byte,
            missing_clock: missing_clock ^ bit,
        }
    }

    /// Replace byte number `at` after the index. One after the last whole
    /// byte of the turn is lost, and so is one where the drive has no track.
    pub fn write(&mut self, head: Head, at: usize, cell: Cell) {
        let (Some(image), Some(place)) = (&self.image, head.place()) else {
            return;
        };
        let kept = head.kept(image.kind());
        self.revision = self.revision.wrapping_add(1);
        let before = self.tracks.tracks[place];
        if before != Track::of(head) {
            self.tracks.tracks[place] = Track::of(head);
            // Nothing of the old settings is left. An untouched track has only
            // zeros, except in a damaged state.
            let cleared = self.patch.fill(place * STRIDE, STRIDE, 0);
            debug_assert!(cleared, "a place of the block");
            if before != Track::UNTOUCHED {
                let gap = plain(super::gap(head.double_density));
                for at in 0..kept {
                    self.patch(place, head, at, gap);
                }
            }
        }
        if at < kept {
            self.patch(place, head, at, cell);
        }
    }

    /// The difference to the image of a byte and its clock.
    fn difference(&self, place: usize, at: usize) -> (u8, bool) {
        let track = &self.patch.bytes()[place * STRIDE..][..STRIDE];
        (track[at], track[LONGEST + at / 8] >> (at % 8) & 1 != 0)
    }

    /// Make a byte of a track that keeps it read as `cell`.
    fn patch(&mut self, place: usize, head: Head, at: usize, cell: Cell) {
        let Some(image) = &self.image else {
            return;
        };
        let original = original(image, head, at);
        let byte = original.value ^ cell.value;
        let bit = original.missing_clock != cell.missing_clock;
        let (old_byte, old_bit) = self.difference(place, at);
        let mut stored = true;
        if byte != old_byte {
            stored &= self.patch.set(place * STRIDE + at, byte);
        }
        if bit != old_bit {
            let flip = |clocks: &mut [u8]| clocks[0] ^= 1 << (at % 8);
            let clocks = place * STRIDE + LONGEST + at / 8;
            stored &= self.patch.update(clocks, 1, flip);
        }
        debug_assert!(stored, "a place of the block");
    }
}

/// Byte number `at` after the index, as the image has it.
fn original(image: &FloppyImage, head: Head, at: usize) -> Cell {
    let readable = head.fits(image.kind()) && head.rpm == image.rpm();
    let place = readable.then_some((head.cylinder, head.side));
    image.cell(place, head.double_density, head.cells(), at)
}

struct TrackBytes<'a> {
    head: Head,
    values: &'a [u8],
    clocks: &'a [u8],
}

/// One exported track and the bytes after it.
fn read_track(bytes: &[u8], kind: Kind) -> Result<(TrackBytes<'_>, &[u8]), ImageError> {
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
    let count = head.kept(kind);
    let (values, rest) = super::cut(rest, count)?;
    let (clocks, rest) = super::cut(rest, count.div_ceil(8))?;
    // The bits after the last byte.
    if count % 8 != 0 && clocks.last().is_some_and(|last| last >> (count % 8) != 0) {
        return Err(ImageError::Inconsistent);
    }
    Ok((
        TrackBytes {
            head,
            values,
            clocks,
        },
        rest,
    ))
}

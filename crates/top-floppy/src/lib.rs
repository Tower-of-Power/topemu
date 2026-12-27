// SPDX-License-Identifier: MPL-2.0
//! Floppy disk images, and the bytes that a track passes to the head.
//!
//! # Overview
//!
//! [`FloppyImage::open`] reads the disks of a file. An image never changes. A
//! [`FloppyDisk`] is an image and what was written since. The image holds
//! sectors; [`FloppyDisk::cell`] gives the formatted track around them byte by
//! byte: sync bytes, marks, checksums and gaps. The crate has no time and no
//! state of a drive. The board says how the drive is set and which byte is
//! under the head.
//!
//! # Formats
//!
//! 1. **Plain sector dump.** The sectors in order of cylinder, side and
//!    number, without a header. The size of the file gives the layout: 80
//!    cylinders of 8 or 9 sectors with 512 bytes (2DD), 77 or 80 cylinders of
//!    8 sectors with 1024 bytes (2HD, 360 rpm), or 80 cylinders of 18 sectors
//!    with 512 bytes (2HD, 300 rpm). `single-source (Geartowns)` \[1].
//! 2. **D88 container.** Little endian. The disk header has the name at 0,
//!    the write protection at `1Ah` (`10h`), the media byte at `1Bh`, the size
//!    of the disk at `1Ch` and the track offsets from `20h`, by cylinder and
//!    side, 0 for a track without a format. There are 164 offsets, or fewer:
//!    then the first track starts where they end. A sector has a header of 16
//!    bytes: cylinder, head, number, length code, the count of sectors in the
//!    track (16 bits), density (`40h` single), data mark (`10h` deleted),
//!    status, and at `0Eh` the length of the data that follows. The status
//!    `A0h` is a bad checksum of the ID, `B0h` of the data, `E0h` a missing
//!    ID, `F0h` missing data. More disks can follow in the file.
//!    `single-source (Geartowns)` \[1].
//! 3. **Refused.** An offset or length outside the disk, a track with more
//!    than 255 sectors, tracks that together are longer than the disk, a
//!    further disk that is cut, and the media bytes `30h` and `40h`. Also a
//!    dump of another size: Geartowns takes one with a filler of `E5h` after
//!    it and some 2HD dumps without their last tracks. Bytes of one value
//!    after the last disk of a container are a filler. `choice`.
//! 4. **Kind.** A disk is 2HD if its media byte says so or if a track has more
//!    than 4608 bytes by the length codes of its sectors. It has 300 rpm if
//!    it is 2DD, or if more than half of its formatted tracks need more than
//!    a turn at 360 rpm. A 2DD disk with the media byte of 2D and nothing
//!    from track 84 on has only every second cylinder of an 80-cylinder
//!    drive. `single-source (Geartowns)` \[1].
//!
//! # Track
//!
//! 5. **Layout.** The images have no gaps, so the track gets those of the IBM
//!    formats. Double density: 80 bytes `4Eh`, index mark, 50 bytes, then
//!    each sector with 22 bytes between ID and data. Single density: 40, 26
//!    and 11 bytes `FFh`. The gap after the data goes by the length code: 27,
//!    54, 84 or 116 bytes, at single density 27, 42, 58 or 138. If they do not
//!    fit in the turn, all get the same shorter length.
//!    `single-source (Geartowns)` \[1]. A sector whose stored length is not
//!    that of its length code passes its stored bytes without a checksum, then
//!    the gap. `choice`: Geartowns fills or cuts the data to the length code
//!    and adds a wrong checksum.
//! 6. **Too many sectors.** Those that do not fit in the turn even without
//!    gaps are not on the track. `choice`: Geartowns lets them overlap.
//! 7. **Mixed density.** A sector of the other density passes as a gap.
//!    `single-source (Geartowns)` \[1].
//! 8. **Writes.** The first write to a track copies all its bytes, and from
//!    then on the copy is the track. A write of a sector and a format both
//!    replace bytes, marks included, and what they leave stays. The disk keeps
//!    the copies beside the image. A turn ends inside a byte, and that part is
//!    not kept, so a sector that a program writes across the index can be
//!    lost. `choice`: Geartowns changes the sectors of its own copy of the
//!    image.
//! 9. **Settings of a write.** A written track reads back only at the density,
//!    bit rate and speed of its last write, and a track with sectors of both
//!    densities keeps those of the written density. `choice`: Geartowns has
//!    one speed for the whole disk and takes that of the last format. A write
//!    at a bit rate that is not that of the coating leaves the track without
//!    a format, and so does one to a 2DD disk at 360 rpm.
//!    `single-source (Geartowns)` \[1].
//! 10. **Export.** The writes as whole tracks, for a local copy of the drive:
//!     a version byte, 1, then each written track in the order of cylinder and
//!     side. A track has the cylinder, the side, the settings (`01h` double
//!     density, `02h` bit rate of 2HD), the turns per minute (16 bits, little
//!     endian), the bytes of the turn, and a bit for each that is set if its
//!     clock is special, low bit first. A track that rule 9 leaves without a
//!     format has no bytes. Unchanged cells can contain image data. `choice`.
//!
//! 11. **State.** The writes are in a block of fixed size, for 83 cylinders with
//!     two sides and the longest turn. A byte in it is the XOR with the one that
//!     the image gives at the settings of the write, so a state has no byte of
//!     the image (ADR-0070 W1). A track that was not written is zero there. A
//!     write outside of those cylinders is lost. `choice`.
//! 12. **Save overlay.** ADR-0070 W1–W4 uses the framing of rule 10, with
//!     the differences of rule 11 for both data and clock bits. A track
//!     header matters even if its patch is all zeros. It fixes the settings
//!     at which the drive can read the track. The owner checks the base
//!     digest before applying a patch. `choice`.
//!
//! # References
//!
//! 1. Geartowns, `ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`:
//!    `src/drive/floppy_image.cpp:51-58` and `878-915` (dumps), `188-218` and
//!    `917-975` (container), `src/drive/floppy_image.h:82-99` (fields),
//!    `src/drive/floppy_disk.cpp:178-204` and `300-345` (sectors, kind),
//!    `src/drive/mb8877.cpp:29-47` and `1019-1142` (track), `802-840`,
//!    `899-914` and `1144-1249` (writes), `src/drive/floppy_disk.cpp:223-273`,
//!    `src/drive/fdc_inline.h:95-124` and `173-185` (settings).
//!
//! The source was read for behaviour; no code is taken from it.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod disk;
mod track;

use alloc::vec::Vec;
use core::ops::Range;

pub use disk::{FloppyDisk, Head, Tracks};
pub use track::Cell;
use track::{Cells, FM, Format, MFM, SYNC, plain};

/// Sizes in the D88 container.
const NAME_AND_FLAGS: usize = 0x20;
const TRACKS: usize = 164;
const SECTOR_HEADER: usize = 16;
/// Sector numbers have one byte.
const MAX_SECTORS: usize = 255;
/// Fields of the disk header.
const PROTECTION: usize = 0x1a;
const MEDIA: usize = 0x1b;
const DISK_SIZE: usize = 0x1c;
/// Media byte: 40 cylinders, 80 cylinders, 2HD.
const MEDIA_2D: u8 = 0x00;
const MEDIA_2DD: u8 = 0x10;
const MEDIA_2HD: u8 = 0x20;
/// Tracks on a disk that has only every second cylinder of the drive.
const TRACKS_2D: usize = 84;
/// Data in a track of 2DD at most.
const LARGEST_2DD: usize = 9 * 512;
/// Bytes in one turn of 2HD at 360 rpm.
const TURN_2HD: usize = 10_416;
/// Fields of a sector header.
const SINGLE_DENSITY: u8 = 0x40;
const DELETED: u8 = 0x10;
/// Values of the status byte of a sector.
const BAD_ID_CRC: u8 = 0xa0;
const BAD_DATA_CRC: u8 = 0xb0;
const NO_ID: u8 = 0xe0;
const NO_DATA: u8 = 0xf0;

/// Address marks.
const INDEX_MARK: u8 = 0xfc;
const ID_MARK: u8 = 0xfe;
const DATA_MARK: u8 = 0xfb;
const DELETED_MARK: u8 = 0xf8;
/// Byte before the index mark at double density.
const INDEX_SYNC: u8 = 0xc2;

const ID_BYTES: usize = 4;

/// Why a file is not a disk image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageError {
    /// Neither a container nor the size of a sector dump.
    Unknown,
    /// A part of the file does not agree with the rest.
    Inconsistent,
}

/// Coating of a disk, which sets its bit rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 2D and 2DD, 250 kbit/s.
    DoubleDensity,
    /// 2HD, 500 kbit/s.
    HighDensity,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Sector {
    /// Cylinder, head, number and length code, as in the ID field.
    id: [u8; ID_BYTES],
    single_density: bool,
    deleted: bool,
    status: u8,
    data: Range<usize>,
}

impl Sector {
    /// Bytes of data that the ID tells a controller to read.
    fn length(&self) -> usize {
        128 << (self.id[3] & 3)
    }
}

/// One disk. Its bytes never change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloppyImage {
    bytes: Vec<u8>,
    has_header: bool,
    kind: Kind,
    rpm: u16,
    /// 40 cylinders, which are every second one of an 80-cylinder drive.
    every_second: bool,
    protected: bool,
    /// By cylinder, then side.
    tracks: Vec<Vec<Sector>>,
}

/// Layout of a plain sector dump.
struct Dump {
    kind: Kind,
    rpm: u16,
    cylinders: u8,
    sectors: u8,
    /// A sector has 128 bytes shifted left by this.
    length: u8,
}

const fn dump(kind: Kind, rpm: u16, cylinders: u8, sectors: u8, length: u8) -> Dump {
    Dump {
        kind,
        rpm,
        cylinders,
        sectors,
        length,
    }
}

const DUMPS: [Dump; 5] = [
    dump(Kind::DoubleDensity, 300, 80, 8, 2),
    dump(Kind::DoubleDensity, 300, 80, 9, 2),
    dump(Kind::HighDensity, 360, 77, 8, 3),
    dump(Kind::HighDensity, 360, 80, 8, 3),
    dump(Kind::HighDensity, 300, 80, 18, 2),
];

impl Dump {
    const fn size(&self) -> usize {
        (self.cylinders as usize * 2 * self.sectors as usize) << (7 + self.length)
    }
}

impl FloppyImage {
    /// The disks in a file: a plain sector dump has one, a D88 container one
    /// or more.
    ///
    /// # Errors
    /// The file is in neither format, or its lengths do not agree.
    pub fn open(bytes: &[u8]) -> Result<Vec<Self>, ImageError> {
        Self::open_container(bytes).or_else(|error| {
            let layout = DUMPS.iter().find(|dump| dump.size() == bytes.len());
            let disk = Self::from_dump(bytes, layout.ok_or(error)?);
            Ok(Vec::from([disk]))
        })
    }

    fn open_container(bytes: &[u8]) -> Result<Vec<Self>, ImageError> {
        let size = disk_size(bytes).ok_or(ImageError::Unknown)?;
        let (disk, mut rest) = cut(bytes, size)?;
        let mut disks = Vec::from([Self::from_container(disk)?]);
        // Some tools fill a file up to a round size.
        while rest.iter().any(|byte| *byte != rest[0]) {
            let size = disk_size(rest).ok_or(ImageError::Inconsistent)?;
            let (disk, after) = cut(rest, size)?;
            disks.push(Self::from_container(disk)?);
            rest = after;
        }
        Ok(disks)
    }

    fn from_dump(bytes: &[u8], layout: &Dump) -> Self {
        let size = 128 << layout.length;
        let sectors = usize::from(layout.sectors);
        let sector = |cylinder, side, number| {
            let track = usize::from(cylinder) * 2 + usize::from(side);
            let start = (track * sectors + usize::from(number) - 1) * size;
            Sector {
                id: [cylinder, side, number, layout.length],
                single_density: false,
                deleted: false,
                status: 0,
                data: start..start + size,
            }
        };
        let numbers = 1..=layout.sectors;
        let track = |(cylinder, side)| numbers.clone().map(|n| sector(cylinder, side, n)).collect();
        let places = (0..layout.cylinders).flat_map(|cylinder| [(cylinder, 0), (cylinder, 1)]);
        Self {
            bytes: bytes.to_vec(),
            has_header: false,
            kind: layout.kind,
            rpm: layout.rpm,
            every_second: false,
            protected: false,
            tracks: places.map(track).collect(),
        }
    }

    /// `disk` has the length that its header gives.
    fn from_container(disk: &[u8]) -> Result<Self, ImageError> {
        let tracks = read_tracks(disk).ok_or(ImageError::Inconsistent)?;
        let media = disk[MEDIA];
        let largest = tracks
            .iter()
            .map(|track| track.iter().map(Sector::length).sum())
            .max();
        let high = media == MEDIA_2HD || largest > Some(LARGEST_2DD);
        // A 1.44 MB disk has more in a track than a turn at 360 rpm takes.
        let formatted = tracks.iter().filter(|track| !track.is_empty()).count();
        let long = tracks.iter().filter(|track| overfull(track)).count();
        let slow = !high || long * 2 > formatted;
        let last = tracks.iter().rposition(|track| !track.is_empty());
        let short = last.is_none_or(|last| last < TRACKS_2D);
        Ok(Self {
            bytes: disk.to_vec(),
            has_header: true,
            kind: if high {
                Kind::HighDensity
            } else {
                Kind::DoubleDensity
            },
            rpm: if slow { 300 } else { 360 },
            every_second: !high && media == MEDIA_2D && short,
            protected: disk[PROTECTION] != 0,
            tracks,
        })
    }

    /// The bytes of this floppy in the file, without the other disks of a
    /// container and without a filler.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The payload of sector 1 on cylinder 0, side 0, for identification.
    /// A container can put it after another sector or mark it unreadable.
    #[must_use]
    pub fn first_sector(&self) -> Option<&[u8]> {
        let sector = self.track(0, 0).iter().find(|s| s.id[..3] == [0, 0, 1])?;
        (sector.status == 0 && !sector.deleted && sector.data.len() == sector.length())
            .then(|| &self.bytes[sector.data.clone()])
    }

    /// The disk has a D88 header. If not, only the size of the file says that
    /// it is a disk.
    #[must_use]
    pub const fn has_header(&self) -> bool {
        self.has_header
    }

    /// Coating of the disk.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// Turns per minute that the disk was written at.
    #[must_use]
    pub const fn rpm(&self) -> u16 {
        self.rpm
    }

    /// The file says that the disk is protected.
    #[must_use]
    pub const fn protected(&self) -> bool {
        self.protected
    }

    /// The track at a place of the head, empty if it is not formatted.
    fn track(&self, cylinder: u8, side: u8) -> &[Sector] {
        let cylinder = usize::from(cylinder);
        let first = match (self.every_second, cylinder % 2) {
            (false, _) => cylinder * 2,
            (true, 0) => cylinder,
            (true, _) => return &[],
        };
        self.tracks
            .get(first + usize::from(side & 1))
            .map_or(&[], Vec::as_slice)
    }

    /// Byte number `cell` after the index, on a track with `cells` bytes in a
    /// turn. `place` is the cylinder of an 80-cylinder drive and the side, or
    /// `None` if the drive cannot read the disk: then only gaps pass.
    fn cell(
        &self,
        place: Option<(u8, u8)>,
        double_density: bool,
        cells: usize,
        cell: usize,
    ) -> Cell {
        let format = if double_density { &MFM } else { &FM };
        let track = place.map_or(&[][..], |(cylinder, side)| self.track(cylinder, side));
        let gap = plain(format.gap);
        let mut left = Cells(cell);

        if left.within(format.gap_before_index).is_some() {
            return gap;
        }
        if left.within(format.zeros).is_some() {
            return plain(0);
        }
        if let Some(byte) = format.mark(&mut left, INDEX_SYNC, INDEX_MARK) {
            return byte;
        }
        if left.within(format.gap_after_index).is_some() {
            return gap;
        }

        let spans = track.iter().map(|sector| format.span(sector.data.len()));
        let gaps = track.iter().map(|sector| format.gap_after(sector));
        let mut end = format.preamble();
        let spare = cells.saturating_sub(end + spans.sum::<usize>());
        let cut = (gaps.sum::<usize>() > spare).then(|| spare / track.len());
        for sector in track {
            let span = format.span(sector.data.len());
            let after = cut.unwrap_or(format.gap_after(sector));
            end += span;
            if end > cells {
                break;
            }
            if let Some(cell) = left.within(span) {
                if sector.single_density == double_density {
                    break;
                }
                return self.sector_cell(format, sector, cell).unwrap_or(gap);
            }
            if left.within(after).is_some() {
                break;
            }
            end += after;
        }
        gap
    }

    /// Byte of a sector from the zeros before its ID to the end of its data,
    /// or `None` in a gap.
    fn sector_cell(&self, format: &Format, sector: &Sector, cell: usize) -> Option<Cell> {
        let mut left = Cells(cell);
        if left.within(format.zeros).is_some() {
            return Some(plain(0));
        }
        let id = format.mark(&mut left, SYNC, ID_MARK).or_else(|| {
            let bad = sector.status == BAD_ID_CRC;
            format.field(&mut left, ID_MARK, &sector.id, bad)
        });
        if id.is_some() {
            return id.filter(|_| sector.status != NO_ID);
        }
        if left.within(format.gap_after_id).is_some() {
            return None;
        }
        if left.within(format.zeros).is_some() {
            return Some(plain(0));
        }
        if sector.status == NO_DATA {
            return None;
        }
        let mark = if sector.deleted {
            DELETED_MARK
        } else {
            DATA_MARK
        };
        let data = &self.bytes[sector.data.clone()];
        format.mark(&mut left, SYNC, mark).or_else(|| {
            if data.len() == sector.length() {
                let bad = sector.status == BAD_DATA_CRC;
                format.field(&mut left, mark, data, bad)
            } else {
                left.within(data.len()).map(|at| plain(data[at]))
            }
        })
    }
}

/// Value of the bytes in a gap.
const fn gap(double_density: bool) -> u8 {
    if double_density { MFM.gap } else { FM.gap }
}

/// Part the first `size` bytes from the rest.
fn cut(bytes: &[u8], size: usize) -> Result<(&[u8], &[u8]), ImageError> {
    bytes.split_at_checked(size).ok_or(ImageError::Inconsistent)
}

/// Size of the disk at the start of `bytes` if it has a D88 header.
fn disk_size(bytes: &[u8]) -> Option<usize> {
    let size = long(bytes, DISK_SIZE)?;
    let known = matches!(bytes[MEDIA], MEDIA_2D | MEDIA_2DD | MEDIA_2HD)
        && matches!(bytes[PROTECTION], 0 | 0x10);
    (known && size >= NAME_AND_FLAGS).then_some(size)
}

/// The tracks of a container, if all are inside the disk.
fn read_tracks(disk: &[u8]) -> Option<Vec<Vec<Sector>>> {
    let entry = |track| NAME_AND_FLAGS + track * 4;
    // A shorter table ends where the first track starts.
    let mut table_end = entry(TRACKS).min(disk.len());
    // No two tracks share bytes, so the table cannot name a part of the disk
    // again and again.
    let mut left = disk.len();
    let mut tracks = Vec::new();
    while entry(tracks.len()) < table_end {
        let offset = long(disk, entry(tracks.len()))?;
        if offset == 0 {
            tracks.push(Vec::new());
            continue;
        }
        table_end = table_end.min(offset);
        let track = read_track(disk, offset)?;
        let sizes = track.iter().map(|sector| SECTOR_HEADER + sector.data.len());
        left = left.checked_sub(sizes.sum())?;
        tracks.push(track);
    }
    // An offset into the table itself.
    (entry(tracks.len()) <= table_end).then_some(tracks)
}

/// The sectors of the track at `start`, if they are inside the disk.
fn read_track(disk: &[u8], start: usize) -> Option<Vec<Sector>> {
    // Each sector has the count of its track. The first one decides.
    let count = short(disk, start.checked_add(4)?)?;
    if count > MAX_SECTORS {
        return None;
    }
    let mut sectors = Vec::with_capacity(count);
    let mut position = start;
    for _ in 0..count {
        let data = position.checked_add(SECTOR_HEADER)?;
        let header = disk.get(position..data)?;
        position = data.checked_add(short(header, 14)?)?;
        disk.get(data..position)?;
        sectors.push(Sector {
            id: [header[0], header[1], header[2], header[3]],
            single_density: header[6] & SINGLE_DENSITY != 0,
            deleted: header[7] & DELETED != 0,
            status: header[8],
            data: data..position,
        });
    }
    Some(sectors)
}

fn short(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(2)?)?;
    Some(usize::from(bytes[0]) | usize::from(bytes[1]) << 8)
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    let high = short(bytes, at.checked_add(2)?)?;
    Some(short(bytes, at)? | high << 16)
}

/// The track does not fit in a turn of 2HD at 360 rpm, even without gaps.
fn overfull(track: &[Sector]) -> bool {
    let sectors = track.iter().map(|sector| MFM.span(sector.length()));
    MFM.preamble() + sectors.sum::<usize>() > TURN_2HD
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation)]
mod tests;

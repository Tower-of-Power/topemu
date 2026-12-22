// SPDX-License-Identifier: MPL-2.0
//! ATX protected disks: the layout, rules 10 to 20 and the typed errors of
//! the parent module's header.
//!
//! The header leaves a few malformed or ambiguous files open (U-3347):
//! a record of any type shorter than 32 bytes is `BadRecordSize`, the sector
//! data region of a sector data chunk is its payload, the last sector list
//! and the last sector data chunk of a record win, and more than 65,535
//! sector copies in one image is `TooLarge`.

use alloc::{collections::BTreeSet, vec, vec::Vec};
use core::ops::Range;

use super::{ANGLE_UNITS, DiskImage, Geometry, MediaError, STATUS_GOOD, SectorCopy};

const FILE_HEADER: usize = 48;
const TRACK_HEADER: usize = 32;
const CHUNK_HEADER: usize = 8;
const ENTRY: usize = 8;

const SECTOR_DATA: u8 = 0x00;
const SECTOR_LIST: u8 = 0x01;
const WEAK_SECTOR: u8 = 0x10;
const EXTENDED_HEADER: u8 = 0x11;

const TRACK_MFM: usize = 0x02;
const TRACK_LONG_STORED: usize = 0x04;

/// Status bits of the file, active high (rule 13).
const FILE_LONG: u8 = 0x04;
const FILE_CRC: u8 = 0x08;
const FILE_MISSING: u8 = 0x10;
const FILE_DELETED: u8 = 0x20;

/// Stored for a sector the file has no bytes for.
const NONE: &[u8] = &[];

/// One entry of a sector list with everything its track says about it.
struct Entry<'a> {
    number: u8,
    flags: u8,
    angle: u16,
    size: u16,
    weak: Option<u16>,
    data: &'a [u8],
}

struct Track<'a> {
    number: u8,
    side: u8,
    mfm: bool,
    /// In file order.
    entries: Vec<Entry<'a>>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes
        .get(at..)?
        .first_chunk()
        .map(|b| u16::from_le_bytes(*b))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    bytes
        .get(at..)?
        .first_chunk()
        .map(|b| usize::try_from(u32::from_le_bytes(*b)).unwrap_or(usize::MAX))
}

pub(super) fn parse(bytes: &[u8]) -> Result<DiskImage, MediaError> {
    if bytes.len() < FILE_HEADER {
        return Err(MediaError::Truncated);
    }
    let mut at = u32_at(bytes, 28).ok_or(MediaError::Truncated)?;
    if at > bytes.len() {
        return Err(MediaError::Truncated);
    }

    let mut tracks = Vec::new();
    let mut seen = BTreeSet::new();
    let mut copies = 0usize;
    loop {
        let tail = &bytes[at..];
        if tail.len() < TRACK_HEADER {
            if tail.is_empty() || u32_at(tail, 0) == Some(0) {
                break;
            }
            return Err(MediaError::Truncated);
        }
        let size = u32_at(tail, 0).ok_or(MediaError::Truncated)?;
        if size < TRACK_HEADER {
            return Err(MediaError::BadRecordSize);
        }
        let record = tail.get(..size).ok_or(MediaError::Truncated)?;
        at += size;
        let (number, face) = (record[8], record[9]);
        if u16_at(record, 4) != Some(0) || face > 1 {
            continue;
        }
        if !seen.insert((number, face)) {
            return Err(MediaError::DuplicateTrack);
        }
        let track = parse_track(record, number, face)?;
        copies += track.entries.len();
        if copies > usize::from(u16::MAX) {
            return Err(MediaError::TooLarge);
        }
        tracks.push(track);
    }
    Ok(assemble(&tracks))
}

/// Walks the chunk chain of a track record and reads its sector list.
fn parse_track(record: &[u8], number: u8, face: u8) -> Result<Track<'_>, MediaError> {
    let count = usize::from(u16_at(record, 10).ok_or(MediaError::Truncated)?);
    let default_size = 128u16 << (record[14] & 3);
    let flags = u32_at(record, 16).ok_or(MediaError::Truncated)?;
    let mut at = u32_at(record, 20).ok_or(MediaError::Truncated)?;

    let mut region: Option<Range<usize>> = None;
    let mut list = None;
    // The weak offset and the extended size code of each physical sector.
    let mut weak = vec![None; count];
    let mut codes = vec![None; count];
    let terminator = loop {
        let size = u32_at(record, at).ok_or(MediaError::UnterminatedChunks)?;
        if size == 0 {
            break at;
        }
        if size < CHUNK_HEADER {
            return Err(MediaError::BadRecordSize);
        }
        let end = at
            .checked_add(size)
            .filter(|&end| end <= record.len())
            .ok_or(MediaError::UnterminatedChunks)?;
        let chunk = &record[at..end];
        match chunk[4] {
            SECTOR_DATA => region = Some(at + CHUNK_HEADER..end),
            SECTOR_LIST => {
                if size < CHUNK_HEADER + ENTRY * count {
                    return Err(MediaError::ShortSectorList);
                }
                list = Some(&chunk[CHUNK_HEADER..CHUNK_HEADER + ENTRY * count]);
            }
            kind @ (WEAK_SECTOR | EXTENDED_HEADER) => {
                let index = usize::from(chunk[5]);
                if index >= count {
                    return Err(MediaError::BadSectorIndex);
                }
                let value = u16_at(chunk, 6).ok_or(MediaError::Truncated)?;
                if kind == WEAK_SECTOR {
                    weak[index] = Some(value);
                } else {
                    codes[index] = Some(value & 3);
                }
            }
            _ => {}
        }
        at = end;
    };
    let region = region.unwrap_or(terminator..record.len());
    let list = list.ok_or(MediaError::MissingSectorList)?;

    let mut entries = Vec::with_capacity(count);
    for (index, entry) in list.chunks_exact(ENTRY).enumerate() {
        let status = entry[1];
        let mut size = default_size;
        if status & FILE_LONG != 0 {
            size = (default_size * 2).min(1024).max(default_size);
            if let Some(code @ (2 | 3)) = codes[index] {
                size = size.max(128 << code);
            }
        }
        let data = if status & FILE_MISSING != 0 {
            NONE
        } else {
            let stored = if flags & TRACK_LONG_STORED != 0 {
                size
            } else {
                default_size
            };
            let start = u32_at(entry, 4).ok_or(MediaError::Truncated)?;
            start
                .checked_add(usize::from(stored))
                .filter(|&end| start >= region.start && start < region.end && end <= region.end)
                .map(|end| &record[start..end])
                .ok_or(MediaError::DataOutOfRange)?
        };
        entries.push(Entry {
            number: entry[0],
            flags: status,
            angle: u16::from_le_bytes([entry[2], entry[3]]),
            size,
            weak: weak[index].filter(|&offset| offset < size),
            data,
        });
    }
    Ok(Track {
        number,
        side: face,
        mfm: flags & TRACK_MFM != 0,
        entries,
    })
}

/// The disk sector size, from track 0 of side 0 (rule 16).
fn sector_size(tracks: &[Track<'_>]) -> u16 {
    let Some(track) = tracks.iter().find(|t| t.number == 0 && t.side == 0) else {
        return 128;
    };
    if !track.mfm {
        return 128;
    }
    let any = |numbers: core::ops::RangeInclusive<u8>, sizes: &[u16]| {
        track
            .entries
            .iter()
            .any(|e| numbers.contains(&e.number) && sizes.contains(&e.size))
    };
    if !any(1..=9, &[128, 256]) && any(1..=9, &[512]) {
        512
    } else if !any(1..=3, &[512, 1024]) && !any(4..=9, &[128]) && any(4..=9, &[256]) {
        256
    } else {
        128
    }
}

/// The controller status of a copy as a 1050 reports it (rule 19).
fn status(flags: u8, long: bool) -> u8 {
    let mut status = STATUS_GOOD;
    if flags & FILE_DELETED != 0 {
        status &= !0x20;
    }
    if flags & FILE_CRC != 0 {
        status &= !0x08;
    }
    if flags & FILE_MISSING != 0 {
        status &= !0x10;
    }
    // Both bits mean a bad address field, which never counts as long.
    let address_error = flags & (FILE_CRC | FILE_MISSING) == FILE_CRC | FILE_MISSING;
    if long && !address_error {
        status &= !0x06;
    }
    status
}

/// Lays the tracks out as logical sectors (rules 17 and 18).
fn assemble(tracks: &[Track<'_>]) -> DiskImage {
    let size = sector_size(tracks);
    let mfm = tracks.iter().any(|t| t.number == 0 && t.side == 0 && t.mfm);
    let spt: u16 = if mfm && size == 128 { 26 } else { 18 };
    let numbered = |e: &Entry<'_>| (1..=spt).contains(&u16::from(e.number));

    let used = |t: &&Track<'_>| t.entries.iter().any(numbered);
    let mut count = tracks
        .iter()
        .filter(used)
        .map(|t| u16::from(t.number) + 1)
        .max()
        .unwrap_or(0)
        .max(40);
    let two_sides = tracks.iter().filter(used).any(|t| t.side == 1);
    if two_sides && count > 40 {
        count = count.max(80);
    }
    let sides = if two_sides { 2 } else { 1 };
    // At most 256 tracks of 26 sectors on two sides.
    let sectors = count * spt * u16::from(sides);
    let geometry = Geometry {
        sector_size: size,
        sectors,
        sectors_per_track: spt,
        sides,
        tracks: count,
        mfm,
        boot_sectors: 3,
    };

    // Reversed, so that the copies of one sector come last file entry first.
    let copies = tracks.iter().rev().flat_map(|track| {
        track
            .entries
            .iter()
            .rev()
            .filter(|&e| numbered(e))
            .map(move |e| {
                let linear = u16::from(track.number) * spt + u16::from(e.number);
                let logical = if track.side == 0 {
                    linear
                } else {
                    sectors + 1 - linear
                };
                let copy = SectorCopy {
                    angle: u16::try_from(u32::from(e.angle) % ANGLE_UNITS).ok(),
                    mfm: track.mfm,
                    size: e.size,
                    status: status(e.flags, e.size > size),
                    weak: e.weak,
                    data: e.data,
                };
                (logical, copy)
            })
    });
    DiskImage::from_copies(geometry, copies)
}

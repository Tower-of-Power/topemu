// SPDX-License-Identifier: MPL-2.0
//! File index of a disc image, read past the emulated drive.
//!
//! The directory reader is `top_disc::iso9660`. It refuses a directory that
//! it reaches twice or that lies too deep, so a cyclic tree ends there. The
//! sector budget here bounds everything else: the descriptors, the number of
//! directories and, with at least 34 bytes for each record, the files.

use alloc::{string::String, vec::Vec};
use core::{fmt::Write, ops::Range};
use top_core::{
    CdMedia, Frame, SectorKind,
    iso9660::{self, DataTrack, Error, Record, Tree},
    mode2::{self, SectorFormat},
};
use top_host_api::{MdDiscFiles, MdDiscFilesStatus as Status, MdFileExtent};

/// Sectors of descriptors and directories read from one disc, 1 MiB.
pub(super) const BLOCKS: u32 = 512;
/// Absolute frame of LBA 0.
const LBA_0: u32 = 150;

/// Why the reader got no block.
enum Stop {
    NotMode1,
    Budget,
    Host,
}

/// List the files of track 1, reading `budget` sectors at most. A tree that
/// cannot be followed to its end gives no files at all.
pub(super) fn index(disc: &CdMedia, budget: u32) -> MdDiscFiles {
    let tracks = disc.tracks();
    let Some(track) = tracks.first().filter(|track| track.data) else {
        return MdDiscFiles::unavailable(Status::NoDataTrack);
    };
    // Between two sessions there are frames that belong to no track.
    let end = disc
        .layout()
        .and_then(|layout| layout.track(1))
        .map_or_else(
            || tracks.get(1).map_or(disc.lead_out(), |next| next.start),
            |track| track.end,
        );
    let blocks = end.saturating_sub(track.index_one);
    let mut left = budget;
    let mut frame = Frame::default();
    let mut read = |block: u32| {
        left = left.checked_sub(1).ok_or(Stop::Budget)?;
        disc.read_normalized(track.index_one + block, &mut frame)
            .map_err(|_| Stop::Host)?;
        if frame.kind != SectorKind::Mode1 || mode2::format(&frame.raw) != SectorFormat::Mode1 {
            return Err(Stop::NotMode1);
        }
        let mut user = [0; iso9660::BLOCK as usize];
        user.copy_from_slice(&frame.raw[16..2064]);
        Ok(user)
    };
    match iso9660::tree(&mut DataTrack::new(blocks, &mut read)) {
        Ok(Some(tree)) => list(&tree, track.index_one, blocks),
        Ok(None) => MdDiscFiles::unavailable(Status::NoVolume),
        Err(Error::Malformed | Error::Read(Stop::NotMode1)) => {
            MdDiscFiles::unavailable(Status::Malformed)
        }
        Err(Error::Read(Stop::Budget)) => MdDiscFiles::unavailable(Status::TooLarge),
        Err(Error::Read(Stop::Host)) => MdDiscFiles::unavailable(Status::Unreadable),
    }
}

/// Where the contents of a file can lie.
struct Space {
    /// Sequence number of the volume.
    volume: u16,
    /// Absolute frame of block 0.
    origin: u32,
    /// End of the volume or, if that comes first, of its track.
    end: u64,
    /// The volume's own structures and its directories. Sorted and disjoint.
    taken: Vec<Range<u64>>,
}

impl Space {
    /// `None` if the volume numbers leave open whether this volume holds the
    /// directories.
    fn of(tree: &Tree, origin: u32, blocks: u32) -> Option<Self> {
        let volume = tree.volume?;
        let directories = || tree.records.iter().filter(|record| record.is_directory());
        if directories().any(|record| record.volume != Some(volume)) {
            return None;
        }
        let mut taken: Vec<_> = tree
            .reserved
            .iter()
            .cloned()
            .chain(directories().map(Record::blocks))
            .filter(|range| !range.is_empty())
            .collect();
        taken.sort_unstable_by_key(|range| range.start);
        taken.dedup_by(|next, last| {
            let joined = next.start <= last.end;
            if joined {
                last.end = last.end.max(next.end);
            }
            joined
        });
        Some(Self {
            volume,
            origin,
            end: blocks.min(tree.blocks).into(),
            taken,
        })
    }

    fn holds(&self, range: &Range<u64>) -> bool {
        let next = self.taken.partition_point(|taken| taken.end <= range.start);
        range.end <= self.end
            && self
                .taken
                .get(next)
                .is_none_or(|taken| range.end <= taken.start)
    }

    /// Where the CDC rows have this block. They count from [`LBA_0`], which
    /// need not be INDEX 01. `None` before it.
    fn lba(&self, block: u32) -> Option<u32> {
        self.origin.checked_add(block)?.checked_sub(LBA_0)
    }
}

fn list(tree: &Tree, origin: u32, blocks: u32) -> MdDiscFiles {
    let Some(space) = Space::of(tree, origin, blocks) else {
        return MdDiscFiles::unavailable(Status::Malformed);
    };
    let mut index = MdDiscFiles::unavailable(Status::Indexed);
    let mut rest = &tree.records[..];
    while let Some(first) = rest.first() {
        // The sections of a file are successive records of one name.
        let more = rest
            .windows(2)
            .take_while(|pair| pair[0].continues() && pair[0].path == pair[1].path)
            .count();
        let (sections, next) = rest.split_at(more + 1);
        rest = next;
        if first.is_directory() {
            continue;
        }
        if let Some(extents) = extents(sections, &space) {
            index.files += 1;
            index.extents.extend(extents);
        } else {
            index.omitted += 1;
        }
    }
    index.extents.sort_unstable();
    index
}

/// The extents of one file. `None` if any of it cannot be placed.
fn extents(sections: &[Record], space: &Space) -> Option<Vec<MdFileExtent>> {
    let here =
        |section: &Record| section.is_contiguous_file() && section.volume == Some(space.volume);
    if sections.last()?.continues() || !sections.iter().all(here) {
        return None;
    }
    let size = sections
        .iter()
        .map(|section| u64::from(section.extent.bytes))
        .sum();
    let mut file_offset = 0;
    let mut extents = Vec::new();
    for section in sections {
        let bytes = section.extent.bytes;
        if bytes == 0 {
            continue;
        }
        if !space.holds(&section.blocks()) {
            return None;
        }
        extents.push(MdFileExtent {
            lba: space.lba(section.extent.start + u32::from(section.extended))?,
            path: shown(&section.path),
            file_offset,
            bytes,
            size,
        });
        file_offset += u64::from(bytes);
    }
    Some(extents)
}

fn shown(path: &[u8]) -> String {
    let mut text = String::with_capacity(path.len());
    for &byte in path {
        if matches!(byte, b' '..=b'~') && byte != b'\\' {
            text.push(char::from(byte));
        } else {
            write!(text, "\\x{byte:02x}").expect("a string takes any text");
        }
    }
    text
}

#[cfg(test)]
mod tests;

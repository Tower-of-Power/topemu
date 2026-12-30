// SPDX-License-Identifier: MPL-2.0
//! File index of a disc image, read past the emulated drive.
//!
//! The directory reader is `top_disc::iso9660`. It refuses a directory that
//! it reaches twice or that lies too deep, so a cyclic tree ends there. The
//! sector budget here bounds everything else: the descriptors, the number of
//! directories and, with at least 34 bytes for each record, the files.

use alloc::{string::String, vec::Vec};
use core::fmt::Write;
use top_core::{
    CdMedia, Frame, SectorKind,
    iso9660::{self, DataTrack, Error, Record},
};
use top_host_api::{MdDiscFiles, MdDiscFilesStatus as Status, MdFileExtent};

/// Sectors of descriptors and directories read from one disc, 1 MiB.
pub(super) const BLOCKS: u32 = 512;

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
    let end = tracks.get(1).map_or(disc.lead_out(), |next| next.start);
    let blocks = end.saturating_sub(track.index_one);
    let mut left = budget;
    let mut frame = Frame::default();
    let mut read = |block: u32| {
        left = left.checked_sub(1).ok_or(Stop::Budget)?;
        disc.read_normalized(track.index_one + block, &mut frame)
            .map_err(|_| Stop::Host)?;
        if frame.kind != SectorKind::Mode1 || frame.raw[15] != 1 {
            return Err(Stop::NotMode1);
        }
        let mut user = [0; iso9660::BLOCK as usize];
        user.copy_from_slice(&frame.raw[16..2064]);
        Ok(user)
    };
    match iso9660::tree(&mut DataTrack::new(blocks, &mut read)) {
        Ok(Some(tree)) => list(&tree.records, blocks),
        Ok(None) => MdDiscFiles::unavailable(Status::NoVolume),
        Err(Error::Malformed | Error::Read(Stop::NotMode1)) => {
            MdDiscFiles::unavailable(Status::Malformed)
        }
        Err(Error::Read(Stop::Budget)) => MdDiscFiles::unavailable(Status::TooLarge),
        Err(Error::Read(Stop::Host)) => MdDiscFiles::unavailable(Status::Unreadable),
    }
}

fn list(records: &[Record], blocks: u32) -> MdDiscFiles {
    let mut index = MdDiscFiles::unavailable(Status::Indexed);
    let mut rest = records;
    while let Some(first) = rest.first() {
        // The sections of a file are successive records of one name.
        let same = rest
            .iter()
            .take_while(|record| record.path == first.path)
            .count();
        let more = rest[..same]
            .iter()
            .take_while(|record| record.continues())
            .count();
        let (sections, next) = rest.split_at((more + 1).min(same));
        rest = next;
        if first.is_directory() {
            continue;
        }
        if let Some(extents) = extents(sections, blocks) {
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
fn extents(sections: &[Record], blocks: u32) -> Option<Vec<MdFileExtent>> {
    if sections.last()?.continues() || !sections.iter().all(Record::is_contiguous_file) {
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
        if section.blocks().end > u64::from(blocks) {
            return None;
        }
        extents.push(MdFileExtent {
            lba: section.extent.start + u32::from(section.extended),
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

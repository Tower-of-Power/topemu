// SPDX-License-Identifier: MPL-2.0
//! ISO 9660 files of a Mega CD disc, to name the source of CDC bytes.
//!
//! The index comes from the disc image, not from what the drive read. It
//! lists what the directory records say and nothing else: a game that finds
//! its data by sector number can keep data that no file covers.

use alloc::{string::String, vec::Vec};

/// File bytes in one sector.
const BLOCK: u32 = 2048;

/// Whether the files of a disc are known, and if not, why.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MdDiscFilesStatus {
    Indexed,
    /// Track 1 is audio.
    NoDataTrack,
    /// Track 1 holds no ISO 9660 volume.
    NoVolume,
    /// The volume or its directory tree breaks the format.
    Malformed,
    /// The directory tree is over the reader's limit.
    TooLarge,
    /// The host could not read the image.
    Unreadable,
}

impl MdDiscFilesStatus {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Indexed => "indexed",
            Self::NoDataTrack => "no_data_track",
            Self::NoVolume => "no_volume",
            Self::Malformed => "malformed",
            Self::TooLarge => "too_large",
            Self::Unreadable => "unreadable",
        }
    }
}

/// Consecutive sectors of one file.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct MdFileExtent {
    /// First sector of the contents, counted like the LBA of the CDC rows.
    pub lba: u32,
    /// Names from the root down, joined with `/`, as the disc spells them,
    /// version suffix included. A byte outside printable ASCII, and a
    /// backslash, is written `\xNN`.
    pub path: String,
    /// Offset in the file of the first byte. Nonzero in the later sections of
    /// a file recorded in several.
    pub file_offset: u64,
    pub bytes: u32,
    /// Length of the whole file.
    pub size: u64,
}

impl MdFileExtent {
    /// Whether `path` names this file, with or without its version suffix, or
    /// a directory above it. Letter case counts.
    #[must_use]
    pub fn is_under(&self, path: &str) -> bool {
        let folder = path.strip_suffix('/').unwrap_or(path);
        self.path == path
            || versionless(&self.path) == path
            || self
                .path
                .strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with('/'))
    }
}

fn versionless(path: &str) -> &str {
    match path.rsplit_once(';') {
        Some((name, version))
            if !version.is_empty() && version.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            name
        }
        _ => path,
    }
}

/// The part of a raw sector span that belongs to one file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MdFileSpan<'a> {
    pub extent: &'a MdFileExtent,
    /// First byte, counted from the start of the raw span.
    pub offset: u32,
    pub file_offset: u64,
    pub bytes: u32,
}

/// Files of one disc of the set.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MdDiscFiles {
    pub status: MdDiscFilesStatus,
    /// Files in the index. An empty one has no extent.
    pub files: u32,
    /// Files left out: interleaved, associated, with a section missing or on
    /// another volume of a set, or (partly) outside the volume or track 1,
    /// before LBA 0 or over the volume's own structures.
    pub omitted: u32,
    /// Sorted. Two files can share sectors.
    pub extents: Vec<MdFileExtent>,
}

impl MdDiscFiles {
    /// A disc without an index.
    #[must_use]
    pub const fn unavailable(status: MdDiscFilesStatus) -> Self {
        Self {
            status,
            files: 0,
            omitted: 0,
            extents: Vec::new(),
        }
    }

    /// Files in `bytes` bytes from raw offset `offset` of the sector at `lba`,
    /// whose user data starts at raw offset `user`
    /// ([`MdCdcSector::user`](super::MdCdcSector::user)). The sync pattern,
    /// the headers, the error correction and what follows the last byte of a
    /// file belong to none.
    pub fn spans(
        &self,
        lba: i32,
        user: u16,
        offset: u16,
        bytes: u32,
    ) -> impl Iterator<Item = MdFileSpan<'_>> {
        let [user, raw] = [user, offset].map(u32::from);
        let first = raw.max(user);
        let end = raw.saturating_add(bytes);
        // The pregap has no file.
        let sector = u32::try_from(lba).ok();
        let candidates = sector.map_or(0, |lba| self.extents.partition_point(|row| row.lba <= lba));
        self.extents[..candidates].iter().filter_map(move |extent| {
            let block = u64::from(sector? - extent.lba) * u64::from(BLOCK);
            let left = u64::from(extent.bytes).checked_sub(block)?;
            let left = u32::try_from(left).unwrap_or(u32::MAX).min(BLOCK);
            let bytes = end.min(user + left).checked_sub(first)?;
            (bytes != 0).then(|| MdFileSpan {
                extent,
                offset: first - raw,
                file_offset: extent.file_offset + block + u64::from(first - user),
                bytes,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extent(lba: u32, path: &str, file_offset: u64, bytes: u32) -> MdFileExtent {
        MdFileExtent {
            lba,
            path: path.into(),
            file_offset,
            bytes,
            size: file_offset + u64::from(bytes),
        }
    }

    /// `A` ends 100 bytes into LBA 22, `B` follows it and shares LBA 23 with
    /// the second section of `C`.
    fn disc() -> MdDiscFiles {
        MdDiscFiles {
            status: MdDiscFilesStatus::Indexed,
            files: 3,
            omitted: 0,
            extents: [
                extent(20, "A.BIN;1", 0, 4196),
                extent(23, "B.BIN;1", 0, 2048),
                extent(23, "C.BIN;1", 6144, 4096),
            ]
            .into(),
        }
    }

    fn spans(lba: i32, offset: u16, bytes: u32) -> Vec<(char, u32, u64, u32)> {
        spans_from(16, lba, offset, bytes)
    }

    fn spans_from(user: u16, lba: i32, offset: u16, bytes: u32) -> Vec<(char, u32, u64, u32)> {
        disc()
            .spans(lba, user, offset, bytes)
            .map(|span| {
                let name = span.extent.path.chars().next().unwrap();
                (name, span.offset, span.file_offset, span.bytes)
            })
            .collect()
    }

    #[test]
    fn only_user_data_inside_the_extent_belongs_to_a_file() {
        assert_eq!(spans(20, 0, 2352), [('A', 16, 0, 2048)]);
        assert_eq!(spans(21, 20, 8), [('A', 0, 2052, 8)]);
        assert_eq!(spans(22, 80, 64), [('A', 0, 4160, 36)]);
        assert_eq!(spans(22, 12, 8), [('A', 4, 4096, 4)]);
        assert_eq!(spans(20, 2060, 8), [('A', 0, 2044, 4)]);
        for (lba, offset, bytes) in [
            (20, 0, 16),
            (20, 2064, 288),
            (20, 16, 0),
            (22, 116, 64),
            (25, 0, 2352),
            (19, 0, 2352),
            (0, 0, 2352),
            (-1, 0, 2352),
            (i32::MIN, 0, 2352),
            (i32::MAX, 0, u32::MAX),
        ] {
            assert!(spans(lba, offset, bytes).is_empty(), "{lba} {offset}");
        }
    }

    #[test]
    fn a_subheader_moves_the_user_data() {
        assert_eq!(spans_from(24, 20, 0, 2352), [('A', 24, 0, 2048)]);
        assert_eq!(spans_from(24, 21, 20, 8), [('A', 4, 2048, 4)]);
        assert_eq!(spans_from(24, 20, 2068, 8), [('A', 0, 2044, 4)]);
        assert_eq!(spans_from(24, 22, 24, 200), [('A', 0, 4096, 100)]);
        for (offset, bytes) in [(16, 8), (2072, 280)] {
            assert!(spans_from(24, 20, offset, bytes).is_empty(), "{offset}");
        }
    }

    #[test]
    fn shared_sectors_name_every_file_and_sections_keep_their_place() {
        assert_eq!(spans(23, 16, 4), [('B', 0, 0, 4), ('C', 0, 6144, 4)]);
        assert_eq!(spans(24, 16, 4), [('C', 0, 8192, 4)]);
    }

    #[test]
    fn a_path_selects_a_file_or_a_whole_directory() {
        let file = extent(20, "DATA/MAP1.BIN;1", 0, 1);
        for path in ["DATA", "DATA/", "DATA/MAP1.BIN", "DATA/MAP1.BIN;1"] {
            assert!(file.is_under(path), "{path}");
        }
        for path in [
            "",
            "/",
            "DAT",
            "data",
            "DATA/MAP1",
            "DATA/MAP1.BIN/",
            "DATA/MAP1.BIN;2",
            "MAP1.BIN",
        ] {
            assert!(!file.is_under(path), "{path}");
        }
    }
}

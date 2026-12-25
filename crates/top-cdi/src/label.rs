// SPDX-License-Identifier: MPL-2.0
//! # CD-i disc label, path table and directories
//!
//! ## Overview
//!
//! The disc label starts at block 16 of track 1 and is a run of 2048-byte
//! records: one or more file structure volume descriptors, then a
//! terminator. A descriptor names the application to start and the block of
//! the path table, which lists every directory of the disc. Official \[1]
//! III.2, III.3.
//!
//! This module reads the records from bytes the caller has fetched. It does
//! not read discs.
//!
//! ## Format map
//!
//! Offsets count from 0 here; \[1] counts from 1. Numbers are big-endian and
//! names are padded with spaces.
//!
//! | Offset | Size | Volume descriptor field |
//! |---|---|---|
//! | 0 | 1 | record type: 1 standard, 2 other character set, 255 terminator |
//! | 1 | 5 | standard identifier, `CD-I` and a space |
//! | 6 | 1 | version, 1 |
//! | 7 | 1 | flags: bit 0, the character set is not registered |
//! | 8 | 32 | system identifier, `CD-RTOS` |
//! | 40 | 32 | volume identifier |
//! | 84 | 4 | blocks on the volume |
//! | 88 | 32 | character set escape sequence |
//! | 122, 126 | 2 | discs in the album, number of this disc |
//! | 130 | 2 | block size, 2048 |
//! | 136 | 4 | path table size in bytes |
//! | 148 | 4 | block of the path table |
//! | 190, 318, 446 | 128 | album, publisher, data preparer |
//! | 574 | 128 | application: path name of the program to start |
//! | 702, 739, 776 | 32 | copyright, abstract and bibliographic file names |
//! | 813, 830, 847, 864 | 16 | creation, change, expiry and effective dates |
//! | 881 | 1 | file structure version, 1 |
//!
//! | Offset | Size | Path table entry field |
//! |---|---|---|
//! | 0 | 1 | name size `n` |
//! | 1 | 1 | extended attribute blocks |
//! | 2 | 4 | block of the directory |
//! | 6 | 2 | entry number of the parent, counted from 1 |
//! | 8 | `n` | name, then a zero byte when `n` is odd |
//!
//! | Offset | Size | Directory record field |
//! |---|---|---|
//! | 0 | 1 | record size |
//! | 1 | 1 | extended attribute blocks |
//! | 6 | 4 | first block |
//! | 14 | 4 | file size; a Form 2 sector counts as 2048 bytes |
//! | 18 | 6 | date: year from 1900, month, day, hour, minute, second |
//! | 25 | 1 | flags: bit 0 hidden |
//! | 26 | 2 | interleave: sectors of the file, sectors between them |
//! | 30 | 2 | disc of the album, 0 for this one |
//! | 32 | 1 | name size `n` |
//! | 33 | `n` | name, then a zero byte when `n` is even; call the end `e` |
//! | `e` | 4 | owner: group, user |
//! | `e + 4` | 2 | attributes: 15 directory, 14 CD-DA file, then execute and read bits for world (10, 8), group (6, 4) and owner (2, 0) |
//! | `e + 8` | 1 | file number, as in the subheader |
//!
//! ## Behaviour and quirks
//!
//! 1. **Byte order.** \[1] states no order for the numbers. The offsets are
//!    those of the big-endian halves in ISO 9660, whose little-endian halves
//!    are the fields marked reserved here, and the processor is big-endian.
//!    Inferred.
//! 2. **Choice of descriptor.** A player takes the descriptor of its own
//!    character set and falls back to the first one. Official \[1] III.2.2.
//! 3. **Directories.** A record never crosses a block; the rest of the block
//!    is zero, so a record size of 0 ends it. The first two records are the
//!    directory itself (name `00`) and its parent (name `01`). Official \[1]
//!    III.3.2.
//! 4. **Path table order.** By level, then by parent, then by name. The first
//!    entry is the root, whose parent is itself. Official \[1] III.3.3.
//! 5. **Names.** At most 28 bytes. Official \[1] III.1. Longer ones are
//!    passed on here.
//!
//! ## References
//!
//! - \[1] *CD-i Full Functional Specification* (Green Book), chapter III.
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap3>

/// First block of the disc label.
pub const LABEL_BLOCK: u32 = 16;
/// Bytes of a block, and of a label record.
pub const BLOCK_BYTES: usize = 2048;
/// Standard identifier of every label record.
pub const STANDARD_ID: [u8; 5] = *b"CD-I ";

/// Attribute bits of a directory record.
pub const ATTRIBUTE_DIRECTORY: u16 = 0x8000;
pub const ATTRIBUTE_CD_DA: u16 = 0x4000;

/// One record of the disc label.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LabelRecord<'a> {
    Volume(Volume<'a>),
    Terminator,
}

impl<'a> LabelRecord<'a> {
    /// Reads a label record. `None` when the identifier is not that of a
    /// CD-i disc or the record type is reserved.
    #[must_use]
    pub fn parse(block: &'a [u8; BLOCK_BYTES]) -> Option<Self> {
        if block[1..6] != STANDARD_ID {
            return None;
        }
        match block[0] {
            1 | 2 => Some(Self::Volume(Volume { block })),
            0xff => Some(Self::Terminator),
            _ => None,
        }
    }
}

/// A file structure volume descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Volume<'a> {
    block: &'a [u8; BLOCK_BYTES],
}

impl<'a> Volume<'a> {
    /// True for the descriptor in the standard character set.
    #[must_use]
    pub const fn standard_characters(&self) -> bool {
        self.block[0] == 1
    }

    fn long(self, offset: usize) -> u32 {
        be32(self.block, offset).unwrap_or(0)
    }

    fn text(self, offset: usize, size: usize) -> &'a [u8] {
        let field = &self.block[offset..offset + size];
        let used = field
            .iter()
            .rposition(|&b| b != b' ' && b != 0)
            .map_or(0, |last| last + 1);
        &field[..used]
    }

    /// Operating system of the disc, without padding.
    #[must_use]
    pub fn system(&self) -> &'a [u8] {
        self.text(8, 32)
    }

    /// Name of the volume, without padding.
    #[must_use]
    pub fn name(&self) -> &'a [u8] {
        self.text(40, 32)
    }

    /// Path name of the program a player starts, without padding.
    #[must_use]
    pub fn application(&self) -> &'a [u8] {
        self.text(574, 128)
    }

    #[must_use]
    pub fn blocks(&self) -> u32 {
        self.long(84)
    }

    #[must_use]
    pub fn path_table_bytes(&self) -> u32 {
        self.long(136)
    }

    #[must_use]
    pub fn path_table_block(&self) -> u32 {
        self.long(148)
    }
}

/// One directory of the path table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PathEntry<'a> {
    pub block: u32,
    /// Entry number of the parent, counted from 1.
    pub parent: u16,
    pub name: &'a [u8],
}

impl<'a> PathEntry<'a> {
    /// Reads the first entry of `table` and returns it with the bytes after
    /// it. `None` at the end of the table or when it is cut short.
    #[must_use]
    pub fn parse(table: &'a [u8]) -> Option<(Self, &'a [u8])> {
        let size = usize::from(*table.first()?);
        if size == 0 {
            return None;
        }
        let entry = Self {
            block: be32(table, 2)?,
            parent: be16(table, 6)?,
            name: table.get(8..8 + size)?,
        };
        let next = 8 + size + size % 2;
        Some((entry, table.get(next..).unwrap_or_default()))
    }
}

/// One record of a directory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectoryRecord<'a> {
    pub block: u32,
    pub size: u32,
    pub hidden: bool,
    /// Sectors of the file and sectors between them; both 0 when the file is
    /// not interleaved.
    pub interleave: (u8, u8),
    pub name: &'a [u8],
    pub attributes: u16,
    /// File number in the subheaders of the file's sectors.
    pub file: u8,
}

impl<'a> DirectoryRecord<'a> {
    /// Reads the first record of `block` and returns it with the bytes after
    /// it. `None` after the last record of a block (quirk 3) or when the
    /// record is cut short.
    #[must_use]
    pub fn parse(block: &'a [u8]) -> Option<(Self, &'a [u8])> {
        let size = usize::from(*block.first()?);
        let record = block.get(..size)?;
        let name_size = usize::from(*record.get(32)?);
        let end = 33 + name_size + usize::from(name_size % 2 == 0);
        let parsed = Self {
            block: be32(record, 6)?,
            size: be32(record, 14)?,
            hidden: record.get(25)? & 1 != 0,
            interleave: (*record.get(26)?, *record.get(27)?),
            name: record.get(33..33 + name_size)?,
            attributes: be16(record, end + 4)?,
            file: *record.get(end + 8)?,
        };
        Some((parsed, &block[size..]))
    }

    #[must_use]
    pub const fn is_directory(&self) -> bool {
        self.attributes & ATTRIBUTE_DIRECTORY != 0
    }

    /// True for a file that is an audio track.
    #[must_use]
    pub const fn is_cd_da(&self) -> bool {
        self.attributes & ATTRIBUTE_CD_DA != 0
    }
}

fn be16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*bytes.get(offset..)?.first_chunk()?))
}

fn be32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*bytes.get(offset..)?.first_chunk()?))
}

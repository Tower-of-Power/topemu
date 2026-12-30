// SPDX-License-Identifier: MPL-2.0
//! Primary volume, root-file discovery and the directory tree of an ISO 9660
//! data track (ECMA-119).
//!
//! The volume can be larger than its track. A `PlayStation` disc with audio
//! tracks may declare a volume that ends at the lead-out (measured on one
//! retail pressing: 292,635 blocks, of which 268,934 are the data track). A
//! declared size is therefore no evidence against a volume. What counts is
//! that each block that is read lies in the track.

use alloc::{collections::BTreeSet, vec, vec::Vec};
use core::ops::Range;

pub const BLOCK: u32 = 2048;
pub type Block = [u8; BLOCK as usize];
const DESCRIPTORS: u32 = 16;
/// Levels a directory hierarchy may have, the root being the first
/// (ECMA-119 §6.8.2.1).
const LEVELS: u32 = 8;

/// Bounded access to 2,048-byte ISO blocks relative to track INDEX 01.
pub struct DataTrack<'a, E> {
    blocks: u32,
    read: &'a mut dyn FnMut(u32) -> Result<Block, E>,
}

/// Invalid ISO structure or a failure from the sector provider.
pub enum Error<E> {
    Malformed,
    Read(E),
}

impl<'a, E> DataTrack<'a, E> {
    #[must_use]
    pub fn new(blocks: u32, read: &'a mut dyn FnMut(u32) -> Result<Block, E>) -> Self {
        Self { blocks, read }
    }

    /// # Errors
    /// Reports an out-of-track LBA or a sector provider failure.
    pub fn block(&mut self, lba: u32) -> Result<Block, Error<E>> {
        if lba >= self.blocks {
            return Err(Error::Malformed);
        }
        (self.read)(lba).map_err(Error::Read)
    }
}

#[derive(Clone, Copy)]
pub struct Extent {
    pub start: u32,
    pub bytes: u32,
}

impl Extent {
    #[must_use]
    pub fn blocks(self) -> u32 {
        self.bytes.div_ceil(BLOCK)
    }
}

struct Entry<'a> {
    name: &'a [u8],
    extent: Extent,
    flags: u8,
}

fn both_u32<E>(bytes: &[u8]) -> Result<u32, Error<E>> {
    let le = u32::from_le_bytes(bytes[..4].try_into().unwrap());
    let be = u32::from_be_bytes(bytes[4..8].try_into().unwrap());
    if le != be {
        return Err(Error::Malformed);
    }
    Ok(le)
}

/// `None` if the two byte orders differ.
fn both_u16(bytes: &[u8]) -> Option<u16> {
    let le = u16::from_le_bytes([bytes[0], bytes[1]]);
    (le == u16::from_be_bytes([bytes[2], bytes[3]])).then_some(le)
}

/// The bytes of the directory record at the start of `input`, and its name.
fn split<E>(input: &[u8]) -> Result<(&[u8], &[u8]), Error<E>> {
    let length = usize::from(input[0]);
    let bytes = input
        .get(..length)
        .filter(|bytes| bytes.len() >= 34)
        .ok_or(Error::Malformed)?;
    let len = usize::from(bytes[32]);
    let name = bytes
        .get(33..33 + len)
        .filter(|name| !name.is_empty())
        .ok_or(Error::Malformed)?;
    Ok((bytes, name))
}

fn entry<E>(input: &[u8], volume: u32) -> Result<Entry<'_>, Error<E>> {
    let (bytes, name) = split(input)?;
    // Account for any extended attribute blocks before the file's contents.
    let start = both_u32(&bytes[2..10])?
        .checked_add(u32::from(bytes[1]))
        .ok_or(Error::Malformed)?;
    let extent = Extent {
        start,
        bytes: both_u32(&bytes[10..18])?,
    };
    if start >= volume || extent.blocks() > volume - start || bytes[26..28] != [0, 0] {
        return Err(Error::Malformed);
    }
    Ok(Entry {
        name,
        extent,
        flags: bytes[25],
    })
}

/// Remove a numeric ISO file-version suffix from a file identifier.
#[must_use]
pub fn basename(name: &[u8]) -> &[u8] {
    if let Some(separator) = name.iter().position(|&b| b == b';') {
        let version = &name[separator + 1..];
        if !version.is_empty() && version.iter().all(u8::is_ascii_digit) {
            return &name[..separator];
        }
    }
    name
}

/// Primary volume descriptor and the checked extent of its root directory.
pub struct Volume {
    pub descriptor: Block,
    /// Declared size. It may be larger than the track.
    blocks: u32,
    root: Extent,
}

impl Volume {
    /// Visit regular, single-extent files in the ISO root in directory order.
    ///
    /// # Errors
    /// Reports a malformed directory record or a sector provider failure.
    pub fn visit_root_files<E>(
        &self,
        track: &mut DataTrack<'_, E>,
        mut visit: impl FnMut(&[u8], Extent),
    ) -> Result<(), Error<E>> {
        for i in 0..self.root.blocks() {
            let block = track.block(self.root.start + i)?;
            let mut records = &block[..(self.root.bytes - i * BLOCK).min(BLOCK) as usize];
            while records.first().is_some_and(|&length| length != 0) {
                let file = entry(records, self.blocks)?;
                if file.flags & 0x82 == 0 {
                    visit(basename(file.name), file.extent);
                }
                records = &records[usize::from(records[0])..];
            }
        }
        Ok(())
    }
}

/// Read the primary ISO 9660 volume and validate the root directory extent.
///
/// # Errors
/// Reports a malformed ISO volume or a sector provider failure.
pub fn primary_volume<E>(track: &mut DataTrack<'_, E>) -> Result<Option<Volume>, Error<E>> {
    if track.blocks <= DESCRIPTORS {
        return Ok(None);
    }
    let first = track.block(DESCRIPTORS)?;
    if &first[1..6] != b"CD001" {
        return Ok(None);
    }
    let (descriptor, descriptor_end) = descriptor_set(track, first)?;
    let blocks = both_u32(&descriptor[80..88])?;
    if blocks <= descriptor_end || descriptor[128..132] != [0, 8, 8, 0] {
        return Err(Error::Malformed);
    }
    let root = entry(&descriptor[156..190], blocks.min(track.blocks))?;
    if root.name != [0] || root.flags & 2 == 0 || root.extent.bytes == 0 {
        return Err(Error::Malformed);
    }
    Ok(Some(Volume {
        descriptor,
        blocks,
        root: root.extent,
    }))
}

fn descriptor_set<E>(
    track: &mut DataTrack<'_, E>,
    mut descriptor: [u8; BLOCK as usize],
) -> Result<(Block, u32), Error<E>> {
    let mut pvd = None;
    for lba in DESCRIPTORS..track.blocks {
        if lba != DESCRIPTORS {
            descriptor = track.block(lba)?;
        }
        if descriptor[1..7] != *b"CD001\x01" {
            break;
        }
        match descriptor[0] {
            1 if pvd.is_none() => pvd = Some(descriptor),
            255 => return pvd.map(|pvd| (pvd, lba)).ok_or(Error::Malformed),
            _ => {}
        }
    }
    Err(Error::Malformed)
}

/// A directory record other than the two each directory begins with.
///
/// Only the extents of directories have been checked against the volume: a
/// disc may list files that lie outside its data track.
pub struct Record {
    /// Names from the root down, joined with `/`, as the disc spells them.
    pub path: Vec<u8>,
    /// The volume block that holds the record, and its first byte there.
    pub block: u32,
    pub offset: usize,
    /// As recorded: an extended attribute record comes before the contents.
    pub extent: Extent,
    /// Blocks of the extended attribute record.
    pub extended: u8,
    /// Sequence number of the volume that holds the extent, which can be
    /// another one of a volume set. `None` if its two byte orders differ.
    pub volume: Option<u16>,
    flags: u8,
    unit: u8,
    gap: u8,
}

impl Record {
    /// Offset in a record of the extent's block, in both byte orders.
    pub const EXTENT: usize = 2;
    /// Offset in a record of the contents' length, in both byte orders.
    pub const LENGTH: usize = 10;

    #[must_use]
    pub const fn is_directory(&self) -> bool {
        self.flags & 2 != 0
    }

    /// One extent of plain contents: not a directory, not an associated file,
    /// not a section of a longer file, not interleaved and without an
    /// extended attribute record.
    #[must_use]
    pub const fn is_plain_file(&self) -> bool {
        self.flags & 0x86 == 0 && self.extended == 0 && !self.is_interleaved()
    }

    /// A section of a file whose bytes follow each other on the disc: not a
    /// directory, not an associated file and not interleaved. The contents
    /// start after the extended attribute record.
    #[must_use]
    pub const fn is_contiguous_file(&self) -> bool {
        self.flags & 6 == 0 && !self.is_interleaved()
    }

    /// The next record of the directory continues this file.
    #[must_use]
    pub const fn continues(&self) -> bool {
        self.flags & 0x80 != 0
    }

    const fn is_interleaved(&self) -> bool {
        self.unit != 0 || self.gap != 0
    }

    /// Every block from the first to the last of the extent, with its extended
    /// attribute record and the gaps of an interleaved file.
    #[must_use]
    pub fn blocks(&self) -> Range<u64> {
        let blocks = u64::from(self.extent.blocks());
        let gaps = if self.unit == 0 {
            0
        } else {
            blocks
                .div_ceil(u64::from(self.unit))
                .saturating_sub(1)
                .saturating_mul(u64::from(self.gap))
        };
        let start = u64::from(self.extent.start);
        start..start + u64::from(self.extended) + blocks + gaps
    }
}

/// Every directory record below the root of the primary volume.
pub struct Tree {
    /// Volume space size the primary descriptor declares. It may be larger
    /// than the track.
    pub blocks: u32,
    /// Sequence number of this volume in its set. `None` if the primary
    /// descriptor contradicts itself: byte orders that differ, a number over
    /// the size of the set, or a root directory on another volume. That makes
    /// no difference to a reader that takes every extent from this volume.
    pub volume: Option<u16>,
    pub records: Vec<Record>,
    /// Blocks of the volume's own structures: everything up to the descriptor
    /// set terminator, the path tables and the root directory.
    pub reserved: Vec<Range<u64>>,
    /// A supplementary or enhanced descriptor names a second directory tree.
    pub second_tree: bool,
}

/// Read the whole directory tree of the primary volume. `None` without an
/// ISO 9660 volume.
///
/// # Errors
/// Reports a sector provider failure, or a malformed volume: among others a
/// directory reached twice or nested more than eight levels deep.
pub fn tree<E>(track: &mut DataTrack<'_, E>) -> Result<Option<Tree>, Error<E>> {
    if track.blocks <= DESCRIPTORS {
        return Ok(None);
    }
    let mut descriptor = track.block(DESCRIPTORS)?;
    if descriptor[1..6] != *b"CD001" {
        return Ok(None);
    }
    let mut primary = None;
    let mut second_tree = false;
    let mut lba = DESCRIPTORS;
    // Unlike `primary_volume`, accept the version 2 of enhanced descriptors.
    loop {
        match descriptor[0] {
            1 if primary.is_none() => primary = Some(descriptor),
            2 => second_tree = true,
            255 => break,
            _ => {}
        }
        lba += 1;
        descriptor = track.block(lba)?;
        if descriptor[1..6] != *b"CD001" {
            return Err(Error::Malformed);
        }
    }
    let descriptor = primary.ok_or(Error::Malformed)?;
    let blocks = both_u32(&descriptor[80..88])?;
    if blocks <= lba || descriptor[128..132] != [0, 8, 8, 0] {
        return Err(Error::Malformed);
    }
    let (root, name) = split(&descriptor[156..190])?;
    let root = record(root, Vec::new(), 0, 0)?;
    if name != [0] || !root.is_directory() || root.extent.bytes == 0 {
        return Err(Error::Malformed);
    }
    let volume = both_u16(&descriptor[120..124])
        .zip(both_u16(&descriptor[124..128]))
        .filter(|&(size, number)| number <= size && root.volume == Some(number))
        .map(|(_, number)| number);
    let mut reserved = path_tables(&descriptor)?;
    let descriptors_end = u64::from(lba) + 1;
    reserved.push(0..descriptors_end);
    reserved.push(root.blocks());
    Ok(Some(Tree {
        blocks,
        volume,
        records: walk(track, &root, blocks.min(track.blocks))?,
        reserved,
        second_tree,
    }))
}

/// The two path tables and the optional copy of each.
fn path_tables<E>(descriptor: &Block) -> Result<Vec<Range<u64>>, Error<E>> {
    let length = u64::from(both_u32(&descriptor[132..140])?.div_ceil(BLOCK));
    let at = |offset: usize| -> [u8; 4] { descriptor[offset..offset + 4].try_into().unwrap() };
    let starts = [
        u32::from_le_bytes(at(140)),
        u32::from_le_bytes(at(144)),
        u32::from_be_bytes(at(148)),
        u32::from_be_bytes(at(152)),
    ];
    let present = starts.into_iter().filter(|&start| start != 0);
    Ok(present
        .map(|start| u64::from(start)..u64::from(start) + length)
        .collect())
}

fn record<E>(bytes: &[u8], path: Vec<u8>, block: u32, offset: usize) -> Result<Record, Error<E>> {
    Ok(Record {
        path,
        block,
        offset,
        extent: Extent {
            start: both_u32(&bytes[2..10])?,
            bytes: both_u32(&bytes[10..18])?,
        },
        extended: bytes[1],
        volume: both_u16(&bytes[28..32]),
        flags: bytes[25],
        unit: bytes[26],
        gap: bytes[27],
    })
}

fn walk<E>(
    track: &mut DataTrack<'_, E>,
    root: &Record,
    volume: u32,
) -> Result<Vec<Record>, Error<E>> {
    let mut records = Vec::new();
    let mut visited = BTreeSet::new();
    // Path, contents and level of each directory still to read.
    let mut open = vec![(Vec::new(), contents(root, volume)?, 1)];
    while let Some((folder, extent, level)) = open.pop() {
        for i in 0..extent.blocks() {
            let lba = extent.start + i;
            if !visited.insert(lba) {
                return Err(Error::Malformed);
            }
            let block = track.block(lba)?;
            let end = (extent.bytes - i * BLOCK).min(BLOCK) as usize;
            let mut offset = 0;
            while offset < end && block[offset] != 0 {
                let (bytes, name) = split(&block[offset..end])?;
                // The directory itself and its parent.
                if !matches!(name, [0 | 1]) {
                    let mut path: Vec<u8> = folder.clone();
                    if !path.is_empty() {
                        path.push(b'/');
                    }
                    path.extend_from_slice(name);
                    let record = record(bytes, path, lba, offset)?;
                    if record.is_directory() {
                        if level == LEVELS {
                            return Err(Error::Malformed);
                        }
                        let extent = contents(&record, volume)?;
                        open.push((record.path.clone(), extent, level + 1));
                    }
                    records.push(record);
                }
                offset += bytes.len();
            }
        }
    }
    Ok(records)
}

/// The blocks of a directory, inside the volume.
fn contents<E>(directory: &Record, volume: u32) -> Result<Extent, Error<E>> {
    let end = directory.blocks().end;
    if directory.flags & 0x80 != 0 || directory.is_interleaved() || end > u64::from(volume) {
        return Err(Error::Malformed);
    }
    Ok(Extent {
        start: directory.extent.start + u32::from(directory.extended),
        bytes: directory.extent.bytes,
    })
}

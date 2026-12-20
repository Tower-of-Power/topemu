// SPDX-License-Identifier: MPL-2.0
//! Bounded `OperaFS` v1 sector provenance.
//! Layout and recovery rules follow `top-content/src/disc/operafs.rs` §§1–5.
//! Interleaved matches are marked uncertain (U-1068). A coherent backup label
//! or directory avatar can recover a damaged primary (U-1069).

use alloc::{collections::BTreeSet, format, string::String, vec, vec::Vec};

use top_core::{Frame, SectorKind, tdo::TdoDisc};
use top_host_api::{TdoOperaMatch, TdoOperaRole};

use super::{be32, name};

const SECTOR: u32 = 2048;
const SECTOR_LEN: usize = 2048;
const END: u32 = u32::MAX;
const LAST_BLOCK: u32 = 1 << 30;
const LAST_DIR: u32 = 1 << 31;
const MAX_DIR_BLOCKS: usize = 256;
const MAX_BLOCK_SECTORS: u32 = 32;
const MAX_READS: usize = 4096;
const MAX_ENTRIES: usize = 4096;
const MAX_AVATARS: usize = 8192;
const MAX_DEPTH: usize = 16;
const MAX_MATCHES: usize = 32;

#[derive(Clone, Debug)]
struct Extent {
    blocks: u32,
    block_sectors: u32,
    bytes: u64,
    burst: u32,
    gap: u32,
    avatars: Vec<u32>,
}

impl Extent {
    fn sector_count(&self) -> u64 {
        let last = u64::from(self.blocks.saturating_sub(1));
        let skipped = if self.gap == 0 {
            0
        } else {
            last / u64::from(self.burst) * u64::from(self.gap)
        };
        (u64::from(self.blocks) + skipped).saturating_mul(u64::from(self.block_sectors))
    }

    fn fits(&self, volume_sectors: u32) -> bool {
        let sectors = self.sector_count();
        self.avatars.iter().all(|&start| {
            start != 0 && u64::from(start).saturating_add(sectors) <= u64::from(volume_sectors)
        })
    }

    fn logical_sector(&self, relative: u32) -> Option<u64> {
        let physical = u64::from(relative / self.block_sectors);
        let logical = if self.gap == 0 {
            physical
        } else {
            let width = u64::from(self.burst) + u64::from(self.gap);
            let within = physical % width;
            if within >= u64::from(self.burst) {
                return None;
            }
            physical / width * u64::from(self.burst) + within
        };
        (logical < u64::from(self.blocks)).then(|| {
            (logical * u64::from(self.block_sectors) + u64::from(relative % self.block_sectors))
                * u64::from(SECTOR)
        })
    }
}

struct Entry {
    path: String,
    dir: bool,
    extent: Extent,
}

struct Reader<F> {
    read: F,
    reads_left: usize,
    truncated: bool,
}

impl<F: FnMut(u32) -> Option<[u8; SECTOR_LEN]>> Reader<F> {
    fn sector(&mut self, sector: u32) -> Option<[u8; SECTOR_LEN]> {
        self.reads_left = self.reads_left.checked_sub(1).or_else(|| {
            self.truncated = true;
            None
        })?;
        (self.read)(sector)
    }

    fn directory_block(&mut self, base: u32, block: u32, ratio: u32) -> Option<Vec<u8>> {
        let start = base.checked_add(block.checked_mul(ratio)?)?;
        let mut bytes = vec![0; usize::try_from(ratio * SECTOR).ok()?];
        for (index, dst) in (0..ratio).zip(bytes.chunks_exact_mut(SECTOR_LEN)) {
            dst.copy_from_slice(&self.sector(start.checked_add(index)?)?);
        }
        Some(bytes)
    }

    fn chain(&mut self, start: u32, extent: &Extent, volume: u32) -> Option<Vec<Entry>> {
        let mut previous = END;
        let mut current = 0;
        let mut visited = BTreeSet::new();
        let mut entries = Vec::new();
        for _ in 0..MAX_DIR_BLOCKS {
            if current >= extent.blocks || !visited.insert(current) {
                return None;
            }
            let bytes = self.directory_block(start, current, extent.block_sectors)?;
            let next = be32(&bytes, 0)?;
            if be32(&bytes, 4)? != previous || (next != END && next >= extent.blocks) {
                return None;
            }
            match parse_block(&bytes, volume, &mut entries)? {
                // Empty is only valid on the sole first block; Directory ends any final block.
                tail @ (Tail::Empty | Tail::Directory)
                    if next == END && (matches!(tail, Tail::Directory) || current == 0) =>
                {
                    return Some(entries);
                }
                Tail::Block if next != END => {
                    previous = current;
                    current = next;
                }
                _ => return None,
            }
        }
        self.truncated = true;
        None
    }
}

#[derive(Clone, Copy)]
enum Tail {
    Empty,
    Block,
    Directory,
}

fn parse_block(bytes: &[u8], volume: u32, entries: &mut Vec<Entry>) -> Option<Tail> {
    let start = usize::try_from(be32(bytes, 16)?).ok()?;
    let end = usize::try_from(be32(bytes, 12)?).ok()?;
    if start < 20 || start & 3 != 0 || end & 3 != 0 {
        return None;
    }
    let mut records = bytes.get(start..end)?;
    if records.is_empty() {
        return Some(Tail::Empty);
    }
    while !records.is_empty() && entries.len() < MAX_ENTRIES {
        let flags = be32(records, 0)?;
        let (entry, len) = parse_entry(records, flags & 1 != 0, volume)?;
        entries.push(entry);
        records = records.get(len..)?;
        if flags & LAST_DIR != 0 && records.is_empty() {
            return Some(Tail::Directory);
        }
        if flags & LAST_BLOCK != 0 && records.is_empty() {
            return Some(Tail::Block);
        }
        if flags & (LAST_BLOCK | LAST_DIR) != 0 {
            return None;
        }
    }
    None
}

fn parse_entry(bytes: &[u8], dir: bool, volume: u32) -> Option<(Entry, usize)> {
    let block_bytes = be32(bytes, 12)?;
    let len = u64::from(be32(bytes, 16)?);
    let blocks = be32(bytes, 20)?;
    let burst = be32(bytes, 24)?;
    let gap = be32(bytes, 28)?;
    let path = name(bytes.get(32..64)?);
    if path.is_empty()
        || block_bytes == 0
        || block_bytes & (SECTOR - 1) != 0
        || len > u64::from(blocks) * u64::from(block_bytes)
        || gap != 0 && (burst == 0 || dir)
        || dir && (blocks == 0 || block_bytes / SECTOR > MAX_BLOCK_SECTORS)
    {
        return None;
    }
    let last = be32(bytes, 64)?;
    let count = if last == END && !dir && blocks == 0 {
        0
    } else {
        avatar_count(last, 255)?
    };
    let avatars = avatars(bytes, 68, count)?;
    let extent = Extent {
        blocks,
        block_sectors: block_bytes / SECTOR,
        bytes: len,
        burst,
        gap,
        avatars,
    };
    extent
        .fits(volume)
        .then_some((Entry { path, dir, extent }, 68 + 4 * count))
}

fn avatar_count(last: u32, limit: u32) -> Option<usize> {
    if last > limit {
        return None;
    }
    usize::try_from(last + 1).ok()
}

fn avatars(bytes: &[u8], offset: usize, count: usize) -> Option<Vec<u32>> {
    (0..count)
        .map(|index| Some(be32(bytes, offset + index * 4)? & 0x00ff_ffff))
        .collect()
}

fn root(label: &[u8], available: u32) -> Option<(u32, Extent)> {
    if label.len() < 0x84 || !label.starts_with(b"\x01ZZZZZ\x01") || be32(label, 0x4c)? != SECTOR {
        return None;
    }
    let volume = be32(label, 0x50)?;
    let blocks = be32(label, 0x58)?;
    let block_bytes = be32(label, 0x5c)?;
    if volume == 0
        || volume > available
        || blocks == 0
        || block_bytes == 0
        || block_bytes & (SECTOR - 1) != 0
        || block_bytes / SECTOR > MAX_BLOCK_SECTORS
    {
        return None;
    }
    let count = avatar_count(be32(label, 0x60)?, 7)?;
    let extent = Extent {
        blocks,
        block_sectors: block_bytes / SECTOR,
        bytes: u64::from(blocks) * u64::from(block_bytes),
        burst: 1,
        gap: 0,
        avatars: avatars(label, 0x64, count)?,
    };
    extent.fits(volume).then_some((volume, extent))
}

struct Directory {
    children: Vec<Entry>,
    start: u32,
    end: u32,
}

fn read_directory<F: FnMut(u32) -> Option<[u8; SECTOR_LEN]>>(
    reader: &mut Reader<F>,
    extent: &Extent,
    volume: u32,
    ancestors: &[(u32, u32)],
) -> Option<Directory> {
    extent.avatars.iter().find_map(|&start| {
        let end = start.checked_add(u32::try_from(extent.sector_count()).ok()?)?;
        if ancestors
            .iter()
            .any(|&(first, last)| start < last && first < end)
        {
            return None;
        }
        let children = reader.chain(start, extent, volume)?;
        Some(Directory {
            children,
            start,
            end,
        })
    })
}

/// Index of a supported Opera volume, using sector offsets relative to the data track.
pub struct TdoOperaIndex {
    label: u32,
    volume: u32,
    extents: Vec<Entry>,
    avatar_count: usize,
    truncated: bool,
}

impl TdoOperaIndex {
    /// Build a bounded index from an immutable 2048-byte sector reader.
    ///
    /// # Panics
    /// Propagates panics from the supplied reader.
    #[must_use]
    pub fn from_reader(
        sectors: u32,
        read: impl FnMut(u32) -> Option<[u8; SECTOR_LEN]>,
    ) -> Option<Self> {
        let mut reader = Reader {
            read,
            reads_left: MAX_READS,
            truncated: false,
        };
        let labels = core::iter::once(0).chain((0..16).map(|copy| 225 + copy * 32_786));
        for label in labels.take_while(|&candidate| candidate < sectors) {
            if let Some(index) = Self::at_label(&mut reader, label, sectors) {
                return Some(index);
            }
        }
        None
    }

    fn at_label<F: FnMut(u32) -> Option<[u8; SECTOR_LEN]>>(
        reader: &mut Reader<F>,
        label: u32,
        sectors: u32,
    ) -> Option<Self> {
        let (volume, extent) = root(&reader.sector(label)?, sectors)?;
        if label >= volume {
            return None;
        }
        let dir = read_directory(reader, &extent, volume, &[])?;
        let mut index = Self {
            label,
            volume,
            avatar_count: extent.avatars.len(),
            extents: vec![Entry {
                path: String::from("/"),
                dir: true,
                extent,
            }],
            truncated: false,
        };
        index.walk(reader, dir, "", &mut Vec::new());
        index.truncated |= reader.truncated;
        Some(index)
    }

    fn walk<F: FnMut(u32) -> Option<[u8; SECTOR_LEN]>>(
        &mut self,
        reader: &mut Reader<F>,
        dir: Directory,
        parent: &str,
        ancestors: &mut Vec<(u32, u32)>,
    ) {
        ancestors.push((dir.start, dir.end));
        for mut entry in dir.children {
            if self.extents.len() == MAX_ENTRIES
                || self.avatar_count + entry.extent.avatars.len() > MAX_AVATARS
                || reader.reads_left == 0
            {
                self.truncated = true;
                break;
            }
            entry.path = format!("{parent}/{}", entry.path);
            if entry.dir {
                if ancestors.len() == MAX_DEPTH {
                    self.truncated = true;
                    continue;
                }
                let Some(child) = read_directory(reader, &entry.extent, self.volume, ancestors)
                else {
                    continue;
                };
                self.walk(reader, child, &entry.path, ancestors);
            }
            self.avatar_count += entry.extent.avatars.len();
            if self.extents.len() == MAX_ENTRIES || self.avatar_count > MAX_AVATARS {
                self.truncated = true;
                break;
            }
            self.extents.push(entry);
        }
        ancestors.pop();
    }

    /// Whether a traversal limit omitted entries.
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Query paths for a data-track-relative sector. The second return value
    /// flags more matches than a single debugger row can retain.
    #[must_use]
    pub fn query(&self, sector: u32) -> (Vec<TdoOperaMatch>, bool) {
        let mut matches = Vec::new();
        if sector >= self.volume {
            return (matches, false);
        }
        if sector == self.label {
            matches.push(TdoOperaMatch {
                path: String::from("/"),
                role: TdoOperaRole::Volume,
                avatar: 0,
                logical_offset: 0,
                bytes: SECTOR,
                interleaved: false,
            });
        }
        for entry in &self.extents {
            for (avatar, &start) in entry.extent.avatars.iter().enumerate() {
                let Some(offset) = sector
                    .checked_sub(start)
                    .and_then(|relative| entry.extent.logical_sector(relative))
                else {
                    continue;
                };
                for hit in sector_hits(entry, avatar, offset).into_iter().flatten() {
                    if !matches.contains(&hit) {
                        if matches.len() == MAX_MATCHES {
                            return (matches, true);
                        }
                        matches.push(hit);
                    }
                }
            }
        }
        (matches, false)
    }
}

fn sector_hits(entry: &Entry, avatar: usize, offset: u64) -> [Option<TdoOperaMatch>; 2] {
    let hit = |role, logical_offset, bytes| TdoOperaMatch {
        path: entry.path.clone(),
        role,
        avatar,
        logical_offset,
        bytes,
        interleaved: entry.extent.gap != 0,
    };
    if entry.dir {
        return [Some(hit(TdoOperaRole::Directory, offset, SECTOR)), None];
    }
    let data = u32::try_from(
        entry
            .extent
            .bytes
            .saturating_sub(offset)
            .min(u64::from(SECTOR)),
    )
    .unwrap_or_default();
    [
        (data != 0).then(|| hit(TdoOperaRole::File, offset, data)),
        (data < SECTOR).then(|| {
            hit(
                TdoOperaRole::Padding,
                offset + u64::from(data),
                SECTOR - data,
            )
        }),
    ]
}

/// First coherent Opera volume on a readable data track.
pub(super) fn disc_index(disc: &TdoDisc) -> Option<(u32, TdoOperaIndex)> {
    let tracks = disc.tracks();
    let mut budget = MAX_READS;
    for (index, track) in tracks.iter().enumerate().filter(|(_, track)| track.data) {
        let start = track.index_one;
        let end = tracks
            .get(index + 1)
            .map_or(disc.lead_out(), |next| next.start);
        let mut frame = Frame::default();
        let read = |relative| {
            budget = budget.checked_sub(1)?;
            disc.read_frame(start.checked_add(relative)?, &mut frame)
                .ok()?;
            if frame.kind != SectorKind::Mode1 || frame.raw.get(15) != Some(&1) {
                return None;
            }
            frame.raw.get(16..16 + SECTOR_LEN)?.try_into().ok()
        };
        if let Some(mut index) = TdoOperaIndex::from_reader(end - start, read) {
            index.truncated |= budget == 0;
            return Some((start, index));
        }
        if budget == 0 {
            break;
        }
    }
    None
}

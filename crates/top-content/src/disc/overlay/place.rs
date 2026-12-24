// SPDX-License-Identifier: MPL-2.0
//! `iso-place-v1` (ADR-0043 §4.3, frozen): where the files of a `files`
//! overlay go in an ISO 9660 volume, and which directory records change. The
//! same description on the same disc must give the same sectors forever.
//!
//! Every decision reads the volume as it is in the disc beneath. Nothing an
//! earlier `[[file]]` of the same overlay did frees a block.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::Range,
};

use top_core::{
    CdToc, Frame, SectorKind,
    iso9660::{self, BLOCK, Block, DataTrack, Record, Tree, basename},
};

use super::{Fault, OverlayProblem, PROGRAM, whole};
use crate::{
    disc::{
        ImportOptions,
        coding::{self, PAYLOAD},
        family,
        import::{CANCEL_STRIDE, ensure_running},
        model::BuiltDisc,
    },
    pack::{FileReplacement, Place},
};

/// What compiling a `files` overlay did, for the author.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FilesReport {
    /// The pack's `name`.
    pub pack: String,
    /// In manifest order.
    pub files: Vec<PlacedFile>,
    /// Free blocks of the volume after the last file.
    pub free_blocks: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlacedFile {
    /// As the manifest writes it.
    pub path: String,
    /// Other names of the same file, which now lead to the replacement too.
    pub aliases: Vec<String>,
    pub placement: Placement,
}

/// Blocks are those of the volume, 0 being the first of the disc's first
/// track.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Placement {
    InPlace { block: u32 },
    Moved { from: u32, to: u32 },
}

impl fmt::Display for FilesReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}:", self.pack)?;
        let mut moved = false;
        for file in &self.files {
            write!(f, "`{}`: ", file.path)?;
            match file.placement {
                Placement::InPlace { block } => write!(f, "in place at block {block}")?,
                Placement::Moved { from, to } => {
                    moved = true;
                    write!(f, "moved from block {from} to block {to}")?;
                }
            }
            for (index, alias) in file.aliases.iter().enumerate() {
                let separator = if index == 0 { "; also named " } else { ", " };
                write!(f, "{separator}`{alias}`")?;
            }
            writeln!(f)?;
        }
        write!(f, "Free blocks left: {}", self.free_blocks)?;
        if moved {
            f.write_str(
                "\nWarning: many disc games read their files by sector number, not by name. Such \
                 a game will keep reading the old data of a moved file. If the change does not \
                 show up in the game, the replacement has to fit in the original space: set \
                 `place = \"in-place\"` and make the file no longer than the original.",
            )?;
        }
        Ok(())
    }
}

/// The blocks one replacement writes.
pub(super) struct Placed {
    pub start: u32,
    /// Bytes of the replacement. Zeros follow it.
    pub length: u32,
    /// Blocks to write, which can be more than the replacement fills.
    pub blocks: u32,
}

pub(super) struct Plan {
    /// One for each `[[file]]`, in order.
    pub files: Vec<Placed>,
    /// Whole directory blocks with their rewritten records.
    pub directories: BTreeMap<u32, Block>,
    /// What the report says of each file.
    pub reported: Vec<PlacedFile>,
    /// Counted only if asked for.
    pub free_blocks: Option<u32>,
}

/// The first track of the disc beneath, by volume block.
pub(super) struct Volume<'a> {
    beneath: &'a CdToc,
    options: &'a ImportOptions<'a>,
    /// Absolute frame of block 0.
    pub first: u32,
    blocks: u32,
}

impl<'a> Volume<'a> {
    pub fn new(
        beneath: &'a CdToc,
        built: &BuiltDisc,
        options: &'a ImportOptions<'a>,
    ) -> Result<Self, OverlayProblem> {
        match built.tracks.first() {
            Some(track) if track.data => Ok(Self {
                beneath,
                options,
                first: track.index_one,
                blocks: track.program,
            }),
            _ => Err(OverlayProblem::NotMode1Track),
        }
    }

    fn frame(&self, block: u32) -> Result<Frame, OverlayProblem> {
        let mut frame = Frame::default();
        self.beneath
            .read_normalized(self.first + block, &mut frame)
            .map_err(|error| family::read_error(&error))?;
        Ok(frame)
    }

    fn tree(&self) -> Result<Tree, OverlayProblem> {
        let mut read = |block: u32| {
            let frame = self.frame(block)?;
            if is_mode1(&frame) {
                Ok(user(&frame))
            } else {
                Err(OverlayProblem::NotMode1Track)
            }
        };
        match iso9660::tree(&mut DataTrack::new(self.blocks, &mut read)) {
            Ok(Some(tree)) => Ok(tree),
            Ok(None) => Err(OverlayProblem::NoVolume),
            Err(iso9660::Error::Malformed) => Err(OverlayProblem::BadVolume),
            Err(iso9660::Error::Read(problem)) => Err(problem),
        }
    }

    /// The user bytes of a block about to be rewritten for `path`. A sector
    /// that was not mastered clean may be marked on purpose (U-3802).
    fn rewritable(&self, block: u32, path: &str) -> Result<Block, OverlayProblem> {
        if block.is_multiple_of(CANCEL_STRIDE) {
            ensure_running(self.options)?;
        }
        let frame = self.frame(block)?;
        let absolute = self.first + block;
        if frame.kind == SectorKind::Audio
            || coding::header_anomaly(&frame.raw, absolute, false)?.is_some()
        {
            return Err(OverlayProblem::MarkedSector {
                path: path.to_owned(),
                sector: absolute - PROGRAM,
            });
        }
        Ok(user(&frame))
    }
}

fn is_mode1(frame: &Frame) -> bool {
    frame.kind != SectorKind::Audio && frame.raw[..12] == coding::SYNC && frame.raw[15] == 1
}

fn user(frame: &Frame) -> Block {
    let mut block = [0; PAYLOAD];
    block.copy_from_slice(&frame.raw[16..16 + PAYLOAD]);
    block
}

/// Place `files`, whose contents have these `lengths`, by `iso-place-v1`.
pub(super) fn plan(
    volume: &Volume<'_>,
    files: &[FileReplacement],
    lengths: &[u64],
    count_free: bool,
) -> Result<Plan, Fault> {
    let mut planner = Planner {
        tree: volume.tree().map_err(whole)?,
        volume,
        replaced: BTreeSet::new(),
        free: None,
        directories: BTreeMap::new(),
    };
    let mut placed = Vec::new();
    let mut reported = Vec::new();
    for (file, &length) in files.iter().zip(lengths) {
        let (blocks, report) = planner
            .place(file, length)
            .map_err(|problem| (Some(file.line), problem))?;
        placed.push(blocks);
        reported.push(report);
    }
    let free_blocks = if count_free {
        Some(planner.free().map_err(whole)?.count())
    } else {
        None
    };
    Ok(Plan {
        files: placed,
        directories: planner.directories,
        reported,
        free_blocks,
    })
}

struct Planner<'a> {
    volume: &'a Volume<'a>,
    tree: Tree,
    /// Records already rewritten, by index in the tree.
    replaced: BTreeSet<usize>,
    /// Found when first needed: it reads every block no file covers.
    free: Option<FreeBlocks>,
    directories: BTreeMap<u32, Block>,
}

impl Planner<'_> {
    fn place(
        &mut self,
        file: &FileReplacement,
        length: u64,
    ) -> Result<(Placed, PlacedFile), OverlayProblem> {
        let path = &file.path;
        let names = self.names(path)?;
        if names.iter().any(|name| self.replaced.contains(name)) {
            return Err(OverlayProblem::ReplacedTwice { path: path.clone() });
        }
        let old = self.tree.records[names[0]].extent;
        let needed = length.div_ceil(u64::from(BLOCK));
        let (start, blocks) = if needed <= u64::from(old.blocks()) {
            for block in old.start..old.start + old.blocks() {
                self.volume.rewritable(block, path)?;
            }
            (old.start, old.blocks())
        } else {
            self.moved(file, length, old.blocks())?
        };
        // Both branches have bounded the length by blocks of the disc.
        let length = u32::try_from(length).map_err(|_| OverlayProblem::BadVolume)?;
        if (start, length) != (old.start, old.bytes) {
            for &name in &names {
                self.rewrite(name, start, length, path)?;
            }
        }
        let placed = PlacedFile {
            path: path.clone(),
            aliases: names[1..]
                .iter()
                .map(|&name| shown(&self.tree.records[name].path))
                .collect(),
            placement: if needed <= u64::from(old.blocks()) {
                Placement::InPlace { block: start }
            } else {
                Placement::Moved {
                    from: old.start,
                    to: start,
                }
            },
        };
        self.replaced.extend(names);
        Ok((
            Placed {
                start,
                length,
                blocks,
            },
            placed,
        ))
    }

    /// The records of a file: the one `path` names, then its other names.
    #[allow(clippy::similar_names)]
    fn names(&self, path: &str) -> Result<Vec<usize>, OverlayProblem> {
        let records = &self.tree.records;
        let named = find(records, path)?;
        let extent = records[named].extent;
        let mut names = vec![named];
        // An empty file has no space to share, whatever block it records.
        if extent.bytes == 0 {
            return Ok(names);
        }
        let blocks = records[named].blocks();
        if blocks.end > u64::from(self.volume.blocks.min(self.tree.blocks)) {
            return Err(OverlayProblem::OutsideTrack { path: path.into() });
        }
        let shared = |other| OverlayProblem::SharedExtent {
            path: path.into(),
            other,
        };
        if self.tree.reserved.iter().any(|own| overlap(own, &blocks)) {
            return Err(shared(None));
        }
        for (index, record) in records.iter().enumerate() {
            if index == named || !overlap(&record.blocks(), &blocks) {
                continue;
            }
            if !record.is_plain_file()
                || (record.extent.start, record.extent.bytes) != (extent.start, extent.bytes)
            {
                return Err(shared(Some(shown(&record.path))));
            }
            names.push(index);
        }
        Ok(names)
    }

    /// The new place of a file that outgrew its `old` blocks.
    fn moved(
        &mut self,
        file: &FileReplacement,
        length: u64,
        old: u32,
    ) -> Result<(u32, u32), OverlayProblem> {
        let path = file.path.clone();
        let needed = length.div_ceil(u64::from(BLOCK));
        let longest = if file.place == Place::InPlace {
            None
        } else if self.tree.second_tree {
            return Err(OverlayProblem::SecondTree { path });
        } else {
            let free = self.free()?;
            if let Ok(blocks) = u32::try_from(needed)
                && let Some(start) = free.take(blocks)
            {
                return Ok((start, blocks));
            }
            Some(free.longest())
        };
        let room = u64::from(longest.unwrap_or(0).max(old)) * u64::from(BLOCK);
        Err(OverlayProblem::NoRoom {
            path,
            more: needed - u64::from(old),
            longest,
            excess: length - room,
        })
    }

    fn rewrite(
        &mut self,
        name: usize,
        start: u32,
        length: u32,
        path: &str,
    ) -> Result<(), OverlayProblem> {
        let record = &self.tree.records[name];
        let mut block = match self.directories.get(&record.block) {
            Some(block) => *block,
            None => self.volume.rewritable(record.block, path)?,
        };
        for (field, value) in [(Record::EXTENT, start), (Record::LENGTH, length)] {
            let at = record.offset + field;
            block[at..at + 4].copy_from_slice(&value.to_le_bytes());
            block[at + 4..at + 8].copy_from_slice(&value.to_be_bytes());
        }
        self.directories.insert(record.block, block);
        Ok(())
    }

    fn free(&mut self) -> Result<&mut FreeBlocks, OverlayProblem> {
        let free = match self.free.take() {
            Some(free) => free,
            None => FreeBlocks::find(&self.tree, self.volume)?,
        };
        Ok(self.free.insert(free))
    }
}

fn overlap(a: &Range<u64>, b: &Range<u64>) -> bool {
    a.start.max(b.start) < a.end.min(b.end)
}

/// Whether each block of the volume is free.
struct FreeBlocks(Vec<bool>);

impl FreeBlocks {
    fn find(tree: &Tree, volume: &Volume<'_>) -> Result<Self, OverlayProblem> {
        let end = tree.blocks.min(volume.blocks);
        let mut free = vec![true; end as usize];
        let extents = tree.records.iter().map(Record::blocks);
        for used in tree.reserved.iter().cloned().chain(extents) {
            let inside = |block: u64| usize::try_from(block.min(u64::from(end))).unwrap_or(0);
            free[inside(used.start)..inside(used.end)].fill(false);
        }
        for (block, free) in (0..end).zip(&mut free) {
            if block.is_multiple_of(CANCEL_STRIDE) {
                ensure_running(volume.options)?;
            }
            if *free {
                let frame = volume.frame(block)?;
                *free = is_mode1(&frame) && user(&frame) == [0; PAYLOAD];
            }
        }
        Ok(Self(free))
    }

    fn count(&self) -> u32 {
        self.runs().map(|run| run.end - run.start).sum()
    }

    /// Runs of free blocks, in ascending order.
    fn runs(&self) -> impl Iterator<Item = Range<u32>> {
        let mut blocks = (0_u32..).zip(self.0.iter().copied()).peekable();
        std::iter::from_fn(move || {
            let (start, _) = blocks.find(|&(_, free)| free)?;
            let mut end = start + 1;
            while blocks.next_if(|&(_, free)| free).is_some() {
                end += 1;
            }
            Some(start..end)
        })
    }

    fn longest(&self) -> u32 {
        self.runs()
            .map(|run| run.end - run.start)
            .max()
            .unwrap_or(0)
    }

    /// Give away the lowest run of `blocks` blocks.
    fn take(&mut self, blocks: u32) -> Option<u32> {
        let run = self.runs().find(|run| run.end - run.start >= blocks)?;
        self.0[run.start as usize..(run.start + blocks) as usize].fill(false);
        Some(run.start)
    }
}

/// The record a manifest's path names, which may leave out the version.
fn find(records: &[Record], path: &str) -> Result<usize, OverlayProblem> {
    let named = |name: fn(&[u8]) -> &[u8]| -> Vec<usize> {
        let matching = records.iter().enumerate();
        matching
            .filter(|(_, record)| name(&record.path) == path.as_bytes())
            .map(|(index, _)| index)
            .collect()
    };
    let mut found = named(|path| path);
    if found.is_empty() {
        found = named(versionless);
    }
    let path = path.to_owned();
    if found.is_empty() {
        return Err(no_such_file(records, path));
    }
    if found.iter().any(|&index| records[index].is_directory()) {
        return Err(OverlayProblem::IsFolder { path });
    }
    // The sections of one file are records of the same name.
    if !found.iter().all(|&index| records[index].is_plain_file()) {
        return Err(OverlayProblem::NotPlainFile { path });
    }
    match found[..] {
        [index] => Ok(index),
        _ => Err(OverlayProblem::SameName { path }),
    }
}

fn no_such_file(records: &[Record], path: String) -> OverlayProblem {
    let folder = path
        .rmatch_indices('/')
        .map(|(at, _)| &path[..at])
        .find(|folder| {
            let mut directories = records.iter().filter(|record| record.is_directory());
            directories.any(|record| record.path == folder.as_bytes())
        })
        .unwrap_or_default()
        .to_owned();
    let holds = records
        .iter()
        .filter(|record| parent_and_name(&record.path).0 == folder.as_bytes())
        .map(|record| shown(parent_and_name(&record.path).1))
        .collect();
    OverlayProblem::NoSuchFile {
        path,
        folder,
        holds,
    }
}

fn parent_and_name(path: &[u8]) -> (&[u8], &[u8]) {
    match path.iter().rposition(|&byte| byte == b'/') {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => (&[], path),
    }
}

/// A path without the version of its file.
fn versionless(path: &[u8]) -> &[u8] {
    let (_, name) = parent_and_name(path);
    &path[..path.len() - name.len() + basename(name).len()]
}

fn shown(path: &[u8]) -> String {
    String::from_utf8_lossy(versionless(path)).into_owned()
}

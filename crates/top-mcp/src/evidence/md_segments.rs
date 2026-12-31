// SPDX-License-Identifier: MPL-2.0
//! `md.segments`: the address space of one Mega Drive family processor for
//! Ghidra and IDA, with what the session knows about it.
//!
//! 1. Geometry comes from `MdProbeExt::md_segments`. This module adds names
//!    and evidence, and never decides what an address maps to.
//! 2. A claim keeps the CPU address it was observed at. It belongs to the
//!    first segment that puts the same stored byte at that address, default
//!    segments first. A claim made through a mirror moves to the canonical
//!    address of the byte. One that fits nowhere is counted, not guessed.
//! 3. RAM claims count only while their bytes are still in the image at the
//!    evidence cut. `mcd.overlays` lists the installations they came from.
//! 4. Only claims of the selected processor count. A DMA read of the same
//!    bytes says nothing about how this CPU uses them.
//! 5. The call publishes no snapshot, so open cursors stay valid.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use top_host_api::{CdlFlags, DebugError, MdSegment, MdSegments, evidence::StoreId};
use top_probe::md::Processor;

use super::{DATA, EXECUTED, Prefix, Projection, check_access, export_cut};
use crate::{
    Result, Server, ToolError,
    args::Args,
    catalog, idc,
    md_annotations::{board, processor},
    recipe::{Blocks, Limit, MAX_BYTES, Marks},
    server::Output,
};

const SYSTEM: &str = "Mega Drive family";
const MAX_FILE: usize = 8 * 1024 * 1024;
/// Entries of each kind of mark. The rest is counted as omitted.
const MAX_MARKS: usize = 65536;
const MAX_NAMES: usize = 16384;
const MAX_NAME: usize = 256;

struct Target {
    /// Ghidra language and the processor to pick in IDA.
    language: &'static str,
    ida: &'static str,
    /// Size of the address space. SH-2 maps stop below the on-chip areas.
    space: u64,
}

fn target(cpu: Processor) -> Target {
    match cpu {
        Processor::Sound => Target {
            language: "z80:LE:16:default",
            ida: "Z80",
            space: 1 << 16,
        },
        Processor::Master | Processor::Slave => Target {
            language: "SuperH:BE:32:SH-2",
            ida: "SH-2 (big-endian)",
            space: 1 << 30,
        },
        _ => Target {
            language: "68000:BE:32:default",
            ida: "68000",
            space: 1 << 24,
        },
    }
}

#[derive(Default)]
struct Counts {
    superseded: u64,
    unplaced: u64,
    omitted: u64,
}

struct Placer<'a> {
    map: &'a [MdSegment],
    /// Claims arrive in address order, so the last hit usually repeats.
    last: usize,
}

impl Placer<'_> {
    fn exact(&mut self, store: StoreId, physical: u32, address: u32) -> Option<usize> {
        let hit = |segment: &MdSegment| {
            segment.store == store && segment.physical(address) == Some(physical)
        };
        // Defaults come first in the map, so a cached default cannot hide one.
        if self
            .map
            .get(self.last)
            .is_some_and(|s| !s.overlay && hit(s))
        {
            return Some(self.last);
        }
        self.last = self.map.iter().position(hit)?;
        Some(self.last)
    }

    /// Where the byte is, whatever address reached it.
    fn canonical(&self, store: StoreId, physical: u32) -> Option<(usize, u32)> {
        self.map.iter().enumerate().find_map(|(index, segment)| {
            let at = physical.checked_sub(segment.offset)?;
            (segment.store == store && segment.lanes.is_empty() && at < segment.len)
                .then(|| (index, segment.address + at))
        })
    }

    fn place(
        &mut self,
        store: StoreId,
        physical: u64,
        address: Option<u64>,
    ) -> Option<(usize, u32)> {
        let physical = u32::try_from(physical).ok()?;
        let address = address.and_then(|at| u32::try_from(at).ok());
        if let Some(address) = address {
            if let Some(index) = self.exact(store, physical, address) {
                return Some((index, address));
            }
        }
        self.canonical(store, physical)
    }
}

fn evidence(
    prefix: &Prefix,
    projection: &Projection,
    map: &MdSegments,
    placer: &mut Placer<'_>,
    marks: &mut Marks,
    counts: &mut Counts,
) {
    let mut bytes: BTreeMap<(usize, u32), CdlFlags> = BTreeMap::new();
    for &(at, flags, ..) in &projection.claims {
        let flags = flags & EXECUTED.union(DATA);
        if at.producer != map.producer || flags == CdlFlags::NONE {
            continue;
        }
        let current = prefix.image(at.store, at.generation).is_some()
            || prefix
                .images
                .iter()
                .find(|image| image.store == at.store)
                .is_some_and(|image| {
                    prefix.survives(at.store, at.generation, at.start, &image.bytes)
                });
        if !current {
            counts.superseded += 1;
            continue;
        }
        let address = at.logical.map(|(_, address, _)| address);
        let Some(key) = placer.place(at.store, at.start, address) else {
            counts.unplaced += 1;
            continue;
        };
        *bytes.entry(key).or_default() |= flags;
    }
    let mut data: Vec<(usize, u32, u32)> = Vec::new();
    for ((block, address), flags) in bytes {
        if flags.intersects(CdlFlags::CODE) {
            marks.code.push((block, address));
        } else if !flags.intersects(EXECUTED) {
            match data.last_mut() {
                Some((last, start, len)) if *last == block && *start + *len == address => *len += 1,
                _ => data.push((block, address, 1)),
            }
        }
    }
    counts.omitted += excess(marks.code.len()) + excess(data.len());
    marks.code.truncate(MAX_MARKS);
    data.truncate(MAX_MARKS);
    marks.data = data;
}

fn excess(len: usize) -> u64 {
    len.saturating_sub(MAX_MARKS) as u64
}

fn blocks(map: &MdSegments, prefix: Option<&Prefix>) -> Result<Value> {
    let mut blocks = Blocks::new(SYSTEM);
    for segment in &map.segments {
        let block = blocks.add(
            &segment.name,
            segment.store.0,
            segment.address.into(),
            segment.offset.into(),
            segment.len.into(),
            segment.overlay,
        )?;
        let mut access = String::from("r");
        access.push(if segment.write { 'w' } else { '-' });
        access.push(if segment.execute { 'x' } else { '-' });
        block["access"] = access.into();
        if let Some(bank) = segment.bank {
            block["bank"] = bank.to_string().into();
        }
        if !segment.lanes.is_empty() {
            block["linear"] = false.into();
        }
        let image = prefix.and_then(|data| data.images.iter().find(|i| i.store == segment.store));
        if let Some(image) = image {
            block["generation"] = image.generation.to_string().into();
        }
    }
    Ok(blocks.into())
}

pub(crate) fn export(server: &mut Server, args: &Args) -> Result<Output> {
    let want = args.text("cpu").unwrap_or_default().to_owned();
    let script = match args.text("format") {
        None | Some("json") => false,
        Some("idc") => true,
        _ => return Err(ToolError::new("Select json or idc.")),
    };
    let session = server.session()?;
    let (board, source, cut, map) = session.probe(move |probe| {
        let board = board(probe)?;
        let source = catalog::find_cpu(probe, Some(&want))?.source;
        let md = probe.md_ext().ok_or(DebugError::Unsupported)?;
        let (cut, _) = md.md_sound_ram()?;
        Ok((board, source, cut, md.md_segments(source)?))
    })?;
    let target = target(processor(source)?);
    let (fresh, _) = export_cut(session, session.coverage.running, false)?;
    let frozen = fresh.as_ref().or_else(|| session.evidence.current());
    if let Some(frozen) = frozen {
        check_access(&frozen.access)?;
    }

    let mut placer = Placer {
        map: &map.segments,
        last: 0,
    };
    let mut marks = Marks::default();
    let mut counts = Counts::default();
    if let Some(frozen) = frozen {
        let projection = frozen
            .projection
            .get_or_init(|| Projection::new(&frozen.data));
        let data = &frozen.data;
        evidence(data, projection, &map, &mut placer, &mut marks, &mut counts);
    }
    let mut unplaced_names = 0u64;
    let mut omitted_names = 0u64;
    for (at, label) in session.symbols.names.display_labels() {
        let plane = at.scope().plane();
        if plane.producer != map.producer {
            continue;
        }
        let found = placer.place(plane.store, at.physical_offset(), Some(at.logical()));
        let Some(key) = found else {
            unplaced_names += 1;
            continue;
        };
        if label.name.len() > MAX_NAME || marks.names.len() >= MAX_NAMES {
            omitted_names += 1;
            continue;
        }
        marks
            .names
            .entry(key)
            .or_insert_with(|| label.name.to_string());
    }

    let board = match (board.cd, board.mars) {
        (false, false) => "md",
        (true, false) => "mcd",
        (false, true) => "32x",
        (true, true) => "32xcd",
    };
    let limit = Limit {
        system: SYSTEM,
        inline: MAX_BYTES,
        file: MAX_FILE,
    };
    let language = Value::from(target.language);
    let mut recipe = json!({
        "schema": "topemu.md.ghidra/1",
        "board": board,
        "language": target.language,
        "cut": cut.edge.to_string(),
        "omitted_views": map.omitted,
        "evidence": frozen.map(|frozen| json!({
            "cut": frozen.data.cut.edge.to_string(),
            "superseded_bytes": counts.superseded.to_string(),
            "unplaced_bytes": counts.unplaced.to_string(),
            "omitted_marks": counts.omitted.to_string(),
        })),
        "unplaced_names": unplaced_names.to_string(),
        "omitted_names": omitted_names.to_string(),
    });
    if script {
        let wide = target.space > 1 << 16;
        let text = idc::script(target.ida, &map.segments, target.space, wide, &marks)?;
        recipe["schema"] = "topemu.md.idc/1".into();
        recipe["segments"] = map.segments.len().into();
        return limit.deliver(args, &language, &text, || {
            recipe["script"] = text.as_str().into();
            recipe
        });
    }
    recipe["blocks"] = blocks(&map, frozen.map(|frozen| &frozen.data))?;
    recipe["marks"] = json!({
        "names": marks.names.iter().map(|((block, at), name)| json!([block, at, name]))
            .collect::<Vec<_>>(),
        "code": marks.code,
        "data": marks.data,
    });
    let text = recipe.to_string();
    limit.deliver(args, &language, &text, || recipe)
}

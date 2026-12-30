// SPDX-License-Identifier: MPL-2.0
//! Code/data logging and the disassembly export built on it.
//!
//! The probe drops its log when logging stops. `cdl.stop` therefore keeps a
//! copy, so a client can stop first and export afterwards.

use std::{fmt::Write, num::NonZeroU8, sync::Arc};

use serde_json::{Value, json};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSummary, DebugError, GBA_ARM_BUS, Probe,
    evidence::{
        EvidenceImage, EvidencePlane, ProducerDescriptor, ProducerId, ProducerKind,
        StoreDescriptor, StoreId,
    },
};
use top_probe::analyze::{
    AnalysisInput, Isa, LogicalAlias, MappingWindow, ObservedClaim, ObservedClaimKind, Seed,
    SeedProvenance,
};
use top_probe::neogeo::{Bases, Board, physical};

use crate::{
    Result, Server, ToolError,
    args::{Args, parse_hex},
    catalog::{self, Cpu},
    evidence,
    inspect::{hex, write_file},
    layout, neo_annotations,
    server::{Output, Session},
    trace,
};

const SCHEMA: &str = "topemu.disassembly/1";
/// A larger space is a processor's sparse bus, not a storage.
const MAX_DENSE: u64 = 64 * 1024 * 1024;
const CHUNK: u32 = 64 * 1024;
const MAX_INLINE_TEXT: usize = 256 * 1024;

const CODE: u8 = CdlFlags::CODE.bits() | CdlFlags::OPERAND.bits();
const DATA: u8 = CdlFlags::DATA_READ.bits() | CdlFlags::DATA_WRITE.bits();

/// Where GBA software runs and reads: BIOS, EWRAM, IWRAM, I/O, palette, VRAM,
/// OAM, the three ROM wait-state mirrors and the save bus.
const GBA_RANGES: [(u64, u64); 9] = [
    (0, 0x4000),
    (0x0200_0000, 0x4_0000),
    (0x0300_0000, 0x8000),
    (0x0400_0000, 0x1_0000),
    (0x0500_0000, 0x1_0000),
    (0x0600_0000, 0x2_0000),
    (0x0700_0000, 0x1_0000),
    (0x0800_0000, 0x0600_0000),
    (0x0e00_0000, 0x2_0000),
];

/// The log of one memory.
#[derive(Clone, Debug, Default)]
struct Map {
    space: u32,
    name: String,
    len: u64,
    /// Flag bytes from an address up, in order. A dense memory has one.
    chunks: Vec<(u64, Vec<u8>)>,
    /// False when the log holds bytes outside the scanned ranges.
    complete: bool,
}

#[derive(Default)]
pub(crate) struct Coverage {
    pub(crate) running: bool,
    edges: bool,
    maps: Vec<Map>,
    /// The source or listing as of `cdl.stop`, or why there is none.
    source: Option<Result<SavedSource>>,
    /// Analysis range from `disasm.configure`, end exclusive.
    range: Option<(u64, u64)>,
}

/// Keep the inputs of the native Neo listing so bases can be chosen after
/// stop. A physical offset has no logical PC, even on an unbanked board.
enum SavedSource {
    Rendered(Source),
    Neo {
        board: Board,
        images: Vec<Vec<u8>>,
        names: std::collections::BTreeMap<u32, String>,
        qualified: String,
    },
}

impl SavedSource {
    fn capture(probe: &dyn Probe, maps: &[Map], cpus: &[Cpu], qualified: String) -> Result<Self> {
        let fallback = || {
            let mut source = export_source(probe, maps, cpus)?;
            source.text.push_str(&qualified);
            Ok(Self::Rendered(source))
        };
        let Ok(board) = neo_annotations::board(probe) else {
            return fallback();
        };
        let mut images = Vec::new();
        for map in maps {
            let [(0, flags)] = map.chunks.as_slice() else {
                return fallback();
            };
            let len = flags
                .iter()
                .rposition(|byte| byte & CODE != 0)
                .map_or(0, |i| i + 1);
            let mut image = vec![0; len];
            // A slot change can leave a shorter backing than at start.
            // Preserve the native export in that case, without guessing bytes.
            if len != 0 && probe.peek(AddressSpace(map.space), 0, &mut image).is_err() {
                return fallback();
            }
            images.push(image);
        }
        Ok(Self::Neo {
            board,
            images,
            names: neo_annotations::names(probe),
            qualified,
        })
    }

    fn render(&self, maps: &[Map], bases: Option<Bases>) -> Result<Source> {
        match self {
            Self::Rendered(source) if bases.is_none() => Ok(source.clone()),
            Self::Rendered(_) => Err(ToolError::new(
                "Annotations require a complete Neo Geo listing snapshot.",
            )),
            Self::Neo {
                board,
                images,
                names,
                qualified,
            } => {
                let mut text = physical::header(if *board == Board::Cd {
                    "Neo Geo CD"
                } else {
                    "Neo Geo"
                });
                for (map, image) in maps.iter().zip(images) {
                    let flags: Vec<_> = map.chunks[0]
                        .1
                        .iter()
                        .copied()
                        .map(CdlFlags::from_bits)
                        .collect();
                    physical::block(
                        &mut text,
                        AddressSpace(map.space),
                        &map.name,
                        &flags,
                        image,
                        |out, row| {
                            if let Some(bases) = bases {
                                neo_annotations::comment(out, row, *board, bases, names);
                            }
                        },
                    );
                }
                text.push_str(qualified);
                Ok(Source {
                    text,
                    dialect: "listing",
                })
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Source {
    text: String,
    /// `source` assembles again. `listing` is for reading.
    dialect: &'static str,
}

fn flags(probe: &dyn Probe, space: AddressSpace, start: u64, len: u64) -> Result<Vec<u8>> {
    let len = usize::try_from(len).map_err(|_| ToolError::new("The log is too large."))?;
    Ok(probe
        .cdl_read(space, start, len)?
        .into_iter()
        .map(CdlFlags::bits)
        .collect())
}

fn collect(probe: &dyn Probe) -> Result<Vec<Map>> {
    collect_maps(probe, &probe.cdl_summary()?)
}

fn collect_maps(probe: &dyn Probe, summary: &CdlSummary) -> Result<Vec<Map>> {
    let mut maps = Vec::new();
    for space in &summary.spaces {
        let name = probe
            .address_spaces()
            .iter()
            .find(|(id, _)| *id == space.space)
            .map_or_else(
                || format!("Memory {}", space.space.0),
                |(_, name)| (*name).into(),
            );
        let mut map = Map {
            space: space.space.0,
            name,
            len: space.total_bytes,
            chunks: Vec::new(),
            complete: true,
        };
        if space.total_bytes <= MAX_DENSE {
            map.chunks
                .push((0, flags(probe, space.space, 0, space.total_bytes)?));
        } else {
            let wanted = space.total_bytes - space.unclassified_bytes;
            let mut found = 0;
            let ranges: &[(u64, u64)] = if space.space == GBA_ARM_BUS {
                &GBA_RANGES
            } else {
                &[]
            };
            'scan: for &(start, len) in ranges {
                for at in (start..start + len).step_by(CHUNK as usize) {
                    if found == wanted {
                        break 'scan;
                    }
                    let size = u64::from(CHUNK).min(start + len - at);
                    let bytes = flags(probe, space.space, at, size)?;
                    let used = bytes.iter().filter(|&&byte| byte != 0).count();
                    if used != 0 {
                        found += used as u64;
                        map.chunks.push((at, bytes));
                    }
                }
            }
            map.complete = found == wanted;
        }
        maps.push(map);
    }
    Ok(maps)
}

#[derive(Clone, Copy, Debug, Default)]
struct Counts {
    code: u64,
    data: u64,
}

impl Map {
    fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for byte in self.chunks.iter().flat_map(|(_, bytes)| bytes) {
            if byte & CODE != 0 {
                counts.code += 1;
            } else if byte & DATA != 0 {
                counts.data += 1;
            }
        }
        counts
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Content {
    Code,
    Data,
    Unknown,
}

impl Content {
    const fn of(flags: u8) -> Self {
        // A byte that ran is code, even when it was read as well.
        if flags & CODE != 0 {
            Self::Code
        } else if flags & DATA != 0 {
            Self::Data
        } else {
            Self::Unknown
        }
    }
    const fn name(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Data => "data",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Region {
    map: usize,
    content: Content,
    cpu: Option<String>,
    start: u64,
    end: u64,
}

/// Which processor touched a byte, where the log records it.
fn owner(cpus: &[Cpu], flags: u8) -> Option<&Cpu> {
    if let [only] = cpus {
        return Some(only);
    }
    [
        (CdlFlags::M68K, "68000"),
        (CdlFlags::Z80, "Z80"),
        (CdlFlags::TLCS900H, "TLCS-900/H"),
    ]
    .iter()
    .filter(|(bit, _)| flags & bit.bits() != 0)
    .find_map(|(_, name)| cpus.iter().find(|cpu| cpu.name == *name))
}

#[derive(Clone, Debug, Default)]
struct Filter {
    cpu: Option<String>,
    space: Option<u32>,
    range: Option<(u64, u64)>,
    unknown: bool,
}

fn regions(maps: &[Map], cpus: &[Cpu], filter: &Filter) -> Vec<Region> {
    let mut out: Vec<Region> = Vec::new();
    for (index, map) in maps.iter().enumerate() {
        if filter.space.is_some_and(|space| space != map.space) {
            continue;
        }
        for (base, bytes) in &map.chunks {
            for (at, &byte) in (*base..).zip(bytes) {
                if filter
                    .range
                    .is_some_and(|(start, end)| at < start || at >= end)
                {
                    continue;
                }
                let content = Content::of(byte);
                let cpu = if content == Content::Unknown {
                    None
                } else {
                    owner(cpus, byte).map(|cpu| cpu.id.as_str())
                };
                if let Some(last) = out.last_mut()
                    && last.map == index
                    && last.end == at
                    && last.content == content
                    && last.cpu.as_deref() == cpu
                {
                    last.end += 1;
                    continue;
                }
                out.push(Region {
                    map: index,
                    content,
                    cpu: cpu.map(str::to_owned),
                    start: at,
                    end: at + 1,
                });
            }
        }
    }
    // Only a gap inside the observed range says something. The unread start
    // and end of a memory do not.
    let inside: Vec<bool> = out
        .iter()
        .enumerate()
        .map(|(i, region)| {
            region.content != Content::Unknown
                || (i != 0
                    && out[i - 1].map == region.map
                    && out.get(i + 1).is_some_and(|next| next.map == region.map))
        })
        .collect();
    out.into_iter()
        .zip(inside)
        .filter(|(region, inside)| match region.content {
            Content::Unknown => filter.unknown && *inside,
            _ => filter.cpu.is_none() || region.cpu.is_none() || region.cpu == filter.cpu,
        })
        .map(|(region, _)| region)
        .collect()
}

impl Session {
    /// The live log, or the copy kept when it stopped.
    fn maps(&mut self) -> Result<Vec<Map>> {
        if self.coverage.running {
            return self.probe(|probe| collect(probe));
        }
        if self.coverage.maps.is_empty() {
            return Err(ToolError::new(
                "Nothing is logged. Call cdl.start, then run.",
            ));
        }
        Ok(self.coverage.maps.clone())
    }
}

pub(crate) fn start(server: &mut Server, args: &Args) -> Result<Output> {
    let want = args.text("cpu").map(str::to_owned);
    let session = server.session()?;
    let edges = args.flag("edges", false);
    if session.coverage.running && !args.flag("clear", false) {
        if args.has("edges") && edges != session.coverage.edges {
            return Err(ToolError::new(
                "Use clear=true to change edge capture while logging.",
            ));
        }
        return Ok(json!({"running": true, "note": "Logging was already on."}).into());
    }
    session.probe(move |probe| {
        let cpus = trace::mask(probe, want.as_deref())?;
        let config = CdlConfig { cpus };
        if edges {
            if let Some(neo) = probe.neogeo_ext_mut() {
                neo.neogeo_start_edges(config)?;
            } else {
                probe
                    .md_ext_mut()
                    .ok_or(DebugError::Unsupported)?
                    .md_start_edges(config)?;
            }
        } else {
            probe.set_cdl_logging(Some(config))?;
        }
        Ok(())
    })?;
    session.evidence.clear();
    session.gen_evidence.clear();
    session.coverage = Coverage {
        running: true,
        edges,
        range: session.coverage.range,
        ..Coverage::default()
    };
    Ok(json!({"running": true}).into())
}

pub(crate) fn stop(server: &mut Server, args: &Args) -> Result<Output> {
    let session = server.session()?;
    if session.coverage.running {
        let cpus = session.cpus.clone();
        session.evidence.reserve()?;
        session.gen_evidence.reserve()?;
        let symbols = session.symbols.clone();
        let (maps, source, frozen, native) = session.probe(move |probe| {
            let frozen = evidence::freeze(probe, &symbols)?;
            let native = evidence::freeze_gen(probe)?;
            let (maps, source) = match probe.cdl_summary() {
                Err(DebugError::Unsupported) if frozen.is_some() => (Vec::new(), None),
                summary => {
                    let maps = collect_maps(probe, &summary?)?;
                    let qualified = frozen
                        .as_ref()
                        .map(evidence::Frozen::symbol_listing)
                        .unwrap_or_default();
                    let source = SavedSource::capture(probe, &maps, &cpus, qualified);
                    (maps, Some(source))
                }
            };
            // Bind any unqueried trace starts before detaching the RAM journal.
            if frozen.is_some() && probe.md_ext().is_some() && probe.trace_config().is_some() {
                probe.trace_log()?;
            }
            probe.set_cdl_logging(None)?;
            Ok((maps, source, frozen, native))
        })?;
        session.evidence.publish(frozen);
        session.gen_evidence.publish(native);
        session.coverage.running = false;
        session.coverage.maps = maps;
        session.coverage.source = source;
    }
    let omitted = session
        .evidence
        .current()
        .map_or(0, evidence::Frozen::omitted_labels);
    let mut output = status(server, args)?;
    if omitted != 0 {
        output.value["omitted_labels"] = omitted.into();
        output.value["note"] =
            "Frozen symbol bindings were truncated at the physical label limit.".into();
    }
    Ok(output)
}

pub(crate) fn clear(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    if session.coverage.running {
        session.probe(|probe| Ok(probe.clear_cdl()?))?;
    }
    session.evidence.clear();
    session.gen_evidence.clear();
    session.coverage.maps.clear();
    session.coverage.source = None;
    Ok(json!({"cleared": true}).into())
}

pub(crate) fn status(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let running = session.coverage.running;
    // A physical-only adapter need not invent legacy spaces or CPU bits.
    // Keep real errors distinct from absent v1 support.
    let live;
    let maps = if running {
        let symbols = session.symbols.clone();
        let (maps, physical) = session.probe(move |probe| match probe.cdl_summary() {
            Err(DebugError::Unsupported) => {
                let frozen = evidence::freeze(probe, &symbols)?.ok_or(DebugError::Unsupported)?;
                Ok((Vec::new(), Some(frozen)))
            }
            summary => Ok((collect_maps(probe, &summary?)?, None)),
        })?;
        if let Some(frozen) = physical {
            return frozen.status(true);
        }
        live = maps;
        &live
    } else {
        if session.coverage.source.is_none()
            && let Some(frozen) = session.evidence.current()
        {
            return frozen.status(false);
        }
        &session.coverage.maps
    };
    let mut total = Counts::default();
    let mut memories = Vec::new();
    for map in maps {
        let counts = map.counts();
        total.code += counts.code;
        total.data += counts.data;
        memories.push(json!({
            "name": map.name,
            "size": map.len,
            "code_bytes": counts.code,
            "data_bytes": counts.data,
            "complete": map.complete,
        }));
    }
    Ok(json!({
        "running": running,
        "code_bytes": total.code,
        "data_bytes": total.data,
        "recorded_items": total.code + total.data,
        "memories": memories,
    })
    .into())
}

/// The map a client named, and where that memory starts in it.
fn pick(session: &mut Session, args: &Args) -> Result<(Map, u64, u64)> {
    let maps = session.maps()?;
    let Some(want) = args.text("memory").map(str::to_owned) else {
        let map = maps
            .iter()
            .find(|map| catalog::plain(&map.name).contains("rom"))
            .or(maps.first())
            .ok_or_else(|| ToolError::new("The log covers no memory."))?;
        return Ok((map.clone(), 0, map.len));
    };
    let prefix = session.memory_prefix();
    let space = session.probe(move |probe| catalog::find_space(probe, &prefix, &want))?;
    let map = maps
        .iter()
        .find(|map| map.space == space.id.0)
        .ok_or_else(|| {
            ToolError(format!(
                "{} is not logged. Logged here: {}.",
                space.name,
                maps.iter()
                    .map(|map| map.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })?;
    let len = if space.base == 0 && space.cpu.is_none() {
        map.len
    } else {
        space.len.unwrap_or(map.len)
    };
    let mut map = map.clone();
    if space.cpu.is_some() {
        map.name = space.name;
    }
    Ok((map, space.base, len))
}

fn describe(flags: u8) -> Value {
    let has = |flag: CdlFlags| flags & flag.bits() != 0;
    json!({
        "flags": flags,
        "code": flags & CODE != 0,
        "opcode": has(CdlFlags::CODE),
        "data": flags & DATA != 0,
        "read": has(CdlFlags::DATA_READ),
        "write": has(CdlFlags::DATA_WRITE),
        "modified_code": has(CdlFlags::MODIFIED_CODE),
    })
}

pub(crate) fn get(server: &mut Server, args: &Args) -> Result<Output> {
    if evidence::v2(args, false)? {
        let session = server.session()?;
        let running = session.coverage.running;
        return evidence::export(session, args, false, running);
    }
    let offset = args.int("offset").unwrap_or(0);
    let length = args.count("length", 16, 16_384)?;
    let (map, base, len) = pick(server.session()?, args)?;
    if offset.checked_add(length).is_none_or(|end| end > len) {
        return Err(ToolError(format!(
            "The range ends past the end of {} at 0x{len:x}.",
            map.name
        )));
    }
    let bytes: Vec<Value> = (base + offset..base + offset + length)
        .map(|at| {
            let flags = map
                .chunks
                .iter()
                .find_map(|(start, bytes)| {
                    let index = usize::try_from(at.checked_sub(*start)?).ok()?;
                    bytes.get(index).copied()
                })
                .unwrap_or(0);
            describe(flags)
        })
        .collect();
    Ok(json!({"memoryType": map.name, "offset": offset, "bytes": bytes}).into())
}

pub(crate) fn export(server: &mut Server, args: &Args) -> Result<Output> {
    if evidence::v2(args, false)? {
        let session = server.session()?;
        let running = session.coverage.running;
        return evidence::export(session, args, false, running);
    }
    let session = server.session()?;
    let (map, base, len) = pick(session, args)?;
    let filter = Filter {
        range: Some((base, base + len)),
        unknown: true,
        ..Filter::default()
    };
    let cpus = session.cpus.clone();
    let summary: Vec<Value> = regions(std::slice::from_ref(&map), &cpus, &filter)
        .iter()
        .map(|region| {
            json!({
                "start": region.start - base,
                "end": region.end - base,
                "classification": region.content.name(),
                // The log does not record how control reached a byte.
                "jumpTarget": null,
                "subEntryPoint": null,
            })
        })
        .collect();
    let window: Vec<(u64, &[u8])> = map
        .chunks
        .iter()
        .filter_map(|(start, bytes)| {
            let end = start + bytes.len() as u64;
            let from = base.max(*start);
            let to = (base + len).min(end);
            (from < to).then(|| {
                let at = |edge: u64| usize::try_from(edge - start).unwrap_or(bytes.len());
                (from - base, &bytes[at(from)..at(to)])
            })
        })
        .collect();
    let (mut code, mut data) = (0u64, 0u64);
    for byte in window.iter().flat_map(|(_, bytes)| *bytes) {
        match Content::of(*byte) {
            Content::Code => code += 1,
            Content::Data => data += 1,
            Content::Unknown => {}
        }
    }
    let mut value = json!({
        "memoryType": map.name,
        "codeBytes": code,
        "dataBytes": data,
        "memorySize": len,
        "coveredBytes": len,
        "complete": map.complete,
        "summaryRanges": summary.len(),
        "sampleRanges": summary.iter().take(16).collect::<Vec<_>>(),
    });
    if let Some(path) = args.text("path") {
        let file = json!({
            "schema": "topemu.cdl/1",
            "system": session.info.system,
            "memoryType": map.name,
            "memorySize": len,
            "flags": {
                "opcode": 1, "operand": 2, "read": 4, "write": 8, "modified_code": 0x40,
            },
            // Bytes outside every chunk were never touched.
            "chunks": window
                .iter()
                .map(|(start, bytes)| json!({"start": start, "flags": hex(bytes)}))
                .collect::<Vec<_>>(),
            "summary": summary,
        });
        write_file(path, file.to_string().as_bytes())?;
        value["path"] = path.into();
    }
    Ok(value.into())
}

pub(crate) fn configure(server: &mut Server, args: &Args) -> Result<Output> {
    let start = args.int("start").unwrap_or(0);
    let end = args.int("end").unwrap_or(u64::MAX);
    if end <= start {
        return Err(ToolError::new("`end` must be above `start`."));
    }
    server.session()?.coverage.range = Some((start, end));
    Ok(json!({"start": start, "end": args.int("end")}).into())
}

const MAX_V1_ANALYZE_BYTES: u64 = 1024 * 1024;

fn parse_v1_entry_points(args: &Args) -> Result<Vec<u64>> {
    let Some(raw) = args.any("entry_points") else {
        return Ok(Vec::new());
    };
    let list = raw
        .as_array()
        .ok_or_else(|| ToolError::new("`entry_points` must be an array of addresses."))?;
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let addr = match item {
            Value::Number(n) => n.as_u64(),
            Value::String(s) => s
                .trim()
                .strip_prefix("0x")
                .or_else(|| s.trim().strip_prefix("0X"))
                .or_else(|| s.trim().strip_prefix('$'))
                .and_then(parse_hex),
            _ => None,
        }
        .ok_or_else(|| {
            ToolError::new(
                "Each v1 entry point must be a non-negative integer or 0x/$ hex address.",
            )
        })?;
        out.push(addr);
    }
    Ok(out)
}

fn read_v1_bytes(
    probe: &dyn Probe,
    space: AddressSpace,
    start: u64,
    explicit_end: Option<u64>,
    hint_len: Option<u64>,
    bus_end: u64,
) -> Result<(Vec<u8>, bool)> {
    let max_end = start.saturating_add(MAX_V1_ANALYZE_BYTES).min(bus_end);
    let target_end = match explicit_end {
        Some(end) => end.min(max_end),
        None => hint_len.map_or(max_end, |len| len.min(max_end)),
    };
    if target_end <= start {
        return Ok((Vec::new(), false));
    }
    let clipped = explicit_end.or(hint_len).is_some_and(|want| want > max_end);
    let wanted = usize::try_from(target_end - start).unwrap_or(1024 * 1024);
    // Try a direct contiguous read first; fall back to bounded 256-byte chunks if
    // the probe's backing is smaller than the guessed bus limit.
    let mut buf = vec![0u8; wanted];
    if probe.peek(space, start, &mut buf).is_ok() {
        return Ok((buf, clipped));
    }
    if explicit_end.is_some() {
        return Err(ToolError(format!(
            "Cannot read 0x{start:x}..0x{target_end:x} from the selected memory."
        )));
    }
    let mut out = Vec::new();
    let mut at = start;
    while at < target_end {
        let step = usize::try_from((target_end - at).min(256)).unwrap_or(256);
        let mut chunk = vec![0u8; step];
        if probe.peek(space, at, &mut chunk).is_err() {
            break;
        }
        out.extend_from_slice(&chunk);
        at += step as u64;
    }
    Ok((out, clipped))
}

#[allow(clippy::too_many_lines)]
pub(crate) fn analyze(server: &mut Server, args: &Args) -> Result<Output> {
    match args.int("version").unwrap_or(1) {
        2 => {
            let session = server.session()?;
            let running = session.coverage.running;
            return evidence::analyze(session, args, running);
        }
        1 => {
            if args.has("filter") || args.has("windows") {
                return Err(ToolError::new("These arguments require version 2."));
            }
        }
        _ => return Err(ToolError::new("Unsupported version. Choose 1 or 2.")),
    }

    let limits = evidence::parse_limits(args)?;
    let entry_points = parse_v1_entry_points(args)?;
    let arg_start = args.int("start");
    let arg_end = args.int("end");
    if let (Some(s), Some(e)) = (arg_start, arg_end)
        && e <= s
    {
        return Err(ToolError::new("`end` must be above `start`."));
    }

    let status_out = status(server, args)?;
    let mut value = status_out.value;
    let session = server.session()?;

    let cpu = if let Some(want) = args.text("cpu").map(str::to_owned) {
        session.probe(move |probe| catalog::find_cpu(probe, Some(&want)))?
    } else if let Some(found) = session
        .cpus
        .iter()
        .find(|c| {
            Isa::from_name(c.name)
                .or_else(|| Isa::from_name(&c.id))
                .is_some()
        })
        .cloned()
    {
        found
    } else if let Some(first) = session.cpus.first().cloned() {
        first
    } else {
        return Err(ToolError::new("This session has no processor debugger."));
    };

    let isa = Isa::from_name(cpu.name).or_else(|| Isa::from_name(&cpu.id));
    let Some(isa) = isa else {
        value["version"] = 1.into();
        value["cpu"] = cpu.id.into();
        value["isa"] = cpu.name.into();
        value["analyzed"] = false.into();
        value["limits"] = json!({
            "max_instructions": limits.max_instructions,
            "max_regions": limits.max_regions,
            "max_xrefs": limits.max_xrefs,
            "max_worklist": limits.max_worklist,
        });
        value["stats"] = json!({
            "seeds_accepted": 0,
            "seeds_rejected": entry_points.len(),
            "instructions_decoded": 0,
            "observed_regions": 0,
            "inferred_regions": 0,
            "user_regions": 0,
            "observed_xrefs": 0,
            "inferred_xrefs": 0,
            "overlapping_instructions": 0,
        });
        value["totals"] =
            json!({"regions": 0, "xrefs": 0, "regions_returned": 0, "xrefs_returned": 0});
        value["truncated"] = false.into();
        value["budget_exceeded"] = json!({
            "instructions": false,
            "regions": false,
            "xrefs": false,
            "worklist": false,
        });
        value["regions"] = json!([]);
        value["xrefs"] = json!([]);
        value["losses"] = json!([{"reason": "unsupported", "unit": "plane", "count": "1"}]);
        return Ok(value.into());
    };

    // Gather logged v1 CDL map if available; explicit `memory` requires either a logged
    // map or a readable address space on the probe.
    let maps = if session.coverage.running {
        session.probe(|probe| match probe.cdl_summary() {
            Ok(summary) => collect_maps(probe, &summary),
            Err(DebugError::Unsupported) => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        })?
    } else {
        session.coverage.maps.clone()
    };

    let (space, base, hint_len, matched_map) =
        if let Some(want) = args.text("memory").map(str::to_owned) {
            let prefix = session.memory_prefix();
            let found = session.probe(move |probe| catalog::find_space(probe, &prefix, &want))?;
            let map = maps.iter().find(|m| m.space == found.id.0).cloned();
            let len = found.len.or_else(|| map.as_ref().map(|m| m.len));
            (found.id, found.base, len, map)
        } else if let Some(map) = maps
            .iter()
            .find(|m| m.space == cpu.space.0)
            .or_else(|| {
                maps.iter()
                    .find(|m| catalog::plain(&m.name).contains("rom"))
            })
            .or_else(|| maps.first())
            .cloned()
        {
            (AddressSpace(map.space), 0, Some(map.len), Some(map))
        } else {
            let space = cpu.space;
            let len = session.probe(move |probe| Ok(probe.memory_len(space)))?;
            (space, 0, len, None)
        };

    let configured = session.coverage.range;
    let range_start = arg_start
        .or_else(|| configured.map(|(s, _)| s))
        .unwrap_or(0);
    let range_end = arg_end.or_else(|| configured.and_then(|(_, e)| (e != u64::MAX).then_some(e)));
    if let Some(end) = range_end
        && end <= range_start
    {
        return Err(ToolError::new("`end` must be above `start`."));
    }

    let bus_end = (cpu.mask + 1).min(u64::from(isa.bus_mask()) + 1);
    let read_start = base.saturating_add(range_start);
    let read_end = range_end.map(|e| base.saturating_add(e));
    let hint_end = hint_len.map(|l| base.saturating_add(l));
    let (bytes, range_clipped) = session
        .probe(move |probe| read_v1_bytes(probe, space, read_start, read_end, hint_end, bus_end))?;

    let actual_end = range_start + bytes.len() as u64;
    let producer_id = ProducerId(0);
    let store_id = StoreId(0);
    let generation = 1u64;
    let rev = Some(0u64);

    let producer = ProducerDescriptor {
        id: producer_id,
        name: "cpu",
        kind: ProducerKind::Cpu { isa: isa.as_str() },
        source: Some(cpu.source),
        space: cpu.space,
        unit: NonZeroU8::MIN,
    };
    let store = StoreDescriptor {
        id: store_id,
        name: "memory",
        byte_len: bytes.len().max(1) as u64,
    };
    let plane = EvidencePlane {
        producer: producer_id,
        store: store_id,
    };

    // Convert v1 CDL flags in [read_start, read_start + bytes.len()) into observed claims.
    let mut observed_claims = Vec::new();
    let cpus = session.cpus.clone();
    if let Some(map) = &matched_map {
        let abs_end = read_start + bytes.len() as u64;
        for (chunk_start, flags) in &map.chunks {
            for (at, &flag) in (*chunk_start..).zip(flags) {
                if at < read_start || at >= abs_end || flag == 0 {
                    continue;
                }
                if let Some(who) = owner(&cpus, flag)
                    && who.id != cpu.id
                {
                    continue;
                }
                let rel = at - read_start;
                let logical = Some(LogicalAlias {
                    mapping_revision: 0,
                    index: range_start + rel,
                    lane: 0,
                });
                let mut push_claim = |kind: ObservedClaimKind| {
                    observed_claims.push(ObservedClaim {
                        producer: producer_id,
                        store: store_id,
                        generation,
                        start: rel,
                        end: rel + 1,
                        logical,
                        kind,
                        hits: Some(1),
                    });
                };
                if flag & CdlFlags::CODE.bits() != 0 {
                    push_claim(ObservedClaimKind::Opcode);
                } else if flag & CdlFlags::OPERAND.bits() != 0 {
                    push_claim(ObservedClaimKind::Operand);
                }
                if flag & CdlFlags::DATA_WRITE.bits() != 0 {
                    push_claim(ObservedClaimKind::DataWrite);
                } else if flag & CdlFlags::DATA_READ.bits() != 0 {
                    push_claim(ObservedClaimKind::DataRead);
                }
            }
        }
    }

    let mut seeds = Vec::with_capacity(entry_points.len());
    for addr in entry_points {
        if addr < range_start || addr >= actual_end {
            return Err(ToolError(format!(
                "Entry point 0x{addr:x} lies outside the analyzed range 0x{range_start:x}..0x{actual_end:x}."
            )));
        }
        let rel = addr - range_start;
        seeds.push(Seed {
            producer: producer_id,
            store: store_id,
            generation,
            offset: rel,
            logical: Some(LogicalAlias {
                mapping_revision: 0,
                index: addr,
                lane: 0,
            }),
            provenance: SeedProvenance::User,
        });
    }

    let result = if bytes.is_empty() {
        top_probe::analyze::AnalysisResult {
            regions: Vec::new(),
            xrefs: Vec::new(),
            losses: std::collections::BTreeMap::new(),
            stats: top_probe::analyze::AnalysisStats::default(),
        }
    } else {
        let image = EvidenceImage {
            store: store_id,
            generation,
            writable: true,
            bytes: Arc::from(bytes),
            labels: Arc::from([]),
        };
        let window = MappingWindow {
            producer: producer_id,
            store: store_id,
            generation,
            mapping_revision: rev,
            logical_start: range_start,
            logical_end: actual_end,
            physical_start: 0,
            unit: NonZeroU8::MIN,
        };
        top_probe::analyze::analyze(&AnalysisInput {
            producers: &[producer],
            stores: &[store],
            planes: &[plane],
            images: &[image],
            windows: &[window],
            observed_claims: &observed_claims,
            observed_edges: &[],
            seeds: &seeds,
            seed_filter: None,
            limits,
        })
    };

    let mut out_regions = Vec::new();
    let mut out_xrefs = Vec::new();
    let mut budget = MAX_INLINE_TEXT.saturating_sub(2048);
    for r in &result.regions {
        let start = range_start + r.location.start;
        let end = range_start + r.location.end;
        let mut row = json!({
            "id": r.id,
            "kind": r.kind.as_str(),
            "evidence": r.evidence.as_str(),
            "start": start,
            "start_hex": format!("0x{start:06x}"),
            "end": end,
            "end_hex": format!("0x{end:06x}"),
            "size": end - start,
        });
        if let Some(text) = &r.text {
            row["text"] = text.as_str().into();
        }
        let len = row.to_string().len() + 1;
        if len > budget {
            break;
        }
        budget -= len;
        out_regions.push(row);
    }
    for x in &result.xrefs {
        let row = json!({
            "from": x.from.region,
            "to": x.to.region,
            "kind": x.kind.as_str(),
            "evidence": x.evidence.as_str(),
        });
        let len = row.to_string().len() + 1;
        if len > budget {
            break;
        }
        budget -= len;
        out_xrefs.push(row);
    }

    let mut losses: Vec<Value> = result
        .losses
        .iter()
        .map(|(&(reason, unit), &count)| {
            let mut loss = json!({"reason": reason.as_str(), "unit": unit.as_str()});
            if count != u64::MAX {
                loss["count"] = count.to_string().into();
            }
            loss
        })
        .collect();
    if range_clipped {
        losses.push(json!({"reason": "budget", "unit": "byte"}));
    }

    value["version"] = 1.into();
    value["cpu"] = cpu.id.into();
    value["isa"] = isa.as_str().into();
    value["analyzed"] = true.into();
    value["range"] = json!({
        "start": range_start,
        "end": actual_end,
    });
    value["limits"] = json!({
        "max_instructions": limits.max_instructions,
        "max_regions": limits.max_regions,
        "max_xrefs": limits.max_xrefs,
        "max_worklist": limits.max_worklist,
    });
    value["stats"] = json!({
        "seeds_accepted": result.stats.seeds_accepted,
        "seeds_rejected": result.stats.seeds_rejected,
        "instructions_decoded": result.stats.instructions_decoded,
        "observed_regions": result.stats.observed_regions,
        "inferred_regions": result.stats.inferred_regions,
        "user_regions": result.stats.user_regions,
        "observed_xrefs": result.stats.observed_xrefs,
        "inferred_xrefs": result.stats.inferred_xrefs,
        "overlapping_instructions": result.stats.overlapping_instructions,
    });
    value["totals"] = json!({
        "regions": result.regions.len(),
        "xrefs": result.xrefs.len(),
        "regions_returned": out_regions.len(),
        "xrefs_returned": out_xrefs.len(),
    });
    value["truncated"] = (result.stats.truncated
        || range_clipped
        || out_regions.len() < result.regions.len()
        || out_xrefs.len() < result.xrefs.len())
    .into();
    value["budget_exceeded"] = json!({
        "instructions": result.stats.hit_instruction_limit,
        "regions": result.stats.hit_region_limit,
        "xrefs": result.stats.hit_xref_limit,
        "worklist": result.stats.hit_worklist_limit,
    });
    value["regions"] = Value::Array(out_regions);
    value["xrefs"] = Value::Array(out_xrefs);
    value["losses"] = Value::Array(losses);
    Ok(value.into())
}

/// Keep the probe's native output when available, including Neo's physical listing.
fn export_source(probe: &dyn Probe, maps: &[Map], cpus: &[Cpu]) -> Result<Source> {
    let native = match probe.cdl_export_source() {
        // Both Neo boards expose this capability even when bus logging is off.
        Ok(text) if probe.neo_bus_tracking().is_some() => {
            return Ok(Source {
                text,
                dialect: "listing",
            });
        }
        Err(DebugError::Unsupported) => probe.a7800_disassembly_export().map(|out| out.source),
        other => other,
    };
    match native {
        Ok(text) => Ok(Source {
            text,
            dialect: "source",
        }),
        Err(DebugError::Unsupported) => Ok(Source {
            text: listing(probe, maps, cpus),
            dialect: "listing",
        }),
        Err(error) => Err(error.into()),
    }
}

/// Every observed region: instructions where the bytes run, a dump elsewhere.
fn listing(probe: &dyn Probe, maps: &[Map], cpus: &[Cpu]) -> String {
    let mut out = String::from("; TopEmu listing of the logged bytes. It does not assemble.\n");
    for region in regions(maps, cpus, &Filter::default()) {
        let map = &maps[region.map];
        let _ = writeln!(
            out,
            "\n; {} {} 0x{:06x}-0x{:06x} {}",
            map.name,
            region.content.name(),
            region.start,
            region.end,
            region.cpu.as_deref().unwrap_or("")
        );
        let mut at = region.start;
        if region.content == Content::Code
            && let Some(cpu) = cpus.iter().find(|cpu| Some(&cpu.id) == region.cpu.as_ref())
            && mapped_flat(probe, AddressSpace(map.space), cpu, &region)
        {
            at = instructions(probe, cpu, &region, &mut out);
        }
        dump(probe, AddressSpace(map.space), at, region.end, &mut out);
    }
    out
}

/// The processor sees the region at its storage offset. Checked against the
/// bytes, because a mapper can place the storage elsewhere.
fn mapped_flat(probe: &dyn Probe, space: AddressSpace, cpu: &Cpu, region: &Region) -> bool {
    if region.end > cpu.mask + 1 || region.end > u64::from(u32::MAX) {
        return false;
    }
    let len = usize::try_from(region.end - region.start).unwrap_or(usize::MAX);
    if cpu.space == space {
        return true;
    }
    let (mut storage, mut bus) = (vec![0; len], vec![0; len]);
    probe.peek(space, region.start, &mut storage).is_ok()
        && probe.peek(cpu.space, region.start, &mut bus).is_ok()
        && storage == bus
}

/// Write the region's instructions and return where they end.
fn instructions(probe: &dyn Probe, cpu: &Cpu, region: &Region, out: &mut String) -> u64 {
    let mut at = region.start;
    while at < region.end {
        let Ok(pc) = u32::try_from(at) else { break };
        let Ok(lines) = probe.listing(cpu.source, pc, 256) else {
            break;
        };
        let before = at;
        for line in lines {
            if u64::from(line.pc) != at || at >= region.end || line.bytes.is_empty() {
                break;
            }
            if let Some((name, 0)) = &line.label {
                let _ = writeln!(out, "{name}:");
            }
            let _ = writeln!(out, "{at:06x}  {:<20}  {}", hex(&line.bytes), line.text);
            at += line.bytes.len() as u64;
        }
        if at == before {
            break;
        }
    }
    at.min(region.end)
}

fn dump(probe: &dyn Probe, space: AddressSpace, start: u64, end: u64, out: &mut String) {
    for at in (start..end).step_by(16) {
        let len = usize::try_from((end - at).min(16)).unwrap_or(16);
        let mut bytes = vec![0; len];
        if probe.peek(space, at, &mut bytes).is_ok() {
            let _ = writeln!(out, "{at:06x}  {}", hex(&bytes));
        } else {
            let _ = writeln!(out, "{at:06x}  (cannot be read)");
        }
    }
}

fn text_listing(session: &Session, maps: &[Map], regions: &[Region]) -> String {
    let mut out = format!(
        "schema {SCHEMA}\nsystem {}\ngame {}\ncpu kind confidence start end size memory\n",
        session.info.system, session.info.game
    );
    for region in regions {
        let _ = writeln!(
            out,
            "{} {} {} 0x{:06x} 0x{:06x} {} {}",
            region.cpu.as_deref().unwrap_or("-"),
            region.content.name(),
            confidence(region),
            region.start,
            region.end,
            region.end - region.start,
            maps[region.map].name,
        );
    }
    out
}

fn confidence(region: &Region) -> &'static str {
    if region.content == Content::Unknown {
        "predicted"
    } else {
        "observed"
    }
}

pub(crate) fn disassembly(server: &mut Server, args: &Args) -> Result<Output> {
    let bases = neo_annotations::options(args)?;
    let md = args.flag("md_annotations", false);
    if md && bases.is_some() {
        return Err(ToolError::new("Choose one board for annotations."));
    }
    if md || (args.has("scope") && args.text("format") == Some("asm")) {
        return crate::md_annotations::assembly(server, args);
    }
    if args.has("address") || args.has("count") {
        return Err(ToolError::new(
            "A CPU assembly range requires scope or md_annotations.",
        ));
    }
    if args.has("scope") && !args.text("format").is_some_and(layout::is_unit) {
        return Err(ToolError::new(
            "A scope requires asm, layout, vasm, asl or asm68k.",
        ));
    }
    if bases.is_some() && args.text("format") != Some("asm") {
        return Err(ToolError::new(
            "Neo Geo annotations require version 1 and format asm.",
        ));
    }
    if evidence::v2(args, true)? {
        let session = server.session()?;
        let running = session.coverage.running;
        return evidence::export(session, args, true, running);
    }
    let format = args.text("format").unwrap_or("json").to_owned();
    let limit = usize::try_from(args.count("max_regions", 1000, 1_000_000)?).unwrap_or(1000);
    let path = args.text("path");
    let session = server.session()?;
    if format == "asm" {
        return assembly(session, path, bases);
    }
    if format != "json" && format != "text" {
        return Err(ToolError(format!(
            "`format` must be json, text or asm, not `{format}`."
        )));
    }
    let maps = session.maps()?;
    let cpus = session.cpus.clone();
    let mut filter = Filter {
        range: session.coverage.range,
        unknown: args.flag("include_unknown", false),
        ..Filter::default()
    };
    if let Some(want) = args.text("cpu").map(str::to_owned) {
        filter.cpu = Some(
            session
                .probe(move |probe| catalog::find_cpu(probe, Some(&want)))?
                .id,
        );
    }
    if args.has("memory") {
        let (map, base, len) = pick(session, args)?;
        filter.space = Some(map.space);
        // The narrower of the memory's window and the configured range.
        let (start, end) = filter.range.unwrap_or((0, u64::MAX));
        filter.range = Some((start.max(base), end.min(base + len)));
    }
    let all = regions(&maps, &cpus, &filter);
    let shown = &all[..all.len().min(limit)];
    let mut value = if format == "text" {
        let mut value = json!({
            "schema": SCHEMA,
            "regions": all.len(),
            "regions_returned": shown.len(),
            "listing": text_listing(session, &maps, shown),
        });
        if let Some(path) = path {
            write_file(path, text_listing(session, &maps, &all).as_bytes())?;
            value["path"] = path.into();
        }
        value
    } else {
        let labels = labels(session, &maps, &all)?;
        let graph = |shown: &[Region]| graph(session, &maps, &all, shown, &labels, &filter);
        if let Some(path) = path {
            write_file(path, graph(&all).to_string().as_bytes())?;
        }
        let mut value = graph(shown);
        if let Some(path) = path {
            value["path"] = path.into();
        }
        value
    };
    if shown.len() < all.len() {
        value["truncated"] = true.into();
        value["truncated_note"] = format!(
            "{} of {} regions are shown. Give `path` for all of them, or raise `max_regions`.",
            shown.len(),
            all.len()
        )
        .into();
    } else {
        value["truncated"] = false.into();
    }
    Ok(value.into())
}

fn assembly(session: &mut Session, path: Option<&str>, bases: Option<Bases>) -> Result<Output> {
    let source = if session.coverage.running {
        let cpus = session.cpus.clone();
        let symbols = session.symbols.clone();
        session.probe(move |probe| {
            let maps = collect(probe)?;
            if bases.is_some() || !symbols.windows.is_empty() {
                let qualified = if symbols.windows.is_empty() {
                    String::new()
                } else {
                    evidence::freeze(probe, &symbols)?
                        .as_ref()
                        .map(evidence::Frozen::symbol_listing)
                        .unwrap_or_default()
                };
                SavedSource::capture(probe, &maps, &cpus, qualified)?.render(&maps, bases)
            } else {
                export_source(probe, &maps, &cpus)
            }
        })?
    } else {
        session
            .coverage
            .source
            .as_ref()
            .ok_or_else(|| ToolError::new("Nothing is logged. Call cdl.start, then run."))?
            .as_ref()
            .map_err(Clone::clone)?
            .render(&session.coverage.maps, bases)?
    };
    let mut value = json!({
        "format": "asm",
        "dialect": source.dialect,
        "lines": source.text.lines().count(),
    });
    if let Some(path) = path {
        write_file(path, source.text.as_bytes())?;
        value["path"] = path.into();
    } else if source.text.len() <= MAX_INLINE_TEXT {
        value["listing"] = source.text.into();
    } else {
        return Err(ToolError(format!(
            "The listing has {} bytes. Give `path` to write it to a file.",
            source.text.len()
        )));
    }
    Ok(value.into())
}

/// Names that start exactly at a code region.
fn labels(session: &mut Session, maps: &[Map], regions: &[Region]) -> Result<Vec<Value>> {
    let starts: Vec<(u32, u64)> = regions
        .iter()
        .filter(|region| region.content == Content::Code)
        .map(|region| (maps[region.map].space, region.start))
        .collect();
    session.probe(move |probe| {
        Ok(starts
            .into_iter()
            .filter_map(|(space, start)| {
                let (name, offset) = probe.space_symbol(AddressSpace(space), start)?;
                (offset == 0).then(|| {
                    json!({
                        "name": name,
                        "address": start,
                        "address_hex": format!("0x{start:06x}"),
                        "space": space,
                    })
                })
            })
            .collect())
    })
}

fn graph(
    session: &Session,
    maps: &[Map],
    all: &[Region],
    shown: &[Region],
    labels: &[Value],
    filter: &Filter,
) -> Value {
    let size = |content: Content| -> u64 {
        all.iter()
            .filter(|region| region.content == content)
            .map(|region| region.end - region.start)
            .sum()
    };
    let (code, data) = (size(Content::Code), size(Content::Data));
    let start = all.iter().map(|region| region.start).min().unwrap_or(0);
    let end = all.iter().map(|region| region.end).max().unwrap_or(0);
    json!({
        "schema": SCHEMA,
        "system": session.info.system,
        "game": session.info.game,
        "processors": session.cpus
            .iter()
            .map(|cpu| json!({"id": cpu.id, "address_bus_mask": cpu.mask}))
            .collect::<Vec<_>>(),
        "analysis": {
            "start": start,
            "start_hex": format!("0x{start:06x}"),
            "end": end,
            "end_hex": format!("0x{end:06x}"),
            "configured_range": filter.range.map(|(start, end)| json!([start, end])),
            "recorded_items": code + data,
            "counts": {
                "code": code,
                "predicted_code": 0,
                "offset": 0,
                "data": data,
                "label": labels.len(),
            },
        },
        "regions": shown
            .iter()
            .map(|region| json!({
                "cpu": region.cpu,
                "kind": region.content.name(),
                "confidence": confidence(region),
                "memory": maps[region.map].name,
                "start": region.start,
                "start_hex": format!("0x{:06x}", region.start),
                "end": region.end,
                "end_hex": format!("0x{:06x}", region.end),
                "size": region.end - region.start,
            }))
            .collect::<Vec<_>>(),
        // The log records bytes, not control flow, so no table is rebuilt.
        "jump_tables": [],
        "labels": labels,
        "totals": {
            "regions": all.len(),
            "regions_returned": shown.len(),
            "jump_tables": 0,
            "labels": labels.len(),
        },
        "incomplete_memories": maps
            .iter()
            .filter(|map| !map.complete)
            .map(|map| map.name.as_str())
            .collect::<Vec<_>>(),
        "parse": {"lines_skipped": 0, "sections_unknown": 0},
    })
}

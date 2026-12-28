// SPDX-License-Identifier: MPL-2.0
//! Code/data logging and the disassembly export built on it.
//!
//! The probe drops its log when logging stops. `cdl.stop` therefore keeps a
//! copy, so a client can stop first and export afterwards.

use std::fmt::Write;

use serde_json::{Value, json};
use top_host_api::{AddressSpace, CdlConfig, CdlFlags, CdlSummary, DebugError, GBA_ARM_BUS, Probe};

use crate::{
    Result, Server, ToolError,
    args::Args,
    catalog::{self, Cpu},
    evidence,
    inspect::{hex, write_file},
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
    running: bool,
    maps: Vec<Map>,
    /// The source or listing as of `cdl.stop`, or why there is none.
    source: Option<Result<Source>>,
    /// Analysis range from `disasm.configure`, end exclusive.
    range: Option<(u64, u64)>,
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
    if session.coverage.running && !args.flag("clear", false) {
        return Ok(json!({"running": true, "note": "Logging was already on."}).into());
    }
    session.probe(move |probe| {
        let cpus = trace::mask(probe, want.as_deref())?;
        Ok(probe.set_cdl_logging(Some(CdlConfig { cpus }))?)
    })?;
    session.evidence.clear();
    session.coverage = Coverage {
        running: true,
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
        let (maps, source, frozen) = session.probe(move |probe| {
            let frozen = evidence::freeze(probe)?;
            let (maps, source) = match probe.cdl_summary() {
                Err(DebugError::Unsupported) if frozen.is_some() => (Vec::new(), None),
                summary => {
                    let maps = collect_maps(probe, &summary?)?;
                    let source = export_source(probe, &maps, &cpus);
                    (maps, Some(source))
                }
            };
            probe.set_cdl_logging(None)?;
            Ok((maps, source, frozen))
        })?;
        session.evidence.publish(frozen);
        session.coverage.running = false;
        session.coverage.maps = maps;
        session.coverage.source = source;
    }
    status(server, args)
}

pub(crate) fn clear(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    if session.coverage.running {
        session.probe(|probe| Ok(probe.clear_cdl()?))?;
    }
    session.evidence.clear();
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
        let (maps, physical) = session.probe(|probe| match probe.cdl_summary() {
            Err(DebugError::Unsupported) => {
                let frozen = evidence::freeze(probe)?.ok_or(DebugError::Unsupported)?;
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
        return assembly(session, path);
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

fn assembly(session: &mut Session, path: Option<&str>) -> Result<Output> {
    let source = if session.coverage.running {
        let cpus = session.cpus.clone();
        session.probe(move |probe| export_source(probe, &collect(probe)?, &cpus))?
    } else {
        session
            .coverage
            .source
            .clone()
            .ok_or_else(|| ToolError::new("Nothing is logged. Call cdl.start, then run."))??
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

// SPDX-License-Identifier: MPL-2.0
//! Passive Mega Drive inspection. Only the requested bytes cross the probe boundary.

use std::ops::Range;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use top_host_api::DebugError;
use top_probe::listing::{self, Cpu};

use crate::{
    Result, Server, ToolError,
    args::{Args, parse_number},
    inspect::{hex, write_file},
    server::Output,
};

const RAM_LEN: usize = 0x2000;

fn selection(args: &Args) -> Result<Range<usize>> {
    let start = usize::try_from(args.int("offset").unwrap_or(0))
        .ok()
        .filter(|&offset| offset < RAM_LEN)
        .ok_or_else(|| ToolError::new("Sound RAM offset must be below 0x2000."))?;
    let remaining = (RAM_LEN - start) as u64;
    let length = args.count("length", remaining, remaining)?;
    Ok(start..start + usize::try_from(length).expect("at most 8 KiB"))
}

fn entry_points(args: &Args, range: &Range<usize>) -> Result<Vec<usize>> {
    let Some(value) = args.any("entry_points") else {
        return Ok(vec![range.start]);
    };
    let entries = value
        .as_array()
        .filter(|entries| !entries.is_empty() && entries.len() <= range.len())
        .ok_or_else(|| {
            ToolError::new("Expected a nonempty array with at most one entry per byte.")
        })?;
    let mut points = Vec::with_capacity(entries.len());
    for entry in entries {
        let number = entry
            .as_u64()
            .or_else(|| parse_number(entry.as_str()?))
            .ok_or_else(|| ToolError::new("Each entry point must be a non-negative integer."))?;
        let point = usize::try_from(number)
            .ok()
            .filter(|n| range.contains(n))
            .ok_or_else(|| ToolError::new("Entry point outside the selected Sound RAM range."))?;
        points.push(point);
    }
    points.sort_unstable();
    points.dedup();
    if points.len() != entries.len() {
        return Err(ToolError::new("Duplicate Sound RAM entry point."));
    }
    Ok(points)
}

// A boundary can split even a prefix train. Give the decoder only the
// current span so it cannot consume a later entry or wrap into the mirror.
fn listing(start: usize, bytes: &[u8], points: &[usize]) -> (Vec<Value>, Vec<Value>) {
    let mut rows = Vec::new();
    let mut gaps = Vec::new();
    let mut pc = points[0];
    if pc > start {
        gaps.push(json!({
            "offset": start, "length": pc - start, "hex": hex(&bytes[..pc - start]),
            "reason": "before_first_entry",
        }));
    }
    for end in points[1..].iter().copied().chain([start + bytes.len()]) {
        while pc < end {
            let span = &bytes[pc - start..end - start];
            let address = u32::try_from(pc).expect("physical Sound RAM offset");
            let Some(row) = listing::decode(Cpu::Z80, address, span) else {
                gaps.push(json!({
                    "offset": pc, "length": span.len(), "hex": hex(span), "reason": "truncated",
                }));
                pc = end;
                break;
            };
            rows.push(json!({
                "pc": row.pc, "hex": hex(row.bytes), "instruction": row.instruction,
            }));
            pc += row.bytes.len();
        }
    }
    (rows, gaps)
}

pub(crate) fn dump_z80_driver(server: &mut Server, args: &Args) -> Result<Output> {
    let range = selection(args)?;
    let points = entry_points(args, &range)?;
    let start = range.start;
    let end = range.end;
    let (cut, bytes) = server.session()?.probe(move |probe| {
        let (cut, ram) = probe
            .md_ext()
            .ok_or(DebugError::Unsupported)?
            .md_sound_ram()?;
        if ram.len() != RAM_LEN {
            return Err(DebugError::Unavailable.into());
        }
        Ok((cut, ram[range].to_vec()))
    })?;
    let (rows, gaps) = listing(start, &bytes, &points);
    let mut result = json!({
        "cut": {"domain": format!("{:?}", cut.domain), "edge": cut.edge},
        "valid_range": {"start": start, "end_exclusive": end},
        "sha256": hex(&Sha256::digest(&bytes)),
        "entry_points": points, "rows": rows, "gaps": gaps,
    });
    if let Some(path) = args.text("path") {
        write_file(path, &bytes)?;
        result["path"] = path.into();
    }
    Ok(result.into())
}

fn asset_json(asset: &top_host_api::MdVdpAsset) -> Value {
    use top_host_api::MdVdpAsset;

    match *asset {
        MdVdpAsset::Palette { entry } => json!({"palette":entry}),
        MdVdpAsset::VerticalScroll { word } => json!({"vscroll":word}),
        MdVdpAsset::Vram {
            plane_a,
            plane_b,
            window,
            sprite,
            hscroll_word,
            tile,
            tile_bytes,
            wide,
            h40,
            planes_known,
        } => json!({
            "plane_a":plane_a, "plane_b":plane_b, "window":window,
            "sprite":sprite, "hscroll":hscroll_word,
            "tile_candidate":tile, "tile_bytes":tile_bytes,
            "wide":wide, "h40":h40, "planes_known":planes_known,
        }),
        MdVdpAsset::Unclassified => Value::Null,
    }
}

fn dma_target(target: top_host_api::DmaDestSpace) -> &'static str {
    use top_host_api::DmaDestSpace;
    match target {
        DmaDestSpace::Vram => "vram",
        DmaDestSpace::Cram => "cram",
        DmaDestSpace::Vsram => "vsram",
    }
}

fn compression_json(row: &top_host_api::MdCompressionCandidate) -> Value {
    let signals = row
        .signals
        .iter()
        .map(|signal| json!({"name":signal.name, "pc":signal.pc}))
        .collect::<Vec<_>>();
    let staging = row.staging.map(|stage| {
        json!({
            "segment":stage.segment.to_string(),
            "writer_seq":stage.writer_seq.to_string(), "dma_seq":stage.dma_seq.to_string(),
            "work_ram_offset":stage.work_ram_offset.to_string(),
            "target":dma_target(stage.target),
        })
    });
    json!({
        "entry_pc":row.entry_pc, "store":row.store.0, "offset":row.offset.to_string(),
        "generation":row.generation.to_string(), "family":row.family,
        "confidence":row.confidence, "signals":signals, "caveats":row.caveats,
        "output_pc":row.output_pc, "output_target":row.output_target, "staging":staging,
    })
}

pub(crate) fn detect_compression(server: &mut Server, _: &Args) -> Result<Output> {
    let report = server.session()?.probe(|probe| {
        let md = probe.md_ext().ok_or(DebugError::Unsupported)?;
        md.md_detect_compression().map_err(|error| match error {
            DebugError::Unsupported => ToolError::new(
                "Requires an active native Mega Drive disasm.start capture with edges=true.",
            ),
            other => other.into(),
        })
    })?;
    let candidates = report
        .candidates
        .iter()
        .map(compression_json)
        .collect::<Vec<_>>();
    Ok(json!({
        "schema":"topemu.md.compression/1", "cut":crate::provenance::cut_json(report.cut),
        "instructions":report.instructions, "dropped":report.dropped.to_string(),
        "edges":{
            "evicted":report.edge_evictions.to_string(), "lost":report.edge_losses.to_string(),
            "unavailable":report.unavailable_edges.to_string(),
        },
        "dma_available":report.dma_available, "truncated":report.truncated,
        "candidates":candidates,
    })
    .into())
}

fn dma_row(row: &top_host_api::MdDmaRecord) -> Value {
    use crate::provenance::{cut_json, record_json};
    use top_host_api::{DmaKind, MdDmaLane};

    let mut value = record_json(&row.transfer);
    let kind = match row.kind {
        DmaKind::Bus => "bus",
        DmaKind::Fill => "fill",
        DmaKind::Copy => "copy",
    };
    let target = dma_target(row.target);
    let lane = match row.lane {
        MdDmaLane::High => "high",
        MdDmaLane::Low => "low",
        MdDmaLane::Byte => "byte",
    };
    value["asset"] = asset_json(&row.asset);
    value["staging"] = row.staging.map_or(Value::Null, |stage| {
        json!({
            "kind":"work_ram", "writer_seq":stage.writer_seq.map(|seq| seq.to_string()),
        })
    });
    value["dma"] = json!({
        "kind":kind, "target":target, "started_at":cut_json(row.started_at),
        "source_start":row.source_start, "destination_start":row.destination_start,
        "increment":row.increment, "length_beats":row.length_beats, "beat":row.beat,
        "source_address":row.source_address, "bank":row.bank,
        "bus_time":row.bus_time.map(cut_json), "lane":lane, "lanes":row.lanes,
        "rollover_64k":row.rollover_64k, "rollover_128k":row.rollover_128k,
    });
    value
}

pub(crate) fn dma_cursor(text: &str) -> Result<(u64, u64)> {
    let (segment, seq) = text
        .split_once(':')
        .ok_or_else(|| ToolError::new("Invalid DMA cursor."))?;
    Ok((
        crate::provenance::decimal_str(segment)?,
        crate::provenance::decimal_str(seq)?,
    ))
}

pub(crate) fn dma_provenance(server: &mut Server, args: &Args) -> Result<Output> {
    use crate::provenance::{counters_json, cut_json};
    use top_host_api::DmaDestSpace;

    let (target, size) = match args.text("target") {
        None => (None, 0x1_0000),
        Some("vram") => (Some(DmaDestSpace::Vram), 0x1_0000),
        Some("cram") => (Some(DmaDestSpace::Cram), 128),
        Some("vsram") => (Some(DmaDestSpace::Vsram), 80),
        Some(_) => return Err(ToolError::new("Expected vram, cram or vsram.")),
    };
    let range = match (args.int("start"), args.int("end")) {
        (None, None) => 0..size,
        (Some(start), Some(end)) if start < end && end <= size => start..end,
        _ => {
            return Err(ToolError::new(
                "Expected a nonempty in-bounds start/end byte range.",
            ));
        }
    };
    let cursor = args.text("cursor").map(dma_cursor).transpose()?;
    let limit = usize::try_from(args.count("limit", 64, 128)?)
        .map_err(|_| ToolError::new("Invalid DMA limit."))?;
    let result = server.session()?.probe(move |probe| {
        let view = probe
            .md_ext()
            .ok_or(DebugError::Unsupported)?
            .md_dma_provenance()?;
        let segment = view.segment.0;
        let matched = view.records.iter().filter(|r| {
            target.is_none_or(|t| t == r.target)
                && range.contains(&r.transfer.destination.span.start)
        });
        if cursor.is_some_and(|(epoch, seq)| {
            epoch != segment || !matched.clone().any(|r| r.transfer.seq == seq)
        }) {
            return Err(ToolError::new("Stale or unmatched DMA cursor."));
        }
        let from = cursor.map_or(0, |(_, seq)| seq);
        let mut remaining = matched.skip_while(|r| r.transfer.seq < from);
        let records = remaining
            .by_ref()
            .take(limit)
            .map(dma_row)
            .collect::<Vec<_>>();
        let next = remaining
            .next()
            .map(|r| format!("{segment}:{}", r.transfer.seq));
        let retained = usize::try_from(
            view.counters
                .total_recorded
                .saturating_sub(view.counters.evicted),
        )
        .map_err(|_| ToolError::new("Invalid DMA counters."))?;
        Ok(json!({
            "schema":"topemu.md.dma-provenance/1", "cut":cut_json(view.cut),
            "segment":segment.to_string(), "counters":counters_json(view.counters, retained),
            "page":{"limit":limit, "returned":records.len(), "next":next},
            "records":records,
        }))
    })?;
    Ok(result.into())
}

fn mars_writer(row: &top_host_api::MdMarsWriter) -> Value {
    use crate::provenance::{cut_json, record_json};

    let mut value = record_json(&row.transfer);
    value["data"] = row.data.into();
    if let Some(at) = row.sampled_at {
        value["sampled_at"] = cut_json(at);
    }
    if let Some(control) = row.control {
        let labels = ["fixed", "increment", "decrement", "reserved"];
        let mode = |shift: u32| labels[usize::from((control >> shift) & 3)];
        let block = control & 0xc00 == 0xc00;
        let request = match row.request {
            _ if control & 0x200 != 0 => "auto",
            Some(0) => "dreq",
            Some(1) => "sci_rx",
            Some(2) => "sci_tx",
            _ => "unknown",
        };
        value["dmac"] = json!({
            "chcr":control,
            "request":request,
            "width":1_u8 << ((control >> 10) & 3).min(2),
            "block":block,
            "source_mode":if block { "increment" } else { mode(12) },
            "destination_mode":mode(14),
        });
    }
    value
}

pub(crate) fn mars_provenance(server: &mut Server, args: &Args) -> Result<Output> {
    use crate::provenance::{counters_json, cut_json};

    let drains = match args.text("stream") {
        None | Some("writers") => false,
        Some("drains") => true,
        Some(_) => return Err(ToolError::new("Expected writers or drains.")),
    };
    let cursor = args.text("cursor").map(dma_cursor).transpose()?;
    let limit = usize::try_from(args.count("limit", 64, 128)?)
        .map_err(|_| ToolError::new("Invalid DMA limit."))?;
    let result = server.session()?.probe(move |probe| {
        let view = probe.md_ext().ok_or(DebugError::Unsupported)?.md_mars_provenance()?;
        let segment = view.segment.0;
        let (base, count) = if drains {
            (view.drains_evicted, view.drains.len())
        } else {
            (view.counters.evicted, view.records.len())
        };
        let from = if let Some((epoch, seq)) = cursor {
            seq.checked_sub(base)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| epoch == segment && n < count)
                .ok_or_else(|| ToolError::new("Stale DMA cursor."))?
        } else {
            0
        };
        let end = (from + limit).min(count);
        let records = if drains {
            view.drains[from..end].iter().enumerate().map(|(i, drain)| json!({
                "seq":(base + (from+i) as u64).to_string(),
                "at":cut_json(top_host_api::Time::md(drain.edge)),
                "producer":drain.producer.0, "channel":drain.channel,
                "offset":drain.offset, "word":drain.word,
            })).collect::<Vec<_>>()
        } else {
            view.records[from..end].iter().map(mars_writer).collect()
        };
        let next = (end < count).then(|| format!("{segment}:{}", base + end as u64));
        Ok(json!({
            "schema":"topemu.md.mars-provenance/1", "cut":cut_json(view.cut),
            "stream":if drains { "drains" } else { "writers" },
            "segment":segment.to_string(), "counters":counters_json(view.counters, view.records.len()),
            "drains_evicted":view.drains_evicted.to_string(),
            "page":{"limit":limit, "returned":records.len(), "next":next},
            "records":records,
        }))
    })?;
    Ok(result.into())
}

fn svp(probe: &dyn top_host_api::Probe) -> Result<top_host_api::MdSvp<'_>> {
    Ok(probe.md_ext().ok_or(DebugError::Unsupported)?.md_svp()?)
}

fn cut_value(cut: top_host_api::Time) -> Value {
    json!({"domain": format!("{:?}", cut.domain), "edge": cut.edge})
}

pub(crate) fn svp_state(server: &mut Server, _: &Args) -> Result<Output> {
    let (cut, r, sizes) = server.session()?.probe(|probe| {
        let view = svp(probe)?;
        Ok((
            view.cut,
            view.registers,
            json!({
                "ram0": view.data.len()/2, "ram1": view.data.len()/2,
                "iram": view.iram.len(), "dram": view.dram.len(), "data": view.data.len(),
                "cart": view.cart.len(), "irom": view.irom.map(<[u8]>::len),
            }),
        ))
    })?;
    let ports = |entries: [(u32, u16); 6]| {
        entries.map(|(cursor, mode)| json!({"cursor": cursor, "mode": mode}))
    };
    Ok(json!({
        "cut": cut_value(cut), "store_bytes": sizes,
        "instruction_pc": r.instruction_pc, "pc": r.pc, "x": r.x, "y": r.y, "a": r.a, "p": r.p, "st": r.st,
        "pointers": r.pointers, "stack": r.stack, "depth": r.depth,
        "pipeline": r.pipeline, "opcode": r.opcode,
        "reads": ports(r.reads), "writes": ports(r.writes),
        "pmc": {"phase": r.pmc_phase, "address": r.pmc_address,
                "mode": r.pmc_mode, "displacement": r.displacement},
        "xst": r.xst, "status": r.status, "halted": r.halted,
        "inputs": r.inputs, "pending": r.pending,
    })
    .into())
}

pub(crate) fn svp_read(server: &mut Server, args: &Args) -> Result<Output> {
    let store = args.text("store").expect("required store").to_owned();
    let start =
        usize::try_from(args.int("offset").unwrap_or(0)).map_err(|_| DebugError::InvalidTarget)?;
    let len = usize::try_from(args.count("length", 16, 65_536)?)
        .map_err(|_| DebugError::InvalidTarget)?;
    let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
    let (cut, store, bytes) = server.session()?.probe(move |probe| {
        let view = svp(probe)?;
        let data = match store.as_str() {
            "iram" => view.iram,
            "irom" => view.irom.ok_or(DebugError::Unavailable)?,
            "cart" => view.cart,
            "dram" => view.dram,
            "data" => view.data,
            "ram0" => &view.data[..512],
            "ram1" => &view.data[512..],
            _ => return Err(DebugError::InvalidTarget.into()),
        };
        let bytes = data.get(start..end).ok_or(DebugError::InvalidTarget)?;
        Ok((view.cut, store, bytes.to_vec()))
    })?;
    Ok(json!({
        "cut": cut_value(cut), "store": store, "offset": start,
        "length": bytes.len(), "hex": hex(&bytes), "bytes": bytes,
    })
    .into())
}

pub(crate) fn ssp1601(server: &mut Server, args: &Args) -> Result<Output> {
    let start = args
        .int("address")
        .map(u16::try_from)
        .transpose()
        .map_err(|_| DebugError::InvalidTarget)?;
    let count = usize::try_from(args.count("count", 16, 4096)?).expect("bounded count");
    let (cut, rows) = server.session()?.probe(move |probe| {
        let view = svp(probe)?;
        let pc = start
            .or(view.registers.instruction_pc)
            .unwrap_or(view.registers.pc);
        let rows: Vec<_> = listing::ssp1601::listing(pc, count, |p| view.program_word(p)).collect();
        if rows.is_empty() {
            return Err(DebugError::Unavailable.into());
        }
        Ok((view.cut, rows))
    })?;
    let rows: Vec<_> = rows.into_iter().map(|row| {
        let mut bytes = row.opcode.to_be_bytes().to_vec();
        if let Some(word) = row.extension {
            bytes.extend(word.to_be_bytes());
        }
        let backing = |pc: u16| {
            let (store, word) = match pc {
                0..=0x03ff => ("iram",pc),
                0x0400..=0xfbff => ("cart",pc),
                _ => ("irom",pc-0xfc00),
            };
            json!({"store":store,"offset":u32::from(word)*2})
        };
        let mut words = vec![backing(row.pc)];
        if row.extension.is_some() {
            words.push(backing(row.pc.wrapping_add(1)));
        }
        json!({"pc": row.pc, "hex": hex(&bytes), "instruction": row.instruction, "target": row.target, "words":words})
    }).collect();
    Ok(json!({"cut": cut_value(cut), "truncated": rows.len() < count, "rows": rows}).into())
}

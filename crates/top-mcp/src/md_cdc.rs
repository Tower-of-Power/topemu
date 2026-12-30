// SPDX-License-Identifier: MPL-2.0
//! Bounded Mega CD CDC ring and transfer history (RE-MD-19). Sector and
//! transfer sequence numbers and the segment are decimal strings.

use std::ops::Range;

use serde_json::{Value, json};
use top_host_api::{
    DebugError, FamilyCommand, MD_CDC_RING_BYTES, MdCdcBlock, MdCdcFormat, MdCdcGeneration,
    MdCdcProvenance, MdCdcSector, MdCdcTransfer, MdCdcTransferKind, MdCommand, Probe,
    WorkspaceCommand,
    evidence::{OccurrenceId, StoreId},
};

use crate::{
    Result, Server, ToolError,
    args::Args,
    provenance::{cut_json, decimal_str},
    server::Output,
};

/// Generation runs listed for one transfer.
const RUNS: usize = 16;

/// The transfer rows a page selects. Every present field has to match.
struct Filter {
    kind: Option<MdCdcTransferKind>,
    store: Option<StoreId>,
    range: Option<Range<u64>>,
    lba: Option<Range<i64>>,
    generation: Option<OccurrenceId>,
}

fn range<T: PartialOrd>(
    [first, end]: [&str; 2],
    value: impl Fn(&str) -> Option<T>,
) -> Result<Option<Range<T>>> {
    match (value(first), value(end)) {
        (None, None) => Ok(None),
        (Some(first), Some(end)) if first < end => Ok(Some(first..end)),
        _ => Err(ToolError(format!(
            "Supply `{first}` and `{end}` as a nonempty range."
        ))),
    }
}

impl Filter {
    fn parse(args: &Args) -> Result<Self> {
        let kind = args
            .text("kind")
            .map(|name| {
                MdCdcTransferKind::ALL
                    .into_iter()
                    .find(|kind| kind.name() == name)
                    .ok_or_else(|| {
                        ToolError::new(
                            "Expected main_host, sub_host, pcm_dma, prg_dma or word_dma.",
                        )
                    })
            })
            .transpose()?;
        let store = args
            .int("store")
            .map(|id| u16::try_from(id).map(StoreId))
            .transpose()
            .map_err(|_| ToolError::new("Expected a 16-bit store ID."))?;
        let range_bytes = range(["start", "end"], |name| args.int(name))?;
        if range_bytes.is_some() && store.is_none() {
            return Err(ToolError::new("Select the store of start and end."));
        }
        Ok(Self {
            kind,
            store,
            range: range_bytes,
            lba: range(["lba_start", "lba_end"], |name| args.signed(name))?,
            generation: crate::ngcd::selection(args)?,
        })
    }

    fn lba(&self, lba: Option<i32>) -> bool {
        self.lba
            .as_ref()
            .is_none_or(|range| lba.is_some_and(|lba| range.contains(&i64::from(lba))))
    }

    fn transfer(&self, row: &MdCdcTransfer, view: &MdCdcProvenance) -> bool {
        let all = 0..u64::MAX;
        self.kind.is_none_or(|kind| kind == row.kind)
            && self
                .store
                .is_none_or(|store| row.touches(store, self.range.as_ref().unwrap_or(&all)))
            && self.lba(row.source.map(|source| source.lba))
            && self.generation.is_none_or(|id| {
                generations(view, row.seq)
                    .iter()
                    .any(|image| image.generation == id)
            })
    }
}

fn generations(view: &MdCdcProvenance, transfer: u64) -> &[MdCdcGeneration] {
    let rows = &view.generations;
    let first = rows.partition_point(|row| row.transfer < transfer);
    let end = rows.partition_point(|row| row.transfer <= transfer);
    &rows[first..end]
}

fn hex(bytes: &[u8]) -> String {
    crate::inspect::hex(bytes)
}

fn block_json(block: &MdCdcBlock) -> Value {
    json!({
        "at": cut_json(block.at),
        "format": match block.format() {
            MdCdcFormat::Mode0 => "mode0",
            MdCdcFormat::Mode1 => "mode1",
            MdCdcFormat::Mode2Form1 => "mode2_form1",
            MdCdcFormat::Mode2Form2 => "mode2_form2",
            MdCdcFormat::Unknown => "unknown",
        },
        "error_free": block.error_free(),
        "uncorrectable": block.uncorrectable(),
        "corrected": block.corrected(),
        "header": hex(&block.header),
        "subheader": hex(&block.subheader),
        "status": hex(&block.status),
        "control": hex(&block.control),
    })
}

fn ring_json(start: u16, bytes: u32) -> Value {
    json!({
        "start": start,
        "bytes": bytes,
        "wraps": u32::from(start) + bytes > MD_CDC_RING_BYTES,
    })
}

fn sector_json(row: &MdCdcSector) -> Value {
    json!({
        "seq": row.seq.to_string(),
        "lba": row.lba,
        "first": cut_json(row.first),
        "last": cut_json(row.last),
        "offset": row.start,
        "ring": ring_json(row.ring, u32::from(row.bytes)),
        "block": row.block.as_ref().map(block_json),
    })
}

/// Successive generations over successive bytes of one transfer.
struct Run {
    segment: u64,
    first: u64,
    last: u64,
    offset: u32,
    bytes: u32,
    active: u32,
}

fn runs(rows: &[MdCdcGeneration]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for row in rows {
        let id = row.generation;
        let bytes = u32::try_from(row.span.end - row.span.start).unwrap_or(u32::MAX);
        if let Some(run) = runs.last_mut().filter(|run| {
            run.segment == id.segment.0
                && run.last + 1 == id.ordinal
                && run.offset + run.bytes == row.offset
        }) {
            run.last = id.ordinal;
            run.bytes += bytes;
            run.active += row.active;
        } else {
            runs.push(Run {
                segment: id.segment.0,
                first: id.ordinal,
                last: id.ordinal,
                offset: row.offset,
                bytes,
                active: row.active,
            });
        }
    }
    runs
}

fn generations_json(
    view: &MdCdcProvenance,
    transfer: u64,
    selected: Option<OccurrenceId>,
) -> Value {
    if view.overlays.is_none() {
        return Value::Null;
    }
    let rows: Vec<_> = generations(view, transfer)
        .iter()
        .filter(|row| selected.is_none_or(|id| id == row.generation))
        .copied()
        .collect();
    let runs = runs(&rows);
    json!({
        "count": rows.len(),
        "runs": runs.iter().take(RUNS).map(|run| json!({
            "segment": run.segment.to_string(),
            "first": run.first.to_string(),
            "last": run.last.to_string(),
            "offset": run.offset,
            "bytes": run.bytes,
            "active_bytes": run.active,
        })).collect::<Vec<_>>(),
        "truncated": runs.len() > RUNS,
    })
}

fn transfer_json(
    row: &MdCdcTransfer,
    view: &MdCdcProvenance,
    selected: Option<OccurrenceId>,
) -> Value {
    json!({
        "seq": row.seq.to_string(),
        "kind": row.kind.name(),
        "first": cut_json(row.first),
        "last": cut_json(row.last),
        "bytes": row.bytes,
        "request": row.request.map(|request| json!({
            "id": request.id.to_string(),
            "at": cut_json(request.at),
            "ring": request.ring,
            "length": request.length,
        })),
        "ring": row.ring.map(|start| ring_json(start, row.bytes)),
        "source": row.source.map(|source| json!({
            "sector": source.sector.to_string(),
            "lba": source.lba,
            "offset": source.offset,
            "end": u32::from(source.offset) + row.bytes,
        })),
        "destination": row.destination.map(|to| json!({
            "store": to.store.0,
            "start": to.start,
            "end": to.offset(row.bytes - 1) + 1,
            "interleaved": to.interleaved,
        })),
        "generations": generations_json(view, row.seq, selected),
    })
}

/// One page of `rows`, which are ordered by sequence number.
fn page<T>(
    rows: &[&T],
    seq: impl Fn(&T) -> u64,
    segment: u64,
    cursor: Option<(u64, u64)>,
    limit: usize,
    row: impl Fn(&T) -> Value,
) -> Result<(Vec<Value>, Option<String>)> {
    let from = match cursor {
        None => 0,
        Some((epoch, next)) => rows
            .binary_search_by_key(&next, |row| seq(row))
            .ok()
            .filter(|_| epoch == segment)
            .ok_or_else(|| ToolError::new("Stale or unmatched CDC cursor."))?,
    };
    let end = from.saturating_add(limit).min(rows.len());
    let records = rows[from..end].iter().map(|item| row(item)).collect();
    let next = rows.get(end).map(|row| format!("{segment}:{}", seq(row)));
    Ok((records, next))
}

fn cursor(text: &str) -> Result<(u64, u64)> {
    let parse = || {
        let (segment, seq) = text.split_once(':')?;
        Some((decimal_str(segment).ok()?, decimal_str(seq).ok()?))
    };
    parse().ok_or_else(|| ToolError::new("Invalid CDC cursor."))
}

/// Whether to start or stop, or `None` for a plain view.
fn control(args: &Args) -> Result<Option<bool>> {
    match args.text("action") {
        None | Some("view") => Ok(None),
        Some("start") => Ok(Some(true)),
        Some("stop") => Ok(Some(false)),
        Some(_) => Err(ToolError::new("Expected view, start or stop.")),
    }
}

fn sector_stream(args: &Args) -> Result<bool> {
    let sectors = match args.text("stream") {
        None | Some("transfers") => false,
        Some("sectors") => true,
        Some(_) => return Err(ToolError::new("Expected transfers or sectors.")),
    };
    let transfer_only = ["kind", "store", "start", "end", "segment", "generation"];
    if sectors && transfer_only.iter().any(|name| args.has(name)) {
        return Err(ToolError::new("Only LBA filters apply to sectors."));
    }
    Ok(sectors)
}

fn view_json(
    view: &MdCdcProvenance,
    filter: &Filter,
    sectors: bool,
    cursor: Option<(u64, u64)>,
    limit: usize,
) -> Result<Value> {
    let segment = view.segment.0;
    if filter
        .generation
        .is_some_and(|id| view.overlays != Some(id.segment))
    {
        return Err(ToolError::new(
            "That generation is not in the overlay capture at this cut.",
        ));
    }
    let (records, next) = if sectors {
        let rows: Vec<_> = view
            .sectors
            .iter()
            .filter(|row| filter.lba(Some(row.lba)))
            .collect();
        page(&rows, |row| row.seq, segment, cursor, limit, sector_json)?
    } else {
        let rows: Vec<_> = view
            .transfers
            .iter()
            .filter(|row| filter.transfer(row, view))
            .collect();
        page(
            &rows,
            |row| row.seq,
            segment,
            cursor,
            limit,
            |row| transfer_json(row, view, filter.generation),
        )?
    };
    Ok(json!({
        "schema": "topemu.mcd.cdc-provenance/1",
        "cut": cut_json(view.cut),
        "segment": segment.to_string(),
        "running": view.running,
        "stream": if sectors { "sectors" } else { "transfers" },
        "overlays": view.overlays.map(|segment| segment.0.to_string()),
        "counters": {
            "sectors": view.sectors.len(),
            "sectors_evicted": view.sectors_evicted.to_string(),
            "transfers": view.transfers.len(),
            "transfers_evicted": view.transfers_evicted.to_string(),
            "dropped": view.dropped.to_string(),
            "gaps": view.gaps.to_string(),
        },
        "page": {"limit": limit, "returned": records.len(), "next": next},
        "records": records,
    }))
}

fn history(probe: &dyn Probe) -> Result<MdCdcProvenance> {
    let view = probe
        .md_ext()
        .ok_or(DebugError::Unsupported)?
        .md_cdc_provenance();
    if view == Err(DebugError::Unavailable) {
        return Err(ToolError::new(
            "No CDC history reaches this cut. Capture one with action=start.",
        ));
    }
    Ok(view?)
}

pub(crate) fn provenance(server: &mut Server, args: &Args) -> Result<Output> {
    let command = control(args)?;
    let sectors = sector_stream(args)?;
    let filter = Filter::parse(args)?;
    let cursor = args.text("cursor").map(cursor).transpose()?;
    // Both select rows of a history that exists.
    let selects = cursor.is_some() || filter.generation.is_some();
    if command == Some(true) && selects {
        return Err(ToolError::new(
            "A start opens an empty history. Omit cursor, segment and generation.",
        ));
    }
    let limit = usize::try_from(args.count("limit", 64, 128)?)
        .map_err(|_| ToolError::new("Invalid CDC limit."))?;
    let result = server.session()?.probe(move |probe| {
        let page = |view: &MdCdcProvenance| view_json(view, &filter, sectors, cursor, limit);
        if let Some(enabled) = command {
            // A stop keeps the rows, so a selection that fails now would also
            // fail after it. Refuse it while the capture still runs.
            if selects {
                page(&history(probe)?)?;
            }
            let command = FamilyCommand::Md(MdCommand::CdcProvenance(enabled));
            WorkspaceCommand::Family(command).apply(probe)?;
        }
        page(&history(probe)?)
    })?;
    Ok(result.into())
}

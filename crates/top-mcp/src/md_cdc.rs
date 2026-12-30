// SPDX-License-Identifier: MPL-2.0
//! Bounded Mega CD CDC ring and transfer history (RE-MD-19). Sector and
//! transfer sequence numbers and the segment are decimal strings.
//!
//! Rows also name the ISO 9660 files of their bytes (RE-MD-20), read from the
//! image of the disc each row came from.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
};

use serde_json::{Value, json};
use top_host_api::{
    DebugError, FamilyCommand, MD_CDC_RING_BYTES, MdCdcBlock, MdCdcFormat, MdCdcGeneration,
    MdCdcProvenance, MdCdcSector, MdCdcTransfer, MdCdcTransferKind, MdCommand, MdDiscFiles,
    MdDiscFilesStatus, MdFileSpan, Probe, WorkspaceCommand,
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
/// Files listed for one row.
const FILES: usize = 16;

struct View {
    history: MdCdcProvenance,
    /// Files of each disc a row came from.
    discs: BTreeMap<u32, Arc<MdDiscFiles>>,
}

/// Raw sector bytes a row covers.
struct Origin {
    disc: Option<u32>,
    lba: i32,
    user: Option<u16>,
    offset: u16,
    bytes: u32,
}

impl Origin {
    fn sector(row: &MdCdcSector) -> Self {
        Self {
            disc: row.disc,
            lba: row.lba,
            user: row.user,
            offset: row.start,
            bytes: row.bytes.into(),
        }
    }

    fn transfer(row: &MdCdcTransfer) -> Option<Self> {
        row.source.map(|source| Self {
            disc: source.disc,
            lba: source.lba,
            user: source.user,
            offset: source.offset,
            bytes: row.bytes,
        })
    }
}

/// The rows a page selects. Every present field has to match.
struct Filter {
    kind: Option<MdCdcTransferKind>,
    store: Option<StoreId>,
    range: Option<Range<u64>>,
    lba: Option<Range<i64>>,
    file: Option<String>,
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
        let file = args.text("file").map(str::to_owned);
        if file.as_ref().is_some_and(String::is_empty) {
            return Err(ToolError::new("Expected the path of a file or directory."));
        }
        Ok(Self {
            kind,
            store,
            range: range_bytes,
            lba: range(["lba_start", "lba_end"], |name| args.signed(name))?,
            file,
            generation: crate::ngcd::selection(args)?,
        })
    }

    fn lba(&self, lba: Option<i32>) -> bool {
        self.lba
            .as_ref()
            .is_none_or(|range| lba.is_some_and(|lba| range.contains(&i64::from(lba))))
    }

    /// Files of a row that match. `None` when its source or the files of its
    /// disc are unknown, or its sector has no user data to place in a file.
    fn files<'a>(&self, from: Option<&Origin>, view: &'a View) -> Option<Vec<MdFileSpan<'a>>> {
        let from = from?;
        let user = from.user?;
        let files = view.discs.get(&from.disc?)?;
        (files.status == MdDiscFilesStatus::Indexed).then(|| {
            files
                .spans(from.lba, user, from.offset, from.bytes)
                .filter(|span| {
                    let file = self.file.as_ref();
                    file.is_none_or(|path| span.extent.is_under(path))
                })
                .collect()
        })
    }

    fn file(&self, from: Option<&Origin>, view: &View) -> bool {
        self.file.is_none()
            || self
                .files(from, view)
                .is_some_and(|files| !files.is_empty())
    }

    fn sector(&self, row: &MdCdcSector, view: &View) -> bool {
        self.lba(Some(row.lba)) && self.file(Some(&Origin::sector(row)), view)
    }

    fn transfer(&self, row: &MdCdcTransfer, view: &View) -> bool {
        let all = 0..u64::MAX;
        self.kind.is_none_or(|kind| kind == row.kind)
            && self
                .store
                .is_none_or(|store| row.touches(store, self.range.as_ref().unwrap_or(&all)))
            && self.lba(row.source.map(|source| source.lba))
            && self.file(Origin::transfer(row).as_ref(), view)
            && self.generation.is_none_or(|id| {
                generations(&view.history, row.seq)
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

fn files_json(files: Option<&[MdFileSpan<'_>]>) -> Value {
    let Some(files) = files else {
        return Value::Null;
    };
    json!({
        "count": files.len(),
        "spans": files.iter().take(FILES).map(|span| json!({
            "path": span.extent.path,
            "offset": span.offset,
            "file_offset": span.file_offset,
            "bytes": span.bytes,
            "size": span.extent.size,
            "extent": {
                "lba": span.extent.lba,
                "file_offset": span.extent.file_offset,
                "bytes": span.extent.bytes,
            },
        })).collect::<Vec<_>>(),
        "truncated": files.len() > FILES,
    })
}

fn sector_json(row: &MdCdcSector, view: &View, filter: &Filter) -> Value {
    json!({
        "seq": row.seq.to_string(),
        "disc": row.disc,
        "lba": row.lba,
        "user_data": row.user,
        "first": cut_json(row.first),
        "last": cut_json(row.last),
        "offset": row.start,
        "ring": ring_json(row.ring, u32::from(row.bytes)),
        "files": files_json(filter.files(Some(&Origin::sector(row)), view).as_deref()),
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

fn transfer_json(row: &MdCdcTransfer, view: &View, filter: &Filter) -> Value {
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
            "disc": source.disc,
            "lba": source.lba,
            "user_data": source.user,
            "offset": source.offset,
            "end": u32::from(source.offset) + row.bytes,
        })),
        "destination": row.destination.map(|to| json!({
            "store": to.store.0,
            "start": to.start,
            "end": to.offset(row.bytes - 1) + 1,
            "interleaved": to.interleaved,
        })),
        "files": files_json(filter.files(Origin::transfer(row).as_ref(), view).as_deref()),
        "generations": generations_json(&view.history, row.seq, filter.generation),
    })
}

/// One page of `rows`, which are ordered by sequence number.
fn page<T>(
    rows: &[&T],
    seq: impl Fn(&T) -> u64,
    segment: u64,
    query: &Query,
    row: impl Fn(&T) -> Value,
) -> Result<(Vec<Value>, Option<String>)> {
    let from = match query.cursor {
        None => 0,
        Some((epoch, next)) => rows
            .binary_search_by_key(&next, |row| seq(row))
            .ok()
            .filter(|_| epoch == segment)
            .ok_or_else(|| ToolError::new("Stale or unmatched CDC cursor."))?,
    };
    let end = from.saturating_add(query.limit).min(rows.len());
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
        return Err(ToolError::new(
            "Only LBA and file filters apply to sectors.",
        ));
    }
    Ok(sectors)
}

struct Query {
    filter: Filter,
    sectors: bool,
    cursor: Option<(u64, u64)>,
    limit: usize,
}

impl Query {
    fn parse(args: &Args) -> Result<Self> {
        Ok(Self {
            sectors: sector_stream(args)?,
            filter: Filter::parse(args)?,
            cursor: args.text("cursor").map(cursor).transpose()?,
            limit: usize::try_from(args.count("limit", 64, 128)?)
                .map_err(|_| ToolError::new("Invalid CDC limit."))?,
        })
    }
}

fn view_json(view: &View, query: &Query) -> Result<Value> {
    let Query { filter, limit, .. } = query;
    let history = &view.history;
    let segment = history.segment.0;
    if filter
        .generation
        .is_some_and(|id| history.overlays != Some(id.segment))
    {
        return Err(ToolError::new(
            "That generation is not in the overlay capture at this cut.",
        ));
    }
    let (records, next) = if query.sectors {
        let rows: Vec<_> = history
            .sectors
            .iter()
            .filter(|row| filter.sector(row, view))
            .collect();
        page(
            &rows,
            |row| row.seq,
            segment,
            query,
            |row| sector_json(row, view, filter),
        )?
    } else {
        let rows: Vec<_> = history
            .transfers
            .iter()
            .filter(|row| filter.transfer(row, view))
            .collect();
        page(
            &rows,
            |row| row.seq,
            segment,
            query,
            |row| transfer_json(row, view, filter),
        )?
    };
    Ok(json!({
        "schema": "topemu.mcd.cdc-provenance/1",
        "cut": cut_json(history.cut),
        "segment": segment.to_string(),
        "running": history.running,
        "stream": if query.sectors { "sectors" } else { "transfers" },
        "overlays": history.overlays.map(|segment| segment.0.to_string()),
        "discs": view.discs.iter().map(|(disc, files)| json!({
            "disc": disc,
            "status": files.status.name(),
            "files": files.files,
            "omitted": files.omitted,
        })).collect::<Vec<_>>(),
        "counters": {
            "sectors": history.sectors.len(),
            "sectors_evicted": history.sectors_evicted.to_string(),
            "transfers": history.transfers.len(),
            "transfers_evicted": history.transfers_evicted.to_string(),
            "dropped": history.dropped.to_string(),
            "gaps": history.gaps.to_string(),
        },
        "page": {"limit": limit, "returned": records.len(), "next": next},
        "records": records,
    }))
}

/// The history and the files of every disc it names.
fn view(probe: &dyn Probe) -> Result<View> {
    let probe = probe.md_ext().ok_or(DebugError::Unsupported)?;
    let history = probe.md_cdc_provenance();
    if history == Err(DebugError::Unavailable) {
        return Err(ToolError::new(
            "No CDC history reaches this cut. Capture one with action=start.",
        ));
    }
    let history = history?;
    let sectors = history.sectors.iter().filter_map(|row| row.disc);
    let transfers = history.transfers.iter().filter_map(|row| row.source?.disc);
    let named: BTreeSet<_> = sectors.chain(transfers).collect();
    let mut discs = BTreeMap::new();
    for disc in named {
        discs.insert(disc, probe.md_disc_files(disc)?);
    }
    Ok(View { history, discs })
}

pub(crate) fn provenance(server: &mut Server, args: &Args) -> Result<Output> {
    let command = control(args)?;
    let query = Query::parse(args)?;
    // Both select rows of a history that exists.
    let selects = query.cursor.is_some() || query.filter.generation.is_some();
    if command == Some(true) && selects {
        return Err(ToolError::new(
            "A start opens an empty history. Omit cursor, segment and generation.",
        ));
    }
    let result = server.session()?.probe(move |probe| {
        if let Some(enabled) = command {
            // A stop keeps the rows, so a selection that fails now would also
            // fail after it. Refuse it while the capture still runs.
            if selects {
                view_json(&view(probe)?, &query)?;
            }
            let command = FamilyCommand::Md(MdCommand::CdcProvenance(enabled));
            WorkspaceCommand::Family(command).apply(probe)?;
        }
        view_json(&view(probe)?, &query)
    })?;
    Ok(result.into())
}

// SPDX-License-Identifier: MPL-2.0
//! Multi-hop transfer chains of the MD family (RE-MD-27). Transfer numbers,
//! the segment, the revision and the counters are decimal strings.

use serde_json::{Value, json};
use top_host_api::{
    DebugError, FamilyCommand, MD_CHAIN_DEPTH, MdChainEnd, MdChainHop, MdChainHopKind,
    MdChainLayout, MdChainQuery, MdChainSpan, MdChainStore, MdCommand, MdTransferChain,
    MdTransferChains, Probe, WorkspaceCommand,
};

use crate::{
    Result, Server, ToolError,
    args::Args,
    provenance::{cut_json, decimal_str},
    server::Output,
};

/// Where a page starts, and the history it belongs to.
struct Cursor {
    segment: u64,
    revision: u64,
    from: (MdChainStore, u32),
}

impl Cursor {
    fn parse(text: &str) -> Result<Self> {
        let parse = || {
            let mut parts = text.split(':');
            let cursor = Self {
                segment: decimal_str(parts.next()?).ok()?,
                revision: decimal_str(parts.next()?).ok()?,
                from: (
                    store_named(parts.next()?)?,
                    u32::try_from(decimal_str(parts.next()?).ok()?).ok()?,
                ),
            };
            parts.next().is_none().then_some(cursor)
        };
        parse().ok_or_else(|| ToolError::new("Invalid chain cursor."))
    }
}

fn store_named(name: &str) -> Option<MdChainStore> {
    MdChainStore::ALL
        .into_iter()
        .find(|store| store.name() == name && store.tracked_bytes().is_some())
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

/// An optional count up to the deepest chain.
fn hops(args: &Args, name: &str, default: u32) -> Result<u32> {
    let Some(value) = args.int(name) else {
        return Ok(default);
    };
    u32::try_from(value)
        .ok()
        .filter(|&hops| hops <= MD_CHAIN_DEPTH)
        .ok_or_else(|| ToolError(format!("Expected `{name}` up to {MD_CHAIN_DEPTH}.")))
}

fn query(args: &Args) -> Result<MdChainQuery> {
    let store = args
        .text("store")
        .map(|name| {
            store_named(name).ok_or_else(|| {
                let names: Vec<_> = MdChainStore::ALL
                    .into_iter()
                    .filter(|store| store.tracked_bytes().is_some())
                    .map(MdChainStore::name)
                    .collect();
                ToolError(format!("Expected a store: {}.", names.join(", ")))
            })
        })
        .transpose()?;
    let range = match (args.int("start"), args.int("end")) {
        (None, None) => None,
        (Some(start), Some(end)) => {
            let offset = |value| {
                u32::try_from(value).map_err(|_| ToolError::new("Expected a 32-bit offset."))
            };
            Some(offset(start)?..offset(end)?)
        }
        _ => return Err(ToolError::new("Supply `start` and `end` together.")),
    };
    // A range asks about every one of its bytes, moved or not.
    let least = u32::from(range.is_none());
    let query = MdChainQuery {
        store,
        range,
        min_hops: hops(args, "min_hops", least)?,
        max_hops: hops(args, "max_hops", MD_CHAIN_DEPTH)?,
        depth: hops(args, "depth", 16)?,
        limit: usize::try_from(args.count("limit", 64, 256)?)
            .map_err(|_| ToolError::new("Invalid chain limit."))?,
        from: None,
    };
    if query.is_valid() {
        Ok(query)
    } else {
        Err(ToolError::new(
            "Expected a nonempty range inside `store`, min_hops up to max_hops and a depth of 1 or more.",
        ))
    }
}

/// `end` is absent where the bytes are not one ascending run.
fn span_json(span: MdChainSpan, bytes: u32) -> Value {
    let last = span.offset(bytes.saturating_sub(1));
    json!({
        "store": span.store.name(),
        "start": span.start,
        "end": match span.layout {
            MdChainLayout::Linear | MdChainLayout::Interleaved => Some(last + 1),
            MdChainLayout::Swapped | MdChainLayout::Ring => None,
        },
        "layout": span.layout.name(),
    })
}

fn hop_json(hop: &MdChainHop, bytes: u32) -> Value {
    let (cpu, channel) = match hop.kind {
        MdChainHopKind::CpuCopy(cpu) => (Some(cpu.name()), None),
        MdChainHopKind::Sh2Dma { chip, channel } => (
            Some(if chip == 0 { "master_sh2" } else { "slave_sh2" }),
            Some(channel),
        ),
        _ => (None, None),
    };
    json!({
        "transfer": hop.transfer.to_string(),
        "kind": hop.kind.name(),
        "cpu": cpu,
        "channel": channel,
        "pc": hop.pc,
        "source": hop.source.map(|span| span_json(span, bytes)),
        "destination": span_json(hop.destination, bytes),
        "offset": hop.offset,
        "length": hop.length,
        "sampled": hop.sampled.map(cut_json),
        "first": cut_json(hop.first),
        "last": cut_json(hop.last),
    })
}

fn end_json(end: &MdChainEnd, bytes: u32) -> Value {
    let mut value = match end {
        MdChainEnd::Disc(source) => json!({
            "disc": source.disc,
            "lba": source.lba,
            "user_data": source.user,
            "offset": source.offset,
            "end": u32::from(source.offset) + bytes,
            "sector": source.sector.to_string(),
        }),
        MdChainEnd::Origin(span) => json!({"span": span_json(*span, bytes)}),
        MdChainEnd::CpuWrite { cpu, pc, at } => json!({
            "cpu": cpu.name(),
            "pc": pc,
            "at": cut_json(*at),
        }),
        MdChainEnd::Generated { by, at } => json!({"by": by.name(), "at": cut_json(*at)}),
        MdChainEnd::Unresolved | MdChainEnd::Loss | MdChainEnd::Evicted | MdChainEnd::Depth => {
            json!({})
        }
    };
    value["kind"] = end.name().into();
    value
}

fn chain_json(chain: &MdTransferChain) -> Value {
    json!({
        "destination": span_json(chain.destination, chain.bytes),
        "bytes": chain.bytes,
        "hops": chain
            .hops
            .iter()
            .map(|hop| hop_json(hop, chain.bytes))
            .collect::<Vec<_>>(),
        "end": end_json(&chain.end, chain.bytes),
    })
}

fn view_json(view: &MdTransferChains, limit: usize) -> Value {
    let segment = view.segment.0;
    let next = view
        .next
        .map(|(store, offset)| format!("{segment}:{}:{}:{offset}", view.revision, store.name()));
    json!({
        "schema": "topemu.md.transfer-chains/1",
        "cut": cut_json(view.cut),
        "segment": segment.to_string(),
        "revision": view.revision.to_string(),
        "running": view.running,
        "counters": {
            "transfers": view.transfers.to_string(),
            "transfers_evicted": view.transfers_evicted.to_string(),
            "dropped": view.dropped.to_string(),
            "gaps": view.gaps.to_string(),
        },
        "page": {"limit": limit, "returned": view.chains.len(), "next": next},
        "records": view.chains.iter().map(chain_json).collect::<Vec<_>>(),
    })
}

fn history(probe: &dyn Probe, query: &MdChainQuery) -> Result<MdTransferChains> {
    let view = probe
        .md_ext()
        .ok_or(DebugError::Unsupported)?
        .md_transfer_chains(query);
    if view == Err(DebugError::Unavailable) {
        return Err(ToolError::new(
            "No transfer history reaches this cut. Capture one with action=start.",
        ));
    }
    Ok(view?)
}

pub(crate) fn chains(server: &mut Server, args: &Args) -> Result<Output> {
    let command = control(args)?;
    let mut query = query(args)?;
    let cursor = args.text("cursor").map(Cursor::parse).transpose()?;
    if command.is_some() && cursor.is_some() {
        return Err(ToolError::new("Omit cursor when starting or stopping."));
    }
    let result = server.session()?.probe(move |probe| {
        if let Some(enabled) = command {
            let command = FamilyCommand::Md(MdCommand::TransferChains(enabled));
            WorkspaceCommand::Family(command).apply(probe)?;
        }
        query.from = cursor.as_ref().map(|cursor| cursor.from);
        let view = history(probe, &query)?;
        // A page starts on the chain that did not fit in the one before, so
        // other filters or a made-up offset do not match.
        let stale = cursor.is_some_and(|cursor| {
            let first = view.chains.first().map(|chain| chain.destination);
            (cursor.segment, cursor.revision) != (view.segment.0, view.revision)
                || first.map(|to| (to.store, to.start)) != Some(cursor.from)
        });
        if stale {
            return Err(ToolError::new("Stale or unmatched chain cursor."));
        }
        Ok(view_json(&view, query.limit))
    })?;
    Ok(result.into())
}

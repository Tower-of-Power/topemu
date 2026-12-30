// SPDX-License-Identifier: MPL-2.0
//! Bounded family-neutral ordered transfer and writer provenance tools
//! (RE-CORE-14, ADR-0084, ADR-0085 §4, ADR-0086).

use serde_json::{Map, Value, json};
use top_host_api::{
    DebugError, Time,
    evidence::{
        ContinuitySegment, EvidencePlane, PhysicalSpan, ProducerDescriptor, ProducerId,
        ProducerKind, StoreDescriptor, StoreId,
    },
    provenance::{
        ChainStopReason, DEFAULT_PROVENANCE_CAPACITY, GenerationId, MAX_PROVENANCE_CHAIN_DEPTH,
        MAX_PROVENANCE_RECORDS, ProvenanceConfig, ProvenanceCounters, ProvenanceFilter,
        TransferContext, TransferHop, TransferKind, TransferRange, TransferRecord,
    },
};

use crate::{Result, Server, ToolError, args::Args, server::Output};

const MAX_INLINE: usize = 256 * 1024;
const DEFAULT_LIMIT: u64 = 64;
const DEFAULT_CHAIN_DEPTH: u64 = 16;

#[derive(Clone, Copy)]
enum ControlAction {
    Status,
    Enable,
    Disable,
    Clear,
}

pub(crate) fn decimal_str(text: &str) -> Result<u64> {
    text.parse::<u64>()
        .ok()
        .filter(|n| n.to_string() == text)
        .ok_or_else(|| ToolError::new("Expected a canonical unsigned decimal string."))
}

fn decimal_value(value: &Value) -> Result<u64> {
    value
        .as_str()
        .ok_or_else(|| ToolError::new("Expected a canonical unsigned decimal string."))
        .and_then(decimal_str)
}

fn small_id(value: &Value) -> Result<u16> {
    value
        .as_u64()
        .and_then(|v| u16::try_from(v).ok())
        .ok_or_else(|| ToolError::new("Expected a valid 16-bit dictionary ID."))
}

fn invalid_filter() -> ToolError {
    ToolError::new("Invalid transfer provenance filter.")
}

pub(crate) fn cut_json(at: Time) -> Value {
    json!({
        "domain": at.domain as u8,
        "edge": at.edge.to_string(),
    })
}

fn generation_json(generation: GenerationId) -> Value {
    json!({
        "segment": generation.segment.0.to_string(),
        "ordinal": generation.ordinal.to_string(),
    })
}

fn producer_json(producer: &ProducerDescriptor) -> Value {
    let kind = match producer.kind {
        ProducerKind::Cpu { .. } => "cpu",
        ProducerKind::Dma => "dma",
        ProducerKind::Device => "device",
    };
    let mut value = json!({
        "id": producer.id.0,
        "name": producer.name,
        "kind": kind,
        "space": producer.space.0,
        "bytes_per_unit": producer.unit.get(),
    });
    if let ProducerKind::Cpu { isa } = producer.kind {
        value["isa"] = isa.into();
    }
    if let Some(source) = producer.source {
        value["source"] = source.0.into();
    }
    value
}

fn store_json(store: &StoreDescriptor) -> Value {
    json!({
        "id": store.id.0,
        "name": store.name,
        "byte_len": store.byte_len.to_string(),
    })
}

fn plane_json(plane: EvidencePlane) -> Value {
    json!({
        "producer": plane.producer.0,
        "store": plane.store.0,
    })
}

pub(crate) fn counters_json(counters: ProvenanceCounters, retained: usize) -> Value {
    json!({
        "capacity": counters.capacity.to_string(),
        "retained": retained.to_string(),
        "total_recorded": counters.total_recorded.to_string(),
        "evicted": counters.evicted.to_string(),
        "dropped": counters.dropped.to_string(),
        "gaps": counters.gaps.to_string(),
        "truncated": counters.has_loss(),
    })
}

fn range_json(range: TransferRange) -> Value {
    let mut out = json!({
        "store": range.span.store.0,
        "start": range.span.start.to_string(),
        "end": range.span.end.to_string(),
    });
    if let Some(generation) = range.generation {
        out["generation"] = generation_json(generation);
    }
    if let Some(logical) = range.logical {
        out["logical"] = logical.to_string().into();
    }
    out
}

fn context_json(context: TransferContext) -> Value {
    let mut out = Map::new();
    if let Some(event) = context.event {
        out.insert(
            "event".into(),
            json!({
                "producer": event.producer.0,
                "at": cut_json(event.at),
                "ordinal": event.ordinal,
            }),
        );
    }
    if let Some(pc) = context.pc {
        out.insert("pc".into(), pc.to_string().into());
    }
    if let Some(location) = context.location {
        let scope = location.scope();
        out.insert(
            "location".into(),
            json!({
                "producer": scope.plane().producer.0,
                "store": scope.plane().store.0,
                "logical": location.logical().to_string(),
                "physical_offset": location.physical_offset().to_string(),
                "generation": generation_json(scope.occurrence()),
            }),
        );
    }
    if let Some(limit) = context.source_before_seq {
        out.insert("source_before_seq".into(), limit.to_string().into());
    }
    if let Some(channel) = context.channel {
        out.insert("channel".into(), channel.into());
    }
    Value::Object(out)
}

pub(crate) fn record_json(record: &TransferRecord) -> Value {
    let mut out = json!({
        "seq": record.seq.to_string(),
        "segment": record.segment.0.to_string(),
        "at": cut_json(record.at),
        "producer": record.producer.0,
        "kind": record.kind.as_str(),
        "destination": range_json(record.destination),
        "context": context_json(record.context),
    });
    if let Some(source) = record.source {
        out["source"] = range_json(source);
    }
    out
}

fn hop_json(hop: &TransferHop) -> Value {
    let mut queried = json!({
        "store": hop.queried.store.0,
        "start": hop.queried.start.to_string(),
        "end": hop.queried.end.to_string(),
    });
    if let Some(generation) = hop.queried_generation {
        queried["generation"] = generation_json(generation);
    }
    json!({
        "hop": hop.hop,
        "queried": queried,
        "exact_subrange": hop.exact_subrange,
        "record": record_json(&hop.record),
    })
}

fn parse_filter(value: &Value) -> Result<ProvenanceFilter> {
    let map = value.as_object().ok_or_else(invalid_filter)?;
    let mut filter = ProvenanceFilter::default();
    let (mut dest_start, mut dest_end) = (None, None);
    let (mut dest_seg, mut dest_ord) = (None, None);
    let (mut src_start, mut src_end) = (None, None);
    let (mut src_seg, mut src_ord) = (None, None);

    for (key, field) in map {
        match key.as_str() {
            "producer" => filter.producer = Some(ProducerId(small_id(field)?)),
            "kind" => {
                let kind = field
                    .as_str()
                    .and_then(TransferKind::parse)
                    .ok_or_else(invalid_filter)?;
                filter.kind = Some(kind);
            }
            "destination_store" => filter.destination_store = Some(StoreId(small_id(field)?)),
            "destination_start" => dest_start = Some(decimal_value(field)?),
            "destination_end" => dest_end = Some(decimal_value(field)?),
            "destination_segment" => dest_seg = Some(ContinuitySegment(decimal_value(field)?)),
            "destination_ordinal" => dest_ord = Some(decimal_value(field)?),
            "source_store" => filter.source_store = Some(StoreId(small_id(field)?)),
            "source_start" => src_start = Some(decimal_value(field)?),
            "source_end" => src_end = Some(decimal_value(field)?),
            "source_segment" => src_seg = Some(ContinuitySegment(decimal_value(field)?)),
            "source_ordinal" => src_ord = Some(decimal_value(field)?),
            "min_seq" => filter.min_seq = Some(decimal_value(field)?),
            "max_seq" => filter.max_seq = Some(decimal_value(field)?),
            _ => return Err(invalid_filter()),
        }
    }

    if dest_start.is_some() != dest_end.is_some()
        || dest_seg.is_some() != dest_ord.is_some()
        || src_start.is_some() != src_end.is_some()
        || src_seg.is_some() != src_ord.is_some()
    {
        return Err(invalid_filter());
    }
    if let (Some(start), Some(end)) = (dest_start, dest_end) {
        let store = filter.destination_store.ok_or_else(invalid_filter)?;
        if start >= end {
            return Err(invalid_filter());
        }
        filter.destination_span = Some(PhysicalSpan { store, start, end });
    }
    if let (Some(segment), Some(ordinal)) = (dest_seg, dest_ord) {
        filter.destination_generation = Some(GenerationId { segment, ordinal });
    }
    if let (Some(start), Some(end)) = (src_start, src_end) {
        let store = filter.source_store.ok_or_else(invalid_filter)?;
        if start >= end {
            return Err(invalid_filter());
        }
        filter.source_span = Some(PhysicalSpan { store, start, end });
    }
    if let (Some(segment), Some(ordinal)) = (src_seg, src_ord) {
        filter.source_generation = Some(GenerationId { segment, ordinal });
    }
    if let (Some(min), Some(max)) = (filter.min_seq, filter.max_seq)
        && min > max
    {
        return Err(invalid_filter());
    }
    Ok(filter)
}

pub(crate) fn control(server: &mut Server, args: &Args) -> Result<Output> {
    let action = match args.text("action") {
        None | Some("status") => ControlAction::Status,
        Some("enable") => ControlAction::Enable,
        Some("disable") => ControlAction::Disable,
        Some("clear") => ControlAction::Clear,
        Some(_) => {
            return Err(ToolError::new(
                "Expected action to be one of status, enable, disable, clear.",
            ));
        }
    };
    if args.has("capacity") && !matches!(action, ControlAction::Enable) {
        return Err(ToolError::new(
            "`capacity` is only accepted with action enable.",
        ));
    }
    let capacity = usize::try_from(args.count(
        "capacity",
        DEFAULT_PROVENANCE_CAPACITY as u64,
        MAX_PROVENANCE_RECORDS as u64,
    )?)
    .map_err(|_| ToolError::new("Invalid provenance capacity."))?;

    let session = server.session()?;
    let system = session.info.system.clone();
    let fallback_cut = session.machine.cut();
    let result = session.probe(move |probe| {
        let provenance = probe
            .transfer_provenance_mut()
            .ok_or(DebugError::Unsupported)?;
        match action {
            ControlAction::Status => {}
            ControlAction::Enable => {
                provenance.set_config(Some(ProvenanceConfig { capacity }))?;
            }
            ControlAction::Disable => {
                provenance.set_config(None)?;
            }
            ControlAction::Clear => {
                if provenance.config().is_none() {
                    return Err(ToolError::new(
                        "Cannot clear a disabled provenance collector.",
                    ));
                }
                provenance.clear()?;
            }
        }
        match provenance.view() {
            Ok(view) => Ok(json!({
                "schema": "topemu.provenance-control/1",
                "system": system,
                "enabled": true,
                "capacity": view.counters().capacity.to_string(),
                "cut": cut_json(view.cut()),
                "segment": view.segment().0.to_string(),
                "retained": view.records().len().to_string(),
                "counters": counters_json(view.counters(), view.records().len()),
            })),
            Err(DebugError::Unavailable) => Ok(json!({
                "schema": "topemu.provenance-control/1",
                "system": system,
                "enabled": false,
                "capacity": null,
                "cut": cut_json(fallback_cut),
                "segment": null,
                "retained": "0",
                "counters": null,
            })),
            Err(error) => Err(error.into()),
        }
    })?;
    Ok(result.into())
}

pub(crate) fn query(server: &mut Server, args: &Args) -> Result<Output> {
    let empty = json!({});
    let given_filter = args.any("filter").unwrap_or(&empty);
    let filter = parse_filter(given_filter)?;
    let newest_first = match args.text("order") {
        None | Some("oldest_first") => false,
        Some("newest_first") => true,
        Some(_) => {
            return Err(ToolError::new(
                "Expected order to be oldest_first or newest_first.",
            ));
        }
    };
    let from = usize::try_from(args.int("from").unwrap_or(0))
        .map_err(|_| ToolError::new("`from` offset is too large."))?;
    let limit =
        usize::try_from(args.count("limit", DEFAULT_LIMIT, MAX_PROVENANCE_RECORDS as u64)?)
            .map_err(|_| ToolError::new("Invalid provenance limit."))?;
    let effective_filter = given_filter.clone();

    let session = server.session()?;
    let system = session.info.system.clone();
    let result = session.probe(move |probe| {
        let provenance = probe.transfer_provenance().ok_or(DebugError::Unsupported)?;
        let view = provenance.view()?;
        let mut matched: Vec<TransferRecord> = view.query(filter)?.copied().collect();
        if newest_first {
            matched.reverse();
        }
        if from > matched.len() {
            return Err(ToolError::new(
                "Provenance page offset exceeds matched record count.",
            ));
        }
        let mut page = json!({
            "schema": "topemu.provenance/1",
            "system": system,
            "cut": cut_json(view.cut()),
            "segment": view.segment().0.to_string(),
            "order": if newest_first { "newest_first" } else { "oldest_first" },
            "producers": view.producers().iter().map(producer_json).collect::<Vec<_>>(),
            "stores": view.stores().iter().map(store_json).collect::<Vec<_>>(),
            "planes": view.planes().iter().copied().map(plane_json).collect::<Vec<_>>(),
            "counters": counters_json(view.counters(), view.records().len()),
            "filter": effective_filter,
            "page": {
                "offset": from.to_string(),
                "limit": limit.to_string(),
                "matched": matched.len().to_string(),
                "returned": "0",
            },
            "records": [],
        });
        let mut size = page.to_string().len() + 64;
        if size > MAX_INLINE {
            return Err(ToolError::new(
                "Provenance response header exceeds the inline budget.",
            ));
        }
        let mut rows = Vec::new();
        for record in matched[from..].iter().take(limit) {
            let value = record_json(record);
            size += value.to_string().len() + 1;
            if size > MAX_INLINE {
                break;
            }
            rows.push(value);
        }
        let next = from + rows.len();
        if next < matched.len() {
            if rows.is_empty() {
                return Err(ToolError::new(
                    "Provenance row exceeds the inline response budget.",
                ));
            }
            page["page"]["next"] = next.to_string().into();
        }
        page["page"]["returned"] = rows.len().to_string().into();
        page["records"] = Value::Array(rows);
        Ok(page)
    })?;
    Ok(result.into())
}

pub(crate) fn chain(server: &mut Server, args: &Args) -> Result<Output> {
    let store = args
        .int("store")
        .and_then(|v| u16::try_from(v).ok())
        .map(StoreId)
        .ok_or_else(|| ToolError::new("Expected a valid 16-bit destination store ID."))?;
    let start = args
        .text("start")
        .ok_or_else(|| ToolError::new("`start` is required."))
        .and_then(decimal_str)?;
    let end = args
        .text("end")
        .ok_or_else(|| ToolError::new("`end` is required."))
        .and_then(decimal_str)?;
    if start >= end {
        return Err(ToolError::new(
            "`start` must be strictly less than exclusive `end`.",
        ));
    }
    let generation = match (args.text("segment"), args.text("ordinal")) {
        (None, None) => None,
        (Some(seg), Some(ord)) => Some(GenerationId {
            segment: ContinuitySegment(decimal_str(seg)?),
            ordinal: decimal_str(ord)?,
        }),
        _ => {
            return Err(ToolError::new(
                "`segment` and `ordinal` must be supplied together.",
            ));
        }
    };
    let max_depth = usize::try_from(args.count(
        "max_depth",
        DEFAULT_CHAIN_DEPTH,
        MAX_PROVENANCE_CHAIN_DEPTH as u64,
    )?)
    .map_err(|_| ToolError::new("Invalid provenance max_depth."))?;

    let span = PhysicalSpan { store, start, end };
    let session = server.session()?;
    let system = session.info.system.clone();
    let result = session.probe(move |probe| {
        let provenance = probe.transfer_provenance().ok_or(DebugError::Unsupported)?;
        let view = provenance.view()?;
        let traced = view.trace_chain(span, generation, max_depth)?;
        let counters = view.counters();
        let complete = !counters.has_loss()
            && !matches!(
                traced.stop,
                ChainStopReason::TruncatedByLoss | ChainStopReason::DepthLimit
            );
        let mut query_json = json!({
            "store": store.0,
            "start": start.to_string(),
            "end": end.to_string(),
            "max_depth": max_depth,
        });
        if let Some(occ) = generation {
            query_json["generation"] = generation_json(occ);
        }
        Ok(json!({
            "schema": "topemu.provenance-chain/1",
            "system": system,
            "cut": cut_json(view.cut()),
            "segment": view.segment().0.to_string(),
            "query": query_json,
            "counters": counters_json(counters, view.records().len()),
            "stop_reason": traced.stop.as_str(),
            "complete": complete,
            "hops": traced.hops.iter().map(hop_json).collect::<Vec<_>>(),
        }))
    })?;
    Ok(result.into())
}

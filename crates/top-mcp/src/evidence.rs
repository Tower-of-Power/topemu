// SPDX-License-Identifier: MPL-2.0
//! Immutable ADR-0085 selections. Only freeze touches the probe. Projection,
//! filtering, pagination and file I/O work on the retained prefix and pins.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{OnceLock, Weak},
};

use serde_json::{Value, json};
use top_host_api::{
    CdlFlags, DebugError, Probe, Time,
    evidence::{
        CycleKind, CycleRole, EvidenceBacking, EvidenceImage, EvidenceKind, EvidenceOrigin,
        EvidencePlane, EvidenceRecord, MAX_RECORDS, ProducerDescriptor, ProducerId, ProducerKind,
        StoreDescriptor, StoreId,
    },
};
use top_session::SparseCdl;

use crate::{
    Result, ToolError,
    args::Args,
    catalog::Cpu,
    cdl_mesen,
    inspect::write_file,
    layout,
    server::{Output, Session},
};

const MAX_IMAGES: usize = 64 * 1024 * 1024;
const MAX_INLINE: usize = 256 * 1024;
const MAX_FILE: usize = 64 * 1024 * 1024;
const MAX_LABEL: usize = 256;

#[derive(Default)]
pub(crate) struct Cache {
    serial: u64,
    snapshot: Option<Frozen>,
}

impl Cache {
    pub fn clear(&mut self) {
        self.snapshot = None;
    }

    pub fn reserve(&self) -> Result<()> {
        if self.serial == u64::MAX {
            return Err(ToolError::new("Evidence snapshot IDs exhausted."));
        }
        Ok(())
    }

    pub fn current(&self) -> Option<&Frozen> {
        self.snapshot.as_ref()
    }

    fn unchanged(&self, new: &Frozen) -> bool {
        self.current()
            .is_some_and(|old| old.access.ptr_eq(&new.access) && old.data == new.data)
    }

    pub fn publish(&mut self, snapshot: Option<Frozen>) {
        match snapshot {
            None => self.clear(),
            Some(new) if self.unchanged(&new) => {}
            Some(new) => self.replace(new),
        }
    }

    fn replace(&mut self, new: Frozen) {
        self.serial = self.serial.checked_add(1).expect("reserved capture ID");
        self.snapshot = Some(new);
    }
}

pub(crate) struct Frozen {
    access: Weak<()>,
    data: Prefix,
    projection: OnceLock<Projection>,
}

#[derive(PartialEq)]
struct Prefix {
    cut: Time,
    mapping: u64,
    symbols: u64,
    producers: Vec<ProducerDescriptor>,
    stores: Vec<StoreDescriptor>,
    planes: Vec<EvidencePlane>,
    records: Vec<EvidenceRecord>,
    dropped: u64,
    origins: Vec<EvidenceOrigin>,
    images: Vec<EvidenceImage>,
}

fn check_access(access: &Weak<()>) -> Result<()> {
    if access.strong_count() == 0 {
        return Err(DebugError::Refused.into());
    }
    Ok(())
}

pub(crate) fn freeze(probe: &dyn Probe) -> Result<Option<Frozen>> {
    let Some(adapter) = probe.physical_evidence() else {
        return Ok(None);
    };
    let input = match adapter.freeze() {
        Ok(input) => input,
        Err(DebugError::Unsupported) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    check_access(&input.access)?;
    let view = input.view;
    let key = |i: &EvidenceImage| (i.store, i.generation);
    if input.origins.len() != view.records().len()
        || input.images.len() > 1024
        || !input.images.is_sorted_by(|a, b| key(a) < key(b))
    {
        return Err(DebugError::InvalidTarget.into());
    }
    let mut bytes = 0usize;
    let mut labels = 0usize;
    for image in input.images {
        bytes = bytes.saturating_add(image.bytes.len());
        labels = labels.saturating_add(image.labels.len());
        let store = view.stores().iter().find(|s| s.id == image.store);
        if bytes > MAX_IMAGES
            || labels > MAX_RECORDS
            || store.is_none_or(|s| s.byte_len != image.bytes.len() as u64)
            || !image.labels.is_sorted_by(|a, b| a.0 < b.0)
            || image.labels.iter().any(|(at, name)| {
                *at >= image.bytes.len() as u64 || name.is_empty() || name.len() > MAX_LABEL
            })
        {
            return Err(ToolError::new(
                "Invalid or oversized frozen evidence image.",
            ));
        }
    }
    Ok(Some(Frozen {
        access: input.access,
        projection: OnceLock::new(),
        data: Prefix {
            cut: input.cut,
            mapping: input.mapping_revision,
            symbols: input.symbol_revision,
            producers: view.producers().to_vec(),
            stores: view.stores().to_vec(),
            planes: view.planes().to_vec(),
            records: view.records().to_vec(),
            dropped: view.dropped,
            origins: input.origins.to_vec(),
            images: input.images.to_vec(),
        },
    }))
}

pub(crate) fn v2(args: &Args, graph: bool) -> Result<bool> {
    match args.int("version").unwrap_or(1) {
        1 if ["filter", "limit", "cursor"]
            .iter()
            .any(|key| args.has(key))
            || (!graph && (args.has("cpu") || args.has("format"))) =>
        {
            Err(ToolError::new("These arguments require version 2."))
        }
        1 => Ok(false),
        2 if [
            "memory",
            "offset",
            "length",
            "include_unknown",
            "max_regions",
        ]
        .iter()
        .any(|key| args.has(key))
            || args.text("format").is_some_and(|format| {
                !matches!(
                    (graph, format),
                    (_, "json") | (false, "mesen") | (true, "layout")
                )
            }) =>
        {
            Err(ToolError::new(
                "Version 2 requires JSON and physical filters. cdl.export also accepts mesen and disasm.export also accepts layout.",
            ))
        }
        2 if mesen(args) && (args.has("limit") || args.has("cursor")) => Err(ToolError::new(
            "The mesen format is one whole file. It takes no limit or cursor.",
        )),
        2 => Ok(true),
        _ => Err(ToolError::new("Unsupported version. Choose 1 or 2.")),
    }
}

fn mesen(args: &Args) -> bool {
    args.text("format") == Some("mesen")
}

fn is_layout(args: &Args) -> bool {
    args.text("format") == Some("layout")
}

fn decimal(value: &Value) -> Result<u64> {
    value
        .as_str()
        .and_then(|s| s.parse::<u64>().ok().filter(|n| n.to_string() == s))
        .ok_or_else(|| ToolError::new("Expected a canonical unsigned decimal string."))
}

fn invalid_filter() -> ToolError {
    ToolError::new("Invalid physical evidence filter.")
}

#[derive(Default)]
struct Filter {
    producer: Option<ProducerId>,
    store: Option<StoreId>,
    generation: Option<u64>,
    window: Option<(u64, u64)>,
    evidence: Option<String>,
}

impl Filter {
    fn parse(value: &Value) -> Result<Self> {
        let map = value.as_object().ok_or_else(invalid_filter)?;
        let mut filter = Self::default();
        let (mut start, mut end) = (None, None);
        for (key, field) in map {
            let id = || {
                field
                    .as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .ok_or_else(invalid_filter)
            };
            match key.as_str() {
                "producer" => filter.producer = Some(ProducerId(id()?)),
                "store" => filter.store = Some(StoreId(id()?)),
                "generation" => filter.generation = Some(decimal(field)?),
                "start" => start = Some(decimal(field)?),
                "end" => end = Some(decimal(field)?),
                "evidence"
                    if matches!(
                        field.as_str(),
                        Some(
                            "observed"
                                | "static_reachable"
                                | "table_candidate"
                                | "callback_candidate"
                                | "user"
                                | "unknown"
                        )
                    ) =>
                {
                    filter.evidence = field.as_str().map(str::to_owned);
                }
                _ => return Err(invalid_filter()),
            }
        }
        if start.is_some() != end.is_some()
            || (filter.store.is_none() && (filter.generation.is_some() || start.is_some()))
            || start.zip(end).is_some_and(|(lo, hi)| lo >= hi)
        {
            return Err(invalid_filter());
        }
        filter.window = start.zip(end);
        Ok(filter)
    }

    fn validate(&self, data: &Prefix) -> Result<()> {
        if let Some(id) = self.producer
            && !data.producers.iter().any(|p| p.id == id)
        {
            return Err(invalid_filter());
        }
        if let Some(store) = self.store {
            let desc = data
                .stores
                .iter()
                .find(|s| s.id == store)
                .ok_or_else(invalid_filter)?;
            if self.window.is_some_and(|(_, hi)| hi > desc.byte_len)
                || self
                    .generation
                    .is_some_and(|g| data.image(store, g).is_none())
                || self.producer.is_some_and(|producer| {
                    !data.planes.contains(&EvidencePlane { producer, store })
                })
            {
                return Err(invalid_filter());
            }
        }
        Ok(())
    }

    fn includes(&self, location: &Location) -> bool {
        self.producer.is_none_or(|id| id == location.producer)
            && self.store.is_none_or(|id| id == location.store)
            && self.generation.is_none_or(|g| g == location.generation)
            && self
                .window
                .is_none_or(|(lo, hi)| lo <= location.start && location.start < hi)
            && self.evidence.as_deref().is_none_or(|e| e == "observed")
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Location {
    producer: ProducerId,
    store: StoreId,
    generation: u64,
    start: u64,
    // Map revision, producer unit index and lane, in ADR-0085 sort order.
    logical: Option<(u64, u64, u8)>,
}

type Losses = BTreeMap<(&'static str, &'static str), u64>;

fn losses_json(losses: &Losses) -> Vec<Value> {
    losses
        .iter()
        .map(|(&(reason, unit), &count)| {
            let mut loss = json!({"reason":reason, "unit":unit});
            if count != u64::MAX {
                loss["count"] = count.to_string().into();
            }
            loss
        })
        .collect()
}

const EXECUTED: CdlFlags = CdlFlags::CODE.union(CdlFlags::OPERAND);
const DATA: CdlFlags = CdlFlags::DATA_READ.union(CdlFlags::DATA_WRITE);

/// Only page keys reached by classified fragments exist. Each physical byte
/// owns all of its producer/alias claims, including competing classifications.
#[derive(Default)]
struct Byte {
    flags: CdlFlags,
    owners: Vec<(Location, CdlFlags)>,
}

type Pages = BTreeMap<(StoreId, u64, u64), BTreeMap<u64, Byte>>;

impl Prefix {
    fn image(&self, store: StoreId, generation: u64) -> Option<&EvidenceImage> {
        let i = self
            .images
            .binary_search_by_key(&(store, generation), |i| (i.store, i.generation))
            .ok()?;
        self.images.get(i)
    }

    fn pages(&self, losses: &mut Losses) -> Pages {
        let mut pages = Pages::new();
        if self.dropped != 0 {
            losses.insert(("overflow", "fragment"), self.dropped);
        }
        // A declared but unused store requires no image. Count each
        // missing referenced occurrence once, independently of lost rows.
        let mut missing = BTreeSet::new();
        for (record, origin) in self.records.iter().zip(&self.origins) {
            let span = match record.backing {
                EvidenceBacking::Physical(span) => span,
                EvidenceBacking::Unknown => {
                    *losses.entry(("unmapped", "fragment")).or_default() += 1;
                    continue;
                }
                EvidenceBacking::IgnoredWrite | EvidenceBacking::Unbacked => continue,
            };
            let Some(image) = origin.generation.and_then(|g| self.image(span.store, g)) else {
                if let Some(generation) = origin.generation
                    && missing.insert((span.store, generation))
                {
                    *losses.entry(("unavailable", "image")).or_default() += 1;
                }
                *losses.entry(("unavailable", "fragment")).or_default() += 1;
                continue;
            };
            let producer = record.part.event.producer;
            let unit = self
                .producers
                .iter()
                .find(|p| p.id == producer)
                .expect("validated producer")
                .unit
                .get();
            for start in span.start..span.end {
                let position = u64::from(record.part.byte) + (start - span.start);
                let mut flags = match record.kind {
                    EvidenceKind::Instruction { .. } if position == 0 => CdlFlags::CODE,
                    EvidenceKind::Instruction { .. } => CdlFlags::OPERAND,
                    EvidenceKind::Cycle { kind, .. } if kind.is_write() => CdlFlags::DATA_WRITE,
                    EvidenceKind::Cycle {
                        kind,
                        role: CycleRole::Data,
                        ..
                    } if kind != CycleKind::Fetch => CdlFlags::DATA_READ,
                    EvidenceKind::Cycle { .. } => continue,
                };
                let logical = origin.mapping_revision.and_then(|revision| {
                    let index = record.logical.checked_add(position / u64::from(unit))?;
                    let lane = u8::try_from(position % u64::from(unit)).ok()?;
                    Some((revision, index, lane))
                });
                if logical.is_none() {
                    *losses.entry(("unmapped", "byte")).or_default() += 1;
                }
                let location = Location {
                    producer,
                    store: span.store,
                    generation: image.generation,
                    start,
                    logical,
                };
                let page = start / SparseCdl::MAX_READ_BYTES as u64;
                let byte = pages
                    .entry((span.store, image.generation, page))
                    .or_default()
                    .entry(start)
                    .or_default();
                if image.writable
                    && flags == CdlFlags::DATA_WRITE
                    && byte.flags.intersects(EXECUTED)
                {
                    flags |= CdlFlags::MODIFIED_CODE;
                }
                byte.flags |= flags;
                byte.owners.push((location, flags));
            }
        }
        pages
    }
}

fn producer_json(p: &ProducerDescriptor) -> Value {
    let kind = match p.kind {
        ProducerKind::Cpu { .. } => "cpu",
        ProducerKind::Dma => "dma",
        ProducerKind::Device => "device",
    };
    let mut value = json!({"id": p.id.0, "name": p.name, "kind": kind, "space": p.space.0,
        "bytes_per_unit": p.unit.get()});
    if let ProducerKind::Cpu { isa } = p.kind {
        value["isa"] = isa.into();
    }
    if let Some(source) = p.source {
        value["source"] = source.0.into();
    }
    value
}

impl Prefix {
    fn header(&self, id: &str, system: &str, losses: &Losses) -> Value {
        json!({
            "system": system, "id": id,
            "cut": {"domain": self.cut.domain as u8, "edge": self.cut.edge.to_string()},
            "mapping_revision": self.mapping.to_string(), "symbol_revision": self.symbols.to_string(),
            "producers": self.producers.iter().map(producer_json).collect::<Vec<_>>(),
            "stores": self.stores.iter().map(|s| json!({"id":s.id.0,"name":s.name,
                "byte_len":s.byte_len.to_string()})).collect::<Vec<_>>(),
            "planes": self.planes.iter().map(|p| json!({"producer":p.producer.0,"store":p.store.0})).collect::<Vec<_>>(),
            "selected": self.images.iter().map(|i| json!({"store":i.store.0,
                "generation":i.generation.to_string()})).collect::<Vec<_>>(),
            "complete":losses.is_empty(), "losses":losses_json(losses),
        })
    }

    fn cpu(&self, cpus: &[Cpu], name: &str) -> Result<ProducerId> {
        let source = cpus.iter().find(|cpu| cpu.id == name).map(|cpu| cpu.source);
        let mut matches = self.producers.iter().filter(|p| {
            matches!(p.kind, ProducerKind::Cpu { .. })
                && source.map_or(p.name == name, |source| p.source == Some(source))
        });
        let id = matches.next().ok_or_else(invalid_filter)?.id;
        if matches.next().is_some() {
            return Err(invalid_filter());
        }
        Ok(id)
    }
}

impl Frozen {
    pub fn status(&self, running: bool) -> Result<Output> {
        check_access(&self.access)?;
        let projection = self.projection.get_or_init(|| Projection::new(&self.data));
        let (mut code, mut data) = (0u64, 0u64);
        let mut memories = Vec::new();
        for image in &self.data.images {
            let store = self
                .data
                .stores
                .iter()
                .find(|s| s.id == image.store)
                .expect("validated image");
            let (executed, accessed) = projection
                .counts
                .get(&(image.store, image.generation))
                .copied()
                .unwrap_or_default();
            code += executed;
            data += accessed;
            memories.push(json!({"name":store.name, "size":store.byte_len,
                "generation":image.generation.to_string(), "code_bytes":executed, "data_bytes":accessed,
                "complete":projection.losses.is_empty()}));
        }
        check_access(&self.access)?;
        Ok(
            json!({"running":running, "code_bytes":code, "data_bytes":data,
            "recorded_items":code + data, "memories":memories})
            .into(),
        )
    }
}

struct Row {
    location: Location,
    kind: &'static str,
    id: Option<usize>,
}

impl Row {
    fn json(&self, data: &Prefix) -> Value {
        let at = self.location;
        let mut location = json!({
            "producer":at.producer.0, "store":at.store.0, "generation":at.generation.to_string(),
            "start":at.start.to_string(), "end":(at.start + 1).to_string(),
        });
        if let Some((revision, index, lane)) = at.logical {
            location["logical"] = json!({"index":index.to_string(), "lane":lane,
                "mapping_revision":revision.to_string()});
        }
        let mut row = json!({"location":location,"kind":self.kind,"evidence":"observed"});
        if let Some(id) = self.id {
            row["id"] = id.to_string().into();
            let image = data.image(at.store, at.generation).expect("selected image");
            let index = usize::try_from(at.start).expect("bounded by image length");
            row["text"] = format!("{:02x}", image.bytes[index]).into();
            if let Ok(i) = image
                .labels
                .binary_search_by_key(&at.start, |label| label.0)
            {
                row["label"] = image.labels[i].1.as_str().into();
            }
        }
        row
    }
}

const RANGES: &[(CdlFlags, &str)] = &[
    (CdlFlags::MODIFIED_CODE, "modified_code"),
    (CdlFlags::CODE, "opcode"),
    (CdlFlags::OPERAND, "operand"),
    (CdlFlags::DATA_READ, "read"),
    (CdlFlags::DATA_WRITE, "write"),
];
const REGIONS: &[(CdlFlags, &str)] = &[(EXECUTED, "code"), (DATA, "data")];

struct Projection {
    losses: Losses,
    /// Location, roles, physical byte ordinal and retained observations.
    claims: Vec<(Location, CdlFlags, usize, u64)>,
    physical_bytes: usize,
    counts: BTreeMap<(StoreId, u64), (u64, u64)>,
}

impl Projection {
    fn new(prefix: &Prefix) -> Self {
        let mut losses = Losses::new();
        let pages = prefix.pages(&mut losses);
        let mut claims = Vec::new();
        let mut physical_bytes = 0;
        let mut counts = BTreeMap::new();
        for ((store, generation, _), page) in pages {
            let (code, data) = counts.entry((store, generation)).or_insert((0u64, 0u64));
            for mut byte in page.into_values() {
                if byte.flags.intersects(EXECUTED) {
                    *code += 1;
                } else {
                    *data += 1;
                }
                byte.owners.sort_unstable_by_key(|&(location, _)| location);
                for group in byte.owners.chunk_by(|a, b| a.0 == b.0) {
                    let flags = group
                        .iter()
                        .fold(CdlFlags::NONE, |mask, item| mask | item.1);
                    claims.push((group[0].0, flags, physical_bytes, group.len() as u64));
                }
                physical_bytes += 1;
            }
        }
        claims.sort_unstable_by_key(|item| item.0);
        Self {
            losses,
            claims,
            physical_bytes,
            counts,
        }
    }
}

struct Selection {
    rows: Vec<Row>,
    totals: Value,
}

impl Selection {
    fn new(projection: &Projection, filter: &Filter, graph: bool) -> Self {
        let mut selected = vec![CdlFlags::NONE; projection.physical_bytes];
        let kinds = if graph { REGIONS } else { RANGES };
        let mut rows = Vec::new();
        let mut index = 0;
        for &(location, flags, byte, _) in &projection.claims {
            for &(mask, kind) in kinds {
                if flags.intersects(mask) {
                    if filter.includes(&location) {
                        selected[byte] |= flags;
                        rows.push(Row {
                            location,
                            kind,
                            id: graph.then_some(index),
                        });
                    }
                    index += 1;
                }
            }
        }
        let (mut code, mut data) = (0u64, 0u64);
        for flags in selected {
            if flags.intersects(EXECUTED) {
                code += 1;
            } else if flags.intersects(DATA) {
                data += 1;
            }
        }
        Self {
            rows,
            totals: json!({"code_bytes":code.to_string(), "data_bytes":data.to_string(),
                "recorded_items":(code+data).to_string()}),
        }
    }
}

struct Document<'a> {
    prefix: &'a Prefix,
    header: Value,
    section: &'static str,
    selection: Selection,
}

impl Document<'_> {
    fn cursor(&self, offset: usize) -> Value {
        let mut cursor = json!({"snapshot":self.header["snapshot"]["id"],
            "schema":self.header["schema"], "filter":self.header["filter"], "offset":offset.to_string()});
        if let Some(revision) = self.header.get("analysis_revision") {
            cursor["analysis_revision"] = revision.clone();
        }
        cursor
    }

    fn page(&self, cursor: Option<&Value>, limit: usize) -> Result<Output> {
        let rows = &self.selection.rows;
        let mut offset = 0;
        if let Some(cursor) = cursor {
            offset = usize::try_from(decimal(&cursor["offset"])?).map_err(|_| invalid_filter())?;
            if *cursor != self.cursor(offset) || offset > rows.len() {
                return Err(ToolError::new("Stale or incompatible evidence cursor."));
            }
        }
        let mut page = self.header.clone();
        page["page"]["offset"] = offset.to_string().into();
        let mut size = page.to_string().len() + 64;
        if size > MAX_INLINE {
            return Err(ToolError::new(
                "Evidence header exceeds the response budget.",
            ));
        }
        let mut result = Vec::new();
        for row in rows[offset..].iter().take(limit) {
            let value = row.json(self.prefix);
            size += value.to_string().len() + 1;
            if size > MAX_INLINE {
                break;
            }
            result.push(value);
        }
        let mut meta = json!({"topemu/totals": self.selection.totals});
        let next = offset + result.len();
        if next < rows.len() {
            if result.is_empty() {
                return Err(ToolError::new("Evidence row exceeds the response budget."));
            }
            page["page"]["next"] = next.to_string().into();
            meta["topemu/cursor"] = self.cursor(next);
        }
        page[self.section] = Value::Array(result);
        Ok(Output {
            value: page,
            image: None,
            meta: Some(meta),
        })
    }

    // Serialize one row at a time. Never materialize the full JSON tree or
    // touch the destination when the complete selection exceeds the budget.
    fn file(&self) -> Result<Vec<u8>> {
        let mut bytes = self.header.to_string().into_bytes();
        bytes.pop(); // closing brace of the header object
        bytes.extend_from_slice(format!(",\"{}\":[", self.section).as_bytes());
        for (index, row) in self.selection.rows.iter().enumerate() {
            let value = row.json(self.prefix).to_string();
            if bytes.len() + value.len() + 3 > MAX_FILE {
                return Err(ToolError::new(
                    "Evidence file exceeds 64 MiB. Narrow the filter.",
                ));
            }
            if index != 0 {
                bytes.push(b',');
            }
            bytes.extend_from_slice(value.as_bytes());
        }
        bytes.extend_from_slice(b"]}");
        Ok(bytes)
    }
}

/// The whole selection as one external file and its loss report.
fn mesen_file(
    prefix: &Prefix,
    projection: &Projection,
    filter: &Filter,
    snapshot: Value,
    effective: Value,
) -> Result<(Output, Vec<u8>)> {
    let stores: Vec<_> = prefix
        .stores
        .iter()
        .filter(|s| filter.store.is_none_or(|id| id == s.id))
        .filter(|s| {
            filter.producer.is_none_or(|producer| {
                let store = s.id;
                prefix.planes.contains(&EvidencePlane { producer, store })
            })
        })
        .copied()
        .collect();
    let images: Vec<_> = prefix
        .images
        .iter()
        .filter(|i| filter.generation.is_none_or(|g| g == i.generation))
        .collect();
    let claims = projection
        .claims
        .iter()
        .filter(|(location, ..)| filter.includes(location))
        .map(|&(at, flags, _, observations)| cdl_mesen::Claim {
            producer: at.producer,
            store: at.store,
            start: at.start,
            mapped: at.logical.is_some(),
            flags,
            observations,
        });
    let cdl_mesen::Projected { file, mut report } = cdl_mesen::project(&stores, &images, claims);
    report["schema"] = cdl_mesen::SCHEMA.into();
    report["snapshot"] = snapshot;
    report["filter"] = effective;
    if report.to_string().len() > MAX_INLINE {
        return Err(ToolError::new(
            "Evidence header exceeds the response budget.",
        ));
    }
    Ok((report.into(), file))
}

fn select_layout_image<'a>(
    prefix: &'a Prefix,
    filter: &Filter,
) -> Result<(&'a StoreDescriptor, &'a EvidenceImage)> {
    if filter.window.is_some() || filter.evidence.is_some() {
        return Err(ToolError::new(
            "The layout format partitions a full store image. Filter by store, generation, or producer only.",
        ));
    }
    let mut matches = prefix.images.iter().filter(|image| {
        filter.store.is_none_or(|id| id == image.store)
            && filter
                .generation
                .is_none_or(|generation| generation == image.generation)
            && filter.producer.is_none_or(|producer| {
                prefix.planes.contains(&EvidencePlane {
                    producer,
                    store: image.store,
                })
            })
    });
    let image = matches
        .next()
        .ok_or_else(|| ToolError::new("No selected image matches the layout filter."))?;
    if matches.next().is_some() {
        return Err(ToolError::new(
            "Multiple images match the layout filter. Specify store (and generation if needed).",
        ));
    }
    let store = prefix
        .stores
        .iter()
        .find(|store| store.id == image.store)
        .ok_or_else(invalid_filter)?;
    Ok((store, image))
}

fn build_layout_output(
    prefix: &Prefix,
    projection: &Projection,
    filter: &Filter,
    want_file: bool,
) -> Result<(top_probe::layout::SourceLayout, Option<Vec<u8>>)> {
    let (store, image) = select_layout_image(prefix, filter)?;
    let (store_id, generation, producer) = (store.id, image.generation, filter.producer);
    let claims = projection
        .claims
        .iter()
        .filter(move |(location, ..)| {
            location.store == store_id
                && location.generation == generation
                && producer.is_none_or(|p| p == location.producer)
        })
        .map(|&(at, flags, _, _)| layout::ByteClaim {
            producer: at.producer,
            start: at.start,
            logical: at.logical,
            flags,
        });
    let built = layout::build(store, image, claims)?;
    let file = want_file
        .then(|| built.manifest_json().map(String::into_bytes))
        .transpose()
        .map_err(|error| ToolError(error.to_string()))?;
    Ok((built, file))
}

pub(crate) fn export(
    session: &mut Session,
    args: &Args,
    graph: bool,
    running: bool,
) -> Result<Output> {
    let limit = usize::try_from(args.count("limit", 256, 1024)?).map_err(|_| invalid_filter())?;
    let cursor = args.any("cursor");
    let empty = json!({});
    let given = args.any("filter").unwrap_or(&empty);
    let mut filter = Filter::parse(given)?;
    let mut effective = given.clone();
    // Stage a different live cut until the entire request succeeds. Even a
    // failed file write must leave previously issued continuations usable.
    let unavailable = || ToolError::new("No frozen v2 evidence is available.");
    let pending = if running && cursor.is_none() {
        session.evidence.reserve()?;
        let fresh = session
            .probe(|probe| freeze(probe))?
            .ok_or_else(unavailable)?;
        (!session.evidence.unchanged(&fresh)).then_some(fresh)
    } else {
        None
    };
    let frozen = pending
        .as_ref()
        .or_else(|| session.evidence.current())
        .ok_or_else(unavailable)?;
    check_access(&frozen.access)?;
    let prefix = &frozen.data;
    if let Some(name) = args.text("cpu") {
        let producer = prefix.cpu(&session.cpus, name)?;
        if filter.producer.is_some_and(|p| p != producer) {
            return Err(invalid_filter());
        }
        filter.producer = Some(producer);
        effective["producer"] = producer.0.into();
    }
    filter.validate(prefix)?;
    let serial = session.evidence.serial + u64::from(pending.is_some());
    let id = format!("{}-cdl-{serial}", session.handle);
    let projection = frozen.projection.get_or_init(|| Projection::new(prefix));
    let snapshot = prefix.header(&id, &session.info.system, &projection.losses);
    let path = args.text("path");
    let (output, bytes) = if mesen(args) {
        let (output, bytes) = mesen_file(prefix, projection, &filter, snapshot, effective)?;
        (output, path.map(|_| bytes))
    } else if is_layout(args) {
        let (built, file) = build_layout_output(prefix, projection, &filter, path.is_some())?;
        let output = layout::export_page(&built, &snapshot, &effective, cursor, limit)?;
        (output, file)
    } else {
        let selection = Selection::new(projection, &filter, graph);
        let schema = if graph {
            "topemu.disassembly/2"
        } else {
            "topemu.cdl/2"
        };
        let mut header = json!({"schema":schema, "snapshot":snapshot, "filter":effective,
            "page":{"offset":"0", "total":selection.rows.len().to_string()}, "losses":[]});
        if graph {
            header["analysis_revision"] = "0".into();
            header["xrefs"] = json!([]);
        }
        let document = Document {
            prefix,
            header,
            section: if graph { "regions" } else { "ranges" },
            selection,
        };
        let output = document.page(cursor, limit)?;
        (output, path.map(|_| document.file()).transpose()?)
    };
    if let Some((path, bytes)) = path.zip(bytes) {
        check_access(&frozen.access)?;
        write_file(path, &bytes)?;
    }
    check_access(&frozen.access)?;
    if let Some(new) = pending {
        session.evidence.replace(new);
    }
    Ok(output)
}

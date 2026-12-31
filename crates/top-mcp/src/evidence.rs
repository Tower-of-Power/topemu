// SPDX-License-Identifier: MPL-2.0
//! Immutable ADR-0085 selections. Only freeze touches the probe. Projection,
//! filtering, pagination and file I/O work on the retained prefix and pins.

mod bizhawk;

use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU8,
    sync::{OnceLock, Weak},
};

use serde_json::{Value, json};
use top_host_api::{
    CdlFlags, DebugError, MdEdgeCut, MdProbeExt, Probe, Time, Ym2610ReadCoverage,
    evidence::{
        CycleKind, CycleRole, EvidenceBacking, EvidenceCut, EvidenceImage, EvidenceKind,
        EvidenceOrigin, EvidencePlane, EvidenceRecord, MAX_RECORDS, ProducerDescriptor, ProducerId,
        ProducerKind, StoreDescriptor, StoreId,
    },
};
use top_probe::analyze::{
    AnalysisInput, AnalysisLimits, AnalysisResult, AnalyzedRegion, AnalyzedXref,
    DEFAULT_MAX_INSTRUCTIONS, DEFAULT_MAX_REGIONS, DEFAULT_MAX_WORKLIST, DEFAULT_MAX_XREFS,
    Evidence, Isa, LogicalAlias, LossReason, LossUnit, MAX_INSTRUCTIONS_CAP, MAX_REGIONS_CAP,
    MAX_WORKLIST_CAP, MAX_XREFS_CAP, MappingWindow, ObservedClaim, ObservedClaimKind,
    ObservedTransition, RegionKind, Seed, SeedFilter, SeedProvenance, XrefKind,
};
use top_session::SparseCdl;

use crate::{
    Result, ToolError,
    args::{Args, parse_number},
    catalog::Cpu,
    cdl_mesen,
    inspect::write_file,
    layout,
    server::{Output, Session},
};

mod mars;
mod md_layout;
pub(crate) mod md_overlays;
pub(crate) mod md_segments;
mod neo;
mod placement;
mod sega2asm;

const MAX_IMAGES: usize = 64 * 1024 * 1024;
const MAX_INLINE: usize = 256 * 1024;
pub(crate) const MAX_FILE: usize = 64 * 1024 * 1024;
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

    fn current_mut(&mut self) -> Option<&mut Frozen> {
        self.snapshot.as_mut()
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

struct AnalyzedGraph {
    revision: u64,
    result: AnalysisResult,
}

pub(crate) struct Frozen {
    access: Weak<()>,
    projection: OnceLock<Projection>,
    analysis: Option<AnalyzedGraph>,
    data: Prefix,
}

#[derive(PartialEq)]
struct Prefix {
    gen_profile: Option<bizhawk::Profile>,
    neo: Option<neo::Capture>,
    mars: Option<mars::Capture>,
    omitted_labels: u64,
    md: Option<sega2asm::Capture>,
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
    // Sparse installations may cover only one word at a high physical
    // offset. Never pad them into whole images for static analysis or CRCs.
    overlays: Overlays,
    md_history: Option<top_host_api::MdOverlays>,
    qualified: BTreeMap<(StoreId, u64, u64), (u64, String)>,
    edges: Vec<ObservedTransition>,
    edge_evictions: u64,
    edge_losses: u64,
    unavailable_edges: u64,
    /// Sample bytes the YM2610 fetched. A union of ranges, never rows.
    fetched: Ym2610ReadCoverage,
}

fn check_access(access: &Weak<()>) -> Result<()> {
    if access.strong_count() == 0 {
        return Err(DebugError::Refused.into());
    }
    Ok(())
}

pub(crate) fn freeze_gen(probe: &dyn Probe) -> Result<Option<Frozen>> {
    bizhawk::native(probe)
}

type Overlays = BTreeMap<(StoreId, u64), top_host_api::evidence::OverlayInstallation>;

fn freeze_overlays(
    probe: &dyn Probe,
    input: &EvidenceCut<'_>,
    mut bytes: usize,
    md: Option<&top_host_api::MdOverlays>,
) -> Result<Overlays> {
    let mut overlays = BTreeMap::new();
    let ngcd = probe
        .ngcd_ext()
        .map(top_host_api::NgcdProbeExt::ngcd_overlays)
        .transpose()?;
    let history = ngcd
        .as_ref()
        .map(|h| (h.cut, h.segment, &h.images))
        .or_else(|| md.map(|h| (h.cut, h.segment, &h.images)));
    if let Some((cut, segment, images)) = history {
        if cut != input.cut || images.len() > 1024 - input.images.len() {
            return Err(DebugError::InvalidTarget.into());
        }
        for image in images {
            let span = image.span;
            let id = image.generation.occurrence;
            bytes = bytes.saturating_add(image.bytes.len());
            if bytes > MAX_IMAGES
                // Neo Geo CD keeps unique ordinals across transfer restarts.
                || id.segment > segment
                || (md.is_some() && id.segment != segment)
                || span.start >= span.end
                || span.end - span.start != image.bytes.len() as u64
                || !input
                    .view
                    .stores()
                    .iter()
                    .any(|s| s.id == span.store && span.end <= s.byte_len)
                || input
                    .images
                    .binary_search_by_key(&(span.store, id.ordinal), |i| (i.store, i.generation))
                    .is_ok()
                || overlays
                    .insert((span.store, id.ordinal), image.clone())
                    .is_some()
            {
                return Err(DebugError::InvalidTarget.into());
            }
        }
    }
    Ok(overlays)
}

fn freeze_fetches(probe: &dyn Probe, input: &EvidenceCut<'_>) -> Result<Ym2610ReadCoverage> {
    let coverage = match probe
        .ym2610_ext()
        .map(top_host_api::Ym2610ProbeExt::ym2610_read_coverage)
    {
        Some(Ok(coverage)) => coverage,
        None | Some(Err(DebugError::Unavailable | DebugError::Unsupported)) => {
            return Ok(Ym2610ReadCoverage::default());
        }
        Some(Err(error)) => return Err(error.into()),
    };
    let valid = coverage.ranges.iter().all(|range| {
        let (producer, span) = (range.producer, range.span);
        let store = span.store;
        span.start < span.end
            && input
                .view
                .planes()
                .contains(&EvidencePlane { producer, store })
            && input
                .view
                .stores()
                .iter()
                .any(|s| s.id == store && span.end <= s.byte_len)
    });
    if !valid {
        return Err(DebugError::InvalidTarget.into());
    }
    Ok(coverage)
}

fn md_transitions(cut: &MdEdgeCut<'_>) -> Vec<ObservedTransition> {
    // A delayed transfer skips the slot when identifying its source. Match
    // both endpoints to their own sampled translations. A split Word RAM
    // view deliberately has no linear alias, even at a matching offset.
    let mut mappings = BTreeMap::new();
    if cut.expansion_revision.is_some() {
        for (row, origin) in cut.view.records().iter().zip(&cut.origins) {
            if row.part.byte != 0 || !matches!(row.kind, EvidenceKind::Instruction { .. }) {
                continue;
            }
            if let (EvidenceBacking::Physical(span), Some(generation)) =
                (row.backing, origin.generation)
            {
                let key = (
                    row.part.event.producer,
                    span.store,
                    generation,
                    row.logical,
                    span.start,
                );
                mappings
                    .entry(key)
                    .and_modify(|revision| {
                        if *revision != origin.mapping_revision {
                            *revision = None;
                        }
                    })
                    .or_insert(origin.mapping_revision);
            }
        }
    }
    let mapping = |pc: top_host_api::evidence::QualifiedLocation| {
        if cut.expansion_revision.is_none() {
            return Some(MdEdgeCut::translation(pc.logical(), pc.physical_offset()));
        }
        let scope = pc.scope();
        let plane = scope.plane();
        mappings
            .get(&(
                plane.producer,
                plane.store,
                scope.occurrence().ordinal,
                pc.logical(),
                pc.physical_offset(),
            ))
            .copied()
            .flatten()
    };
    cut.edges
        .iter()
        .map(|&edge| ObservedTransition {
            origin_mapping_revision: mapping(edge.key.origin),
            destination_mapping_revision: mapping(edge.key.destination),
            ..ObservedTransition::from_edge(edge, None)
        })
        .collect()
}

pub(crate) fn freeze(probe: &dyn Probe, symbols: &crate::symbols::Table) -> Result<Option<Frozen>> {
    let Some(adapter) = probe.physical_evidence() else {
        return Ok(None);
    };
    let md = match probe.md_ext().map(MdProbeExt::md_edge_cut) {
        Some(Ok(cut)) => Some(cut),
        None | Some(Err(DebugError::Unsupported)) => None,
        Some(Err(error)) => return Err(error.into()),
    };
    let input = if let Some(cut) = &md {
        cut.evidence()
    } else {
        match adapter.freeze() {
            Ok(input) => input,
            Err(DebugError::Unsupported) => return Ok(None),
            Err(error) => return Err(error.into()),
        }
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
    let md_history = probe.md_ext().map(MdProbeExt::md_overlays).transpose()?;
    let overlays = freeze_overlays(probe, &input, bytes, md_history.as_ref())?;
    let fetched = freeze_fetches(probe, &input)?;
    let mut frozen = Frozen {
        access: input.access,
        projection: OnceLock::new(),
        analysis: None,
        data: Prefix {
            gen_profile: probe.md_ext().map(bizhawk::Profile::from_md),
            neo: None,
            mars: mars::capture(probe)?,
            omitted_labels: 0,
            md: md
                .as_ref()
                .filter(|cut| cut.expansion_revision.is_none())
                .map(|cut| sega2asm::capture(probe, cut.cut))
                .transpose()?,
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
            overlays,
            md_history,
            qualified: BTreeMap::new(),
            edges: md.as_ref().map_or_else(Vec::new, md_transitions),
            edge_evictions: md.as_ref().map_or(0, |cut| cut.evicted),
            edge_losses: md.as_ref().map_or(0, |cut| cut.lost),
            unavailable_edges: md.as_ref().map_or(0, |cut| cut.unavailable),
            fetched,
        },
    };
    frozen.data.neo = neo::capture(probe, &frozen.data)?;
    if let Some(log) = probe
        .neogeo_ext()
        .map(top_host_api::NeoGeoProbeExt::neogeo_edges)
        .transpose()?
        .flatten()
    {
        frozen.data.attach_neo(log);
    }
    if !symbols.windows.is_empty() {
        frozen.data.attach_symbols(probe, symbols)?;
    }
    if !frozen.data.edges.is_empty() {
        frozen.analysis = Some(observed_graph(&frozen.data));
    }
    Ok(Some(frozen))
}

// Reuse the analyzer's endpoint splitting, canonical IDs and aggregation at
// revision zero. An empty root window excludes all static traversal.
fn observed_graph(prefix: &Prefix) -> AnalyzedGraph {
    let result = prefix.analyze(&AnalysisInput {
        producers: &prefix.producers,
        stores: &prefix.stores,
        planes: &prefix.planes,
        images: &prefix.images,
        windows: &[],
        observed_claims: &prefix_observed_claims(prefix),
        observed_edges: &prefix.edges,
        seeds: &[],
        seed_filter: Some(SeedFilter {
            window: Some((0, 0)),
            ..SeedFilter::default()
        }),
        limits: AnalysisLimits::default(),
    });
    AnalyzedGraph {
        revision: 0,
        result,
    }
}

pub(crate) fn v2(args: &Args, graph: bool) -> Result<bool> {
    if args.has("dialect") && !layout::is_source(args.text("format")) {
        return Err(ToolError::new(
            "dialect requires format vasm, asl, asm68k or gnu_as.",
        ));
    }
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
                !(matches!(
                    (graph, format),
                    (_, "json") | (false, "mesen" | "bizhawk") | (true, "sega2asm")
                ) || graph && layout::is_unit(Some(format)))
            }) =>
        {
            Err(ToolError::new(
                "Version 2 requires JSON and physical filters. cdl.export also accepts mesen or bizhawk and disasm.export also accepts layout, vasm, asl, asm68k, gnu_as or sega2asm.",
            ))
        }
        2 if matches!(args.text("format"), Some("mesen" | "bizhawk"))
            && (args.has("limit") || args.has("cursor")) =>
        {
            Err(ToolError::new(
                "Binary CDL export is one whole file. It takes no limit or cursor.",
            ))
        }
        2 if args.text("format") == Some("sega2asm")
            && (args.has("limit") || args.has("cursor")) =>
        {
            Err(ToolError::new(
                "The sega2asm format is one whole file. It takes no limit or cursor.",
            ))
        }
        2 => Ok(true),
        _ => Err(ToolError::new("Unsupported version. Choose 1 or 2.")),
    }
}

pub(crate) fn decimal(value: &Value) -> Result<u64> {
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
    fn bind_cpu(
        &mut self,
        prefix: &Prefix,
        cpus: &[Cpu],
        args: &Args,
        effective: &mut Value,
    ) -> Result<()> {
        if let Some(name) = args.text("cpu") {
            let producer = prefix.cpu(cpus, name)?;
            if self.producer.is_some_and(|p| p != producer) {
                return Err(invalid_filter());
            }
            self.producer = Some(producer);
            effective["producer"] = producer.0.into();
        }
        self.validate(prefix)
    }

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
                || self.generation.is_some_and(|g| {
                    data.image(store, g).is_none() && !data.overlays.contains_key(&(store, g))
                })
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

    /// The selected part of a fetched range.
    fn clip(&self, range: &Fetched) -> Option<Fetched> {
        let (lo, hi) = self.window.unwrap_or((0, u64::MAX));
        let mut part = *range;
        part.at.start = part.at.start.max(lo);
        part.end = part.end.min(hi);
        (part.at.start < part.end && self.includes(&part.at)).then_some(part)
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

/// Contiguous sample bytes one YM2610 engine read from one image.
#[derive(Clone, Copy)]
struct Fetched {
    at: Location,
    end: u64,
}

/// A selected image, by store and generation.
type Occurrence = (StoreId, u64);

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
    fn attach_symbols(&mut self, probe: &dyn Probe, table: &crate::symbols::Table) -> Result<()> {
        let segment = if probe.ngcd_ext().is_none() {
            probe
                .neogeo_ext()
                .ok_or(DebugError::Unsupported)?
                .neogeo_rom_windows()?
                .first()
                .map(|w| w.scope.occurrence().segment)
        } else {
            None
        };
        let mut names = BTreeMap::new();
        for (at, label) in table.names.display_labels() {
            let scope = at.scope();
            let store = scope.plane().store;
            let id = scope.occurrence();
            let offset = at.physical_offset();
            if label.name.len() > MAX_LABEL {
                continue;
            }
            let retained = self
                .overlays
                .get(&(store, id.ordinal))
                .is_some_and(|image| image.scope == Some(scope));
            if retained || (Some(id.segment) == segment && table.windows.contains_key(&scope)) {
                names
                    .entry((store, id.ordinal, offset))
                    .and_modify(|(_, name): &mut (u64, String)| name.clear())
                    .or_insert_with(|| (at.logical(), label.name.to_string()));
            }
        }
        names.retain(|_, (_, name)| !name.is_empty());
        // Different selectors can expose the same physical opcode at the
        // same PC. A physical export cannot represent competing identities.
        if segment.is_some() {
            let cart = probe.neogeo_ext().ok_or(DebugError::Unsupported)?;
            for (index, record) in self.records.iter().enumerate() {
                if record.part.byte != 0 || !matches!(record.kind, EvidenceKind::Instruction { .. })
                {
                    continue;
                }
                let (EvidenceBacking::Physical(span), Some(generation)) =
                    (record.backing, self.origins[index].generation)
                else {
                    continue;
                };
                let key = (span.store, generation, span.start);
                let Some((pc, _)) = names.get(&key) else {
                    continue;
                };
                let mapping = cart.neogeo_cdl_pc(index)?.and_then(|origin| origin.mapping);
                if record.logical != *pc || !mapping.is_some_and(|m| table.accepts(&m)) {
                    names.remove(&key);
                }
            }
        }
        // Reserve the existing bindings first. Replacing a flat name at
        // the same offset does not consume another slot.
        let mut remaining = MAX_RECORDS - self.images.iter().map(|i| i.labels.len()).sum::<usize>();
        let mut omitted = 0;
        names.retain(|&(store, generation, offset), _| {
            if let Some(image) = self.image(store, generation) {
                if image.labels.binary_search_by_key(&offset, |l| l.0).is_ok() {
                    return true;
                }
            } else if !self.overlays.contains_key(&(store, generation)) {
                return false;
            }
            if remaining == 0 {
                omitted += 1;
                return false;
            }
            remaining -= 1;
            true
        });
        self.omitted_labels = omitted;
        for image in &mut self.images {
            let mut merged: BTreeMap<_, _> = image.labels.iter().cloned().collect();
            let key = |offset| (image.store, image.generation, offset);
            for (&(_, _, offset), (_, name)) in names.range(key(0)..=key(u64::MAX)) {
                merged.insert(offset, name.clone());
            }
            image.labels = merged.into_iter().collect::<Vec<_>>().into();
        }
        self.qualified = names;
        Ok(())
    }

    // Sparse CD installations have no whole-image label table. Match each
    // observed region start to its own retained installation after analysis.
    fn analyze(&self, input: &AnalysisInput<'_>) -> AnalysisResult {
        let mut result = top_probe::analyze::analyze_with_extents(
            input,
            &self.extents(),
            self.md_history.is_some(),
        );
        if !self.overlays.is_empty() && !self.qualified.is_empty() {
            for region in &mut result.regions {
                let at = &region.location;
                if let Some((_, name)) = self.qualified.get(&(at.store, at.generation, at.start)) {
                    region.label = Some(name.clone());
                }
            }
        }
        result
    }

    fn extents(&self) -> top_probe::analyze::ObservedExtents<'_> {
        self.overlays
            .iter()
            .map(|(&key, piece)| (key, (piece.span.start, piece.bytes.as_slice())))
            .collect()
    }

    fn attach_neo(&mut self, log: top_host_api::NeoGeoEdges) {
        self.edge_evictions = log.evicted;
        self.edge_losses = log.lost;
        // The latest traversal owns the mapping revisions. Both revisions
        // are fetch ticks, which may precede the corresponding execution.
        let mut pending = BTreeMap::new();
        for edge in log.edges {
            let from = edge.key.origin;
            let to = edge.key.destination;
            let available = [from, to].iter().all(|pc| {
                let scope = pc.scope();
                let start = pc.physical_offset();
                let span = top_host_api::evidence::PhysicalSpan {
                    store: scope.plane().store,
                    start,
                    end: start + 1,
                };
                self.writable(span, scope.occurrence().ordinal).is_some()
            });
            if !available {
                self.unavailable_edges += 1;
                continue;
            }
            pending.insert(
                (to.scope().plane().producer, edge.last.edge),
                self.edges.len(),
            );
            self.edges.push(ObservedTransition::from_edge(edge, None));
        }
        let mut previous = BTreeMap::new();
        for (row, origin) in self.records.iter().zip(&self.origins) {
            if row.part.byte != 0 || !matches!(row.kind, EvidenceKind::Instruction { .. }) {
                continue;
            }
            let key = row.part.event;
            let prior = previous.insert(key.producer, origin.mapping_revision);
            if let Some(index) = pending.remove(&(key.producer, key.at.edge)) {
                self.edges[index].origin_mapping_revision = prior.flatten();
                self.edges[index].destination_mapping_revision = origin.mapping_revision;
            }
        }
    }

    fn image(&self, store: StoreId, generation: u64) -> Option<&EvidenceImage> {
        let i = self
            .images
            .binary_search_by_key(&(store, generation), |i| (i.store, i.generation))
            .ok()?;
        self.images.get(i)
    }

    /// Is this byte of an MD installation still the one in the whole image?
    fn survives(&self, store: StoreId, generation: u64, physical: u64, image: &[u8]) -> bool {
        let Some(piece) = self.overlays.get(&(store, generation)) else {
            return false;
        };
        let live = piece
            .active
            .iter()
            .any(|span| (span.start..span.end).contains(&physical));
        let byte = |bytes: &[u8], at: u64| bytes.get(usize::try_from(at).ok()?).copied();
        live && physical
            .checked_sub(piece.span.start)
            .and_then(|at| byte(&piece.bytes, at))
            .is_some_and(|value| byte(image, physical) == Some(value))
    }

    /// Physical start and length of the bytes a window can map. MD RAM
    /// generations contain only the observed beat: a window is anchored there
    /// and never extends into another installation.
    fn mapped_extent(&self, store: StoreId, generation: u64) -> Option<(u64, u64)> {
        if let Some(image) = self.image(store, generation) {
            return Some((0, image.bytes.len() as u64));
        }
        self.md_history.as_ref()?;
        let piece = self.overlays.get(&(store, generation))?;
        Some((piece.span.start, piece.bytes.len() as u64))
    }

    fn writable(
        &self,
        span: top_host_api::evidence::PhysicalSpan,
        generation: u64,
    ) -> Option<bool> {
        if let Some(image) = self.image(span.store, generation) {
            return Some(image.writable);
        }
        let piece = self.overlays.get(&(span.store, generation))?;
        (piece.span.start <= span.start && piece.span.end >= span.end).then_some(true)
    }

    fn selected(&self) -> Vec<Value> {
        let mut keys: Vec<_> = self
            .images
            .iter()
            .map(|i| (i.store, i.generation))
            .chain(self.overlays.keys().copied())
            .collect();
        keys.sort_unstable();
        keys.into_iter()
            .map(
                |(store, generation)| json!({"store":store.0, "generation":generation.to_string()}),
            )
            .collect()
    }

    // The chip has no CPU address and a tune can read megabytes. Keep the
    // ranges whole instead of expanding them into the byte pages.
    fn fetches(&self, losses: &mut Losses, missing: &mut BTreeSet<Occurrence>) -> Vec<Fetched> {
        let mut found = Vec::new();
        for range in &self.fetched.ranges {
            let span = range.span;
            let known = range
                .generation
                .filter(|&generation| self.writable(span, generation).is_some());
            if let Some(generation) = known {
                found.push(Fetched {
                    at: Location {
                        producer: range.producer,
                        store: span.store,
                        generation,
                        start: span.start,
                        logical: None,
                    },
                    end: span.end,
                });
                continue;
            }
            if range
                .generation
                .is_some_and(|generation| missing.insert((span.store, generation)))
            {
                *losses.entry(("unavailable", "image")).or_default() += 1;
            }
            *losses.entry(("unavailable", "byte")).or_default() += span.end - span.start;
        }
        if self.fetched.lost != 0 {
            *losses.entry(("overflow", "byte")).or_default() += self.fetched.lost;
        }
        found.sort_unstable_by_key(|range| range.at);
        found
    }

    fn pages(&self, losses: &mut Losses, missing: &mut BTreeSet<Occurrence>) -> Pages {
        let mut pages = Pages::new();
        if self.omitted_labels != 0 {
            losses.insert(("overflow", "label"), self.omitted_labels);
        }
        if self.edge_evictions != 0 {
            losses.insert(("overflow", "xref"), self.edge_evictions);
        }
        if self.unavailable_edges != 0 {
            losses.insert(("unavailable", "xref"), self.unavailable_edges);
        }
        if self.edge_losses != 0 {
            losses.insert(("unmapped", "xref"), self.edge_losses);
        }
        if self.dropped != 0 {
            losses.insert(("overflow", "fragment"), self.dropped);
        }
        // A declared but unused store requires no image. Count each
        // missing referenced occurrence once, independently of lost rows.
        let mut executed = BTreeSet::new();
        for (record, origin) in self.records.iter().zip(&self.origins) {
            let span = match record.backing {
                EvidenceBacking::Physical(span) => span,
                EvidenceBacking::Unknown => {
                    *losses.entry(("unmapped", "fragment")).or_default() += 1;
                    continue;
                }
                EvidenceBacking::IgnoredWrite | EvidenceBacking::Unbacked => continue,
            };
            // Execution follows physical bytes across generations, even if the
            // old image is gone. Only the later write owns the modification.
            if matches!(record.kind, EvidenceKind::Instruction { .. }) {
                executed.extend((span.start..span.end).map(|offset| (span.store, offset)));
            }
            let Some((generation, writable)) = origin
                .generation
                .and_then(|g| self.writable(span, g).map(|writable| (g, writable)))
            else {
                if let Some(generation) = origin.generation
                    && missing.insert((span.store, generation))
                {
                    *losses.entry(("unavailable", "image")).or_default() += 1;
                }
                *losses.entry(("unavailable", "fragment")).or_default() += 1;
                continue;
            };
            let producer = record.part.event.producer;
            let desc = self
                .producers
                .iter()
                .find(|p| p.id == producer)
                .expect("validated producer");
            let unit = desc.unit.get();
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
                    let index = logical_index(record, desc, position)?;
                    let lane = u8::try_from(position % u64::from(unit)).ok()?;
                    Some((revision, index, lane))
                });
                if logical.is_none() {
                    *losses.entry(("unmapped", "byte")).or_default() += 1;
                }
                let location = Location {
                    producer,
                    store: span.store,
                    generation,
                    start,
                    logical,
                };
                let page = start / SparseCdl::MAX_READ_BYTES as u64;
                let byte = pages
                    .entry((span.store, generation, page))
                    .or_default()
                    .entry(start)
                    .or_default();
                if writable
                    && flags == CdlFlags::DATA_WRITE
                    && executed.contains(&(span.store, start))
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

fn logical_index(record: &EvidenceRecord, desc: &ProducerDescriptor, position: u64) -> Option<u64> {
    let index = record
        .logical
        .checked_add(position / u64::from(desc.unit.get()))?;
    // The SSP1601 program counter wraps independently of its wider PM cursors.
    Some(
        if matches!(desc.kind, ProducerKind::Cpu { isa: "ssp1601" })
            && matches!(record.kind, EvidenceKind::Instruction { .. })
        {
            index & 0xffff
        } else {
            index
        },
    )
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
            "selected": self.selected(),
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

impl Prefix {
    // Match only the consumed bytes of this instruction. A bank edge or a
    // different RAM installation cannot complete a truncated encoding.
    fn encoding(&self, index: usize, generation: u64) -> Vec<u8> {
        let start = &self.records[index];
        let EvidenceBacking::Physical(first) = start.backing else {
            return Vec::new();
        };
        let mut bytes = Vec::new();
        for (row, origin) in self.records[index..].iter().zip(&self.origins[index..]) {
            if row.part.event.producer != start.part.event.producer
                || !matches!(row.kind, EvidenceKind::Instruction { .. })
            {
                continue;
            }
            let EvidenceBacking::Physical(span) = row.backing else {
                break;
            };
            if row.logical != start.logical
                || origin.generation != Some(generation)
                || span.store != first.store
                || span.start != first.start + bytes.len() as u64
                || usize::try_from(row.part.byte) != Ok(bytes.len())
                || bytes.len() + row.size as usize > top_host_api::MAX_TRACE_BYTES
            {
                break;
            }
            bytes.extend_from_slice(&row.data.to_le_bytes()[..row.size as usize]);
        }
        bytes
    }
}

impl Frozen {
    pub(super) fn omitted_labels(&self) -> u64 {
        self.data.omitted_labels
    }

    /// The legacy map has no M1 block or occurrence keys. Keep qualified
    /// starts in their own section, tied to the observed physical opcode.
    pub fn symbol_listing(&self) -> String {
        use std::fmt::Write;
        use top_probe::listing::{self, Cpu as Decoder};
        let data = &self.data;
        let mut out = String::new();
        if data.qualified.is_empty() {
            return out;
        }
        let mut shown = BTreeSet::new();
        for (index, (record, origin)) in data.records.iter().zip(&data.origins).enumerate() {
            if record.part.byte != 0 || !matches!(record.kind, EvidenceKind::Instruction { .. }) {
                continue;
            }
            let (EvidenceBacking::Physical(span), Some(generation)) =
                (record.backing, origin.generation)
            else {
                continue;
            };
            let key = (span.store, generation, span.start);
            let Some((pc, name)) = data.qualified.get(&key) else {
                continue;
            };
            if *pc != record.logical || shown.contains(&key) {
                continue;
            }
            let bytes = data.encoding(index, generation);
            let cpu = match record.part.event.producer {
                ProducerId(0) => Decoder::M68k,
                ProducerId(1) => Decoder::Z80,
                _ => continue,
            };
            let Ok(address) = u32::try_from(*pc) else {
                continue;
            };
            let Some(row) = listing::decode(cpu, address, &bytes) else {
                continue;
            };
            shown.insert(key);
            if out.is_empty() {
                out.push_str("\n; Named instruction starts by physical store and generation\n");
            }
            let _ = writeln!(
                out,
                "    ${:06X}  {} ; store {} generation {generation} PC ${pc:X} user {}",
                span.start,
                row.instruction,
                span.store.0,
                name.escape_debug()
            );
        }
        out
    }

    pub fn status(&self, running: bool) -> Result<Output> {
        check_access(&self.access)?;
        let projection = self.projection.get_or_init(|| Projection::new(&self.data));
        let (mut code, mut data) = (0u64, 0u64);
        let mut memories = Vec::new();
        let images = self
            .data
            .images
            .iter()
            .map(|i| (i.store, i.generation))
            .chain(
                self.data
                    .overlays
                    .keys()
                    .copied()
                    .filter(|_| self.data.md_history.is_some()),
            );
        for (id, generation) in images {
            let store = self
                .data
                .stores
                .iter()
                .find(|s| s.id == id)
                .expect("validated image");
            let (executed, accessed) = projection
                .counts
                .get(&(id, generation))
                .copied()
                .unwrap_or_default();
            code += executed;
            data += accessed;
            memories.push(json!({"name":store.name, "size":store.byte_len,
                "generation":generation.to_string(), "code_bytes":executed, "data_bytes":accessed,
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
    end: u64,
    kind: &'static str,
    id: Option<usize>,
}

impl Row {
    fn json(&self, data: &Prefix) -> Result<Value> {
        let at = self.location;
        let mut location = json!({
            "producer":at.producer.0, "store":at.store.0, "generation":at.generation.to_string(),
            "start":at.start.to_string(), "end":self.end.to_string(),
        });
        if let Some((revision, index, lane)) = at.logical {
            location["logical"] = json!({"index":index.to_string(), "lane":lane,
                "mapping_revision":revision.to_string()});
        }
        let mut row = json!({"location":location,"kind":self.kind,"evidence":"observed"});
        if let Some(id) = self.id {
            row["id"] = id.to_string().into();
            if let Some(image) = data.overlays.get(&(at.store, at.generation)) {
                let byte = at
                    .start
                    .checked_sub(image.span.start)
                    .and_then(|offset| usize::try_from(offset).ok())
                    .and_then(|index| image.bytes.get(index))
                    .ok_or(DebugError::InvalidTarget)?;
                row["text"] = format!("{byte:02x}").into();
                if let Some((_, name)) = data.qualified.get(&(at.store, at.generation, at.start)) {
                    row["label"] = name.as_str().into();
                }
                return Ok(row);
            }
            let image = data
                .image(at.store, at.generation)
                .ok_or(DebugError::Unavailable)?;
            let byte = usize::try_from(at.start)
                .ok()
                .and_then(|index| image.bytes.get(index))
                .ok_or(DebugError::InvalidTarget)?;
            row["text"] = format!("{byte:02x}").into();
            if let Ok(i) = image
                .labels
                .binary_search_by_key(&at.start, |label| label.0)
            {
                row["label"] = image.labels[i].1.as_str().into();
            }
        }
        Ok(row)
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

/// Bytes of the ranges in each image, less the ones a CPU row already counts.
fn fetched_bytes(
    ranges: impl IntoIterator<Item = Fetched>,
    counted: impl IntoIterator<Item = Location>,
) -> BTreeMap<Occurrence, u64> {
    let mut spans: Vec<_> = ranges
        .into_iter()
        .map(|r| ((r.at.store, r.at.generation), r.at.start, r.end))
        .collect();
    let mut totals = BTreeMap::new();
    if spans.is_empty() {
        return totals;
    }
    spans.sort_unstable();
    // Both engines can read the same bytes of a shared store.
    let mut merged: Vec<(Occurrence, u64, u64)> = Vec::new();
    for (key, start, end) in spans {
        match merged.last_mut() {
            Some(last) if last.0 == key && start <= last.2 => last.2 = last.2.max(end),
            _ => merged.push((key, start, end)),
        }
    }
    for &(key, start, end) in &merged {
        *totals.entry(key).or_insert(0) += end - start;
    }
    let mut seen = BTreeSet::new();
    for at in counted {
        let key = (at.store, at.generation);
        let next = merged.partition_point(|&(k, start, _)| (k, start) <= (key, at.start));
        let inside = next
            .checked_sub(1)
            .is_some_and(|i| merged[i].0 == key && at.start < merged[i].2);
        if inside && seen.insert((key, at.start)) {
            *totals.entry(key).or_insert(0) -= 1;
        }
    }
    totals
}

struct Projection {
    losses: Losses,
    /// Fetched ranges, in location order after the claims.
    fetched: Vec<Fetched>,
    /// Location, roles, physical byte ordinal and retained observations.
    claims: Vec<(Location, CdlFlags, usize, u64)>,
    physical_bytes: usize,
    counts: BTreeMap<(StoreId, u64), (u64, u64)>,
}

impl Projection {
    fn new(prefix: &Prefix) -> Self {
        let mut losses = bizhawk::capture_losses(prefix);
        let mut missing = BTreeSet::new();
        let pages = prefix.pages(&mut losses, &mut missing);
        let fetched = prefix.fetches(&mut losses, &mut missing);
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
        let extra = fetched_bytes(fetched.iter().copied(), claims.iter().map(|c| c.0));
        for (image, bytes) in extra {
            counts.entry(image).or_insert((0, 0)).1 += bytes;
        }
        Self {
            losses,
            fetched,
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
                            end: location.start + 1,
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
        // Sample data says nothing about code, so the graph leaves it out.
        if !graph {
            let parts: Vec<_> = projection
                .fetched
                .iter()
                .filter_map(|range| filter.clip(range))
                .collect();
            let claimed = projection.claims.iter().map(|claim| claim.0);
            let claimed = claimed.filter(|location| filter.includes(location));
            data += fetched_bytes(parts.iter().copied(), claimed)
                .values()
                .sum::<u64>();
            rows.extend(parts.into_iter().map(|part| Row {
                location: part.at,
                end: part.end,
                kind: "read",
                id: None,
            }));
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
            let value = row.json(self.prefix)?;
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
            let value = row.json(self.prefix)?.to_string();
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
fn mesen_file(prefix: &Prefix, projection: &Projection, filter: &Filter) -> cdl_mesen::Projected {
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
    let reads: Vec<_> = projection
        .fetched
        .iter()
        .filter_map(|range| filter.clip(range))
        .map(|part| cdl_mesen::DeviceRead {
            producer: part.at.producer,
            store: part.at.store,
            start: part.at.start,
            end: part.end,
        })
        .collect();
    let mut result = cdl_mesen::project(&stores, &images, claims, &reads);
    result.report["schema"] = cdl_mesen::SCHEMA.into();
    result
}

fn select_layout_image<'a>(
    prefix: &'a Prefix,
    filter: &Filter,
) -> Result<(&'a StoreDescriptor, &'a EvidenceImage)> {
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

fn export_scope(
    session: &mut Session,
    args: &Args,
    filter: &mut Filter,
    effective: &mut Value,
) -> Result<Option<top_host_api::evidence::LocationScope>> {
    if !args.has("scope") {
        return Ok(None);
    }
    if !layout::is_unit(args.text("format")) {
        return Err(invalid_filter());
    }
    let scope = crate::symbols::checked_scope(session, args)?.scope;
    if !session.probe(|probe| Ok(probe.md_ext().is_some()))?
        || filter.store.is_some_and(|s| s != scope.plane().store)
    {
        return Err(invalid_filter());
    }
    filter.store = Some(scope.plane().store);
    effective["store"] = scope.plane().store.0.into();
    effective["scope"] = args.any("scope").cloned().unwrap_or_default();
    effective["symbol_revision"] = session.symbols.revision.into();
    Ok(Some(scope))
}

fn build_layout<'a>(
    prefix: &'a Prefix,
    projection: &Projection,
    filter: &Filter,
    scope: Option<top_host_api::evidence::LocationScope>,
    symbols: &top_probe::symbols::QualifiedSymbols,
) -> Result<(top_probe::layout::SourceLayout, &'a [u8])> {
    if filter.window.is_some() || filter.evidence.is_some() {
        return Err(ToolError::new(
            "The layout format partitions a full store image. Filter by store, generation, or producer only.",
        ));
    }
    if let Some(neo) = &prefix.neo {
        return neo.layout(prefix, projection, filter);
    }
    if prefix.md_history.is_some() {
        return md_layout::layout(prefix, projection, filter, scope, symbols);
    }
    complete_layout(
        prefix,
        projection,
        filter,
        scope.map(|window| (window, symbols)),
    )
}

fn complete_layout<'a>(
    prefix: &'a Prefix,
    projection: &Projection,
    filter: &Filter,
    bindings: Option<(
        top_host_api::evidence::LocationScope,
        &top_probe::symbols::QualifiedSymbols,
    )>,
) -> Result<(top_probe::layout::SourceLayout, &'a [u8])> {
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
    if bindings
        .is_some_and(|(s, _)| producer != Some(s.plane().producer) || s.plane().store != store_id)
    {
        return Err(invalid_filter());
    }
    Ok((layout::build(store, image, claims, bindings)?, &image.bytes))
}

fn analyzed_losses_json(losses: &BTreeMap<(LossReason, LossUnit), u64>) -> Vec<Value> {
    losses
        .iter()
        .map(|(&(reason, unit), &count)| {
            let mut loss = json!({"reason": reason.as_str(), "unit": unit.as_str()});
            if count != u64::MAX {
                loss["count"] = count.to_string().into();
            }
            loss
        })
        .collect()
}

fn analyzed_region_json(r: &AnalyzedRegion) -> Value {
    let loc = &r.location;
    let mut location = json!({
        "producer": loc.producer.0,
        "store": loc.store.0,
        "generation": loc.generation.to_string(),
        "start": loc.start.to_string(),
        "end": loc.end.to_string(),
    });
    if let Some(logical) = loc.logical {
        location["logical"] = json!({
            "index": logical.index.to_string(),
            "lane": logical.lane,
            "mapping_revision": logical.mapping_revision.to_string(),
        });
    }
    let mut row = json!({
        "id": r.id.to_string(),
        "location": location,
        "kind": r.kind.as_str(),
        "evidence": r.evidence.as_str(),
    });
    if let Some(label) = &r.label {
        row["label"] = label.as_str().into();
    }
    if let Some(text) = &r.text {
        row["text"] = text.as_str().into();
    }
    row
}

fn analyzed_xref_json(x: &AnalyzedXref) -> Value {
    let mut row = json!({
        "from": {
            "region": x.from.region.to_string(),
            "generation": x.from.generation.to_string(),
        },
        "to": {
            "region": x.to.region.to_string(),
            "generation": x.to.generation.to_string(),
        },
        "kind": x.kind.as_str(),
        "evidence": x.evidence.as_str(),
    });
    if let Some(hits) = x.hits {
        row["hits"] = hits.to_string().into();
    }
    row
}

fn interval_union_len(intervals: &mut [(u64, u64)]) -> u64 {
    if intervals.is_empty() {
        return 0;
    }
    intervals.sort_unstable();
    let mut total = 0u64;
    let (mut cur_s, mut cur_e) = intervals[0];
    for &(s, e) in &intervals[1..] {
        if s <= cur_e {
            cur_e = cur_e.max(e);
        } else {
            total = total.saturating_add(cur_e - cur_s);
            cur_s = s;
            cur_e = e;
        }
    }
    total.saturating_add(cur_e - cur_s)
}

fn analyzed_totals(regions: &[&AnalyzedRegion]) -> Value {
    let mut code_by_img: BTreeMap<(StoreId, u64), Vec<(u64, u64)>> = BTreeMap::new();
    let mut both_by_img: BTreeMap<(StoreId, u64), Vec<(u64, u64)>> = BTreeMap::new();
    for r in regions {
        let key = (r.location.store, r.location.generation);
        let span = (r.location.start, r.location.end);
        match r.kind {
            RegionKind::Code => {
                code_by_img.entry(key).or_default().push(span);
                both_by_img.entry(key).or_default().push(span);
            }
            RegionKind::Data | RegionKind::Table => {
                both_by_img.entry(key).or_default().push(span);
            }
            RegionKind::Unknown => {}
        }
    }
    let mut code_bytes = 0u64;
    let mut total_bytes = 0u64;
    for spans in code_by_img.values_mut() {
        code_bytes = code_bytes.saturating_add(interval_union_len(spans));
    }
    for spans in both_by_img.values_mut() {
        total_bytes = total_bytes.saturating_add(interval_union_len(spans));
    }
    let data_bytes = total_bytes.saturating_sub(code_bytes);
    json!({
        "code_bytes": code_bytes.to_string(),
        "data_bytes": data_bytes.to_string(),
        "recorded_items": total_bytes.to_string(),
    })
}

impl Filter {
    fn includes_region(&self, r: &AnalyzedRegion) -> bool {
        let loc = &r.location;
        self.producer.is_none_or(|id| id == loc.producer)
            && self.store.is_none_or(|id| id == loc.store)
            && self.generation.is_none_or(|g| g == loc.generation)
            && self
                .window
                .is_none_or(|(lo, hi)| loc.end > lo && loc.start < hi)
            && self
                .evidence
                .as_deref()
                .is_none_or(|e| e == r.evidence.as_str())
    }
}

struct AnalyzedDocument<'a> {
    header: Value,
    regions: Vec<&'a AnalyzedRegion>,
    xrefs: Vec<&'a AnalyzedXref>,
    totals: Value,
}

impl AnalyzedDocument<'_> {
    fn total(&self) -> usize {
        self.regions.len() + self.xrefs.len()
    }

    fn cursor(&self, offset: usize) -> Value {
        json!({
            "snapshot": self.header["snapshot"]["id"],
            "schema": self.header["schema"],
            "filter": self.header["filter"],
            "offset": offset.to_string(),
            "analysis_revision": self.header["analysis_revision"],
        })
    }

    fn page(&self, cursor: Option<&Value>, limit: usize) -> Result<Output> {
        let total = self.total();
        let mut offset = 0usize;
        if let Some(cursor) = cursor {
            offset = usize::try_from(decimal(&cursor["offset"])?).map_err(|_| invalid_filter())?;
            if *cursor != self.cursor(offset) || offset > total {
                return Err(ToolError::new("Stale or incompatible evidence cursor."));
            }
        }
        let mut page = self.header.clone();
        page["page"]["offset"] = offset.to_string().into();
        page["regions"] = Value::Array(Vec::new());
        page["xrefs"] = Value::Array(Vec::new());
        let mut size = page.to_string().len() + 64;
        if size > MAX_INLINE {
            return Err(ToolError::new(
                "Evidence header exceeds the response budget.",
            ));
        }
        let mut out_regions = Vec::new();
        let mut out_xrefs = Vec::new();
        let end = offset.saturating_add(limit).min(total);
        for idx in offset..end {
            if idx < self.regions.len() {
                let value = analyzed_region_json(self.regions[idx]);
                size += value.to_string().len() + 1;
                if size > MAX_INLINE {
                    break;
                }
                out_regions.push(value);
            } else {
                let value = analyzed_xref_json(self.xrefs[idx - self.regions.len()]);
                size += value.to_string().len() + 1;
                if size > MAX_INLINE {
                    break;
                }
                out_xrefs.push(value);
            }
        }
        let emitted = out_regions.len() + out_xrefs.len();
        let mut meta = json!({"topemu/totals": self.totals});
        let next = offset + emitted;
        if next < total {
            if emitted == 0 {
                return Err(ToolError::new("Evidence row exceeds the response budget."));
            }
            page["page"]["next"] = next.to_string().into();
            meta["topemu/cursor"] = self.cursor(next);
        }
        page["regions"] = Value::Array(out_regions);
        page["xrefs"] = Value::Array(out_xrefs);
        Ok(Output {
            value: page,
            image: None,
            meta: Some(meta),
        })
    }

    fn file(&self) -> Result<Vec<u8>> {
        let mut bytes = self.header.to_string().into_bytes();
        bytes.pop(); // closing brace
        bytes.extend_from_slice(b",\"regions\":[");
        for (idx, region) in self.regions.iter().enumerate() {
            let value = analyzed_region_json(region).to_string();
            if bytes.len() + value.len() + 16 > MAX_FILE {
                return Err(ToolError::new(
                    "Evidence file exceeds 64 MiB. Narrow the filter.",
                ));
            }
            if idx != 0 {
                bytes.push(b',');
            }
            bytes.extend_from_slice(value.as_bytes());
        }
        bytes.extend_from_slice(b"],\"xrefs\":[");
        for (idx, xref) in self.xrefs.iter().enumerate() {
            let value = analyzed_xref_json(xref).to_string();
            if bytes.len() + value.len() + 4 > MAX_FILE {
                return Err(ToolError::new(
                    "Evidence file exceeds 64 MiB. Narrow the filter.",
                ));
            }
            if idx != 0 {
                bytes.push(b',');
            }
            bytes.extend_from_slice(value.as_bytes());
        }
        bytes.extend_from_slice(b"]}");
        Ok(bytes)
    }
}

fn decimal_or_int(value: &Value) -> Result<u64> {
    match value {
        Value::Number(n) => n.as_u64().ok_or_else(|| {
            ToolError::new("Expected a non-negative integer or canonical decimal string.")
        }),
        Value::String(s) => {
            if s.starts_with("0x") || s.starts_with("0X") || s.starts_with('$') {
                parse_number(s).ok_or_else(|| ToolError::new("Invalid hexadecimal integer."))
            } else {
                decimal(value)
            }
        }
        _ => Err(ToolError::new(
            "Expected a non-negative integer or canonical decimal string.",
        )),
    }
}

fn parse_u16_field(map: &serde_json::Map<String, Value>, key: &str) -> Result<u16> {
    map.get(key)
        .and_then(Value::as_u64)
        .and_then(|v| u16::try_from(v).ok())
        .ok_or_else(|| ToolError(format!("Invalid or missing `{key}` id.")))
}

fn parse_windows(args: &Args, prefix: &Prefix) -> Result<Vec<MappingWindow>> {
    let Some(raw) = args.any("windows") else {
        return Ok(Vec::new());
    };
    let list = raw
        .as_array()
        .ok_or_else(|| ToolError::new("`windows` must be an array of mapping window objects."))?;
    let mut windows = Vec::with_capacity(list.len());
    for item in list {
        let map = item
            .as_object()
            .ok_or_else(|| ToolError::new("Each entry in `windows` must be an object."))?;
        for key in map.keys() {
            if !matches!(
                key.as_str(),
                "producer"
                    | "store"
                    | "generation"
                    | "logical_start"
                    | "logical_end"
                    | "physical_start"
                    | "mapping_revision"
            ) {
                return Err(ToolError(format!("Unknown field `{key}` in `windows`.")));
            }
        }
        let producer = ProducerId(parse_u16_field(map, "producer")?);
        let store = StoreId(parse_u16_field(map, "store")?);
        let generation = decimal(
            map.get("generation")
                .ok_or_else(|| ToolError::new("Missing `generation` in `windows`."))?,
        )?;
        let logical_start = decimal_or_int(
            map.get("logical_start")
                .ok_or_else(|| ToolError::new("Missing `logical_start` in `windows`."))?,
        )?;
        let logical_end = decimal_or_int(
            map.get("logical_end")
                .ok_or_else(|| ToolError::new("Missing `logical_end` in `windows`."))?,
        )?;
        let physical_start = decimal_or_int(
            map.get("physical_start")
                .ok_or_else(|| ToolError::new("Missing `physical_start` in `windows`."))?,
        )?;
        let mapping_revision = map
            .get("mapping_revision")
            .map(decimal_or_int)
            .transpose()?;

        let desc = prefix
            .producers
            .iter()
            .find(|p| p.id == producer)
            .ok_or_else(|| ToolError::new("Unknown producer in `windows`."))?;
        if !prefix.planes.contains(&EvidencePlane { producer, store }) {
            return Err(ToolError::new("Unsupported plane in `windows`."));
        }
        let (start, len) = prefix
            .mapped_extent(store, generation)
            .ok_or_else(|| ToolError::new("Unselected image generation in `windows`."))?;
        let w = MappingWindow {
            producer,
            store,
            generation,
            mapping_revision,
            logical_start,
            logical_end,
            physical_start,
            unit: desc.unit,
        };
        if physical_start < start || w.physical_end().is_none_or(|end| end > start + len) {
            return Err(ToolError::new(
                "Mapping window exceeds selected image bounds.",
            ));
        }
        windows.push(w);
    }
    Ok(windows)
}

fn parse_v2_seeds(args: &Args, prefix: &Prefix) -> Result<Vec<Seed>> {
    let Some(raw) = args.any("entry_points") else {
        return Ok(Vec::new());
    };
    let list = raw
        .as_array()
        .ok_or_else(|| ToolError::new("`entry_points` must be an array."))?;
    let mut seeds = Vec::with_capacity(list.len());
    for item in list {
        let map = item
            .as_object()
            .ok_or_else(|| ToolError::new("Each v2 entry point must be an object."))?;
        for key in map.keys() {
            if !matches!(
                key.as_str(),
                "producer" | "store" | "generation" | "offset" | "logical" | "mapping_revision"
            ) {
                return Err(ToolError(format!(
                    "Unknown field `{key}` in `entry_points`."
                )));
            }
        }
        let producer = ProducerId(parse_u16_field(map, "producer")?);
        let store = StoreId(parse_u16_field(map, "store")?);
        let generation = decimal(
            map.get("generation")
                .ok_or_else(|| ToolError::new("Missing `generation` in `entry_points`."))?,
        )?;
        let offset = decimal_or_int(
            map.get("offset")
                .ok_or_else(|| ToolError::new("Missing `offset` in `entry_points`."))?,
        )?;
        let logical_val = map.get("logical").map(decimal_or_int).transpose()?;
        let rev_val = map
            .get("mapping_revision")
            .map(decimal_or_int)
            .transpose()?;
        if logical_val.is_some() != rev_val.is_some() {
            return Err(ToolError::new(
                "Entry point `logical` and `mapping_revision` must be supplied together.",
            ));
        }
        if !prefix.planes.contains(&EvidencePlane { producer, store }) {
            return Err(ToolError::new("Unsupported plane in `entry_points`."));
        }
        let (start, len) = prefix
            .mapped_extent(store, generation)
            .ok_or_else(|| ToolError::new("Unselected image generation in `entry_points`."))?;
        if offset < start || offset - start >= len {
            return Err(ToolError::new("Entry point offset exceeds image bounds."));
        }
        let logical = logical_val
            .zip(rev_val)
            .map(|(index, mapping_revision)| LogicalAlias {
                mapping_revision,
                index,
                lane: 0,
            });
        seeds.push(Seed {
            producer,
            store,
            generation,
            offset,
            logical,
            provenance: SeedProvenance::User,
        });
    }
    Ok(seeds)
}

fn prefix_observed_claims(prefix: &Prefix) -> Vec<ObservedClaim> {
    let mut claims = Vec::new();
    for (record, origin) in prefix.records.iter().zip(&prefix.origins) {
        let EvidenceBacking::Physical(span) = record.backing else {
            continue;
        };
        let Some(generation) = origin.generation else {
            continue;
        };
        if prefix.writable(span, generation).is_none() {
            continue;
        }
        let producer = record.part.event.producer;
        let Some(desc) = prefix.producers.iter().find(|p| p.id == producer) else {
            continue;
        };
        let unit = u64::from(desc.unit.get());
        for start in span.start..span.end {
            let position = u64::from(record.part.byte) + (start - span.start);
            let kind = match record.kind {
                EvidenceKind::Instruction { .. } if position == 0 => {
                    if origin.mapping_revision.is_some() {
                        ObservedClaimKind::Opcode
                    } else {
                        ObservedClaimKind::PhysicalOpcode
                    }
                }
                EvidenceKind::Instruction { .. } => ObservedClaimKind::Operand,
                EvidenceKind::Cycle { kind, .. } if kind.is_write() => ObservedClaimKind::DataWrite,
                EvidenceKind::Cycle {
                    kind,
                    role: CycleRole::Data,
                    ..
                } if kind != CycleKind::Fetch => ObservedClaimKind::DataRead,
                EvidenceKind::Cycle { .. } => continue,
            };
            let logical = origin.mapping_revision.and_then(|mapping_revision| {
                let index = logical_index(record, desc, position)?;
                let lane = u8::try_from(position % unit).ok()?;
                Some(LogicalAlias {
                    mapping_revision,
                    index,
                    lane,
                })
            });
            claims.push(ObservedClaim {
                producer,
                store: span.store,
                generation,
                start,
                end: start + 1,
                logical,
                kind,
                hits: Some(1),
            });
        }
    }
    claims
}

/// Synthesize flat linear windows for (producer, store, generation, revision)
/// groups that have observed instruction mappings agreeing on a single linear
/// base inside the CPU's address space, unless explicit windows already cover them.
fn synthesize_flat_windows(
    prefix: &Prefix,
    claims: &[ObservedClaim],
    seeds: &[Seed],
    explicit: &[MappingWindow],
) -> Vec<MappingWindow> {
    let mut windows = explicit.to_vec();
    let covered: BTreeSet<(ProducerId, StoreId, u64, Option<u64>)> = explicit
        .iter()
        .map(|w| (w.producer, w.store, w.generation, w.mapping_revision))
        .collect();

    // Map (producer, store, generation, mapping_revision) -> Option<i128> (None = conflicting deltas)
    let mut deltas: BTreeMap<(ProducerId, StoreId, u64, u64), Option<i128>> = BTreeMap::new();
    let mut observe_pair = |producer: ProducerId,
                            store: StoreId,
                            generation: u64,
                            offset: u64,
                            logical: Option<LogicalAlias>| {
        let Some(alias) = logical else { return };
        if alias.lane != 0
            || covered.contains(&(producer, store, generation, Some(alias.mapping_revision)))
        {
            return;
        }
        let delta = i128::from(alias.index) - i128::from(offset);
        deltas
            .entry((producer, store, generation, alias.mapping_revision))
            .and_modify(|existing| {
                if *existing != Some(delta) {
                    *existing = None;
                }
            })
            .or_insert(Some(delta));
    };

    for claim in claims {
        if claim.kind == ObservedClaimKind::Opcode {
            observe_pair(
                claim.producer,
                claim.store,
                claim.generation,
                claim.start,
                claim.logical,
            );
        }
    }
    for seed in seeds {
        observe_pair(
            seed.producer,
            seed.store,
            seed.generation,
            seed.offset,
            seed.logical,
        );
    }

    for ((producer, store, generation, rev), delta_opt) in deltas {
        if let Some(window) = flat_window_for(prefix, producer, store, generation, rev, delta_opt) {
            windows.push(window);
        }
    }
    windows
}

fn flat_window_for(
    prefix: &Prefix,
    producer: ProducerId,
    store: StoreId,
    generation: u64,
    rev: u64,
    delta_opt: Option<i128>,
) -> Option<MappingWindow> {
    let delta = delta_opt?;
    let desc = prefix.producers.iter().find(|p| p.id == producer)?;
    if desc.unit.get() != 1 {
        return None;
    }
    let ProducerKind::Cpu { isa } = desc.kind else {
        return None;
    };
    let isa = Isa::from_name(isa)?;
    let (physical_start, len) = prefix.mapped_extent(store, generation)?;
    let base = u64::try_from(delta + i128::from(physical_start)).ok()?;
    if len == 0 {
        return None;
    }
    let bus_end = u64::from(isa.bus_mask()) + 1;
    let logical_end = base.checked_add(len)?;
    if logical_end > bus_end {
        return None;
    }
    Some(MappingWindow {
        producer,
        store,
        generation,
        mapping_revision: Some(rev),
        logical_start: base,
        logical_end,
        physical_start,
        unit: NonZeroU8::MIN,
    })
}

pub(crate) fn parse_limits(args: &Args) -> Result<AnalysisLimits> {
    let max_instructions = usize::try_from(args.count(
        "max_instructions",
        DEFAULT_MAX_INSTRUCTIONS as u64,
        MAX_INSTRUCTIONS_CAP as u64,
    )?)
    .map_err(|_| ToolError::new("Invalid `max_instructions`."))?;
    let max_regions = usize::try_from(args.count(
        "max_regions",
        DEFAULT_MAX_REGIONS as u64,
        MAX_REGIONS_CAP as u64,
    )?)
    .map_err(|_| ToolError::new("Invalid `max_regions`."))?;
    let max_xrefs =
        usize::try_from(args.count("max_xrefs", DEFAULT_MAX_XREFS as u64, MAX_XREFS_CAP as u64)?)
            .map_err(|_| ToolError::new("Invalid `max_xrefs`."))?;
    let max_worklist = usize::try_from(args.count(
        "max_worklist",
        DEFAULT_MAX_WORKLIST as u64,
        MAX_WORKLIST_CAP as u64,
    )?)
    .map_err(|_| ToolError::new("Invalid `max_worklist`."))?;
    Ok(AnalysisLimits {
        max_instructions,
        max_regions,
        max_xrefs,
        max_worklist,
        ..AnalysisLimits::default()
    })
}

fn analysis_summary_json(
    id: &str,
    snapshot_complete: bool,
    revision: u64,
    effective: &Value,
    limits: AnalysisLimits,
    result: &AnalysisResult,
) -> Value {
    json!({
        "version": 2,
        "snapshot_id": id,
        "snapshot_complete": snapshot_complete,
        "analysis_revision": revision.to_string(),
        "filter": effective,
        "limits": {
            "max_instructions": limits.max_instructions,
            "max_regions": limits.max_regions,
            "max_xrefs": limits.max_xrefs,
            "max_worklist": limits.max_worklist,
        },
        "stats": {
            "seeds_accepted": result.stats.seeds_accepted,
            "seeds_rejected": result.stats.seeds_rejected,
            "instructions_decoded": result.stats.instructions_decoded,
            "observed_regions": result.stats.observed_regions,
            "inferred_regions": result.stats.inferred_regions,
            "user_regions": result.stats.user_regions,
            "observed_xrefs": result.stats.observed_xrefs,
            "inferred_xrefs": result.stats.inferred_xrefs,
            "overlapping_instructions": result.stats.overlapping_instructions,
            "table_entries": result.regions.iter().filter(|r| r.kind == RegionKind::Table).count(),
            "table_dispatches": result.xrefs.iter().filter(|x| {
                x.evidence == Evidence::TableCandidate &&
                    matches!(x.kind, XrefKind::Branch | XrefKind::Call | XrefKind::Return)
            }).map(|x| x.from.region).collect::<BTreeSet<_>>().len(),
            "inline_data_regions": result.regions.iter().filter(|r| r.kind == RegionKind::Data && r.evidence == Evidence::TableCandidate).count(),
            "callback_dispatches": result.xrefs.iter().filter(|x| x.kind == XrefKind::Callback && x.evidence == Evidence::CallbackCandidate).count(),
        },
        "totals": {
            "regions": result.regions.len(),
            "xrefs": result.xrefs.len(),
        },
        "truncated": result.stats.truncated,
        "budget_exceeded": {
            "instructions": result.stats.hit_instruction_limit,
            "regions": result.stats.hit_region_limit,
            "xrefs": result.stats.hit_xref_limit,
            "worklist": result.stats.hit_worklist_limit,
        },
        "losses": analyzed_losses_json(&result.losses),
    })
}

// A caller may supply a logical alias for a revision absent from the
// capture. Only caller seeds can establish a flat mapping.
// Keep the gap containing each seed bounded by any known windows.
fn add_seed_windows(prefix: &Prefix, seeds: &[Seed], windows: &mut Vec<MappingWindow>) {
    if seeds.is_empty() {
        return;
    }
    let mut known: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for w in windows.iter() {
        if let Some(rev) = w.mapping_revision {
            known.entry((w.producer, rev)).or_default().push(w);
        }
    }
    let uncovered: Vec<_> = seeds
        .iter()
        .filter(|seed| {
            seed.logical.is_some_and(|alias| {
                known
                    .get(&(seed.producer, alias.mapping_revision))
                    .is_none_or(|group| !group.iter().any(|w| w.contains_logical(alias.index)))
            })
        })
        .copied()
        .collect();
    let candidates: BTreeMap<_, _> = synthesize_flat_windows(prefix, &[], &uncovered, &[])
        .into_iter()
        .map(|w| ((w.producer, w.store, w.generation, w.mapping_revision), w))
        .collect();
    let mut extra = BTreeSet::new();
    for seed in uncovered {
        let Some(alias) = seed.logical else { continue };
        let key = (
            seed.producer,
            seed.store,
            seed.generation,
            Some(alias.mapping_revision),
        );
        let Some(mut gap) = candidates.get(&key).copied() else {
            continue;
        };
        if let Some(group) = known.get(&(seed.producer, alias.mapping_revision)) {
            for w in group {
                if w.logical_end <= alias.index {
                    gap.logical_start = gap.logical_start.max(w.logical_end);
                } else {
                    gap.logical_end = gap.logical_end.min(w.logical_start);
                }
            }
        }
        gap.physical_start = seed.offset - (alias.index - gap.logical_start);
        extra.insert(gap);
    }
    windows.extend(extra);
}

fn analyze_prefix(
    prefix: &Prefix,
    args: &Args,
    filter: &Filter,
    limits: AnalysisLimits,
) -> Result<(AnalysisResult, Option<(&'static str, Value)>)> {
    let explicit_windows = parse_windows(args, prefix)?;
    let mut seeds = parse_v2_seeds(args, prefix)?;
    let observed_claims = prefix_observed_claims(prefix);
    let seed_filter = (filter.producer.is_some()
        || filter.store.is_some()
        || filter.generation.is_some()
        || filter.window.is_some())
    .then_some(SeedFilter {
        producer: filter.producer,
        store: filter.store,
        generation: filter.generation,
        window: filter.window,
    });
    let mut mars_roots = None;
    let (windows, roots) = if let Some(neo) = &prefix.neo {
        let mut windows = explicit_windows;
        let user_count = seeds.len();
        let roots = neo.prepare(prefix, seed_filter, &mut windows, &mut seeds);
        add_seed_windows(prefix, &seeds[..user_count], &mut windows);
        (windows, roots)
    } else if let Some(mars) = &prefix.mars {
        let mut windows = explicit_windows;
        let user_count = seeds.len();
        mars_roots = Some(mars.prepare(prefix, seed_filter, &mut windows, &mut seeds));
        let user = &mut seeds[..user_count];
        mars.qualify(prefix, &windows, user);
        let (sh, rest): (Vec<_>, Vec<_>) =
            user.iter().copied().partition(|s| mars.owns(s.producer));
        // The board windows already give SH-2 seeds a mapping. Only a seed
        // outside all of them, such as an SDRAM mirror, needs its own.
        let mut windows = synthesize_flat_windows(prefix, &observed_claims, &rest, &windows);
        add_seed_windows(prefix, &sh, &mut windows);
        (windows, Vec::new())
    } else {
        (
            synthesize_flat_windows(prefix, &observed_claims, &seeds, &explicit_windows),
            Vec::new(),
        )
    };
    let result = prefix.analyze(&AnalysisInput {
        producers: &prefix.producers,
        stores: &prefix.stores,
        planes: &prefix.planes,
        images: &prefix.images,
        windows: &windows,
        observed_claims: &observed_claims,
        observed_edges: &prefix.edges,
        seeds: &seeds,
        seed_filter,
        limits,
    });
    let board = prefix
        .neo
        .as_ref()
        .map(|neo| ("neogeo", neo.summary(prefix, &result, seed_filter, roots)))
        .or_else(|| mars_roots.map(|roots| ("mars", roots)));
    Ok((result, board))
}

pub(crate) fn analyze(session: &mut Session, args: &Args, running: bool) -> Result<Output> {
    if ["memory", "start", "end"].iter().any(|k| args.has(k)) {
        return Err(ToolError::new(
            "Version 2 disasm.analyze requires physical filters and windows, not v1 memory/start/end.",
        ));
    }
    let limits = parse_limits(args)?;
    let empty = json!({});
    let given = args.any("filter").unwrap_or(&empty);
    let mut filter = Filter::parse(given)?;
    let mut effective = given.clone();

    let unavailable = || ToolError::new("No frozen v2 evidence is available.");
    let mut pending = if running {
        session.evidence.reserve()?;
        let symbols = session.symbols.clone();
        let fresh = session
            .probe(move |probe| freeze(probe, &symbols))?
            .ok_or_else(unavailable)?;
        (!session.evidence.unchanged(&fresh)).then_some(fresh)
    } else {
        None
    };

    let (serial, result, next_revision, snapshot_complete, board) = {
        let frozen = pending
            .as_ref()
            .or_else(|| session.evidence.current())
            .ok_or_else(unavailable)?;
        check_access(&frozen.access)?;
        let prefix = &frozen.data;
        filter.bind_cpu(prefix, &session.cpus, args, &mut effective)?;
        let next_revision = if pending.is_some() {
            1u64
        } else {
            frozen
                .analysis
                .as_ref()
                .map_or(0u64, |a| a.revision)
                .checked_add(1)
                .ok_or_else(|| ToolError::new("Analysis revisions exhausted."))?
        };
        let (result, board) = analyze_prefix(prefix, args, &filter, limits)?;
        let projection = frozen.projection.get_or_init(|| Projection::new(prefix));
        check_access(&frozen.access)?;
        let serial = session.evidence.serial + u64::from(pending.is_some());
        (
            serial,
            result,
            next_revision,
            projection.losses.is_empty(),
            board,
        )
    };

    let id = format!("{}-cdl-{serial}", session.handle);
    let mut summary = analysis_summary_json(
        &id,
        snapshot_complete,
        next_revision,
        &effective,
        limits,
        &result,
    );

    if let Some((name, board)) = board {
        summary[name] = board;
    }
    if let Some(mut new) = pending.take() {
        new.analysis = Some(AnalyzedGraph {
            revision: next_revision,
            result,
        });
        session.evidence.replace(new);
    } else if let Some(current) = session.evidence.current_mut() {
        current.analysis = Some(AnalyzedGraph {
            revision: next_revision,
            result,
        });
    }

    Ok(summary.into())
}

fn analyzed_document<'a>(
    analyzed: &'a AnalyzedGraph,
    filter: &Filter,
    snapshot: &Value,
    effective: &Value,
) -> AnalyzedDocument<'a> {
    let regions: Vec<&AnalyzedRegion> = analyzed
        .result
        .regions
        .iter()
        .filter(|r| filter.includes_region(r))
        .collect();
    let surviving: BTreeSet<u64> = regions.iter().map(|r| r.id).collect();
    let xrefs: Vec<&AnalyzedXref> = analyzed
        .result
        .xrefs
        .iter()
        .filter(|x| {
            surviving.contains(&x.from.region)
                && surviving.contains(&x.to.region)
                && filter
                    .evidence
                    .as_deref()
                    .is_none_or(|e| e == x.evidence.as_str())
        })
        .collect();
    let totals = analyzed_totals(&regions);
    let total_rows = regions.len() + xrefs.len();
    let header = json!({
        "schema": "topemu.disassembly/2",
        "snapshot": snapshot,
        "analysis_revision": analyzed.revision.to_string(),
        "filter": effective,
        "page": {"offset": "0", "total": total_rows.to_string()},
        "losses": analyzed_losses_json(&analyzed.result.losses),
    });
    AnalyzedDocument {
        header,
        regions,
        xrefs,
        totals,
    }
}

/// A Mega Drive unit shows every imported name of its store, so a cursor must
/// not continue across a change of the names.
fn bind_symbols(prefix: &Prefix, args: &Args, revision: u64, effective: &mut Value) {
    if prefix.md_history.is_some() && revision != 0 && layout::is_unit(args.text("format")) {
        effective["symbol_revision"] = revision.into();
    }
}

fn binary_cdl(
    prefix: &Prefix,
    projection: &Projection,
    filter: &Filter,
    snapshot: Value,
    effective: Value,
    gen_file: bool,
) -> Result<(Output, Vec<u8>)> {
    let cdl_mesen::Projected { file, mut report } = if gen_file {
        bizhawk::project(prefix, projection, filter)?
    } else {
        mesen_file(prefix, projection, filter)
    };
    report["snapshot"] = snapshot;
    report["filter"] = effective;
    if report.to_string().len() > MAX_INLINE {
        return Err(ToolError::new(
            "Evidence header exceeds the response budget.",
        ));
    }
    Ok((report.into(), file))
}

fn export_cut(
    session: &mut Session,
    capture: bool,
    gen_file: bool,
) -> Result<(Option<Frozen>, bool)> {
    // Stage a different live cut until the entire request succeeds. Even a
    // failed file write must leave previously issued continuations usable.
    let unavailable = || ToolError::new("No frozen v2 evidence is available.");
    let fresh = if capture {
        let symbols = session.symbols.clone();
        Some(session.probe(move |probe| {
            if gen_file {
                if let Some(native) = freeze_gen(probe)? {
                    return Ok(native);
                }
            }
            freeze(probe, &symbols)?.ok_or_else(unavailable)
        })?)
    } else {
        None
    };
    let native = gen_file
        && fresh.as_ref().map_or_else(
            || session.gen_evidence.current().is_some(),
            |cut| cut.data.native_md(),
        );
    Ok((fresh, native))
}

fn check_overlay_format(args: &Args, prefix: &Prefix, filter: &Filter) -> Result<()> {
    let supported = match args.text("format") {
        None | Some("json") => true,
        Some("sega2asm" | "bizhawk") => prefix.md_history.is_some(),
        format => layout::is_unit(format),
    };
    if !supported
        && prefix.overlays.keys().any(|&(store, g)| {
            filter.store.is_none_or(|s| s == store) && filter.generation.is_none_or(|id| id == g)
        })
    {
        return Err(ToolError::new(
            "This format cannot represent sparse overlays.",
        ));
    }
    Ok(())
}

pub(crate) fn export(
    session: &mut Session,
    args: &Args,
    graph: bool,
    running: bool,
) -> Result<Output> {
    let limit = usize::try_from(args.count("limit", 256, 1024)?).map_err(|_| invalid_filter())?;
    let cursor = args.any("cursor");
    let gen_file = args.text("format") == Some("bizhawk");
    let empty = json!({});
    let given = args.any("filter").unwrap_or(&empty);
    let mut filter = Filter::parse(given)?;
    let mut effective = given.clone();
    let scope = export_scope(session, args, &mut filter, &mut effective)?;
    let (fresh, native) = export_cut(session, running && cursor.is_none(), gen_file)?;
    let unavailable = || ToolError::new("No frozen v2 evidence is available.");
    let (cache, tag) = if native {
        (&mut session.gen_evidence, "gen")
    } else {
        (&mut session.evidence, "cdl")
    };
    let pending = fresh.filter(|cut| !cache.unchanged(cut));
    if pending.is_some() {
        cache.reserve()?;
    }
    let frozen = pending
        .as_ref()
        .or_else(|| cache.current())
        .ok_or_else(unavailable)?;
    check_access(&frozen.access)?;
    let prefix = &frozen.data;
    filter.bind_cpu(prefix, &session.cpus, args, &mut effective)?;
    check_overlay_format(args, prefix, &filter)?;
    bind_symbols(prefix, args, session.symbols.revision, &mut effective);
    let serial = cache.serial + u64::from(pending.is_some());
    let id = format!("{}-{tag}-{serial}", session.handle);
    let projection = frozen.projection.get_or_init(|| Projection::new(prefix));
    let snapshot = prefix.header(&id, &session.info.system, &projection.losses);
    let path = args.text("path");
    let (output, bytes) = if gen_file || args.text("format") == Some("mesen") {
        let (output, bytes) =
            binary_cdl(prefix, projection, &filter, snapshot, effective, gen_file)?;
        (output, path.map(|_| bytes))
    } else if args.text("format") == Some("sega2asm") {
        sega2asm::export(frozen, projection, &filter, &snapshot, path.is_some())?
    } else if let Some(format) = args.text("format").filter(|&f| layout::is_unit(Some(f))) {
        let (built, image) =
            build_layout(prefix, projection, &filter, scope, &session.symbols.names)?;
        if format == "layout" {
            let output = layout::export_page(&built, &snapshot, &effective, cursor, limit)?;
            let file = path
                .map(|_| built.manifest_json().map(String::into_bytes))
                .transpose()
                .map_err(|error| ToolError(error.to_string()))?;
            (output, file)
        } else {
            let dialect = layout::dialect(format, args.text("dialect"))?;
            let source = top_probe::vasm::Source::new(&built, image, dialect)
                .map_err(|error| ToolError(error.to_string()))?
                .with_producers(&prefix.producers);
            let output = layout::source_page(&source, &snapshot, &effective, cursor, limit)?;
            let file = path.map(|_| layout::source_file(&source)).transpose()?;
            (output, file)
        }
    } else if let Some(analyzed) = frozen.analysis.as_ref().filter(|_| graph) {
        let document = analyzed_document(analyzed, &filter, &snapshot, &effective);
        let output = document.page(cursor, limit)?;
        (output, path.map(|_| document.file()).transpose()?)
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
        cache.replace(new);
    }
    Ok(output)
}

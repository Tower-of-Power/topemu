// SPDX-License-Identifier: MPL-2.0
//! Family-neutral, bounded ordered transfer and writer provenance (RE-CORE-14,
//! ADR-0084 §§2–6, ADR-0085 §4, ADR-0086 §§2–5).
//!
//! ## Overview
//!
//! Tracks committed data transfers and writes across declared physical stores
//! in retained semantic application order. Records integrate directly with
//! ADR-0084 [`ProducerId`], [`StoreId`], [`PhysicalSpan`], and [`EvidenceKey`],
//! and ADR-0086 [`ContinuitySegment`], [`GenerationId`] ([`OccurrenceId`]), and
//! [`QualifiedLocation`].
//!
//! ## Invariants
//!
//! 1. All records in a [`ProvenanceView`] belong to one [`ContinuitySegment`]
//!    and carry strictly increasing, never-recycled `seq` numbers.
//! 2. Physical spans are nonempty half-open byte intervals `[start, end)`
//!    checked against the declared [`StoreDescriptor::byte_len`].
//! 3. Bounded ring eviction, pass overflow, and continuity gaps are reported
//!    explicitly through [`ProvenanceCounters`]. Traversal never fabricates
//!    earlier hops across lost history.
//! 4. Provenance metadata is host-only and never enters saved states, hashes,
//!    rewind images, or movie identity.
//!
//! ## References
//!
//! 1. `docs/adr/0084-physical-debug-evidence.md:27–133`, producer/store
//!    dictionaries, bounded capture, and retained replay.
//! 2. `docs/adr/0085-disassembly-interchange.md:78–92`, lossless decimal
//!    encoding for wide counters, offsets, and clock edges.
//! 3. `docs/adr/0086-debug-location-history.md:24–113`, continuity segments,
//!    image occurrences, and separation of writer/transfer order.

use super::{
    DebugError,
    evidence::{
        ContinuitySegment, EvidenceKey, EvidencePlane, EvidenceView, OccurrenceId, PhysicalSpan,
        ProducerDescriptor, ProducerId, QualifiedLocation, StoreDescriptor, StoreId,
    },
};
use crate::Time;
use alloc::vec::Vec;

/// Canonical ADR-0086 image occurrence identifier (`ContinuitySegment` +
/// segment-wide monotonic ordinal).
pub type GenerationId = OccurrenceId;

/// Maximum retained transfer records in one provenance view or ring.
pub const MAX_PROVENANCE_RECORDS: usize = 256;
/// Default ring capacity when provenance capture is enabled without an explicit size.
pub const DEFAULT_PROVENANCE_CAPACITY: usize = MAX_PROVENANCE_RECORDS;
/// Maximum backward hops followed in one multi-hop provenance chain lookup.
pub const MAX_PROVENANCE_CHAIN_DEPTH: usize = 64;
/// Maximum byte budget reserved for provenance state within the shared ADR-0084 cap.
pub const MAX_PROVENANCE_BYTES: usize = 128 * 1024;

/// Family-neutral mechanism that committed a transfer or write.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum TransferKind {
    /// Committed CPU data store (byte, word, long, or burst write).
    CpuWrite,
    /// Hardware DMA copy from a source store or stream into destination storage.
    DmaCopy,
    /// Hardware DMA fill (constant or patterned write without a source range).
    DmaFill,
    /// Device or coprocessor transfer (CD decoder, blitter, DSP, audio engine, etc.).
    DeviceTransfer,
    /// Host debugger mutation admitted through the debugger gate.
    DebugMutation,
    /// Committed write whose transfer mechanism could not be proven.
    Unknown,
}

impl TransferKind {
    /// Stable lowercase wire identifier used by JSON projections and filters.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CpuWrite => "cpu_write",
            Self::DmaCopy => "dma_copy",
            Self::DmaFill => "dma_fill",
            Self::DeviceTransfer => "device_transfer",
            Self::DebugMutation => "debug_mutation",
            Self::Unknown => "unknown",
        }
    }

    /// Parse a wire identifier returned by [`Self::as_str`].
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "cpu_write" => Some(Self::CpuWrite),
            "dma_copy" => Some(Self::DmaCopy),
            "dma_fill" => Some(Self::DmaFill),
            "device_transfer" => Some(Self::DeviceTransfer),
            "debug_mutation" => Some(Self::DebugMutation),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// Physical byte range participating in a transfer, optionally pinned to an
/// ADR-0086 image occurrence and an event-time logical address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransferRange {
    /// Nonempty half-open physical byte range `[start, end)` in a declared store.
    pub span: PhysicalSpan,
    /// Active image occurrence at event time, when known.
    pub generation: Option<GenerationId>,
    /// Event-time logical address in producer address units, when known.
    pub logical: Option<u64>,
}

impl TransferRange {
    /// Byte length of this physical span, or zero if malformed.
    #[must_use]
    pub const fn len(self) -> u64 {
        self.span.end.saturating_sub(self.span.start)
    }

    /// True when `start >= end`.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.span.start >= self.span.end
    }

    /// True when `span` lies in the same store and overlaps at least one byte.
    #[must_use]
    pub const fn overlaps(self, span: PhysicalSpan) -> bool {
        self.span.store.0 == span.store.0
            && self.span.start < span.end
            && span.start < self.span.end
    }

    /// Nonempty byte intersection with `span`, if any.
    #[must_use]
    pub const fn intersection(self, span: PhysicalSpan) -> Option<PhysicalSpan> {
        if !self.overlaps(span) {
            return None;
        }
        let start = if self.span.start > span.start {
            self.span.start
        } else {
            span.start
        };
        let end = if self.span.end < span.end {
            self.span.end
        } else {
            span.end
        };
        Some(PhysicalSpan {
            store: self.span.store,
            start,
            end,
        })
    }

    /// True when `offset` lies inside `[start, end)` in `store`.
    #[must_use]
    pub const fn contains_offset(self, store: StoreId, offset: u64) -> bool {
        self.span.store.0 == store.0 && self.span.start <= offset && offset < self.span.end
    }
}

/// Event-time execution or controller context for the producer of a transfer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TransferContext {
    /// Producer-local ADR-0084 event key linking back to physical evidence, if any.
    pub event: Option<EvidenceKey>,
    /// Logical PC of the writing or initiating instruction, when known.
    pub pc: Option<u64>,
    /// Fully qualified ADR-0086 execution location, when proven at event time.
    pub location: Option<QualifiedLocation>,
    /// Optional DMA or device channel/beat identifier supplied by the adapter.
    pub channel: Option<u32>,
    /// Exclusive writer sequence limit at a latched source read. With no
    /// separate read, the transfer's own sequence is the limit. Zero
    /// excludes all earlier writers, including when a known intervening
    /// write was lost and the collector reports that loss.
    pub source_before_seq: Option<u64>,
}

/// One committed transfer or write submitted to a provenance recorder pass
/// before sequence and segment assignment at retention.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransferInput {
    /// Canonical guest timestamp at commit time.
    pub at: Time,
    /// Producer responsible for committing the transfer or write.
    pub producer: ProducerId,
    /// Transfer mechanism.
    pub kind: TransferKind,
    /// Source physical range and generation, when known.
    pub source: Option<TransferRange>,
    /// Destination physical range and generation committed by this transfer.
    pub destination: TransferRange,
    /// Execution or controller context at the event.
    pub context: TransferContext,
}

/// One committed transfer or write in retained semantic application order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransferRecord {
    /// Strictly increasing sequence number within `segment` (never recycled).
    pub seq: u64,
    /// Continuity segment owning this record and its sequence space.
    pub segment: ContinuitySegment,
    /// Canonical guest timestamp at commit time.
    pub at: Time,
    /// Producer responsible for committing the transfer or write.
    pub producer: ProducerId,
    /// Transfer mechanism.
    pub kind: TransferKind,
    /// Source physical range and generation, when known.
    pub source: Option<TransferRange>,
    /// Destination physical range and generation committed by this transfer.
    pub destination: TransferRange,
    /// Execution or controller context at the event.
    pub context: TransferContext,
}

impl TransferRecord {
    /// Project this retained record back to its unsequenced [`TransferInput`].
    #[must_use]
    pub const fn as_input(&self) -> TransferInput {
        TransferInput {
            at: self.at,
            producer: self.producer,
            kind: self.kind,
            source: self.source,
            destination: self.destination,
            context: self.context,
        }
    }
}

/// Opt-in configuration for bounded transfer and writer provenance capture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProvenanceConfig {
    /// Maximum retained records in the bounded ring (`1..=MAX_PROVENANCE_RECORDS`).
    pub capacity: usize,
}

impl Default for ProvenanceConfig {
    fn default() -> Self {
        Self {
            capacity: DEFAULT_PROVENANCE_CAPACITY,
        }
    }
}

impl ProvenanceConfig {
    /// True when `capacity` lies within `1..=MAX_PROVENANCE_RECORDS`.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.capacity >= 1 && self.capacity <= MAX_PROVENANCE_RECORDS
    }
}

/// Explicit bounded capacity and loss counters for one provenance collector.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProvenanceCounters {
    /// Configured ring capacity.
    pub capacity: u64,
    /// Total committed records admitted in this continuity segment.
    pub total_recorded: u64,
    /// Oldest retained records evicted from the ring due to `capacity`.
    pub evicted: u64,
    /// Records dropped due to pass overflow, sequence exhaustion, or upstream loss.
    pub dropped: u64,
    /// Continuity gaps observed within this segment.
    pub gaps: u64,
}

impl ProvenanceCounters {
    /// True when any eviction, drop, or gap may have hidden earlier provenance.
    #[must_use]
    pub const fn has_loss(self) -> bool {
        self.evicted != 0 || self.dropped != 0 || self.gaps != 0
    }
}

/// Family-neutral intersection filter over retained transfer provenance records.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProvenanceFilter {
    pub producer: Option<ProducerId>,
    pub kind: Option<TransferKind>,
    pub destination_store: Option<StoreId>,
    pub destination_span: Option<PhysicalSpan>,
    pub destination_generation: Option<GenerationId>,
    pub source_store: Option<StoreId>,
    pub source_span: Option<PhysicalSpan>,
    pub source_generation: Option<GenerationId>,
    pub min_seq: Option<u64>,
    pub max_seq: Option<u64>,
}

impl ProvenanceFilter {
    /// True when `record` satisfies every specified predicate.
    #[must_use]
    pub fn matches(&self, record: &TransferRecord) -> bool {
        self.producer.is_none_or(|p| record.producer == p)
            && self.kind.is_none_or(|k| record.kind == k)
            && self
                .destination_store
                .is_none_or(|s| record.destination.span.store == s)
            && self
                .destination_span
                .is_none_or(|span| record.destination.overlaps(span))
            && self
                .destination_generation
                .is_none_or(|g| record.destination.generation == Some(g))
            && self
                .source_store
                .is_none_or(|s| record.source.is_some_and(|src| src.span.store == s))
            && self
                .source_span
                .is_none_or(|span| record.source.is_some_and(|src| src.overlaps(span)))
            && self
                .source_generation
                .is_none_or(|g| record.source.is_some_and(|src| src.generation == Some(g)))
            && self.min_seq.is_none_or(|min| record.seq >= min)
            && self.max_seq.is_none_or(|max| record.seq <= max)
    }
}

/// Why backward multi-hop provenance traversal terminated.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChainStopReason {
    /// The earliest matched record has no physical source range.
    NoSourceRange,
    /// No earlier retained writer overlaps the queried range, and no loss occurred.
    OriginNotWritten,
    /// No earlier retained writer overlaps the queried range, and earlier history was lost.
    TruncatedByLoss,
    /// Traversal reached the requested maximum hop depth while another source remained.
    DepthLimit,
}

impl ChainStopReason {
    /// Stable lowercase wire identifier for JSON serialization.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoSourceRange => "no_source_range",
            Self::OriginNotWritten => "origin_not_written",
            Self::TruncatedByLoss => "truncated_by_loss",
            Self::DepthLimit => "depth_limit",
        }
    }
}

/// One hop in a backward multi-hop transfer chain (hop 0 is the newest writer).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TransferHop {
    /// Zero-based hop index from the queried destination range.
    pub hop: u32,
    /// Physical byte span searched at this hop.
    pub queried: PhysicalSpan,
    /// Optional generation required at this hop.
    pub queried_generation: Option<GenerationId>,
    /// True when every preceding hop mapped subranges 1:1 without widening.
    pub exact_subrange: bool,
    /// Retained transfer record matched at this hop.
    pub record: TransferRecord,
}

/// Result of tracing a destination range backward through retained transfers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransferChain {
    /// Matched hops, newest first.
    pub hops: Vec<TransferHop>,
    /// Reason traversal stopped.
    pub stop: ChainStopReason,
}

/// Validate a single transfer input against a validated composition dictionary
/// and active continuity segment.
///
/// # Errors
/// Returns [`DebugError::InvalidTarget`] for undeclared producers, stores,
/// destination planes, malformed or out-of-store spans, mismatched segments,
/// or inconsistent context metadata.
pub fn validate_input(
    dictionary: EvidenceView<'_>,
    segment: ContinuitySegment,
    input: &TransferInput,
) -> Result<(), DebugError> {
    let producers = dictionary.producers();
    let stores = dictionary.stores();
    let planes = dictionary.planes();

    if producers
        .binary_search_by_key(&input.producer, |p| p.id)
        .is_err()
    {
        return Err(DebugError::InvalidTarget);
    }

    let check_span = |span: PhysicalSpan| -> Result<(), DebugError> {
        let index = stores
            .binary_search_by_key(&span.store, |s| s.id)
            .map_err(|_| DebugError::InvalidTarget)?;
        if span.start >= span.end || span.end > stores[index].byte_len {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    };

    check_span(input.destination.span)?;
    if input.kind != TransferKind::DebugMutation
        && planes
            .binary_search(&EvidencePlane {
                producer: input.producer,
                store: input.destination.span.store,
            })
            .is_err()
    {
        return Err(DebugError::InvalidTarget);
    }
    if input
        .destination
        .generation
        .is_some_and(|occ| occ.segment != segment)
    {
        return Err(DebugError::InvalidTarget);
    }

    if let Some(src) = input.source {
        check_span(src.span)?;
        if src.generation.is_some_and(|occ| occ.segment != segment) {
            return Err(DebugError::InvalidTarget);
        }
    }

    if input
        .context
        .event
        .is_some_and(|key| key.producer != input.producer)
    {
        return Err(DebugError::InvalidTarget);
    }
    if let Some(location) = input.context.location
        && (!dictionary.contains_location(location)
            || location.scope().plane().producer != input.producer
            || location.scope().occurrence().segment != segment)
    {
        return Err(DebugError::InvalidTarget);
    }

    Ok(())
}

/// Optional family-neutral capability returned by
/// [`crate::Probe::transfer_provenance`] and
/// [`crate::Probe::transfer_provenance_mut`].
pub trait TransferProvenance {
    /// Active configuration, or `None` when capture is disabled.
    fn config(&self) -> Option<ProvenanceConfig>;

    /// Enable (`Some(config)`) or disable (`None`) provenance capture.
    /// Disabling drops retained state and restores zero-overhead execution.
    ///
    /// # Errors
    /// Return `Refused` under integrity policy or `InvalidTarget` for an
    /// invalid configuration.
    fn set_config(&mut self, config: Option<ProvenanceConfig>) -> Result<(), DebugError>;

    /// Clear retained records and advance to a fresh continuity segment while
    /// keeping capture enabled.
    ///
    /// # Errors
    /// Return `Unavailable` while disabled or `Refused` under integrity policy.
    fn clear(&mut self) -> Result<(), DebugError>;

    /// Borrow the retained, validated provenance view at the current cut
    /// without advancing emulated time.
    ///
    /// # Errors
    /// Return `Unavailable` while disabled or `Refused` under integrity policy.
    fn view(&self) -> Result<ProvenanceView<'_>, DebugError>;
}

/// Borrowed, validated read-only view of retained ordered transfer provenance
/// at one cut.
#[derive(Clone, Copy, Debug)]
pub struct ProvenanceView<'a> {
    dictionary: EvidenceView<'a>,
    segment: ContinuitySegment,
    cut: Time,
    records: &'a [TransferRecord],
    counters: ProvenanceCounters,
}

impl<'a> ProvenanceView<'a> {
    /// Construct a validated view over sorted, unique dictionaries and retained
    /// transfer records in strictly increasing `seq` order.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] on invalid dictionaries, capacity
    /// violations, non-monotonic sequences, mismatched segments, or malformed
    /// transfer records.
    pub fn new(
        producers: &'a [ProducerDescriptor],
        stores: &'a [StoreDescriptor],
        planes: &'a [EvidencePlane],
        segment: ContinuitySegment,
        cut: Time,
        records: &'a [TransferRecord],
        counters: ProvenanceCounters,
    ) -> Result<Self, DebugError> {
        let dictionary = EvidenceView::new(producers, stores, planes, &[], 0)?;
        if records.len() > MAX_PROVENANCE_RECORDS
            || counters.capacity == 0
            || counters.capacity > MAX_PROVENANCE_RECORDS as u64
            || (records.len() as u64) > counters.capacity
            || counters.total_recorded < records.len() as u64
        {
            return Err(DebugError::InvalidTarget);
        }
        let mut previous_seq = None;
        for record in records {
            if record.segment != segment {
                return Err(DebugError::InvalidTarget);
            }
            if previous_seq.is_some_and(|prev| record.seq <= prev) {
                return Err(DebugError::InvalidTarget);
            }
            previous_seq = Some(record.seq);
            validate_input(dictionary, segment, &record.as_input())?;
        }
        Ok(Self {
            dictionary,
            segment,
            cut,
            records,
            counters,
        })
    }

    #[must_use]
    pub const fn segment(&self) -> ContinuitySegment {
        self.segment
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.cut
    }

    #[must_use]
    pub const fn counters(&self) -> ProvenanceCounters {
        self.counters
    }

    #[must_use]
    pub const fn producers(&self) -> &'a [ProducerDescriptor] {
        self.dictionary.producers()
    }

    #[must_use]
    pub const fn stores(&self) -> &'a [StoreDescriptor] {
        self.dictionary.stores()
    }

    #[must_use]
    pub const fn planes(&self) -> &'a [EvidencePlane] {
        self.dictionary.planes()
    }

    #[must_use]
    pub const fn records(&self) -> &'a [TransferRecord] {
        self.records
    }

    fn validate_span(&self, span: PhysicalSpan) -> Result<(), DebugError> {
        let stores = self.dictionary.stores();
        let index = stores
            .binary_search_by_key(&span.store, |s| s.id)
            .map_err(|_| DebugError::InvalidTarget)?;
        if span.start >= span.end || span.end > stores[index].byte_len {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    /// Validate a query filter against this view's dictionaries.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for undeclared IDs, malformed or
    /// out-of-store spans, conflicting store selectors, or reversed sequence bounds.
    pub fn validate_filter(&self, filter: &ProvenanceFilter) -> Result<(), DebugError> {
        if let Some(producer) = filter.producer
            && self
                .dictionary
                .producers()
                .binary_search_by_key(&producer, |p| p.id)
                .is_err()
        {
            return Err(DebugError::InvalidTarget);
        }
        if let Some(store) = filter.destination_store
            && self
                .dictionary
                .stores()
                .binary_search_by_key(&store, |s| s.id)
                .is_err()
        {
            return Err(DebugError::InvalidTarget);
        }
        if let Some(span) = filter.destination_span {
            self.validate_span(span)?;
            if filter
                .destination_store
                .is_some_and(|store| store != span.store)
            {
                return Err(DebugError::InvalidTarget);
            }
        }
        if let Some(store) = filter.source_store
            && self
                .dictionary
                .stores()
                .binary_search_by_key(&store, |s| s.id)
                .is_err()
        {
            return Err(DebugError::InvalidTarget);
        }
        if let Some(span) = filter.source_span {
            self.validate_span(span)?;
            if filter.source_store.is_some_and(|store| store != span.store) {
                return Err(DebugError::InvalidTarget);
            }
        }
        if let (Some(min), Some(max)) = (filter.min_seq, filter.max_seq)
            && min > max
        {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    /// Iterate matching retained records in ascending sequence order (oldest first).
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] if `filter` fails [`Self::validate_filter`].
    pub fn query(
        &self,
        filter: ProvenanceFilter,
    ) -> Result<impl Iterator<Item = &'a TransferRecord>, DebugError> {
        self.validate_filter(&filter)?;
        Ok(self.records.iter().filter(move |row| filter.matches(row)))
    }

    /// Iterate all retained writers whose destination overlaps `span` and
    /// optionally matches `generation`, oldest first.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an undeclared store or
    /// empty/out-of-bounds span.
    pub fn writers_for(
        &self,
        span: PhysicalSpan,
        generation: Option<GenerationId>,
    ) -> Result<impl Iterator<Item = &'a TransferRecord>, DebugError> {
        self.validate_span(span)?;
        Ok(self.records.iter().filter(move |row| {
            row.destination.overlaps(span)
                && generation.is_none_or(|occ| row.destination.generation == Some(occ))
        }))
    }

    /// Find the most recent retained writer whose destination overlaps `span`,
    /// optionally constrained by `generation` and strictly earlier than `before_seq`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an undeclared store or
    /// empty/out-of-bounds span.
    pub fn latest_writer(
        &self,
        span: PhysicalSpan,
        generation: Option<GenerationId>,
        before_seq: Option<u64>,
    ) -> Result<Option<&'a TransferRecord>, DebugError> {
        self.validate_span(span)?;
        Ok(self.records.iter().rev().find(|row| {
            before_seq.is_none_or(|limit| row.seq < limit)
                && row.destination.overlaps(span)
                && generation.is_none_or(|occ| row.destination.generation == Some(occ))
        }))
    }

    /// Trace backward from a destination span and optional generation through
    /// retained transfer records up to `max_depth` hops. Each source lookup
    /// excludes writes after the sample, even if they precede the commit.
    ///
    /// When a matched transfer has equal source and destination byte lengths
    /// (a 1:1 linear copy), the queried subrange narrows proportionally into
    /// the source span. When lengths differ (e.g. decompression or strided
    /// packing), traversal conservatively follows the full source span and
    /// marks subsequent hops with `exact_subrange = false`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an invalid span or when
    /// `max_depth` is zero or exceeds [`MAX_PROVENANCE_CHAIN_DEPTH`].
    pub fn trace_chain(
        &self,
        span: PhysicalSpan,
        generation: Option<GenerationId>,
        max_depth: usize,
    ) -> Result<TransferChain, DebugError> {
        self.validate_span(span)?;
        if max_depth == 0 || max_depth > MAX_PROVENANCE_CHAIN_DEPTH {
            return Err(DebugError::InvalidTarget);
        }
        let mut hops = Vec::new();
        let mut current_span = span;
        let mut current_gen = generation;
        let mut upper_seq: Option<u64> = None;
        let mut exact_subrange = true;
        let mut stop = ChainStopReason::OriginNotWritten;

        for hop_index in 0..max_depth {
            let Some(record) = self.latest_writer(current_span, current_gen, upper_seq)? else {
                stop = if self.counters.has_loss() {
                    ChainStopReason::TruncatedByLoss
                } else {
                    ChainStopReason::OriginNotWritten
                };
                break;
            };
            let hop = u32::try_from(hop_index).unwrap_or(u32::MAX);
            hops.push(TransferHop {
                hop,
                queried: current_span,
                queried_generation: current_gen,
                exact_subrange,
                record: *record,
            });
            // The producer samples once before committing the fragments
            // of an event. In-place expansion must not follow another
            // output lane of the same sample as its own input.
            let mut before = record.seq;
            if let Some(event) = record.context.event {
                let index = self.records.partition_point(|row| row.seq < record.seq);
                for prior in self.records[..index].iter().rev() {
                    if prior.context.event != Some(event) {
                        break;
                    }
                    before = prior.seq;
                }
            }
            upper_seq = Some(
                record
                    .context
                    .source_before_seq
                    .unwrap_or(before)
                    .min(before),
            );
            let Some(source) = record.source else {
                stop = ChainStopReason::NoSourceRange;
                break;
            };
            let Some(overlap) = record.destination.intersection(current_span) else {
                stop = ChainStopReason::NoSourceRange;
                break;
            };
            if source.len() == record.destination.len() {
                let rel_start = overlap.start - record.destination.span.start;
                let rel_end = overlap.end - record.destination.span.start;
                current_span = PhysicalSpan {
                    store: source.span.store,
                    start: source.span.start + rel_start,
                    end: source.span.start + rel_end,
                };
            } else {
                current_span = source.span;
                exact_subrange = false;
            }
            current_gen = source.generation;
            if hop_index + 1 == max_depth {
                stop = ChainStopReason::DepthLimit;
            }
        }

        Ok(TransferChain { hops, stop })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AddressSpace, SourceId, evidence::ProducerKind};
    use alloc::vec;
    use core::num::NonZeroU8;

    const CPU: ProducerId = ProducerId(1);
    const DMA: ProducerId = ProducerId(2);
    const DEV: ProducerId = ProducerId(3);
    const ROM: StoreId = StoreId(10);
    const WRAM: StoreId = StoreId(20);
    const VRAM: StoreId = StoreId(30);
    const SEG: ContinuitySegment = ContinuitySegment(7);

    const PRODUCERS: [ProducerDescriptor; 3] = [
        ProducerDescriptor {
            id: CPU,
            name: "main_cpu",
            kind: ProducerKind::Cpu { isa: "test16" },
            source: Some(SourceId(1)),
            space: AddressSpace(0),
            unit: NonZeroU8::MIN,
        },
        ProducerDescriptor {
            id: DMA,
            name: "dma0",
            kind: ProducerKind::Dma,
            source: None,
            space: AddressSpace(1),
            unit: NonZeroU8::new(2).unwrap(),
        },
        ProducerDescriptor {
            id: DEV,
            name: "decoder",
            kind: ProducerKind::Device,
            source: None,
            space: AddressSpace(2),
            unit: NonZeroU8::MIN,
        },
    ];
    const STORES: [StoreDescriptor; 3] = [
        StoreDescriptor {
            id: ROM,
            name: "rom",
            byte_len: 4096,
        },
        StoreDescriptor {
            id: WRAM,
            name: "wram",
            byte_len: 2048,
        },
        StoreDescriptor {
            id: VRAM,
            name: "vram",
            byte_len: 1024,
        },
    ];
    const PLANES: [EvidencePlane; 4] = [
        EvidencePlane {
            producer: CPU,
            store: WRAM,
        },
        EvidencePlane {
            producer: CPU,
            store: VRAM,
        },
        EvidencePlane {
            producer: DMA,
            store: WRAM,
        },
        EvidencePlane {
            producer: DEV,
            store: VRAM,
        },
    ];

    const fn generation(ordinal: u64) -> GenerationId {
        GenerationId {
            segment: SEG,
            ordinal,
        }
    }

    const fn range(store: StoreId, start: u64, end: u64, ordinal: Option<u64>) -> TransferRange {
        TransferRange {
            span: PhysicalSpan { store, start, end },
            generation: match ordinal {
                Some(ord) => Some(generation(ord)),
                None => None,
            },
            logical: None,
        }
    }

    fn counters(count: u64, evicted: u64) -> ProvenanceCounters {
        ProvenanceCounters {
            capacity: 16,
            total_recorded: count + evicted,
            evicted,
            dropped: 0,
            gaps: 0,
        }
    }

    fn sample_chain_records() -> [TransferRecord; 3] {
        [
            // Hop 2 (oldest): DMA copies 16 bytes from ROM [0x100, 0x110) -> WRAM [0x200, 0x210)
            TransferRecord {
                seq: 0,
                segment: SEG,
                at: Time::md(10),
                producer: DMA,
                kind: TransferKind::DmaCopy,
                source: Some(range(ROM, 0x100, 0x110, Some(1))),
                destination: range(WRAM, 0x200, 0x210, Some(2)),
                context: TransferContext {
                    channel: Some(0),
                    ..TransferContext::default()
                },
            },
            // Hop 1: CPU copies 4 bytes from WRAM [0x204, 0x208) -> VRAM [0x40, 0x44)
            TransferRecord {
                seq: 1,
                segment: SEG,
                at: Time::md(20),
                producer: CPU,
                kind: TransferKind::CpuWrite,
                source: Some(range(WRAM, 0x204, 0x208, Some(2))),
                destination: range(VRAM, 0x40, 0x44, Some(3)),
                context: TransferContext {
                    pc: Some(0x8000),
                    ..TransferContext::default()
                },
            },
            // Non-1:1 device expansion: 2 bytes in WRAM -> 8 bytes in VRAM [0x80, 0x88)
            TransferRecord {
                seq: 2,
                segment: SEG,
                at: Time::md(30),
                producer: DEV,
                kind: TransferKind::DeviceTransfer,
                source: Some(range(WRAM, 0x208, 0x20a, Some(2))),
                destination: range(VRAM, 0x80, 0x88, Some(4)),
                context: TransferContext::default(),
            },
        ]
    }

    #[test]
    fn multi_hop_chain_narrows_1_to_1_copies_and_marks_non_linear_steps() {
        let records = sample_chain_records();
        let view = ProvenanceView::new(
            &PRODUCERS,
            &STORES,
            &PLANES,
            SEG,
            Time::md(40),
            &records,
            counters(3, 0),
        )
        .unwrap();

        let linear = view
            .trace_chain(
                PhysicalSpan {
                    store: VRAM,
                    start: 0x42,
                    end: 0x44,
                },
                Some(generation(3)),
                8,
            )
            .unwrap();
        assert_eq!(linear.stop, ChainStopReason::OriginNotWritten);
        assert_eq!(linear.hops.len(), 2);
        assert_eq!(linear.hops[0].record.seq, 1);
        assert!(linear.hops[0].exact_subrange);
        assert_eq!(
            linear.hops[1].queried,
            PhysicalSpan {
                store: WRAM,
                start: 0x206,
                end: 0x208,
            }
        );
        assert!(linear.hops[1].exact_subrange);
        assert_eq!(linear.hops[1].record.seq, 0);

        let expanded = view
            .trace_chain(
                PhysicalSpan {
                    store: VRAM,
                    start: 0x84,
                    end: 0x86,
                },
                Some(generation(4)),
                8,
            )
            .unwrap();
        assert_eq!(expanded.hops.len(), 2);
        assert!(expanded.hops[0].exact_subrange);
        assert!(!expanded.hops[1].exact_subrange);
        assert_eq!(
            expanded.hops[1].queried,
            PhysicalSpan {
                store: WRAM,
                start: 0x208,
                end: 0x20a,
            }
        );

        let capped = view
            .trace_chain(
                PhysicalSpan {
                    store: VRAM,
                    start: 0x40,
                    end: 0x42,
                },
                Some(generation(3)),
                1,
            )
            .unwrap();
        assert_eq!(capped.hops.len(), 1);
        assert_eq!(capped.stop, ChainStopReason::DepthLimit);
    }

    #[test]
    fn writer_lookup_distinguishes_generations_and_reports_truncation() {
        let records = [
            TransferRecord {
                seq: 5,
                segment: SEG,
                at: Time::md(10),
                producer: CPU,
                kind: TransferKind::CpuWrite,
                source: None,
                destination: range(WRAM, 0x10, 0x14, Some(1)),
                context: TransferContext {
                    pc: Some(0x100),
                    ..TransferContext::default()
                },
            },
            TransferRecord {
                seq: 6,
                segment: SEG,
                at: Time::md(20),
                producer: CPU,
                kind: TransferKind::CpuWrite,
                source: Some(range(ROM, 0x20, 0x24, Some(1))),
                destination: range(WRAM, 0x10, 0x14, Some(2)),
                context: TransferContext {
                    pc: Some(0x200),
                    ..TransferContext::default()
                },
            },
        ];

        let view = ProvenanceView::new(
            &PRODUCERS,
            &STORES,
            &PLANES,
            SEG,
            Time::md(30),
            &records,
            counters(2, 5),
        )
        .unwrap();

        let target = PhysicalSpan {
            store: WRAM,
            start: 0x12,
            end: 0x13,
        };
        let gen1 = view
            .latest_writer(target, Some(generation(1)), None)
            .unwrap();
        assert_eq!(gen1.unwrap().seq, 5);
        let gen2 = view
            .latest_writer(target, Some(generation(2)), None)
            .unwrap();
        assert_eq!(gen2.unwrap().seq, 6);
        let latest = view.latest_writer(target, None, None).unwrap();
        assert_eq!(latest.unwrap().seq, 6);
        assert_eq!(view.writers_for(target, None).unwrap().count(), 2);

        // Tracing gen 2 reaches ROM which has no retained writer, and eviction > 0 flags truncation.
        let chain = view.trace_chain(target, Some(generation(2)), 4).unwrap();
        assert_eq!(chain.hops.len(), 1);
        assert_eq!(chain.stop, ChainStopReason::TruncatedByLoss);

        // Tracing gen 1 stops at NoSourceRange because its source is None.
        let no_src = view.trace_chain(target, Some(generation(1)), 4).unwrap();
        assert_eq!(no_src.hops.len(), 1);
        assert_eq!(no_src.stop, ChainStopReason::NoSourceRange);
    }

    #[test]
    fn rejects_invalid_records_and_sequences() {
        let valid = TransferRecord {
            seq: 1,
            segment: SEG,
            at: Time::md(10),
            producer: CPU,
            kind: TransferKind::CpuWrite,
            source: None,
            destination: range(WRAM, 0, 4, Some(1)),
            context: TransferContext::default(),
        };

        // Non-monotonic sequence
        let duplicate = [valid, valid];
        assert_eq!(
            ProvenanceView::new(
                &PRODUCERS,
                &STORES,
                &PLANES,
                SEG,
                Time::md(20),
                &duplicate,
                counters(2, 0),
            )
            .unwrap_err(),
            DebugError::InvalidTarget
        );

        // Undeclared destination plane (DMA -> VRAM is not in PLANES)
        let bad_plane = [TransferRecord {
            producer: DMA,
            destination: range(VRAM, 0, 4, None),
            ..valid
        }];
        assert_eq!(
            ProvenanceView::new(
                &PRODUCERS,
                &STORES,
                &PLANES,
                SEG,
                Time::md(20),
                &bad_plane,
                counters(1, 0),
            )
            .unwrap_err(),
            DebugError::InvalidTarget
        );

        // Excess records rejected
        let too_many = vec![valid; MAX_PROVENANCE_RECORDS + 1];
        assert_eq!(
            ProvenanceView::new(
                &PRODUCERS,
                &STORES,
                &PLANES,
                SEG,
                Time::md(20),
                &too_many,
                ProvenanceCounters {
                    capacity: MAX_PROVENANCE_RECORDS as u64,
                    total_recorded: (MAX_PROVENANCE_RECORDS + 1) as u64,
                    ..ProvenanceCounters::default()
                },
            )
            .unwrap_err(),
            DebugError::InvalidTarget
        );
    }

    #[test]
    fn allows_debug_mutation_and_rejects_invalid_queries() {
        let debug_records = [TransferRecord {
            seq: 1,
            segment: SEG,
            at: Time::md(10),
            producer: DMA,
            kind: TransferKind::DebugMutation,
            source: None,
            destination: range(VRAM, 0, 4, None),
            context: TransferContext::default(),
        }];
        let view = ProvenanceView::new(
            &PRODUCERS,
            &STORES,
            &PLANES,
            SEG,
            Time::md(20),
            &debug_records,
            counters(1, 0),
        )
        .unwrap();
        assert_eq!(view.records().len(), 1);

        assert_eq!(
            view.validate_filter(&ProvenanceFilter {
                min_seq: Some(10),
                max_seq: Some(5),
                ..ProvenanceFilter::default()
            }),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(
            view.trace_chain(
                PhysicalSpan {
                    store: VRAM,
                    start: 0,
                    end: 1,
                },
                None,
                0,
            ),
            Err(DebugError::InvalidTarget)
        );
        assert_eq!(
            view.trace_chain(
                PhysicalSpan {
                    store: VRAM,
                    start: 0,
                    end: 1,
                },
                None,
                MAX_PROVENANCE_CHAIN_DEPTH + 1,
            ),
            Err(DebugError::InvalidTarget)
        );
    }

    #[test]
    fn transfer_kind_round_trips() {
        for kind in [
            TransferKind::CpuWrite,
            TransferKind::DmaCopy,
            TransferKind::DmaFill,
            TransferKind::DeviceTransfer,
            TransferKind::DebugMutation,
            TransferKind::Unknown,
        ] {
            assert_eq!(TransferKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(TransferKind::parse("invalid"), None);
    }
}

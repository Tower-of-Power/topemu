// SPDX-License-Identifier: MPL-2.0
//! Opt-in bounded ordered transfer and writer provenance recorder (RE-CORE-14,
//! ADR-0013 §§1–3, ADR-0084 §§2–6, ADR-0086 §§2–5).
//!
//! ## Overview
//!
//! [`ProvenanceRecorder`] stages transfer and write observations during a
//! discovery or replay pass ([`ProvenancePass`]) and publishes them atomically
//! at [`ProvenancePass::retain`] over the exclusive interval `[S, T)`.
//! Dropping a pass or rewinding via [`Rewind`] withdraws all provisional
//! transfers, overflow counts, and gap markers without altering retained state.
//!
//! [`ProvenanceSlot`] wraps an optional heap-allocated recorder so disabled
//! sessions pay zero allocations and a single inline branch.
//!
//! ## References
//!
//! 1. `docs/adr/0013-debugger-stop-and-replay.md`, exclusive cuts and
//!    retained replay withdrawal.
//! 2. `docs/adr/0084-physical-debug-evidence.md:62–133`, bounded capture and
//!    shared 8 MiB payload budget.
//! 3. `docs/adr/0086-debug-location-history.md:45–113`, continuity segments
//!    and separation of writer/transfer order from image history.

use super::{evidence::SparseCdl, writers::committed_write};
use alloc::{boxed::Box, vec::Vec};
use top_core::Rewind;
use top_host_api::{
    DebugError, Time,
    evidence::{
        ContinuitySegment, EvidenceBacking, EvidenceRecord, EvidenceView, MAX_BYTES,
        MAX_VIEW_BYTES, PhysicalSpan, ProducerKind,
    },
    provenance::{
        GenerationId, MAX_PROVENANCE_BYTES, MAX_PROVENANCE_RECORDS, ProvenanceConfig,
        ProvenanceCounters, ProvenanceView, TransferChain, TransferContext, TransferInput,
        TransferKind, TransferProvenance, TransferRange, TransferRecord, validate_input,
    },
};
use top_time::Timebase;

/// Bounded, host-only ordered transfer and writer provenance collector for one
/// uninterrupted continuity segment. Construct only on opt-in and drop on
/// disable so Play and unarmed sessions pay zero memory overhead.
pub struct ProvenanceRecorder<'a> {
    dictionary: EvidenceView<'a>,
    segment: ContinuitySegment,
    cut: Time,
    capacity: usize,
    next_seq: u64,
    seq_exhausted: bool,
    records: Vec<TransferRecord>,
    staged: Vec<TransferInput>,
    pass_limit: usize,
    counters: ProvenanceCounters,
}

const _: () = assert!(ProvenanceRecorder::MAX_PAYLOAD_BYTES <= MAX_PROVENANCE_BYTES);
const _: () = assert!(
    ProvenanceRecorder::MAX_PAYLOAD_BYTES + SparseCdl::MAX_PAYLOAD_BYTES + MAX_VIEW_BYTES
        <= MAX_BYTES
);

impl<'a> ProvenanceRecorder<'a> {
    /// Maximum staged transfers accepted during a single pass before overflow
    /// accounting drops trailing entries.
    pub const MAX_PASS_TRANSFERS: usize = 128;

    /// Worst-case byte budget including the bounded ring, pass staging buffer,
    /// and rollback marks at S and T.
    pub const MAX_PAYLOAD_BYTES: usize = size_of::<Self>()
        + MAX_PROVENANCE_RECORDS * size_of::<TransferRecord>()
        + Self::MAX_PASS_TRANSFERS * size_of::<TransferInput>()
        + 2 * size_of::<usize>()
        + 3 * size_of::<ProvenanceMark>();

    /// Create an empty recorder at `cut` for the given validated composition
    /// dictionary, continuity segment, and bounded configuration.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an invalid configuration or
    /// malformed dictionary.
    pub fn new(
        view: EvidenceView<'a>,
        segment: ContinuitySegment,
        cut: Time,
        config: ProvenanceConfig,
    ) -> Result<Self, DebugError> {
        Self::with_pass_limit(view, segment, cut, config, Self::MAX_PASS_TRANSFERS)
    }

    // Adapters that resolve a compact event journal after rollback may
    // retain one tick at a time and reserve less space for expanded rows.
    pub(crate) fn with_pass_limit(
        view: EvidenceView<'a>,
        segment: ContinuitySegment,
        cut: Time,
        config: ProvenanceConfig,
        pass_limit: usize,
    ) -> Result<Self, DebugError> {
        if !config.is_valid() || !(1..=Self::MAX_PASS_TRANSFERS).contains(&pass_limit) {
            return Err(DebugError::InvalidTarget);
        }
        let dictionary = EvidenceView::new(view.producers(), view.stores(), view.planes(), &[], 0)?;
        Ok(Self {
            dictionary,
            segment,
            cut,
            capacity: config.capacity,
            next_seq: 0,
            seq_exhausted: false,
            records: Vec::with_capacity(config.capacity),
            staged: Vec::with_capacity(pass_limit),
            pass_limit,
            counters: ProvenanceCounters {
                capacity: config.capacity as u64,
                total_recorded: 0,
                evicted: 0,
                dropped: 0,
                gaps: 0,
            },
        })
    }

    /// Start a disposable observer pass at exclusive cut `from`. Dropping the
    /// pass without calling [`ProvenancePass::retain`] withdraws all staged
    /// observations.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when `from` does not match the
    /// recorder's current retained cut.
    pub fn begin<'r, T: Timebase>(
        &'r mut self,
        from: Time,
        clock: &'r T,
    ) -> Result<ProvenancePass<'r, 'a, T>, DebugError> {
        if from != self.cut {
            return Err(DebugError::InvalidTarget);
        }
        self.staged.clear();
        Ok(ProvenancePass {
            recorder: self,
            clock,
            cursor: ProvenanceMark {
                len: 0,
                dropped: 0,
                gaps: 0,
                last: from,
                has_events: false,
                invalid: false,
            },
        })
    }

    /// Advance to a fresh continuity segment on user load, rewind, reset,
    /// reconfiguration, or an unobserved gap, discarding prior retained rows.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] unless `segment` is strictly
    /// greater than the current continuity segment.
    pub fn discontinuity(
        &mut self,
        segment: ContinuitySegment,
        cut: Time,
    ) -> Result<(), DebugError> {
        if segment <= self.segment {
            return Err(DebugError::InvalidTarget);
        }
        self.segment = segment;
        self.cut = cut;
        self.next_seq = 0;
        self.seq_exhausted = false;
        self.records.clear();
        self.staged.clear();
        self.counters = ProvenanceCounters {
            capacity: self.capacity as u64,
            total_recorded: 0,
            evicted: 0,
            dropped: 0,
            gaps: 0,
        };
        Ok(())
    }

    #[must_use]
    pub const fn config(&self) -> ProvenanceConfig {
        ProvenanceConfig {
            capacity: self.capacity,
        }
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

    /// Retained records in strictly ascending `seq` order (oldest first).
    #[must_use]
    pub fn records(&self) -> &[TransferRecord] {
        &self.records
    }

    /// Borrow a validated read-only [`ProvenanceView`] at the current cut.
    ///
    /// # Errors
    /// Propagates any dictionary or invariant check failure.
    pub fn view(&self) -> Result<ProvenanceView<'_>, DebugError> {
        ProvenanceView::new(
            self.dictionary.producers(),
            self.dictionary.stores(),
            self.dictionary.planes(),
            self.segment,
            self.cut,
            &self.records,
            self.counters,
        )
    }

    /// Look up the latest retained writer overlapping `span` and optional
    /// `generation`, optionally restricted to `seq < before_seq`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an invalid span.
    pub fn latest_writer(
        &self,
        span: PhysicalSpan,
        generation: Option<GenerationId>,
        before_seq: Option<u64>,
    ) -> Result<Option<TransferRecord>, DebugError> {
        Ok(self
            .view()?
            .latest_writer(span, generation, before_seq)?
            .copied())
    }

    /// Trace a destination span and optional generation backward across
    /// retained multi-hop transfers.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an invalid span or depth.
    pub fn trace_chain(
        &self,
        span: PhysicalSpan,
        generation: Option<GenerationId>,
        max_depth: usize,
    ) -> Result<TransferChain, DebugError> {
        self.view()?.trace_chain(span, generation, max_depth)
    }
}

/// Checkpoint for an in-flight [`ProvenancePass`]. Restore alongside the
/// machine's ADR-0013 rollback mark at S or T.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProvenanceMark {
    len: usize,
    dropped: u64,
    gaps: u64,
    last: Time,
    has_events: bool,
    invalid: bool,
}

/// Private staged observations for a single call. Published once by
/// [`Self::retain`]; dropped passes leave retained history untouched.
pub struct ProvenancePass<'r, 'a, T> {
    recorder: &'r mut ProvenanceRecorder<'a>,
    clock: &'r T,
    cursor: ProvenanceMark,
}

impl<T> Drop for ProvenancePass<'_, '_, T> {
    fn drop(&mut self) {
        self.recorder.staged.clear();
    }
}

impl<T> Rewind for ProvenancePass<'_, '_, T> {
    type Mark = ProvenanceMark;

    fn mark(&mut self) -> Self::Mark {
        self.cursor
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.recorder.staged.truncate(mark.len);
        self.cursor = *mark;
    }
}

impl<T: Timebase> ProvenancePass<'_, '_, T> {
    /// Stage one committed transfer or write in semantic application order.
    ///
    /// Timestamps must be non-decreasing on the composition's timebase. When
    /// the pass buffer reaches [`ProvenanceRecorder::MAX_PASS_TRANSFERS`],
    /// trailing entries are counted as dropped without allocating.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for malformed transfer metadata
    /// or a timestamp earlier than the previous observation in this pass.
    pub fn observe(&mut self, input: TransferInput) -> Result<(), DebugError> {
        self.validate_next(&input)?;
        if self.recorder.staged.len() == self.recorder.pass_limit {
            self.cursor.dropped = self.cursor.dropped.saturating_add(1);
        } else {
            self.recorder.staged.push(input);
            self.cursor.len = self.recorder.staged.len();
        }
        Ok(())
    }

    fn validate_next(&mut self, input: &TransferInput) -> Result<(), DebugError> {
        validate_input(self.recorder.dictionary, self.recorder.segment, input)?;
        if self.clock.cmp(self.cursor.last, input.at).is_gt() {
            self.cursor.invalid = true;
            return Err(DebugError::InvalidTarget);
        }
        self.cursor.last = input.at;
        self.cursor.has_events = true;
        Ok(())
    }

    /// A rewindable adapter may already own the complete bounded suffix.
    /// Validate and publish it in place so even a single DMA edge larger
    /// than the pass buffer is atomic at the exclusive cut.
    pub(crate) fn retain_journal(
        mut self,
        until: Time,
        inputs: &[TransferInput],
        dropped: u64,
    ) -> Result<(), DebugError> {
        if self.cursor.has_events || inputs.len() > MAX_PROVENANCE_RECORDS {
            return Err(DebugError::InvalidTarget);
        }
        for input in inputs {
            self.validate_next(input)?;
        }
        self.cursor.dropped = dropped;
        self.publish(until, Some(inputs))
    }

    /// Record an upstream observation gap during this pass. Rewinding past the
    /// gap withdraws it.
    pub const fn note_gap(&mut self) {
        self.cursor.gaps = self.cursor.gaps.saturating_add(1);
    }

    /// Project a committed ADR-0084 write fragment into this provenance pass.
    ///
    /// Non-write cycles, failed writes, ignored writes, and unbacked ports
    /// return `Ok(false)` without staging. An `Unknown` committed write marks
    /// a provenance gap and returns `Ok(false)`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for malformed evidence or a
    /// reversed timestamp.
    pub fn record_evidence_write(
        &mut self,
        record: &EvidenceRecord,
        generation: Option<GenerationId>,
        context: TransferContext,
    ) -> Result<bool, DebugError> {
        let dictionary = self.recorder.dictionary;
        EvidenceView::new(
            dictionary.producers(),
            dictionary.stores(),
            dictionary.planes(),
            core::slice::from_ref(record),
            0,
        )?;
        let Some(backing) = committed_write(record) else {
            return Ok(false);
        };
        let span = match backing {
            EvidenceBacking::Physical(span) => span,
            EvidenceBacking::IgnoredWrite | EvidenceBacking::Unbacked => return Ok(false),
            EvidenceBacking::Unknown => {
                self.note_gap();
                return Ok(false);
            }
        };
        let producer = record.part.event.producer;
        let kind = dictionary
            .producers()
            .binary_search_by_key(&producer, |p| p.id)
            .ok()
            .map_or(TransferKind::Unknown, |idx| {
                match dictionary.producers()[idx].kind {
                    ProducerKind::Cpu { .. } => TransferKind::CpuWrite,
                    ProducerKind::Dma => TransferKind::DmaCopy,
                    ProducerKind::Device => TransferKind::DeviceTransfer,
                }
            });
        self.observe(TransferInput {
            at: record.part.event.at,
            producer,
            kind,
            source: None,
            destination: TransferRange {
                span,
                generation,
                logical: Some(record.logical),
            },
            context: TransferContext {
                event: context.event.or(Some(record.part.event)),
                ..context
            },
        })?;
        Ok(true)
    }

    /// Commit staged transfers once over the settled exclusive interval
    /// `[S, until)`.
    ///
    /// # Errors
    /// Rejects reversed intervals, out-of-order timestamps, or observations at
    /// or past `until` without modifying any retained state.
    pub fn retain(self, until: Time) -> Result<(), DebugError> {
        self.publish(until, None)
    }

    fn publish(self, until: Time, journal: Option<&[TransferInput]>) -> Result<(), DebugError> {
        let from_cmp = self.clock.cmp(self.recorder.cut, until);
        let last_cmp = self.clock.cmp(self.cursor.last, until);
        if self.cursor.invalid
            || from_cmp.is_gt()
            || last_cmp.is_gt()
            || (last_cmp.is_eq() && self.cursor.has_events)
        {
            return Err(DebugError::InvalidTarget);
        }

        let inputs = journal.unwrap_or(&self.recorder.staged);
        let staged_len = inputs.len();
        let remaining_seqs: u128 = if self.recorder.seq_exhausted {
            0
        } else {
            u128::from(u64::MAX - self.recorder.next_seq) + 1
        };
        let admissible = usize::try_from(remaining_seqs.min(staged_len as u128)).unwrap_or(0);
        let seq_overflow_drops = (staged_len - admissible) as u64;

        let cap = self.recorder.capacity;
        let existing = self.recorder.records.len();
        let skip_staged = if existing + admissible > cap {
            let evict_total = existing + admissible - cap;
            self.recorder.counters.evicted = self
                .recorder
                .counters
                .evicted
                .saturating_add(evict_total as u64);
            if evict_total >= existing {
                self.recorder.records.clear();
                evict_total - existing
            } else {
                self.recorder.records.drain(..evict_total);
                0
            }
        } else {
            0
        };

        let base_seq = self.recorder.next_seq;
        let segment = self.recorder.segment;
        for (offset, input) in inputs[skip_staged..admissible].iter().enumerate() {
            let seq = base_seq + (skip_staged + offset) as u64;
            self.recorder.records.push(TransferRecord {
                seq,
                segment,
                at: input.at,
                producer: input.producer,
                kind: input.kind,
                source: input.source,
                destination: input.destination,
                context: input.context,
            });
        }

        if admissible > 0 {
            let last_assigned = base_seq + (admissible - 1) as u64;
            if let Some(next) = last_assigned.checked_add(1) {
                self.recorder.next_seq = next;
            } else {
                self.recorder.next_seq = u64::MAX;
                self.recorder.seq_exhausted = true;
            }
            self.recorder.counters.total_recorded = self
                .recorder
                .counters
                .total_recorded
                .saturating_add(admissible as u64);
        }

        self.recorder.counters.dropped = self
            .recorder
            .counters
            .dropped
            .saturating_add(self.cursor.dropped)
            .saturating_add(seq_overflow_drops);
        self.recorder.counters.gaps = self.recorder.counters.gaps.saturating_add(self.cursor.gaps);
        self.recorder.cut = until;
        Ok(())
    }
}

/// Zero-overhead opt-in container owning an optional [`ProvenanceRecorder`]
/// and implementing [`TransferProvenance`].
///
/// While disabled, no ring or staging buffers are allocated.
pub struct ProvenanceSlot<'a> {
    dictionary: EvidenceView<'a>,
    cut: Time,
    next_segment: u64,
    refused: bool,
    active: Option<Box<ProvenanceRecorder<'a>>>,
}

impl<'a> ProvenanceSlot<'a> {
    /// Construct a disabled provenance slot at `cut` for the given validated
    /// composition dictionary. Allocates zero heap memory.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for malformed dictionaries.
    pub fn new(view: EvidenceView<'a>, cut: Time) -> Result<Self, DebugError> {
        let dictionary = EvidenceView::new(view.producers(), view.stores(), view.planes(), &[], 0)?;
        Ok(Self {
            dictionary,
            cut,
            next_segment: 1,
            refused: false,
            active: None,
        })
    }

    /// Fast inline check for family adapters to skip all work when disabled.
    #[inline]
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.active.is_some()
    }

    /// Gate access under an active integrity policy (ADR-0005 §10).
    pub fn set_refused(&mut self, refused: bool) {
        self.refused = refused;
        if refused {
            self.active = None;
        }
    }

    /// Current cut tracked by this slot (either the active recorder's cut or
    /// the last cut reported while disabled).
    #[must_use]
    pub fn cut(&self) -> Time {
        self.active
            .as_deref()
            .map_or(self.cut, ProvenanceRecorder::cut)
    }

    /// Advance the slot's cut while disabled (a no-op if a recorder is active,
    /// because active cuts advance through [`ProvenancePass::retain`]).
    pub fn advance_disabled_cut(&mut self, cut: Time) {
        if self.active.is_none() {
            self.cut = cut;
        }
    }

    /// Begin a pass if and only if provenance capture is enabled.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when `from` does not match the
    /// active recorder's current cut.
    #[inline]
    pub fn begin<'r, T: Timebase>(
        &'r mut self,
        from: Time,
        clock: &'r T,
    ) -> Result<Option<ProvenancePass<'r, 'a, T>>, DebugError> {
        let Some(recorder) = self.active.as_deref_mut() else {
            return Ok(None);
        };
        recorder.begin(from, clock).map(Some)
    }

    /// Notify the slot of a timeline discontinuity (load, rewind, reset,
    /// reconfiguration). Advances the continuity segment if active.
    ///
    /// # Errors
    /// Returns [`DebugError::QueueFull`] if continuity segments are exhausted.
    pub fn discontinuity(&mut self, cut: Time) -> Result<(), DebugError> {
        self.cut = cut;
        if self.active.is_some() {
            let segment = self.allocate_segment()?;
            if let Some(recorder) = self.active.as_deref_mut() {
                recorder.discontinuity(segment, cut)?;
            }
        }
        Ok(())
    }

    /// Account for a retained prefix already evicted from a bounded upstream
    /// journal. Call only at publication, immediately before projecting the
    /// suffix that replaces the entire ring. No skipped event can be queried.
    pub(crate) fn account_evicted_prefix(
        &mut self,
        evicted: u64,
        suffix: usize,
    ) -> Result<(), DebugError> {
        if evicted == 0 {
            return Ok(());
        }
        let recorder = self.active.as_deref_mut().ok_or(DebugError::Unavailable)?;
        if suffix < recorder.capacity || recorder.seq_exhausted {
            return Err(DebugError::InvalidTarget);
        }
        let next = recorder
            .next_seq
            .checked_add(evicted)
            .ok_or(DebugError::QueueFull)?;
        // The entire replacement must fit before advancing the sequence.
        next.checked_add(suffix as u64 - 1)
            .ok_or(DebugError::QueueFull)?;
        recorder.next_seq = next;
        let counters = &mut recorder.counters;
        counters.total_recorded = counters.total_recorded.saturating_add(evicted);
        counters.evicted = counters.evicted.saturating_add(evicted);
        Ok(())
    }

    /// Borrow the active recorder if enabled.
    #[must_use]
    pub fn recorder(&self) -> Option<&ProvenanceRecorder<'a>> {
        self.active.as_deref()
    }

    fn allocate_segment(&mut self) -> Result<ContinuitySegment, DebugError> {
        let segment = ContinuitySegment(self.next_segment);
        self.next_segment = self
            .next_segment
            .checked_add(1)
            .ok_or(DebugError::QueueFull)?;
        Ok(segment)
    }
}

impl TransferProvenance for ProvenanceSlot<'_> {
    fn config(&self) -> Option<ProvenanceConfig> {
        self.active.as_deref().map(ProvenanceRecorder::config)
    }

    fn set_config(&mut self, config: Option<ProvenanceConfig>) -> Result<(), DebugError> {
        if self.refused {
            return Err(DebugError::Refused);
        }
        self.cut = self.cut();
        let Some(config) = config else {
            self.active = None;
            return Ok(());
        };
        if !config.is_valid() {
            return Err(DebugError::InvalidTarget);
        }
        let segment = self.allocate_segment()?;
        let recorder = ProvenanceRecorder::new(self.dictionary, segment, self.cut, config)?;
        self.active = Some(Box::new(recorder));
        Ok(())
    }

    fn clear(&mut self) -> Result<(), DebugError> {
        if self.refused {
            return Err(DebugError::Refused);
        }
        let cut = self.cut();
        if self.active.is_none() {
            return Err(DebugError::Unavailable);
        }
        let segment = self.allocate_segment()?;
        if let Some(recorder) = self.active.as_deref_mut() {
            recorder.discontinuity(segment, cut)?;
        }
        Ok(())
    }

    fn view(&self) -> Result<ProvenanceView<'_>, DebugError> {
        if self.refused {
            return Err(DebugError::Refused);
        }
        self.active
            .as_deref()
            .ok_or(DebugError::Unavailable)?
            .view()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::num::NonZeroU8;
    use top_host_api::{
        AddressSpace, SourceId,
        evidence::{
            CycleKind, CycleRole, CycleStatus, EvidenceKey, EvidenceKind, EvidencePart,
            EvidencePlane, ProducerDescriptor, ProducerId, Size, StoreDescriptor, StoreId,
        },
        provenance::ChainStopReason,
    };
    use top_time::{DomainTimebase, Epoch};

    const CPU: ProducerId = ProducerId(7);
    const DMA: ProducerId = ProducerId(30);
    const DEV: ProducerId = ProducerId(40);
    const ROM: StoreId = StoreId(1);
    const WRAM: StoreId = StoreId(2);
    const VRAM: StoreId = StoreId(3);
    const SEG: ContinuitySegment = ContinuitySegment(1);
    const CLOCK: DomainTimebase = DomainTimebase::new(Epoch::NTSC_CD);

    const PRODUCERS: [ProducerDescriptor; 3] = [
        ProducerDescriptor {
            id: CPU,
            name: "cpu",
            kind: ProducerKind::Cpu { isa: "test16" },
            source: Some(SourceId(1)),
            space: AddressSpace(0),
            unit: NonZeroU8::MIN,
        },
        ProducerDescriptor {
            id: DMA,
            name: "dma",
            kind: ProducerKind::Dma,
            source: None,
            space: AddressSpace(1),
            unit: NonZeroU8::new(2).unwrap(),
        },
        ProducerDescriptor {
            id: DEV,
            name: "cd_decoder",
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

    fn dict() -> EvidenceView<'static> {
        EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &[], 0).unwrap()
    }

    const fn generation(segment: ContinuitySegment, ordinal: u64) -> GenerationId {
        GenerationId { segment, ordinal }
    }

    fn transfer(
        at: u64,
        producer: ProducerId,
        kind: TransferKind,
        source: Option<(StoreId, u64, u64, Option<GenerationId>)>,
        dest: (StoreId, u64, u64, Option<GenerationId>),
        pc: Option<u64>,
    ) -> TransferInput {
        TransferInput {
            at: Time::md(at),
            producer,
            kind,
            source: source.map(|(store, start, end, generation)| TransferRange {
                span: PhysicalSpan { store, start, end },
                generation,
                logical: Some(start),
            }),
            destination: TransferRange {
                span: PhysicalSpan {
                    store: dest.0,
                    start: dest.1,
                    end: dest.2,
                },
                generation: dest.3,
                logical: Some(dest.1),
            },
            context: TransferContext {
                pc,
                ..TransferContext::default()
            },
        }
    }

    #[test]
    fn ordered_multi_hop_chain_and_generation_lookup() {
        let mut recorder =
            ProvenanceRecorder::new(dict(), SEG, Time::md(0), ProvenanceConfig { capacity: 16 })
                .unwrap();

        let mut pass = recorder.begin(Time::md(0), &CLOCK).unwrap();
        // Hop 2: DMA copies ROM [0x100, 0x120) -> WRAM [0x200, 0x220) gen 1
        pass.observe(transfer(
            10,
            DMA,
            TransferKind::DmaCopy,
            Some((ROM, 0x100, 0x120, Some(generation(SEG, 1)))),
            (WRAM, 0x200, 0x220, Some(generation(SEG, 2))),
            None,
        ))
        .unwrap();
        // Hop 1: CPU copies WRAM [0x208, 0x210) gen 2 -> VRAM [0x40, 0x48) gen 3
        pass.observe(transfer(
            20,
            CPU,
            TransferKind::CpuWrite,
            Some((WRAM, 0x208, 0x210, Some(generation(SEG, 2)))),
            (VRAM, 0x40, 0x48, Some(generation(SEG, 3))),
            Some(0x1234),
        ))
        .unwrap();
        // Overwrite VRAM [0x40, 0x44) with a later generation 4 (no source)
        pass.observe(transfer(
            30,
            CPU,
            TransferKind::CpuWrite,
            None,
            (VRAM, 0x40, 0x44, Some(generation(SEG, 4))),
            Some(0x1238),
        ))
        .unwrap();
        pass.retain(Time::md(40)).unwrap();

        // Lookup for VRAM [0x42, 0x44) at generation 3 still finds seq 1 and traces to ROM!
        let chain = recorder
            .trace_chain(
                PhysicalSpan {
                    store: VRAM,
                    start: 0x42,
                    end: 0x44,
                },
                Some(generation(SEG, 3)),
                8,
            )
            .unwrap();
        assert_eq!(chain.stop, ChainStopReason::OriginNotWritten);
        assert_eq!(chain.hops.len(), 2);
        assert_eq!(chain.hops[0].record.seq, 1);
        assert_eq!(chain.hops[1].record.seq, 0);
        assert_eq!(
            chain.hops[1].queried,
            PhysicalSpan {
                store: WRAM,
                start: 0x20a,
                end: 0x20c,
            }
        );

        // Unqualified latest writer at VRAM [0x42, 0x44) returns seq 2 (gen 4).
        let latest = recorder
            .latest_writer(
                PhysicalSpan {
                    store: VRAM,
                    start: 0x42,
                    end: 0x44,
                },
                None,
                None,
            )
            .unwrap()
            .unwrap();
        assert_eq!(latest.seq, 2);
        assert_eq!(latest.context.pc, Some(0x1238));
    }

    #[test]
    fn ring_eviction_and_pass_overflow_account_loss_deterministically() {
        let mut recorder =
            ProvenanceRecorder::new(dict(), SEG, Time::md(0), ProvenanceConfig { capacity: 3 })
                .unwrap();

        // First pass: 5 transfers into a capacity-3 ring -> retains seq 2, 3, 4; evicted = 2.
        let mut pass = recorder.begin(Time::md(0), &CLOCK).unwrap();
        for i in 0..5u64 {
            pass.observe(transfer(
                i,
                CPU,
                TransferKind::CpuWrite,
                None,
                (WRAM, i * 2, i * 2 + 2, None),
                Some(0x100 + i),
            ))
            .unwrap();
        }
        pass.retain(Time::md(10)).unwrap();

        assert_eq!(
            recorder.records().iter().map(|r| r.seq).collect::<Vec<_>>(),
            alloc::vec![2, 3, 4]
        );
        assert_eq!(recorder.counters().total_recorded, 5);
        assert_eq!(recorder.counters().evicted, 2);
        assert_eq!(recorder.counters().dropped, 0);

        // Second pass overflows MAX_PASS_TRANSFERS by 4 entries.
        let mut pass = recorder.begin(Time::md(10), &CLOCK).unwrap();
        for i in 0..(ProvenanceRecorder::MAX_PASS_TRANSFERS + 4) {
            pass.observe(transfer(
                10 + i as u64,
                CPU,
                TransferKind::CpuWrite,
                None,
                (WRAM, 0, 2, None),
                None,
            ))
            .unwrap();
        }
        pass.retain(Time::md(1000)).unwrap();
        assert_eq!(recorder.records().len(), 3);
        assert_eq!(recorder.counters().dropped, 4);
        assert_eq!(
            recorder.counters().total_recorded,
            5 + ProvenanceRecorder::MAX_PASS_TRANSFERS as u64
        );
        assert_eq!(
            recorder.counters().evicted,
            2 + ProvenanceRecorder::MAX_PASS_TRANSFERS as u64
        );
    }

    #[test]
    fn adr0013_rewind_withdrawal_and_replay_parity() {
        let mut direct =
            ProvenanceRecorder::new(dict(), SEG, Time::md(0), ProvenanceConfig { capacity: 8 })
                .unwrap();
        let mut replayed =
            ProvenanceRecorder::new(dict(), SEG, Time::md(0), ProvenanceConfig { capacity: 8 })
                .unwrap();

        let t0 = transfer(
            5,
            DMA,
            TransferKind::DmaCopy,
            Some((ROM, 0, 8, None)),
            (WRAM, 0, 8, None),
            None,
        );
        let t1 = transfer(
            12,
            CPU,
            TransferKind::CpuWrite,
            Some((WRAM, 0, 4, None)),
            (VRAM, 0, 4, None),
            Some(0x200),
        );
        let speculative = transfer(
            18,
            CPU,
            TransferKind::CpuWrite,
            None,
            (VRAM, 4, 8, None),
            Some(0x204),
        );

        // Direct retained pass over [0, 15).
        let mut pass = direct.begin(Time::md(0), &CLOCK).unwrap();
        pass.observe(t0).unwrap();
        pass.observe(t1).unwrap();
        pass.retain(Time::md(15)).unwrap();

        // Discovery pass: observes t0, t1, plus speculative event & gap past cut 15, then rewinds
        // to mark after t1 (simulating cut discovery rollback) and drops a completely aborted pass
        // before replaying cleanly to 15.
        {
            let mut aborted = replayed.begin(Time::md(0), &CLOCK).unwrap();
            aborted.observe(t0).unwrap();
            aborted.observe(speculative).unwrap();
            aborted.note_gap();
            // Dropped without retain -> must leave replayed untouched.
        }
        assert!(replayed.records().is_empty());
        assert_eq!(replayed.counters().gaps, 0);
        assert_eq!(replayed.cut(), Time::md(0));

        let mut pass = replayed.begin(Time::md(0), &CLOCK).unwrap();
        let mark_s = pass.mark();
        pass.observe(t0).unwrap();
        pass.observe(t1).unwrap();
        let mark_t = pass.mark();
        pass.observe(speculative).unwrap();
        pass.note_gap();
        // Rewind to T withdraws speculative transfer and gap.
        pass.rewind(&mark_t);
        // Disposable equality check: rewind to S and replay t0, t1.
        pass.rewind(&mark_s);
        pass.observe(t0).unwrap();
        pass.observe(t1).unwrap();
        pass.retain(Time::md(15)).unwrap();

        assert_eq!(direct.records(), replayed.records());
        assert_eq!(direct.counters(), replayed.counters());
        assert_eq!(direct.cut(), replayed.cut());

        // Exclusive boundary check: an observation at `until` (15) must be rejected without mutating state.
        let mut bad = replayed.begin(Time::md(15), &CLOCK).unwrap();
        bad.observe(transfer(
            15,
            CPU,
            TransferKind::CpuWrite,
            None,
            (WRAM, 0, 2, None),
            None,
        ))
        .unwrap();
        assert_eq!(bad.retain(Time::md(15)), Err(DebugError::InvalidTarget));
        assert_eq!(replayed.records().len(), 2);
        assert_eq!(replayed.cut(), Time::md(15));
    }

    fn evidence_cycle(edge: u64, kind: CycleKind, backing: EvidenceBacking) -> EvidenceRecord {
        EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    producer: CPU,
                    at: Time::md(edge),
                    ordinal: 0,
                },
                byte: 0,
            },
            logical: 0x100,
            kind: EvidenceKind::Cycle {
                kind,
                status: CycleStatus::Ok,
                role: CycleRole::Data,
            },
            backing,
            size: Size::Word,
            data: 0x1234,
        }
    }

    #[test]
    fn evidence_write_projection_and_slot_lifecycle() {
        let mut slot = ProvenanceSlot::new(dict(), Time::md(0)).unwrap();
        assert!(!slot.is_enabled());
        assert_eq!(slot.view().unwrap_err(), DebugError::Unavailable);
        assert_eq!(slot.clear(), Err(DebugError::Unavailable));
        assert!(slot.begin(Time::md(0), &CLOCK).unwrap().is_none());

        slot.advance_disabled_cut(Time::md(10));
        slot.set_config(Some(ProvenanceConfig { capacity: 8 }))
            .unwrap();
        assert!(slot.is_enabled());
        assert_eq!(slot.cut(), Time::md(10));

        let span = EvidenceBacking::Physical(PhysicalSpan {
            store: WRAM,
            start: 0x10,
            end: 0x12,
        });
        let read_row = evidence_cycle(11, CycleKind::Read, span);
        let write_row = evidence_cycle(12, CycleKind::Write, span);
        let ignored_row = evidence_cycle(13, CycleKind::Write, EvidenceBacking::IgnoredWrite);
        let unknown_row = evidence_cycle(14, CycleKind::Write, EvidenceBacking::Unknown);

        let mut pass = slot.begin(Time::md(10), &CLOCK).unwrap().unwrap();
        assert!(
            !pass
                .record_evidence_write(&read_row, None, TransferContext::default())
                .unwrap()
        );
        assert!(
            pass.record_evidence_write(
                &write_row,
                None,
                TransferContext {
                    pc: Some(0x500),
                    ..TransferContext::default()
                },
            )
            .unwrap()
        );
        assert!(
            !pass
                .record_evidence_write(&ignored_row, None, TransferContext::default())
                .unwrap()
        );
        assert!(
            !pass
                .record_evidence_write(&unknown_row, None, TransferContext::default())
                .unwrap()
        );
        pass.retain(Time::md(20)).unwrap();

        let view = slot.view().unwrap();
        assert_eq!(view.records().len(), 1);
        assert_eq!(view.records()[0].kind, TransferKind::CpuWrite);
        assert_eq!(view.records()[0].context.pc, Some(0x500));
        assert_eq!(view.counters().gaps, 1);

        // Clear advances continuity segment and empties retained records.
        let old_segment = view.segment();
        slot.clear().unwrap();
        let cleared = slot.view().unwrap();
        assert!(cleared.segment() > old_segment);
        assert!(cleared.records().is_empty());
        assert_eq!(cleared.counters().gaps, 0);

        // Integrity refusal drops active capture and blocks further mutations/views.
        slot.set_refused(true);
        assert!(!slot.is_enabled());
        assert_eq!(slot.view().unwrap_err(), DebugError::Refused);
        assert_eq!(
            slot.set_config(Some(ProvenanceConfig::default())),
            Err(DebugError::Refused)
        );
    }

    #[test]
    fn sequence_exhaustion_drops_without_wrapping() {
        let mut recorder =
            ProvenanceRecorder::new(dict(), SEG, Time::md(0), ProvenanceConfig { capacity: 4 })
                .unwrap();
        recorder.next_seq = u64::MAX - 1;

        let mut pass = recorder.begin(Time::md(0), &CLOCK).unwrap();
        for i in 0..4u64 {
            pass.observe(transfer(
                i,
                CPU,
                TransferKind::CpuWrite,
                None,
                (WRAM, 0, 2, None),
                None,
            ))
            .unwrap();
        }
        pass.retain(Time::md(10)).unwrap();

        assert_eq!(
            recorder.records().iter().map(|r| r.seq).collect::<Vec<_>>(),
            alloc::vec![u64::MAX - 1, u64::MAX]
        );
        assert_eq!(recorder.counters().total_recorded, 2);
        assert_eq!(recorder.counters().dropped, 2);
        assert!(recorder.seq_exhausted);
    }
}

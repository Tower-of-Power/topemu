// SPDX-License-Identifier: MPL-2.0
//! Bounded observation journal. Capture off leaves this value absent, so Play
//! does not consult it. Records live in one pre-reserved buffer; publication
//! swaps that view into a mailbox the UI can take under a short lock.

use alloc::{boxed::Box, collections::VecDeque, vec::Vec};
use top_host_api::Time;
use top_host_api::observe::{
    AdmissionError, CAPS, COMPLETE_FIELDS, CapturePlan, CapturedBytes, CategoryMask, Discontinuity,
    FIELD_SLOTS, JOURNAL_BYTES, LOSS_CATEGORIES, ObservationMailbox, ObservationPacket,
    ObservationRecord, PacketHeader, Phase, SCHEMA, SOURCES, SemanticKey, Stage, SuffixGap,
    category_of, claim_index, claim_name, domain_tag,
};

use top_host_api::observe::Context;
pub use top_host_api::observe::ObservationFact;

mod capture;
pub(crate) use capture::CaptureJournal;
use capture::Instruction;
use top_host_api::observe::semantic_key as key;
use top_probe::rules::Correlations;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admit {
    Stored,
    /// The same semantic key was already admitted. Forwarding keeps it.
    Forwarded,
    /// Outside the capture plan or retained coverage. Not loss.
    Excluded,
    /// The payload cap dropped this record. Its key is still the gap boundary.
    Dropped,
    Inactive,
}

/// Watermark of one private pass (schema §4): the journal is append-only
/// between marks, so a mark is only the record/omission lengths, the field
/// table and the small counters. Fixed-size, allocated by value, and the
/// same mark can be rewound to repeatedly.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools)] // The mark copies the journal's independent flags.
pub struct ObservationMark {
    position: JournalPosition,
    epoch: u64,
    generation: u64,
    revision: u64,
    published: Option<(u64, JournalPosition)>,
    unknown_before: bool,
    speculative: bool,
    discontinuity: Option<Discontinuity>,
    active: bool,
}

/// Private prediction temporarily installs its own rollback watermark.
pub struct PredictionMark {
    entry: ObservationMark,
    previous_mark: Option<ObservationMark>,
    pinned: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ObservationView<'a> {
    pub active: bool,
    pub session: u64,
    pub epoch: u64,
    pub generation: u64,
    pub revision: u64,
    pub unknown_before: bool,
    /// Number of records to reserve in a recycled handoff buffer.
    pub packet_capacity: usize,
    pub latest: Option<&'a ObservationPacket>,
    pub frozen: Option<&'a ObservationPacket>,
}

#[derive(Clone, Debug)]
struct Stored {
    key: SemanticKey,
    claim: u8,
    kind: u16,
    phase: Phase,
    initiator: u16,
    receiver: u16,
    field_id: u64,
    context: Context,
    instruction: CapturedBytes,
    peek: CapturedBytes,
}

impl Stored {
    fn to_record(&self) -> ObservationRecord {
        ObservationRecord {
            claim: claim_name(self.claim).unwrap_or(""),
            kind: self.kind,
            phase: self.phase,
            source: self.key.source,
            initiator: none_if_max(self.initiator),
            receiver: none_if_max(self.receiver),
            at: self
                .key
                .at()
                .expect("journal keys come from typed observations"),
            key: self.key,
            field_id: self.field_id,
            context: self.context,
            instruction: self.instruction,
            peek: self.peek,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct FieldSlot {
    id: u64,
    partial: bool,
    start: Time,
    end: Time,
    /// Omissions the exact arena could not record.
    overflow: Option<Overflow>,
    /// Earliest omitted key in this field (its suffix-gap boundary).
    boundary: Option<SemanticKey>,
}

impl FieldSlot {
    fn open(id: u64, start: Time) -> Self {
        Self {
            id,
            partial: true,
            start,
            end: start,
            overflow: None,
            boundary: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Loss {
    gap: SuffixGap,
    category: [u64; LOSS_CATEGORIES],
    source: [u64; SOURCES.len()],
}

/// Append cursors and mutable field state for one pass. Each exact loss
/// counter is derived from the entries below the omission cursor.
#[derive(Clone, Copy, Debug)]
struct JournalPosition {
    cpu: [Instruction; 2],
    correlations: Correlations,
    fields: [FieldSlot; FIELD_SLOTS],
    field_len: usize,
    max_key: Option<SemanticKey>,
    records_len: usize,
    omitted_len: usize,
    retired_loss: Loss,
    coverage_start: Time,
    evicted: bool,
}

// Two CPU beats and their side effects, host /HL, one raster dot, line
// drives and CPU decisions fit on one reset edge (schema §7).
const RESET_SLOTS: usize = 32;
const SLOT_BYTES: usize = if size_of::<Stored>() > size_of::<ObservationRecord>() {
    size_of::<Stored>()
} else {
    size_of::<ObservationRecord>()
} + OMISSION_BYTES
    + size_of::<SemanticKey>();

/// A distinct loss inside the exact omission arena.
#[derive(Clone, Copy, Debug)]
struct Omitted {
    key: SemanticKey,
    kind: u16,
    field_id: u64,
}

const OMISSION_BYTES: usize = core::mem::size_of::<Omitted>();

/// Once the exact arena fills, keep the extent of the untracked loss. Two
/// individual endpoints still split exactly. With untracked interior keys a
/// split must conservatively keep the intersecting suffix closed on each side.
#[derive(Clone, Copy, Debug)]
struct Overflow {
    first: SemanticKey,
    last: SemanticKey,
    first_kind: Option<u16>,
    last_kind: Option<u16>,
    interior: bool,
}

impl Overflow {
    fn include(&mut self, key: SemanticKey, kind: u16) {
        self.interior |= self.first != self.last && key != self.first && key != self.last;
        if key <= self.first {
            self.first = key;
            self.first_kind = Some(kind);
        }
        if key >= self.last {
            self.last = key;
            self.last_kind = Some(kind);
        }
    }

    fn single(key: SemanticKey, kind: Option<u16>) -> Self {
        Self {
            first: key,
            last: key,
            first_kind: kind,
            last_kind: kind,
            interior: false,
        }
    }

    fn split(self, cut: Time) -> (Option<Self>, Option<Self>) {
        if self.last.edge < cut.edge {
            return (Some(self), None);
        }
        if self.first.edge >= cut.edge {
            return (None, Some(self));
        }
        if !self.interior {
            return (
                Some(Self::single(self.first, self.first_kind)),
                Some(Self::single(self.last, self.last_kind)),
            );
        }
        // Only bounds survive this degree of saturation. These are private
        // admission bounds, never published as observed hardware event IDs.
        let floor = SemanticKey {
            domain: domain_tag(cut.domain),
            edge: cut.edge,
            stage: Stage::Sample,
            application_order: 0,
            source: 0,
            slot: 0,
            subevent: 0,
        };
        let ceiling = SemanticKey {
            edge: cut.edge - 1,
            stage: Stage::CpuDecision,
            application_order: u8::MAX,
            source: u16::MAX,
            slot: u16::MAX,
            subevent: u32::MAX,
            ..floor
        };
        (
            Some(Self {
                last: ceiling,
                last_kind: None,
                ..self
            }),
            Some(Self {
                first: floor,
                first_kind: None,
                ..self
            }),
        )
    }
}

#[allow(clippy::struct_excessive_bools)] // Capture flags are independent journal state.
pub struct Observation {
    cpu: [Instruction; 2],
    correlations: Correlations,
    max_key: Option<SemanticKey>,
    reset_edge: Option<Box<Self>>,
    budget: usize,
    record_bytes: usize,
    session: u64,
    epoch: u64,
    generation: u64,
    revision: u64,
    categories: CategoryMask,
    records: Vec<Stored>,
    fields: [FieldSlot; FIELD_SLOTS],
    field_len: usize,
    retired_loss: Loss,
    coverage_start: Time,
    evicted: bool,
    unknown_before: bool,
    pinned: bool,
    speculative: bool,
    discontinuity: Option<Discontinuity>,
    active: bool,
    slots: usize,
    /// Exact omission ticks inside the accounted arena (schema §5).
    /// Append-only between marks; also the dedup set for dropped keys.
    omitted: Vec<Omitted>,
    /// Recent retired keys distinguish known forwardings from new arrivals
    /// outside coverage. Eviction only updates this before a pass is pinned.
    retired_keys: VecDeque<SemanticKey>,
    mark: Option<ObservationMark>,
    published: Option<(u64, JournalPosition)>,
    mailbox: ObservationMailbox,
}

impl Observation {
    /// Reserve the payload and the two handoff buffers before any record arrives.
    ///
    /// # Errors
    /// Refuses an unsupported plan, or a reservation the allocator cannot make.
    /// Either refusal leaves the caller with no journal.
    pub fn try_new(
        session: u64,
        plan: CapturePlan,
        budget: usize,
        at: Time,
    ) -> Result<Self, AdmissionError> {
        if !plan.supported() {
            return Err(AdmissionError::Unsupported);
        }
        if budget > JOURNAL_BYTES {
            return Err(AdmissionError::Exhausted);
        }
        // A scheduled reset may share an edge with a breakpoint. Reserve a
        // small second arena inside the same byte budget so either epoch can
        // be selected without allocating or overwriting the old one.
        let total = budget / SLOT_BYTES;
        let edge_slots = (total / 2).min(RESET_SLOTS);
        let slots = if total < 2 * RESET_SLOTS {
            edge_slots
        } else {
            total - edge_slots
        };
        let mut journal = Self::reserve(session, plan, budget, at, slots, true)?;
        journal.reset_edge = Some(Box::new(Self::reserve(
            session, plan, budget, at, edge_slots, false,
        )?));
        Ok(journal)
    }

    fn reserve(
        session: u64,
        plan: CapturePlan,
        budget: usize,
        at: Time,
        slots: usize,
        publish: bool,
    ) -> Result<Self, AdmissionError> {
        let record_bytes = core::mem::size_of::<Stored>();
        let mut retired_keys = VecDeque::new();
        retired_keys
            .try_reserve_exact(slots)
            .map_err(|_| AdmissionError::Exhausted)?;
        let mut records = Vec::new();
        if records.try_reserve_exact(slots).is_err() {
            return Err(AdmissionError::Exhausted);
        }
        let mut omitted = Vec::new();
        if omitted.try_reserve_exact(slots).is_err() {
            return Err(AdmissionError::Exhausted);
        }
        let mailbox = ObservationMailbox::try_with_capacity(if publish { slots } else { 0 })?;
        let mut journal = Self {
            cpu: Default::default(),
            correlations: Correlations::default(),
            max_key: None,
            reset_edge: None,
            budget,
            record_bytes,
            session,
            epoch: 1,
            generation: 1,
            revision: 0,
            categories: plan.categories,
            records,
            fields: [FieldSlot::open(0, Time::md(0)); FIELD_SLOTS],
            field_len: 0,
            retired_loss: Loss::default(),
            coverage_start: Time::md(0),
            evicted: false,
            unknown_before: false,
            pinned: false,
            speculative: false,
            discontinuity: None,
            active: true,
            slots,
            omitted,
            retired_keys,
            mark: None,
            published: None,
            mailbox,
        };
        journal.coverage_start = at;
        journal.open_partial(0, at);
        Ok(journal)
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    #[must_use]
    pub const fn record_bytes(&self) -> usize {
        self.record_bytes
    }

    #[must_use]
    pub const fn caps_match_schema(&self) -> bool {
        self.budget <= JOURNAL_BYTES && CAPS.schema == SCHEMA
    }

    #[must_use]
    pub fn view(&self) -> ObservationView<'_> {
        ObservationView {
            active: self.active,
            session: self.session,
            epoch: self.epoch,
            generation: self.generation,
            revision: self.revision,
            unknown_before: self.unknown_before,
            packet_capacity: self.slots,
            latest: self
                .mailbox
                .latest()
                .filter(|packet| packet.header.revision > 0),
            frozen: self
                .mailbox
                .frozen()
                .filter(|packet| packet.header.historical),
        }
    }

    /// Swap the latest packet into a caller-owned recycled buffer for the
    /// runtime handoff. No records are copied; Play never calls it.
    /// Returns false unless its capacity matches the journal reservation.
    pub fn swap_latest_into(&mut self, recycled: &mut ObservationPacket) -> bool {
        if recycled.records.capacity() != self.slots {
            return false;
        }
        self.mailbox.take_latest_into(recycled);
        true
    }

    pub fn admit(&mut self, fact: ObservationFact) -> Admit {
        if !self.active {
            return Admit::Inactive;
        }
        // A field and its loss suffix use one timebase (§3).
        if fact.at.domain != self.coverage_start.domain {
            return Admit::Excluded;
        }
        let key = key(&fact);
        if self.evicted && key.edge < self.coverage_start.edge {
            return if self.retired_keys.contains(&key) {
                Admit::Forwarded
            } else {
                Admit::Excluded
            };
        }
        // Most facts arrive in semantic order. Only ties that arrive in
        // reverse order, late CPU boundaries and forwarding need a lookup.
        if self.max_key.is_some_and(|max| key <= max)
            && (self.records.iter().any(|record| record.key == key)
                || self.omitted.iter().any(|omitted| omitted.key == key))
        {
            return Admit::Forwarded;
        }
        let Some(category) = category_of(fact.kind) else {
            return Admit::Excluded;
        };
        if !self.categories.contains(category) {
            return Admit::Excluded;
        }
        let Some(claim) = claim_index(fact.claim) else {
            return Admit::Excluded;
        };
        let rejects = self.gap_rejects(key);
        if !self.pinned {
            // Reserve room at pass entry, before taking its checkpoint. Once
            // admission starts, cancellation must be able to restore every
            // retained record, even if the UI has already taken its packet.
            let mut retired = false;
            while !rejects && self.records.len() >= self.slots && self.evict_oldest_complete() {
                retired = true;
            }
            if let Some((cut, _)) = self.published.filter(|_| retired) {
                self.save_published_cut(cut);
            }
            if retired && key.edge < self.coverage_start.edge {
                return Admit::Excluded;
            }
            self.pinned = true;
        }
        self.max_key = Some(self.max_key.map_or(key, |previous| previous.max(key)));
        if rejects || (self.records.len() >= self.slots && !self.displace_newest(key)) {
            self.note_omit(key, fact.kind);
            return Admit::Dropped;
        }
        let field_id = self.partial_id().unwrap_or(0);
        let stored = Stored {
            key,
            claim,
            kind: fact.kind,
            phase: fact.phase,
            initiator: fact.initiator.unwrap_or(u16::MAX),
            receiver: fact.receiver.unwrap_or(u16::MAX),
            field_id,
            context: fact.context,
            instruction: fact.instruction,
            peek: fact.peek,
        };
        // Append-only in admission order; semantic ordering is applied at
        // publication. Watermark truncation is exact (schema §4).
        debug_assert!(self.records.len() < self.slots, "record arena overflow");
        self.records.push(stored);
        Admit::Stored
    }

    /// Recovery pins the current arena. Reclaim a full completed field
    /// before the first checkpoint of a real capture interval.
    fn capture_mark(&mut self) -> ObservationMark {
        if !self.pinned
            && self
                .partial_mut()
                .is_some_and(|field| field.boundary.is_none())
        {
            let mut retired = false;
            while self.records.len() >= self.slots && self.evict_oldest_complete() {
                retired = true;
            }
            if retired && let Some((cut, _)) = self.published {
                self.save_published_cut(cut);
            }
        }
        self.mark()
    }

    pub fn mark(&mut self) -> ObservationMark {
        self.pinned = true;
        let mark = ObservationMark {
            position: self.position(),
            epoch: self.epoch,
            generation: self.generation,
            revision: self.revision,
            published: self.published,
            unknown_before: self.unknown_before,
            speculative: self.speculative,
            discontinuity: self.discontinuity,
            active: self.active,
        };
        self.mark = Some(mark.clone());
        mark
    }

    /// Drop the mark. The retained prefix stays; eviction may run again.
    pub fn commit(&mut self) {
        self.pinned = false;
        self.mark = None;
    }

    /// Truncate back to the watermark. Repeatable: the mark and its pin
    /// persist until [`Self::commit`], so the same mark can be rewound to
    /// repeatedly under pressure (schema §4).
    pub fn rewind(&mut self, mark: &ObservationMark) {
        self.restore_position(&mark.position);
        self.epoch = mark.epoch;
        self.generation = mark.generation;
        self.revision = mark.revision;
        self.published = mark.published;
        self.unknown_before = mark.unknown_before;
        // The mark and pin persist; only commit releases them.
        self.pinned = true;
        self.mark = Some(mark.clone());
        self.speculative = mark.speculative;
        self.discontinuity = mark.discontinuity;
        self.active = mark.active;
    }

    /// Run-ahead and any other private pass: remember the journal, then publish nothing.
    pub fn suspend_prediction(&mut self) -> PredictionMark {
        let previous_mark = self.mark.take();
        let pinned = self.pinned;
        let entry = self.mark();
        self.speculative = true;
        PredictionMark {
            entry,
            previous_mark,
            pinned,
        }
    }

    pub fn restore_prediction(&mut self, mark: &PredictionMark) {
        self.rewind(&mark.entry);
        self.mark.clone_from(&mark.previous_mark);
        self.pinned = mark.pinned;
    }

    /// Cancel to the active mark, or to the retained side of the last cut.
    /// Both restore the arena cursors, field boundaries and loss state.
    pub fn cancel_provisional(&mut self) {
        if let Some(mark) = self.mark.take() {
            self.rewind(&mark);
            return;
        }
        self.pinned = false;
        let Some((until, snapshot)) = self.published else {
            self.records.clear();
            self.omitted.clear();
            if let Some(field) = self.partial_mut() {
                field.overflow = None;
                field.boundary = None;
            }
            return;
        };
        self.restore_position(&snapshot);
        self.records.retain(|record| record.key.edge < until);
        self.omitted.retain(|omitted| omitted.key.edge < until);
        self.save_published_cut(until);
    }

    pub fn on_user_load(&mut self, at: Time) {
        if !self.active {
            return;
        }
        self.begin_epoch(Discontinuity::Load);
        self.records.clear();
        self.omitted.clear();
        self.field_len = 0;
        self.unknown_before = true;
        self.evicted = false;
        self.coverage_start = at;
        self.open_partial(0, at);
        self.mailbox.clear_latest();
        self.mailbox.mark_historical();
    }

    /// §4: drop the discarded future entirely and restart incomplete
    /// coverage at the restored cut. Old receipts survive only in an
    /// explicitly frozen historical packet, never under the new epoch.
    pub fn on_user_rewind(&mut self, cut: Time) {
        if !self.active {
            return;
        }
        self.begin_epoch(Discontinuity::Rewind);
        self.records.clear();
        self.omitted.clear();
        self.field_len = 0;
        self.unknown_before = true;
        self.evicted = false;
        self.coverage_start = cut;
        self.open_partial(0, cut);
        self.publish(cut, true);
        self.mailbox.mark_historical();
    }

    /// The caller executes only the scheduled reset edge. A stop on the
    /// exclusive edge can still cancel it. Stage its facts until the core
    /// reports which side of that edge it actually retained.
    pub(crate) fn run_reset_edge<R>(
        &mut self,
        at: Time,
        count: usize,
        run: impl FnOnce(&mut Self) -> (Time, R),
    ) -> R {
        let mut edge = self.reset_edge.take().expect("reserved reset edge");
        edge.categories = self.categories;
        edge.on_reset_at(at);
        let (cut, result) = run(&mut edge);
        if cut.edge > at.edge {
            for _ in 0..count {
                self.on_reset_at(at);
            }
            self.cpu = edge.cpu;
            self.correlations = edge.correlations;
            self.max_key = edge.max_key;
            self.fields[0] = edge.fields[0];
            self.records.append(&mut edge.records);
            self.omitted.append(&mut edge.omitted);
        }
        self.reset_edge = Some(edge);
        result
    }

    pub fn on_reset(&mut self, cut: Time) {
        if !self.active {
            return;
        }
        self.on_reset_at(cut);
        self.publish(cut, true);
        self.mailbox.mark_historical();
    }

    /// Epoch for a reset that executed mid-run. The caller's retained
    /// publication in the same call carries the discontinuity.
    pub fn on_reset_at(&mut self, cut: Time) {
        if !self.active {
            return;
        }
        self.begin_epoch(Discontinuity::Reset);
        self.records.clear();
        self.omitted.clear();
        self.field_len = 0;
        self.unknown_before = false;
        self.evicted = false;
        self.coverage_start = cut;
        self.open_partial(0, cut);
        self.mailbox.mark_historical();
    }

    /// Publish the retained prefix `[previous, cut)`. An effect at `cut`
    /// stays pending. Field ids are epoch-local and owned by the journal.
    pub fn on_retained_return(&mut self, cut: Time, partial: bool) {
        if !self.active || self.speculative {
            return;
        }
        // Even a zero-length (equal-cut) return releases the pin (§4).
        self.commit();
        if self.published.is_some_and(|(until, _)| cut.edge <= until) {
            return;
        }
        if !partial {
            self.finish_field(cut);
        }
        self.publish(cut, partial);
    }

    fn finish_field(&mut self, cut: Time) {
        let field = self
            .partial_mut()
            .expect("active journal has an open field");
        let next = field.id.wrapping_add(1);
        field.partial = false;
        field.end = cut;
        let (sealed, pending) = field.overflow.map_or((None, None), |span| span.split(cut));
        field.overflow = sealed;
        field.boundary = field.boundary.filter(|key| key.edge < cut.edge);
        let mut boundary = pending.map(|span| span.first);
        for omitted in &mut self.omitted {
            if omitted.key.edge >= cut.edge {
                omitted.field_id = next;
                boundary = Some(boundary.map_or(omitted.key, |old| old.min(omitted.key)));
            }
        }
        for record in &mut self.records {
            if record.key.edge >= cut.edge {
                record.field_id = next;
            }
        }
        if self.complete_count() > COMPLETE_FIELDS {
            self.evict_oldest_complete();
        }
        self.open_partial(next, cut);
        let field = self.partial_mut().expect("new field is open");
        field.boundary = boundary;
        field.overflow = pending;
    }

    pub fn detach(&mut self, cut: Time) {
        if !self.active {
            return;
        }
        self.discontinuity = Some(Discontinuity::Detach);
        if self.published.is_some_and(|(until, _)| cut.edge <= until) {
            self.published = None;
        }
        self.on_retained_return(cut, true);
        self.records.clear();
        self.omitted.clear();
        self.active = false;
        self.mailbox.mark_historical();
    }

    /// # Errors
    /// An unsupported plan leaves the journal unchanged.
    pub fn reattach(&mut self, plan: CapturePlan, at: Time) -> Result<(), AdmissionError> {
        if !plan.supported() {
            return Err(AdmissionError::Unsupported);
        }
        self.begin_epoch(Discontinuity::Plan);
        self.generation = self.generation.wrapping_add(1);
        self.records.clear();
        self.omitted.clear();
        self.field_len = 0;
        self.categories = plan.categories;
        self.active = true;
        self.unknown_before = false;
        self.evicted = false;
        self.coverage_start = at;
        self.open_partial(0, at);
        self.mailbox.clear_latest();
        Ok(())
    }

    pub fn freeze(&mut self) {
        self.mailbox.freeze();
    }

    fn publish(&mut self, cut: Time, partial: bool) {
        let domain = domain_tag(cut.domain);
        let (gap, category_loss, source_loss) = self.loss_before(cut);
        let header = PacketHeader {
            schema: SCHEMA,
            session: self.session,
            epoch: self.epoch,
            generation: self.generation,
            revision: self.revision.wrapping_add(1),
            coverage_start: self.coverage_start,
            coverage_end: cut,
            cut,
            partial,
            confirmed: false,
            historical: false,
            evicted: self.evicted,
            unknown_before: self.unknown_before,
            discontinuity: self.discontinuity,
            gap,
            category_loss,
            source_loss,
        };
        {
            let latest = self.mailbox.latest_mut().expect("mailbox reserves latest");
            latest.header = header;
            latest.records.clear();
            for record in &self.records {
                if record.key.domain == domain && record.key.edge < cut.edge {
                    debug_assert!(latest.records.len() < latest.records.capacity());
                    latest.records.push(record.to_record());
                }
            }
            // Semantic order is a publication property (schema §1).
            latest.records.sort_unstable_by_key(|record| record.key);
            capture::resolve_anchors(&mut latest.records);
        }
        self.revision = self.revision.wrapping_add(1);
        self.discontinuity = None;
        self.save_published_cut(cut.edge);
    }

    fn position(&self) -> JournalPosition {
        JournalPosition {
            cpu: self.cpu,
            correlations: self.correlations,
            fields: self.fields,
            field_len: self.field_len,
            max_key: self.max_key,
            records_len: self.records.len(),
            omitted_len: self.omitted.len(),
            evicted: self.evicted,
            retired_loss: self.retired_loss,
            coverage_start: self.coverage_start,
        }
    }

    fn restore_position(&mut self, position: &JournalPosition) {
        self.max_key = position.max_key;
        self.cpu = position.cpu;
        self.correlations = position.correlations;
        self.records.truncate(position.records_len);
        self.omitted.truncate(position.omitted_len);
        self.fields = position.fields;
        self.field_len = position.field_len;
        self.retired_loss = position.retired_loss;
        self.coverage_start = position.coverage_start;
        self.evicted = position.evicted;
    }

    fn save_published_cut(&mut self, cut: u64) {
        let mut position = self.position();
        for field in &mut position.fields[..position.field_len] {
            field.boundary = field.boundary.filter(|key| key.edge < cut);
            let at = Time {
                domain: field.start.domain,
                edge: cut,
            };
            field.overflow = field.overflow.and_then(|span| span.split(at).0);
        }
        self.published = Some((cut, position));
    }

    /// Exact loss at `cut`: every recorded omission tick before the cut
    /// counts, in partial and complete fields alike; an omission exactly
    /// at the exclusive cut does not (schema §4-§5).
    fn loss_before(&self, cut: Time) -> (SuffixGap, [u64; LOSS_CATEGORIES], [u64; SOURCES.len()]) {
        let mut loss = if cut.domain == self.coverage_start.domain {
            self.retired_loss
        } else {
            Loss::default()
        };
        for field in &self.fields[..self.field_len] {
            loss.add_field(field, &self.omitted, cut);
        }
        (loss.gap, loss.category, loss.source)
    }

    fn begin_epoch(&mut self, reason: Discontinuity) {
        self.epoch = self.epoch.wrapping_add(1);
        self.revision = 0;
        self.max_key = None;
        self.cpu = Default::default();
        self.correlations = Correlations::default();
        self.discontinuity = Some(reason);
        self.retired_loss = Loss::default();
        self.retired_keys.clear();
        self.pinned = false;
        self.speculative = false;
        self.published = None;
        self.mark = None;
    }

    /// Only the current partial field's suffix gap rejects. A completed
    /// field's gap is sealed history and must not spill into later fields.
    fn gap_rejects(&self, key: SemanticKey) -> bool {
        self.fields[..self.field_len]
            .iter()
            .filter(|field| field.partial)
            .filter_map(|field| field.boundary)
            .any(|boundary| key >= boundary)
    }

    fn displace_newest(&mut self, incoming: SemanticKey) -> bool {
        let Some(field_id) = self.partial_id() else {
            return false;
        };
        let floor = self
            .mark
            .as_ref()
            .map_or(0, |mark| mark.position.records_len);
        let Some(index) = self
            .records
            .iter()
            .enumerate()
            .skip(floor)
            .filter(|(index, record)| {
                record.field_id == field_id
                    && !self.published.is_some_and(|(cut, snapshot)| {
                        *index < snapshot.records_len && record.key.edge < cut
                    })
            })
            .max_by_key(|(_, record)| record.key)
            .map(|(index, _)| index)
        else {
            return false;
        };
        if self.records[index].key <= incoming {
            return false;
        }
        let removed = self.records.remove(index);
        if let Some((_, snapshot)) = self
            .published
            .as_mut()
            .filter(|(_, s)| index < s.records_len)
        {
            // Only a pending record from that publication could be displaced.
            snapshot.records_len -= 1;
        }
        self.note_omit(removed.key, removed.kind);
        true
    }

    fn note_omit(&mut self, key: SemanticKey, kind: u16) {
        // Exact dedup first: forwarding a recorded omission is free.
        if self.omitted.iter().any(|omitted| omitted.key == key) {
            return;
        }
        let full = self.omitted.len() >= self.slots;
        let field = self
            .partial_mut()
            .expect("active journal has an open field");
        field.boundary = Some(field.boundary.map_or(key, |old| old.min(key)));
        if full {
            field
                .overflow
                .get_or_insert(Overflow::single(key, Some(kind)))
                .include(key, kind);
        } else {
            let field_id = field.id;
            self.omitted.push(Omitted {
                key,
                kind,
                field_id,
            });
        }
    }

    fn evict_oldest_complete(&mut self) -> bool {
        let Some(index) = self.fields[..self.field_len]
            .iter()
            .position(|field| !field.partial)
        else {
            return false;
        };
        let id = self.fields[index].id;
        // Preserve actual drops in fixed epoch totals before freeing their
        // dedup entries. Evicting a stored record adds no loss of its own.
        let field = &self.fields[index];
        self.retired_loss.add_field(field, &self.omitted, field.end);
        let keys = self
            .records
            .iter()
            .filter(|r| r.field_id == id)
            .map(|r| r.key)
            .chain(
                self.omitted
                    .iter()
                    .filter(|o| o.field_id == id)
                    .map(|o| o.key),
            );
        for key in keys {
            if self.retired_keys.len() == self.slots {
                self.retired_keys.pop_front();
            }
            self.retired_keys.push_back(key);
        }
        self.records.retain(|record| record.field_id != id);
        self.omitted.retain(|omitted| omitted.field_id != id);
        if index + 1 < self.field_len {
            self.fields.copy_within(index + 1..self.field_len, index);
        }
        self.field_len -= 1;
        self.evicted = true;
        if let Some(first) = self.fields[..self.field_len].first() {
            self.coverage_start = first.start;
        }
        true
    }

    fn open_partial(&mut self, id: u64, start: Time) {
        if self.partial_id().is_some() {
            return;
        }
        if self.field_len == FIELD_SLOTS && (self.pinned || !self.evict_oldest_complete()) {
            return;
        }
        if self.field_len >= FIELD_SLOTS {
            return;
        }
        self.fields[self.field_len] = FieldSlot::open(id, start);
        self.field_len += 1;
        if self.field_len == 1 {
            self.coverage_start = start;
        }
    }

    fn partial_id(&self) -> Option<u64> {
        self.fields[..self.field_len]
            .iter()
            .find(|field| field.partial)
            .map(|field| field.id)
    }

    fn partial_mut(&mut self) -> Option<&mut FieldSlot> {
        self.fields[..self.field_len]
            .iter_mut()
            .find(|field| field.partial)
    }

    fn complete_count(&self) -> usize {
        self.fields[..self.field_len]
            .iter()
            .filter(|field| !field.partial)
            .count()
    }
}

impl Loss {
    fn add_field(&mut self, field: &FieldSlot, omissions: &[Omitted], cut: Time) {
        let in_packet =
            |key: SemanticKey| key.domain == domain_tag(cut.domain) && key.edge < cut.edge;
        let mut counted = false;
        for omitted in omissions
            .iter()
            .filter(|o| o.field_id == field.id && in_packet(o.key))
        {
            self.count(omitted.key, omitted.kind);
            counted = true;
        }
        if let Some(span) = field.overflow.filter(|span| in_packet(span.first)) {
            self.gap.inexact = true;
            self.gap.payload_cap = true;
            // The arena supplies the count's lower bound. If it held no entry
            // for this field, a witnessed endpoint still proves one drop.
            for (key, kind) in [(span.first, span.first_kind), (span.last, span.last_kind)] {
                if let Some(kind) = kind.filter(|_| in_packet(key)) {
                    if counted {
                        self.extend(key);
                    } else {
                        self.count(key, kind);
                        counted = true;
                    }
                }
            }
        }
    }

    fn extend(&mut self, key: SemanticKey) {
        if self.gap.first.is_none_or(|first| key < first) {
            self.gap.boundary = Some(key);
            self.gap.first = Some(key);
            self.gap.first_tick = Some(key.edge);
        }
        if self.gap.last.is_none_or(|last| key > last) {
            self.gap.last = Some(key);
            self.gap.last_tick = Some(key.edge);
        }
    }

    fn count(&mut self, key: SemanticKey, kind: u16) {
        self.extend(key);
        self.gap.payload_cap = true;
        self.gap.dropped = self.gap.dropped.saturating_add(1);
        if let Some(cat) = category_of(kind) {
            let count = &mut self.category[usize::from(cat.index())];
            *count = count.saturating_add(1);
        }
        if let Some(index) = source_index(key.source) {
            self.source[index] = self.source[index].saturating_add(1);
        }
    }
}

fn source_index(source: u16) -> Option<usize> {
    SOURCES.iter().position(|known| *known == source)
}

impl crate::NativeSession<top_core::Md> {
    /// Attach the product journal. Refusal leaves any current journal in place.
    ///
    /// # Errors
    /// An unsupported plan or an allocator refusal admits nothing.
    pub fn attach_observation(&mut self, session: u64) -> Result<(), AdmissionError> {
        self.attach_observation_with(session, CapturePlan::DEFAULT, JOURNAL_BYTES)
    }

    /// # Errors
    /// An unsupported plan or an allocator refusal admits nothing.
    pub fn attach_observation_with(
        &mut self,
        session: u64,
        plan: CapturePlan,
        budget: usize,
    ) -> Result<(), AdmissionError> {
        if self.integrity_gate.check().is_err() {
            return Err(AdmissionError::Unsupported);
        }
        let at = self.cut();
        if let Some(journal) = &mut self.staging.observation {
            if journal.budget != budget {
                // Refusal must preserve both the current epoch and its packets.
                let mut resized = Observation::try_new(journal.session, plan, budget, at)?;
                resized.epoch = journal.epoch;
                resized.generation = journal.generation;
                resized.mailbox.inherit_frozen(&mut journal.mailbox);
                **journal = resized;
            }
            journal.reattach(plan, at)?;
        } else {
            self.staging.observation =
                Some(Box::new(Observation::try_new(session, plan, budget, at)?));
        }
        self.rebuild_reset_mirror();
        Ok(())
    }

    /// Finish publication at the current cut and stop admitting.
    pub fn detach_observation(&mut self) {
        let cut = self.cut();
        if let Some(journal) = &mut self.staging.observation {
            journal.detach(cut);
            self.rebuild_reset_mirror();
        }
    }

    /// Debug accessor for the developer UI. Absent when capture is off.
    #[must_use]
    pub fn observation(&self) -> Option<ObservationView<'_>> {
        self.staging.observation.as_deref().map(Observation::view)
    }

    /// Admit one fact from a test owner or a future chip hook.
    pub fn admit_observation(&mut self, fact: ObservationFact) -> Admit {
        self.staging
            .observation
            .as_mut()
            .map_or(Admit::Inactive, |journal| journal.admit(fact))
    }

    /// An immutable ticket for a desktop paint, issued at a retained cut.
    pub fn read_observation(&mut self) -> Option<alloc::sync::Weak<ObservationPacket>> {
        let journal = self.staging.observation.as_mut().filter(|j| j.active)?;
        journal
            .mailbox
            .reader_packet(journal.epoch, journal.generation)
    }

    /// Freeze the latest packet as the UI selection.
    pub fn freeze_observation(&mut self) {
        if let Some(journal) = &mut self.staging.observation {
            journal.freeze();
        }
    }

    /// Swap the latest packet into a recycled UI buffer. No copy is made.
    /// Returns false when capture is absent or the capacity differs from the view.
    pub fn swap_observation(&mut self, recycled: &mut ObservationPacket) -> bool {
        self.staging
            .observation
            .as_mut()
            .is_some_and(|journal| journal.swap_latest_into(recycled))
    }

    pub(crate) fn observation_active(&self) -> bool {
        self.staging
            .observation
            .as_deref()
            .is_some_and(Observation::is_active)
    }

    pub(crate) fn rebuild_reset_mirror(&mut self) {
        self.staging.observation_resets.clear();
        if self.observation_active() || self.staging.debug.has_conditional() {
            self.staging
                .observation_resets
                .extend(self.system.queued_reset_edges());
        }
    }

    pub(crate) fn note_user_load(&mut self) {
        let at = self.cut();
        // Rebuild the mirror from the restored core's own queued host
        // events, so a reset queued before the save still fires (§4).
        self.rebuild_reset_mirror();
        if let Some(journal) = &mut self.staging.observation {
            journal.on_user_load(at);
        }
    }

    pub(crate) fn note_user_rewind(&mut self, cut: Time) {
        self.rebuild_reset_mirror();
        if let Some(journal) = &mut self.staging.observation {
            journal.on_user_rewind(cut);
        }
    }

    pub(crate) fn note_reset(&mut self, cut: Time) {
        self.staging.debug.reset_rules();
        if let Some(journal) = &mut self.staging.observation {
            journal.on_reset(cut);
        }
    }
}

const fn none_if_max(value: u16) -> Option<u16> {
    if value == u16::MAX { None } else { Some(value) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use top_host_api::observe::{
        CONSUMER_LUA_FIRST, KIND_IRQ_LINE, SLOT_IPL, SLOT_Z80_INT, SOURCE_VDP, application_order,
        pack_occurrence,
    };

    fn fact(edge: u64, slot: u16, subevent: u32) -> ObservationFact {
        ObservationFact {
            claim: top_host_api::observe::CLAIM_IRQ_VINT,
            kind: KIND_IRQ_LINE,
            phase: Phase::Device,
            source: SOURCE_VDP,
            initiator: None,
            receiver: Some(top_host_api::observe::SOURCE_M68000),
            at: Time::md(edge),
            stage: Stage::DeviceChange,
            application_order: 0,
            slot,
            subevent,
            context: Context::default(),
            instruction: CapturedBytes::default(),
            peek: CapturedBytes::default(),
        }
    }

    fn journal_fn(records: usize) -> Observation {
        let budget = (records + records.min(RESET_SLOTS)) * SLOT_BYTES;
        Observation::try_new(7, CapturePlan::DEFAULT, budget, Time::md(0)).unwrap()
    }

    #[test]
    fn product_cap_and_lua_plan_are_the_schema() {
        assert_eq!(JOURNAL_BYTES, 8_388_608);
        assert_eq!(top_host_api::observe::CAPTURED_BYTES, 32);
        let refused = Observation::try_new(
            1,
            CapturePlan {
                categories: CategoryMask::DEFAULT,
                consumers: &[CONSUMER_LUA_FIRST],
            },
            64,
            Time::md(0),
        );
        assert_eq!(refused.err(), Some(AdmissionError::Unsupported));
        // Budgets above the schema cap are refused, never silently kept.
        assert_eq!(
            Observation::try_new(3, CapturePlan::DEFAULT, JOURNAL_BYTES + 1, Time::md(0)).err(),
            Some(AdmissionError::Exhausted)
        );
        let attached =
            Observation::try_new(3, CapturePlan::DEFAULT, JOURNAL_BYTES, Time::md(0)).unwrap();
        assert!(attached.caps_match_schema());
        assert!(attached.record_bytes() > 0);
        assert!(JOURNAL_BYTES / attached.record_bytes() >= 1);
    }

    #[test]
    fn packet_reservation_stays_inside_the_handoff_cap() {
        let journal =
            Observation::try_new(3, CapturePlan::DEFAULT, JOURNAL_BYTES, Time::md(0)).unwrap();
        let record = core::mem::size_of::<ObservationRecord>();
        assert!(journal.records.capacity() * record <= JOURNAL_BYTES);
        let reserved = |j: &Observation| {
            j.records.capacity() * j.record_bytes()
                + j.omitted.capacity() * OMISSION_BYTES
                + j.retired_keys.capacity() * core::mem::size_of::<SemanticKey>()
        };
        assert!(
            reserved(&journal) + reserved(journal.reset_edge.as_ref().unwrap()) <= JOURNAL_BYTES
        );
    }

    #[test]
    fn cancelled_reset_edge_preserves_the_old_epoch_and_committed_edge_counts_only_its_losses() {
        let mut j = journal_fn(1);
        assert_eq!(j.admit(fact(1, SLOT_IPL, 0)), Admit::Stored);
        j.on_retained_return(Time::md(2), true);
        let epoch = j.epoch;
        for cut in [3, 4] {
            j.run_reset_edge(Time::md(3), 1, |edge| {
                assert_eq!(edge.admit(fact(3, SLOT_IPL, 0)), Admit::Stored);
                assert_eq!(edge.admit(fact(3, SLOT_Z80_INT, 0)), Admit::Dropped);
                (Time::md(cut), ())
            });
            j.on_retained_return(Time::md(cut), true);
            let p = j.view().latest.unwrap();
            let committed = cut == 4;
            assert_eq!(p.header.epoch, epoch + u64::from(committed));
            assert_eq!(p.header.gap.dropped, u64::from(committed));
            assert_eq!(p.records.len(), 1);
            assert_eq!(p.records[0].at, Time::md(if committed { 3 } else { 1 }));
        }
    }

    #[test]
    fn saturation_keeps_a_prefix_and_a_suffix_gap() {
        let mut journal = journal_fn(2);
        let mut next = 0u32;
        {
            let mut admit_owned = |journal: &mut Observation, edge: u64| {
                let subevent = next;
                next += 1;
                journal.admit(fact(edge, SLOT_IPL, subevent))
            };
            assert_eq!(admit_owned(&mut journal, 1), Admit::Stored);
            assert_eq!(admit_owned(&mut journal, 3), Admit::Stored);
            assert_eq!(admit_owned(&mut journal, 4), Admit::Dropped);
        }
        assert_eq!(next, 3, "the owner enumerates a dropped subevent");
        // Forwarding an already-dropped key is not a second loss.
        assert_eq!(journal.admit(fact(4, SLOT_IPL, 2)), Admit::Forwarded);
        let early = fact(2, SLOT_IPL, next);
        assert!(key(&early) < key(&fact(3, SLOT_IPL, 1)));
        assert_eq!(journal.admit(early), Admit::Stored);
        journal.on_retained_return(Time::md(10), false);
        let packet = journal.view().latest.unwrap();
        let edges: Vec<_> = packet
            .records
            .iter()
            .map(|record| record.key.edge)
            .collect();
        assert_eq!(edges, vec![1, 2]);
        assert!(packet.header.gap.payload_cap);
        assert!(packet.header.gap.dropped >= 2);
        assert_eq!(packet.header.gap.boundary.unwrap().edge, 3);
        // The completed field's gap is sealed: the next field admits again
        // (evicting the old complete field) instead of inheriting the gap.
        assert_eq!(journal.admit(fact(11, SLOT_IPL, 9)), Admit::Stored);
        assert_eq!(journal.admit(fact(11, SLOT_IPL, 9)), Admit::Forwarded);
    }

    #[test]
    fn field_eviction_moves_coverage_without_a_fake_event() {
        let mut journal = journal_fn(8);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(2), false);
        journal.admit(fact(3, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(4), false);
        journal.admit(fact(5, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(6), false);
        let packet = journal.view().latest.unwrap();
        assert!(packet.header.evicted);
        assert_eq!(packet.header.coverage_start.edge, 2);
        assert!(packet.records.iter().all(|record| record.key.edge != 1));
        assert_eq!(packet.records.len(), 2);
        // §5: the evicted record is not a dropped hardware event.
        let irq = usize::from(top_host_api::observe::LossCategory::Irq.index());
        assert_eq!(packet.header.category_loss[irq], 0);
        assert_eq!(packet.header.gap.dropped, 0);
    }

    #[test]
    fn evicting_a_full_field_leaves_room_to_count_new_losses() {
        let mut journal = journal_fn(2);
        for edge in [1, 2] {
            assert_eq!(journal.admit(fact(edge, SLOT_IPL, 0)), Admit::Stored);
        }
        journal.on_retained_return(Time::md(3), false);
        for edge in [4, 5] {
            assert_eq!(journal.admit(fact(edge, SLOT_IPL, 0)), Admit::Stored);
        }
        let drop = fact(6, SLOT_IPL, 0);
        assert_eq!(journal.admit(drop), Admit::Dropped);
        assert_eq!(journal.admit(drop), Admit::Forwarded);
        assert_eq!(journal.admit(fact(1, SLOT_IPL, 0)), Admit::Forwarded);
        assert_eq!(journal.admit(fact(1, SLOT_IPL, 1)), Admit::Excluded);
        journal.on_retained_return(Time::md(10), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.header.coverage_start, Time::md(3));
        assert!(packet.header.evicted);
        assert_eq!(packet.header.gap.boundary, Some(key(&drop)));
        assert_eq!(packet.header.gap.dropped, 1);
        assert!(!packet.header.gap.inexact);
        assert_eq!(packet.header.category_loss.iter().sum::<u64>(), 1);
        assert_eq!(packet.header.source_loss.iter().sum::<u64>(), 1);
    }

    #[test]
    fn complete_return_transfers_the_pending_suffix_to_the_new_field() {
        let mut journal = journal_fn(2);
        for edge in [1, 2, 3, 5, 6, 8] {
            journal.admit(fact(edge, SLOT_IPL, 0));
        }
        // Both the exact loss at the cut and overflow beyond it are pending.
        journal.on_retained_return(Time::md(5), false);
        let gap = journal.view().latest.unwrap().header.gap;
        assert_eq!(gap.dropped, 1);
        assert!(!gap.inexact);
        assert_eq!(journal.admit(fact(7, SLOT_IPL, 0)), Admit::Dropped);
        assert_eq!(journal.admit(fact(5, SLOT_IPL, 0)), Admit::Forwarded);
        // This pass is pinned. After publication the next earlier key can
        // evict the sealed field, leaving the successor to report its losses.
        assert_eq!(journal.admit(fact(5, SLOT_IPL - 1, 0)), Admit::Dropped);
        journal.on_retained_return(Time::md(7), true);
        assert_eq!(journal.admit(fact(5, SLOT_IPL - 2, 0)), Admit::Stored);
        journal.on_retained_return(Time::md(9), true);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.header.coverage_start.edge, 5);
        assert!(packet.header.gap.inexact);
        assert_eq!(packet.header.gap.boundary, Some(key(&fact(3, SLOT_IPL, 0))));
        assert_eq!(packet.header.gap.last_tick, Some(8));
        assert!(
            packet
                .records
                .iter()
                .all(|r| r.key < key(&fact(5, SLOT_IPL - 1, 0)))
        );
    }

    #[test]
    fn overflow_on_both_sides_of_a_field_cut_keeps_the_pending_gap_closed() {
        let mut journal = journal_fn(1);
        for edge in [1, 2, 4, 6, 8] {
            journal.admit(fact(edge, SLOT_IPL, 0));
        }
        journal.on_retained_return(Time::md(5), false);
        assert!(journal.view().latest.unwrap().header.gap.inexact);
        assert_eq!(journal.admit(fact(7, SLOT_IPL, 0)), Admit::Dropped);
        // Cancelling pending observations at the cut releases the new field.
        journal.cancel_provisional();
        assert_eq!(journal.admit(fact(7, SLOT_IPL, 0)), Admit::Stored);
        journal.on_retained_return(Time::md(9), true);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.header.gap.last_tick, Some(4));
        assert_eq!(packet.records[0].key.edge, 7);
    }

    #[test]
    fn journal_refuses_a_foreign_tag_and_preserves_ngcd_keys() {
        let mut journal = journal_fn(4);
        let mut ngcd = fact(1, SLOT_IPL, 0);
        ngcd.at = Time::ngcd(1);
        assert_eq!(journal.admit(ngcd), Admit::Excluded);
        journal.on_user_load(Time::ngcd(0));
        assert_eq!(journal.admit(fact(1, SLOT_IPL, 0)), Admit::Excluded);
        assert_eq!(journal.admit(ngcd), Admit::Stored);
        journal.on_retained_return(Time::ngcd(2), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records[0].at, Time::ngcd(1));
        assert_eq!(packet.records[0].key.domain, 3);
    }

    #[test]
    fn observation_admission_keeps_jaguar_and_foreign_grids_separate() {
        let mut journal = journal_fn(4);
        let jag = ObservationFact {
            at: Time::jag(1),
            ..fact(1, SLOT_IPL, 0)
        };
        for domain in (0..=u8::MAX)
            .filter_map(top_host_api::observe::domain_from_u8)
            .filter(|&domain| domain != jag.at.domain)
        {
            let foreign = ObservationFact {
                at: Time { domain, edge: 1 },
                ..jag
            };
            journal.on_user_load(Time { domain, edge: 0 });
            assert_eq!(journal.admit(jag), Admit::Excluded);
            journal.on_user_load(Time::jag(0));
            assert_eq!(journal.admit(foreign), Admit::Excluded);
        }
        assert_eq!(journal.admit(jag), Admit::Stored);
        journal.on_retained_return(Time::jag(2), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records[0].key.at(), Some(jag.at));
    }

    #[test]
    fn loss_uses_the_same_domain_as_published_records() {
        let mut journal = journal_fn(1);
        for edge in [1, 2, 3] {
            journal.admit(fact(edge, SLOT_IPL, 0));
        }
        let cut = Time {
            domain: top_host_api::DomainId::Cd,
            edge: 5,
        };
        let (gap, categories, sources) = journal.loss_before(cut);
        assert_eq!(gap, SuffixGap::default());
        assert_eq!(categories, [0; LOSS_CATEGORIES]);
        assert_eq!(sources, [0; SOURCES.len()]);
    }

    #[test]
    fn out_of_order_arrival_keeps_the_assigned_key() {
        let mut journal = journal_fn(4);
        assert_eq!(journal.admit(fact(5, SLOT_IPL, 1)), Admit::Stored);
        assert_eq!(journal.admit(fact(5, SLOT_IPL, 0)), Admit::Stored);
        assert_eq!(journal.admit(fact(5, SLOT_IPL, 0)), Admit::Forwarded);
        journal.on_retained_return(Time::md(6), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(
            packet
                .records
                .iter()
                .map(|record| record.key.subevent)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );
    }

    #[test]
    fn effect_at_the_cut_stays_pending_until_the_next_cut() {
        let mut journal = journal_fn(4);
        journal.admit(fact(10, SLOT_IPL, 0));
        journal.admit(fact(11, SLOT_Z80_INT, 0));
        journal.on_retained_return(Time::md(11), true);
        let first = journal.view().latest.unwrap();
        assert_eq!(first.records.len(), 1);
        assert_eq!(first.records[0].key.edge, 10);
        assert!(!first.header.confirmed);
        let revision = first.header.revision;
        journal.on_retained_return(Time::md(11), true);
        assert_eq!(journal.view().latest.unwrap().header.revision, revision);
        journal.on_retained_return(Time::md(12), false);
        let second = journal.view().latest.unwrap();
        assert_eq!(second.records.len(), 2);
        assert_eq!(second.header.revision, revision + 1);
        assert_eq!(second.skipped_revisions(revision), 0);
    }

    #[test]
    fn rewind_restores_records_gaps_and_counters() {
        let mut journal = journal_fn(2);
        journal.admit(fact(1, SLOT_IPL, 0));
        let mark = journal.mark();
        assert_eq!(journal.admit(fact(2, SLOT_IPL, 0)), Admit::Stored);
        // The watermark protects the retained prefix: it cannot be displaced.
        assert_eq!(journal.admit(fact(3, SLOT_IPL, 0)), Admit::Dropped);
        journal.rewind(&mark);
        journal.on_retained_return(Time::md(10), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records.len(), 1);
        assert_eq!(packet.records[0].key.edge, 1);
        assert_eq!(packet.header.gap.dropped, 0);
        assert!(!journal.pinned);
    }

    #[test]
    fn prediction_publishes_nothing_and_restores_the_mark() {
        let mut journal = journal_fn(4);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(2), false);
        let revision = journal.view().latest.unwrap().header.revision;
        let mark = journal.suspend_prediction();
        assert_eq!(journal.admit(fact(3, SLOT_Z80_INT, 0)), Admit::Stored);
        journal.on_retained_return(Time::md(4), false);
        assert_eq!(journal.view().latest.unwrap().header.revision, revision);
        journal.restore_prediction(&mark);
        journal.on_retained_return(Time::md(4), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records.len(), 1);
        assert_eq!(packet.records[0].key.edge, 1);
    }

    #[test]
    fn prediction_restores_both_the_pin_and_the_callers_rollback_mark() {
        let mut journal = journal_fn(2);
        for edge in [1, 2] {
            journal.admit(fact(edge, SLOT_IPL, 0));
        }
        journal.on_retained_return(Time::md(3), false);
        let prediction = journal.suspend_prediction();
        assert_eq!(journal.admit(fact(4, SLOT_IPL, 0)), Admit::Dropped);
        journal.restore_prediction(&prediction);
        assert!(!journal.pinned);
        assert!(journal.mark.is_none());
        assert_eq!(journal.admit(fact(4, SLOT_IPL, 0)), Admit::Stored);
        // Admission pins without an explicit mark.
        let prediction = journal.suspend_prediction();
        journal.restore_prediction(&prediction);
        assert!(journal.pinned && journal.mark.is_none());
        // A caller's earlier mark must survive a different prediction watermark.
        journal.mark();
        journal.admit(fact(5, SLOT_IPL, 0));
        let prediction = journal.suspend_prediction();
        journal.restore_prediction(&prediction);
        journal.cancel_provisional();
        assert!(journal.pinned);
        assert_eq!(journal.records.len(), 1);
        assert_eq!(journal.records[0].key.edge, 4);
    }

    #[test]
    fn load_reset_and_detach_start_a_new_epoch() {
        let mut journal = journal_fn(4);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(2), false);
        let epoch = journal.view().epoch;
        journal.on_user_load(Time::md(0));
        assert_eq!(journal.view().epoch, epoch + 1);
        assert!(journal.view().latest.is_none());
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.on_reset(Time::md(9));
        assert_eq!(journal.view().epoch, epoch + 2);
        journal.on_retained_return(Time::md(9), true);
        assert!(journal.view().latest.unwrap().records.is_empty());
        assert_eq!(
            journal.view().latest.unwrap().header.discontinuity,
            Some(Discontinuity::Reset)
        );
        journal.detach(Time::md(9));
        assert!(!journal.is_active());
        assert_eq!(journal.admit(fact(10, SLOT_IPL, 0)), Admit::Inactive);
        journal.reattach(CapturePlan::DEFAULT, Time::md(0)).unwrap();
        assert!(journal.is_active());
        assert!(journal.view().epoch > epoch + 2);
    }

    #[test]
    fn detached_journal_ignores_every_timeline_notification() {
        let mut journal = journal_fn(1);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.detach(Time::md(2));
        let detached = journal.view().latest.unwrap().clone();
        for notify in [
            Observation::on_user_load,
            Observation::on_user_rewind,
            Observation::on_reset,
            Observation::on_reset_at,
        ] {
            notify(&mut journal, Time::md(3));
            assert_eq!(journal.view().epoch, detached.header.epoch);
            assert_eq!(journal.view().latest, Some(&detached));
        }
    }

    #[test]
    fn failed_plan_replacement_keeps_the_epoch() {
        let mut journal = journal_fn(2);
        let epoch = journal.view().epoch;
        let refused = journal.reattach(
            CapturePlan {
                categories: CategoryMask::DEFAULT,
                consumers: &[CONSUMER_LUA_FIRST],
            },
            Time::md(0),
        );
        assert_eq!(refused, Err(AdmissionError::Unsupported));
        assert_eq!(journal.view().epoch, epoch);
        assert!(journal.is_active());
    }

    #[test]
    fn same_dot_ipl_and_z80_int_have_distinct_event_ids() {
        let mut journal = journal_fn(4);
        let ipl = fact(50, SLOT_IPL, 0);
        let int = ObservationFact {
            claim: top_host_api::observe::CLAIM_IRQ_Z80,
            slot: SLOT_Z80_INT,
            receiver: Some(top_host_api::observe::SOURCE_Z80),
            ..ipl
        };
        assert_eq!(journal.admit(int), Admit::Stored);
        assert_eq!(journal.admit(ipl), Admit::Stored);
        journal.on_retained_return(Time::md(51), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records.len(), 2);
        let left = packet.records[0].event_id(journal.session, journal.epoch);
        let right = packet.records[1].event_id(journal.session, journal.epoch);
        assert_ne!(left, right);
        assert_eq!(left.at, right.at);
        assert_eq!(left.source, right.source);
        assert_eq!(
            left.occurrence,
            pack_occurrence(Stage::DeviceChange.tag(), 0, SLOT_IPL, 0)
        );
        assert_eq!(
            right.occurrence,
            pack_occurrence(Stage::DeviceChange.tag(), 0, SLOT_Z80_INT, 0)
        );
        assert_eq!(application_order(1, true), 254);
        assert_eq!(
            top_core::application_rank(1, true),
            application_order(1, true)
        );
    }

    #[test]
    fn provisional_omission_at_the_cut_is_not_published_or_kept_after_cancel() {
        let mut journal = journal_fn(1);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.admit(fact(2, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(2), true);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records.len(), 1);
        // The event at the cut is still pending; its omission is not loss yet.
        assert_eq!(packet.header.gap.dropped, 0);
        journal.cancel_provisional();
        journal.on_retained_return(Time::md(4), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records.len(), 1);
        assert_eq!(packet.header.gap.dropped, 0);
    }

    #[test]
    fn marked_pass_commits_and_eviction_resumes() {
        let mut journal = journal_fn(4);
        journal.admit(fact(1, SLOT_IPL, 0));
        let _mark = journal.mark();
        assert!(journal.pinned);
        journal.on_retained_return(Time::md(2), false);
        assert!(!journal.pinned, "retained publication releases the pin");
        journal.admit(fact(3, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(4), false);
        journal.admit(fact(5, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(6), false);
        let packet = journal.view().latest.unwrap();
        assert!(packet.header.evicted);
        assert!(packet.records.iter().all(|record| record.key.edge != 1));
    }

    #[test]
    fn coverage_starts_at_the_attach_cut_not_tick_zero() {
        let mut journal =
            Observation::try_new(3, CapturePlan::DEFAULT, JOURNAL_BYTES, Time::md(42)).unwrap();
        journal.on_retained_return(Time::md(50), true);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.header.coverage_start.edge, 42);
        let epoch = journal.view().epoch;
        journal
            .reattach(CapturePlan::DEFAULT, Time::md(77))
            .unwrap();
        assert!(journal.view().epoch > epoch);
        // The old latest packet is not visible under the new epoch.
        assert!(journal.view().latest.is_none());
        journal.on_retained_return(Time::md(80), true);
        assert_eq!(
            journal.view().latest.unwrap().header.coverage_start.edge,
            77
        );
    }

    #[test]
    fn mark_store_retained_return_keeps_prefix_and_mark_rewinds_twice() {
        let mut journal = journal_fn(4);
        journal.admit(fact(1, SLOT_IPL, 0));
        let mark = journal.mark();
        journal.admit(fact(2, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(10), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(
            packet
                .records
                .iter()
                .map(|r| r.key.edge)
                .collect::<Vec<_>>(),
            vec![1, 2],
            "a marked pass must not lose the retained prefix"
        );
        journal.admit(fact(3, SLOT_IPL, 0));
        journal.rewind(&mark);
        journal.on_retained_return(Time::md(10), false);
        assert_eq!(journal.view().latest.unwrap().records.len(), 1);
        journal.admit(fact(4, SLOT_IPL, 0));
        journal.rewind(&mark);
        journal.on_retained_return(Time::md(10), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records.len(), 1);
        assert_eq!(packet.records[0].key.edge, 1);
    }

    #[test]
    fn omission_ticks_are_exact_per_cut() {
        // Review example: capacity 1, store t=1, drops at t=2 and t=4.
        let mut journal = journal_fn(1);
        assert_eq!(journal.admit(fact(1, SLOT_IPL, 0)), Admit::Stored);
        assert_eq!(journal.admit(fact(2, SLOT_IPL, 0)), Admit::Dropped);
        assert_eq!(journal.admit(fact(4, SLOT_IPL, 0)), Admit::Dropped);
        journal.on_retained_return(Time::md(3), true);
        // Exactly one drop precedes cut 3; the t=4 omission is pending.
        assert_eq!(journal.view().latest.unwrap().header.gap.dropped, 1);

        // With arena room for both ticks the count stays exact at cut 6.
        let mut roomy = journal_fn(2);
        roomy.admit(fact(1, SLOT_IPL, 0));
        roomy.admit(fact(2, SLOT_IPL, 0));
        assert_eq!(roomy.admit(fact(3, SLOT_IPL, 0)), Admit::Dropped);
        assert_eq!(roomy.admit(fact(5, SLOT_IPL, 0)), Admit::Dropped);
        roomy.on_retained_return(Time::md(4), true);
        assert_eq!(roomy.view().latest.unwrap().header.gap.dropped, 1);
        roomy.on_retained_return(Time::md(6), false);
        let gap = roomy.view().latest.unwrap().header.gap;
        assert_eq!(gap.dropped, 2);
        assert!(!gap.inexact);
    }

    #[test]
    fn full_dedup_arena_flags_inexact_instead_of_recounting() {
        let mut journal = journal_fn(1);
        assert_eq!(journal.admit(fact(1, SLOT_IPL, 0)), Admit::Stored);
        assert_eq!(journal.admit(fact(2, SLOT_IPL, 0)), Admit::Dropped);
        assert_eq!(journal.admit(fact(3, SLOT_IPL, 0)), Admit::Dropped);
        // Forwarding the recorded omission is free, even with a full arena.
        assert_eq!(journal.admit(fact(2, SLOT_IPL, 0)), Admit::Forwarded);
        journal.on_retained_return(Time::md(10), false);
        let gap = journal.view().latest.unwrap().header.gap;
        // One omission fit the arena; the second is flagged, not fabricated.
        assert_eq!(gap.dropped, 1);
        assert!(gap.inexact);
    }

    #[test]
    fn equal_cut_retained_return_releases_the_pin() {
        let mut journal = journal_fn(2);
        journal.admit(fact(1, SLOT_IPL, 0));
        let _mark = journal.mark();
        journal.on_retained_return(Time::md(2), false);
        assert!(!journal.pinned);
        let _mark = journal.mark();
        assert!(journal.pinned);
        // Zero-length return: publishes nothing but still commits.
        journal.on_retained_return(Time::md(2), false);
        assert!(!journal.pinned);
    }

    #[test]
    fn capacities_never_change_after_construction() {
        // With spare omission bytes, the byte budget alone would admit a
        // seventeenth record. Exercise the slot ceiling before any omission exists.
        let mut journal = journal_fn(16);
        let capacities = |j: &Observation| {
            [
                j.records.capacity(),
                j.omitted.capacity(),
                j.retired_keys.capacity(),
                j.mailbox.latest().unwrap().records.capacity(),
                j.mailbox.frozen().unwrap().records.capacity(),
            ]
        };
        let initial = capacities(&journal);
        for edge in (1..=16).rev() {
            assert_eq!(journal.admit(fact(edge, SLOT_IPL, 0)), Admit::Stored);
        }
        assert_eq!(journal.admit(fact(17, SLOT_IPL, 0)), Admit::Dropped);
        journal.on_retained_return(Time::md(18), false);
        journal.freeze();
        let mut small = ObservationPacket::reserved(0);
        assert!(!journal.swap_latest_into(&mut small));
        assert_eq!(journal.view().latest.unwrap().records.len(), 16);
        let mut large = ObservationPacket::reserved(17);
        assert!(!journal.swap_latest_into(&mut large));
        let mut recycled = ObservationPacket::reserved(journal.view().packet_capacity);
        assert!(journal.swap_latest_into(&mut recycled));
        assert!(
            recycled
                .records
                .windows(2)
                .all(|pair| pair[0].key < pair[1].key)
        );
        for edge in 18..60 {
            journal.admit(fact(edge, SLOT_IPL, 0));
            journal.on_retained_return(Time::md(edge + 1), edge % 7 != 0);
            assert_eq!(capacities(&journal), initial);
        }
    }

    #[test]
    fn displacement_chooses_the_largest_key_in_admission_order() {
        let mut journal = journal_fn(3);
        for edge in [9, 1, 4, 6] {
            assert_eq!(journal.admit(fact(edge, SLOT_IPL, 0)), Admit::Stored);
        }
        journal.on_retained_return(Time::md(10), true);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.header.gap.first_tick, Some(9));
        assert_eq!(
            packet
                .records
                .iter()
                .map(|r| r.key.edge)
                .collect::<Vec<_>>(),
            [1, 4, 6]
        );
    }

    #[test]
    fn append_only_admission_rewinds_exactly() {
        let mut journal = journal_fn(4);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.admit(fact(5, SLOT_IPL, 0));
        let mark = journal.mark();
        journal.admit(fact(3, SLOT_IPL, 0));
        journal.rewind(&mark);
        journal.commit();
        journal.on_retained_return(Time::md(10), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(
            packet
                .records
                .iter()
                .map(|r| r.key.edge)
                .collect::<Vec<_>>(),
            vec![1, 5]
        );
    }

    #[test]
    fn pinned_mark_survives_rewind_and_pressure() {
        let mut journal = journal_fn(1);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(2), false);
        let mark = journal.mark();
        journal.rewind(&mark);
        // Pinned: record 1 in the completed field cannot be evicted.
        assert_eq!(journal.admit(fact(3, SLOT_IPL, 0)), Admit::Dropped);
        journal.rewind(&mark);
        assert!(journal.pinned, "rewind must not release the mark");
        journal.on_retained_return(Time::md(10), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records.len(), 1);
        assert_eq!(packet.records[0].key.edge, 1);
        assert_eq!(packet.header.gap, SuffixGap::default());
    }

    #[test]
    fn cancel_restores_the_published_snapshot() {
        let mut journal = journal_fn(2);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.admit(fact(2, SLOT_IPL, 0));
        assert_eq!(journal.admit(fact(3, SLOT_IPL, 0)), Admit::Dropped);
        journal.on_retained_return(Time::md(2), true);
        journal.cancel_provisional();
        // The provisional boundary is gone: t=3 admits against the snapshot.
        assert_eq!(journal.admit(fact(3, SLOT_IPL, 0)), Admit::Stored);
        journal.on_retained_return(Time::md(4), true);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.header.gap, SuffixGap::default());
        assert_eq!(packet.header.category_loss, [0; LOSS_CATEGORIES]);
        assert_eq!(packet.header.source_loss, [0; SOURCES.len()]);
        assert_eq!(
            packet
                .records
                .iter()
                .map(|r| r.key.edge)
                .collect::<Vec<_>>(),
            [1, 3]
        );
    }

    #[test]
    fn inexact_is_scoped_to_its_tick() {
        let mut journal = journal_fn(1);
        journal.admit(fact(1, SLOT_IPL, 0));
        assert_eq!(journal.admit(fact(2, SLOT_IPL, 0)), Admit::Dropped);
        assert_eq!(journal.admit(fact(3, SLOT_IPL, 0)), Admit::Dropped);
        journal.on_retained_return(Time::md(2), true);
        // Inexactness began at t=3, after this cut: not yet visible.
        assert!(!journal.view().latest.unwrap().header.gap.inexact);
        journal.cancel_provisional();
        journal.on_retained_return(Time::md(10), false);
        assert!(!journal.view().latest.unwrap().header.gap.inexact);
    }

    #[test]
    fn inexact_tracks_the_earliest_unrecorded_tick_in_semantic_order() {
        let mut journal = journal_fn(1);
        for edge in [1, 2, 8, 4] {
            journal.admit(fact(edge, SLOT_IPL, 0));
        }
        journal.on_retained_return(Time::md(4), true);
        assert!(!journal.view().latest.unwrap().header.gap.inexact);
        journal.on_retained_return(Time::md(5), true);
        assert!(journal.view().latest.unwrap().header.gap.inexact);
        journal.cancel_provisional();
        journal.on_retained_return(Time::md(9), true);
        assert!(journal.view().latest.unwrap().header.gap.inexact);
    }

    #[test]
    fn cancellation_keeps_the_open_field_after_a_complete_return() {
        let mut journal = journal_fn(2);
        for edge in [1, 2, 3] {
            journal.admit(fact(edge, SLOT_IPL, 0));
        }
        journal.on_retained_return(Time::md(4), false);
        journal.cancel_provisional();
        assert_eq!(journal.partial_id(), Some(1));
        assert_eq!(journal.admit(fact(5, SLOT_IPL, 0)), Admit::Stored);
        journal.on_retained_return(Time::md(6), true);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records[0].field_id, 1);
        assert_eq!(packet.header.gap.dropped, 1);
    }

    #[test]
    fn cancel_restores_an_explicit_pass_entry_before_first_publication() {
        let mut journal = journal_fn(2);
        journal.admit(fact(1, SLOT_IPL, 0));
        let _mark = journal.mark();
        for _ in 0..2 {
            assert_eq!(journal.admit(fact(2, SLOT_IPL, 0)), Admit::Stored);
            assert_eq!(journal.admit(fact(3, SLOT_IPL, 0)), Admit::Dropped);
            journal.cancel_provisional();
            assert!(journal.pinned);
            assert_eq!(journal.records.len(), 1);
            assert_eq!(journal.records[0].key.edge, 1);
            assert!(journal.omitted.is_empty());
            assert!(journal.partial_mut().unwrap().boundary.is_none());
        }
    }

    #[test]
    fn cancel_uses_both_the_admission_cursor_and_the_exclusive_cut() {
        let mut journal = journal_fn(2);
        for edge in [5, 1] {
            journal.admit(fact(edge, SLOT_IPL, 0));
        }
        journal.on_retained_return(Time::md(3), true);
        // A deferred candidate displaces the still-pending t=5 but was
        // itself admitted after publication, despite its earlier tick.
        assert_eq!(journal.admit(fact(2, SLOT_IPL, 0)), Admit::Stored);
        journal.cancel_provisional();
        journal.on_retained_return(Time::md(6), true);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records.len(), 1);
        assert_eq!(packet.records[0].key.edge, 1);
        assert_eq!(packet.header.gap, SuffixGap::default());
    }

    #[test]
    fn cancel_drops_the_provisional_suffix_only() {
        let mut journal = journal_fn(4);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(2), true);
        journal.admit(fact(3, SLOT_IPL, 0));
        journal.cancel_provisional();
        journal.on_retained_return(Time::md(4), false);
        let packet = journal.view().latest.unwrap();
        assert_eq!(packet.records.len(), 1);
        assert_eq!(packet.records[0].key.edge, 1);
    }

    #[test]
    fn slow_consumer_sees_the_revision_it_skipped() {
        let mut journal = journal_fn(4);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(2), true);
        let seen = journal.view().latest.unwrap().header.revision;
        journal.admit(fact(3, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(4), true);
        journal.admit(fact(5, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(6), false);
        let latest = journal.view().latest.unwrap();
        assert_eq!(latest.skipped_revisions(seen), 1);
        assert_eq!(latest.records.len(), 3);
    }

    #[test]
    fn filtered_category_is_coverage_exclusion() {
        let mut journal = journal_fn(2);
        let hidden = ObservationFact {
            kind: top_host_api::observe::KIND_Z80_BUS_REQUEST,
            claim: top_host_api::observe::CLAIM_Z80_REQUEST,
            ..fact(
                1,
                top_host_api::observe::slot_for_kind(top_host_api::observe::KIND_Z80_BUS_REQUEST),
                0,
            )
        };
        assert_eq!(journal.admit(hidden), Admit::Excluded);
        journal.on_retained_return(Time::md(2), false);
        let packet = journal.view().latest.unwrap();
        assert!(packet.records.is_empty());
        assert_eq!(packet.header.gap.dropped, 0);
    }

    #[test]
    fn freeze_keeps_a_historical_packet_after_rewind() {
        let mut journal = journal_fn(4);
        journal.admit(fact(1, SLOT_IPL, 0));
        journal.on_retained_return(Time::md(2), false);
        journal.freeze();
        assert!(journal.view().frozen.unwrap().header.historical);
        let frozen_len = journal.view().frozen.unwrap().records.len();
        journal.on_user_rewind(Time::md(2));
        assert_eq!(journal.view().frozen.unwrap().records.len(), frozen_len);
        assert!(journal.view().frozen.unwrap().header.historical);
        assert!(journal.view().unknown_before);
    }
}

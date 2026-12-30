// SPDX-License-Identifier: MPL-2.0
//! Bounded physical instruction evidence (ADR-0084, ADR-0013 §§1–3).
//!
//! A family adapter owns one stage only while armed. Gate sampling, resolution
//! and forwarding on `ENABLED`, `PHYSICAL_EVIDENCE` and `wants_physical_evidence`,
//! independently of trace. Resolve backing at the effect and forward each
//! complete sample once via After, with its original effect time and sequence.
//! Use composition order before filtering and one clock domain per producer.
//! Feed `Insn` and `InsnEnd` probes and the CPU's decode associations through the
//! same source. Flush future boundaries at each exclusive cut. Expose the
//! journal only after the retained pass. Discard it on load or an unobserved gap.
//!
//! The last two 68000 fetches point into immutable cycle rows. A write, remap
//! or later fetch cannot change an open instruction.
//! Only the indices, ordinals and open starts need copying at S and T. Never
//! update an earlier start in place when its completion arrives.
//!
//! For control flow, reserve [`Stage::MAX_ROWS_WITH_EDGES`] or fewer rows.
//! Use [`Stage::edge_recorder`] and feed executed starts and completions in
//! application order. Supply producer-local flow sequences before filtering.
//! Signal any missing boundary with `Flow::Gap`. If loss could hide a mapping
//! change, start a fresh continuity segment before recording again.
//!
//! Feed newly retained rows to [`SparseCdl::retain`] once. Only the
//! producer plane owns flags. A store read unions its planes, so an alias
//! needs neither a second table nor a mapping lookup at the debugger cut.

#[path = "edges.rs"]
mod edges;
pub use edges::{EdgeMark, EdgePass, EdgeRecorder};

use super::{cdl::modified_code, overlays::OverlayHistory};
use alloc::{borrow::Cow, boxed::Box, vec, vec::Vec};
use top_core::{InputKind, ProbeEvent, Rewind, Time, observe::DecodeEvent};
use top_host_api::{
    CdlFlags, DebugError,
    evidence::{
        CycleKind, CycleRole, CycleStatus, EvidenceBacking, EvidenceKey, EvidenceKind,
        EvidencePart, EvidencePlane, EvidenceRecord, EvidenceView, MAX_BYTES, MAX_PRODUCERS,
        MAX_RECORDS, MAX_STORES, MAX_VIEW_BYTES, PhysicalSpan, ProducerDescriptor, ProducerId,
        Size, StoreDescriptor, StoreId,
    },
};
use top_probe::listing;
use top_time::DomainId;

/// One addressed fragment of a transfer, in ADR-0084 byte order.
#[derive(Clone, Copy, Debug)]
pub struct Fragment {
    pub byte: u32,
    pub size: Size,
    pub data: u32,
    pub status: CycleStatus,
    pub backing: EvidenceBacking,
}

/// All fragments of a single committed effect, in increasing byte order.
#[derive(Clone, Copy, Debug)]
pub struct Sample<'a> {
    pub seq: u32,
    pub logical: u64,
    pub kind: CycleKind,
    /// The adapter's cycle role. A matching Z80 decode request qualifies
    /// program reads even when they use ordinary memory cycles.
    pub role: CycleRole,
    pub fragments: &'a [Fragment],
}

/// Starts and completions are separate facts. Consumption rows between them
/// have their own keys because operands can be fetched after `Insn`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boundary {
    Start {
        key: EvidenceKey,
        pc: u32,
    },
    End {
        key: EvidenceKey,
        /// None when attaching inside an instruction.
        start: Option<EvidenceKey>,
        /// Unknown without a start or when the stream is incomplete.
        bytes: Option<u32>,
    },
}

#[derive(Clone, Copy)]
struct Fetch {
    first: usize,
    end: usize,
}

#[derive(Clone, Copy)]
struct Open {
    start: EvidenceKey,
    pc: u32,
    bytes: u32,
    expected: Option<u32>,
}

#[derive(Clone, Copy, Default)]
struct Shadow {
    last: Option<EvidenceKey>,
    z80: Option<(u32, u32, u8)>,
    ir: Option<Fetch>,
    irc: Option<Fetch>,
    open: Option<Open>,
    end: Option<Time>,
}

// Reserve sparse CDL, overlay history (including its pass) and dictionary
// alongside both preallocated vectors, the live shadow and ADR-0013 marks
// at S and T. Each view borrows the journal, so charge its rows only once.
const COPIES: usize = 3;
const JOINS: usize = 5;
const DICTIONARY: usize = MAX_VIEW_BYTES - MAX_RECORDS * size_of::<EvidenceRecord>();
const FIXED: usize = SparseCdl::MAX_PAYLOAD_BYTES
    + OverlayHistory::MAX_PAYLOAD_BYTES
    + DICTIONARY
    + size_of::<Stage<'static>>()
    + 2 * size_of::<Mark>()
    + MAX_PRODUCERS * COPIES * size_of::<Shadow>();
const ROW_BYTES: usize = size_of::<EvidenceRecord>() + size_of::<Boundary>();
const CAPACITY: usize = (MAX_BYTES - FIXED) / ROW_BYTES;
const _: () = assert!(CAPACITY + COPIES * JOINS * MAX_PRODUCERS <= MAX_RECORDS);
const _: () = assert!(FIXED + CAPACITY * ROW_BYTES <= MAX_BYTES);

struct Journal {
    records: Vec<EvidenceRecord>,
    boundaries: Vec<Boundary>,
    dropped: u64,
    capacity: usize,
}

impl Journal {
    fn admit(&mut self, count: usize) -> bool {
        if count <= self.capacity - self.records.len() - self.boundaries.len() {
            return true;
        }
        self.lose(count);
        false
    }

    fn lose(&mut self, count: usize) {
        self.dropped = self.dropped.saturating_add(count as u64);
    }
}

/// One bounded history. A disabled session needs no stage or shadow table.
pub struct Stage<'a> {
    dictionary: EvidenceView<'a>,
    sources: Box<[Shadow]>,
    journal: Journal,
}

impl<'a> Stage<'a> {
    /// Reserve a shared limit for cycles, instruction fragments and boundaries.
    ///
    /// # Errors
    /// Reject malformed dictionaries or capacities beyond the staging budget.
    pub fn new(
        producers: &'a [ProducerDescriptor],
        stores: &'a [StoreDescriptor],
        planes: &'a [EvidencePlane],
        capacity: usize,
    ) -> Result<Self, DebugError> {
        if capacity > CAPACITY {
            return Err(DebugError::InvalidTarget);
        }
        let dictionary = EvidenceView::new(producers, stores, planes, &[], 0)?;
        Ok(Self {
            dictionary,
            sources: vec![Shadow::default(); producers.len()].into_boxed_slice(),
            journal: Journal {
                records: Vec::with_capacity(capacity),
                boundaries: Vec::with_capacity(capacity),
                dropped: 0,
                capacity,
            },
        })
    }

    /// Maximum combined rows with sparse coverage, overlays and both rollback marks.
    pub const MAX_ROWS: usize = CAPACITY;

    /// Largest stage that leaves space for the optional recorder, its
    /// in-flight joins and its replay journal. Unarmed stages keep `MAX_ROWS`.
    pub const MAX_ROWS_WITH_EDGES: usize =
        (MAX_BYTES - FIXED - EdgeRecorder::MAX_PAYLOAD_BYTES) / ROW_BYTES;

    /// Arm control-flow recording alongside this physical evidence journal.
    /// The recorder shares only the immutable composition dictionary.
    ///
    /// # Errors
    /// Refuse a stage without enough headroom or an invalid edge capacity.
    pub fn edge_recorder(
        &self,
        segment: top_host_api::evidence::ContinuitySegment,
        cut: Time,
        capacity: usize,
    ) -> Result<EdgeRecorder<'a>, DebugError> {
        if self.journal.capacity > Self::MAX_ROWS_WITH_EDGES {
            return Err(DebugError::InvalidTarget);
        }
        EdgeRecorder::new(self.dictionary, segment, cut, capacity)
    }

    /// Borrow the producer's state, independent of ISA or trace selection.
    pub fn source(&mut self, producer: ProducerId) -> Option<Source<'_>> {
        let index = self
            .dictionary
            .producers()
            .binary_search_by_key(&producer, |p| p.id)
            .ok()?;
        Some(Source {
            producer,
            shadow: &mut self.sources[index],
            journal: &mut self.journal,
        })
    }

    // The owner released its edge recorder. Preserve all retained rows,
    // fetch shadows, boundaries and losses while returning the row budget.
    pub(crate) fn grow(&mut self, capacity: usize) {
        let journal = &mut self.journal;
        assert!((journal.capacity..=CAPACITY).contains(&capacity));
        journal
            .records
            .reserve_exact(capacity - journal.records.len());
        journal
            .boundaries
            .reserve_exact(capacity - journal.boundaries.len());
        journal.capacity = capacity;
    }

    pub(crate) fn clear(&mut self) {
        self.sources.fill(Shadow::default());
        self.journal.records.clear();
        self.journal.boundaries.clear();
        self.journal.dropped = 0;
    }

    // A runtime composition owns its dictionary in SparseCdl. The stage
    // needs just the stable producer IDs for dispatch. Validate the rows
    // against the complete dictionary on retention and publication.
    pub(crate) fn staged(&self) -> &[EvidenceRecord] {
        &self.journal.records
    }

    pub(crate) fn cdl_view<'b>(
        &'b self,
        cdl: &'b SparseCdl<'_>,
    ) -> Result<EvidenceView<'b>, DebugError> {
        cdl.view(
            self.staged(),
            self.journal.dropped.saturating_add(cdl.dropped()),
        )
    }

    /// Borrow the evidence at a retained cut.
    ///
    /// # Errors
    /// Refuse invalid adapter input such as undeclared spans.
    pub fn view(&self) -> Result<EvidenceView<'_>, DebugError> {
        EvidenceView::new(
            self.dictionary.producers(),
            self.dictionary.stores(),
            self.dictionary.planes(),
            &self.journal.records,
            self.journal.dropped,
        )
    }

    #[must_use]
    pub fn boundaries(&self) -> &[Boundary] {
        &self.journal.boundaries
    }
}

/// Checkpoint local to this stage and run.
#[derive(Clone)]
pub struct Mark {
    sources: Box<[Shadow]>,
    records: usize,
    boundaries: usize,
    dropped: u64,
}

impl Rewind for Stage<'_> {
    type Mark = Mark;

    fn mark(&mut self) -> Mark {
        Mark {
            sources: self.sources.clone(),
            records: self.journal.records.len(),
            boundaries: self.journal.boundaries.len(),
            dropped: self.journal.dropped,
        }
    }

    fn rewind(&mut self, mark: &Mark) {
        self.sources.copy_from_slice(&mark.sources);
        self.journal.records.truncate(mark.records);
        self.journal.boundaries.truncate(mark.boundaries);
        self.journal.dropped = mark.dropped;
    }
}

/// Temporary access to one producer in the shared history.
pub struct Source<'a> {
    producer: ProducerId,
    shadow: &'a mut Shadow,
    journal: &'a mut Journal,
}

impl Source<'_> {
    /// Drop stale associations on a debugger edit or reset without reusing keys.
    pub fn invalidate(&mut self) {
        *self.shadow = Shadow {
            last: self.shadow.last,
            ..Shadow::default()
        };
    }

    fn key(&mut self, at: Time, count: usize) -> Option<EvidenceKey> {
        let ordinal = match self.shadow.last {
            None => Some(0),
            Some(last) if last.at == at => last.ordinal.checked_add(1),
            Some(last) if last.at.domain == at.domain && last.at.edge < at.edge => Some(0),
            Some(_) => None,
        };
        let Some(ordinal) = ordinal else {
            self.journal.lose(count);
            self.invalidate();
            return None;
        };
        let key = EvidenceKey {
            producer: self.producer,
            at,
            ordinal,
        };
        self.shadow.last = Some(key);
        self.journal.admit(count).then_some(key)
    }

    /// Forward instruction probes only once per occurrence. The adapter maps
    /// the master to this producer and supplies the CPU's clock domain.
    pub fn probe(&mut self, domain: DomainId, event: &ProbeEvent) {
        match *event {
            ProbeEvent::Insn { pc, at, .. } => {
                let at = Time { domain, edge: at };
                self.complete_through(at);
                self.shadow.open = None;
                if let Some(key) = self.key(at, 1) {
                    self.journal.boundaries.push(Boundary::Start { key, pc });
                    self.shadow.open = Some(Open {
                        start: key,
                        pc,
                        bytes: 0,
                        expected: None,
                    });
                }
            }
            ProbeEvent::InsnEnd { at, .. } => self.shadow.end = Some(Time { domain, edge: at }),
            ProbeEvent::Accept {
                at,
                kind: InputKind::Reset,
                ..
            } => {
                self.complete_through(Time { domain, edge: at });
                self.invalidate();
            }
            ProbeEvent::Accept {
                kind: InputKind::Halted,
                ..
            } => {
                // Z80 HALT announces both InsnEnd and Halted at the next
                // edge during an earlier sample. Keep the pair private until
                // that edge is retained. A fault halt has no such retirement.
                self.shadow.ir = None;
                self.shadow.irc = None;
                self.shadow.z80 = None;
                if self.shadow.end.is_none() {
                    self.shadow.open = None;
                }
            }
            _ => {}
        }
    }

    /// A future announcement stays private until its edge is retained.
    pub fn finish(&mut self, exclusive: Time) {
        if let Some(edge) = exclusive.edge.checked_sub(1) {
            self.complete_through(Time { edge, ..exclusive });
        }
    }

    fn complete_through(&mut self, at: Time) {
        if let Some(end) = self.shadow.end
            && end.domain == at.domain
            && end.edge <= at.edge
        {
            self.shadow.end = None;
            let open = self.shadow.open.take();
            if let Some(key) = self.key(end, 1) {
                self.journal.boundaries.push(Boundary::End {
                    key,
                    start: open.map(|o| o.start),
                    bytes: open
                        .filter(|o| o.bytes != 0 && o.expected.is_none_or(|n| n == o.bytes))
                        .map(|o| o.bytes),
                });
            }
        }
    }

    /// The ordinal still advances when the journal fills. An independent
    /// writer ring can therefore retain a key after the cycle row was lost.
    pub(crate) fn last_key(&self) -> Option<EvidenceKey> {
        self.shadow.last
    }

    pub(crate) fn open_pc(&self) -> Option<u32> {
        self.shadow.open.map(|open| open.pc)
    }

    /// An atomic device operation can discard a prefix of fully overwritten
    /// strobes. Keep its original iteration numbers and account for the loss.
    pub(crate) fn skip_prefix(&mut self, first: EvidenceKey, lost: u64) {
        debug_assert_eq!(first.producer, self.producer);
        debug_assert!(
            self.shadow
                .last
                .is_none_or(|key| key.at.edge < first.at.edge)
        );
        self.shadow.last = Some(EvidenceKey {
            ordinal: first.ordinal.checked_sub(1).expect("nonempty prefix"),
            ..first
        });
        self.journal.dropped = self.journal.dropped.saturating_add(lost);
    }

    /// Stage a whole transfer at its effect, including data reads and writes.
    pub fn cycle(&mut self, at: Time, sample: Sample<'_>) {
        self.complete_through(at);
        let program = self.shadow.z80.take().filter(|&(seq, address, _)| {
            seq == sample.seq
                && u64::from(address) == sample.logical
                && matches!(sample.kind, CycleKind::Fetch | CycleKind::Read)
        });
        let Some(event) = self.key(at, sample.fragments.len()) else {
            if sample.kind == CycleKind::Fetch {
                self.shift(None);
            }
            if program.is_some() {
                self.shadow.open = None;
            }
            return;
        };
        let first = self.journal.records.len();
        let role = match (program, sample.kind) {
            (Some(_), CycleKind::Fetch) => CycleRole::Opcode,
            (Some(_), CycleKind::Read) => CycleRole::Operand,
            _ => sample.role,
        };
        for f in sample.fragments {
            self.journal.records.push(EvidenceRecord {
                part: EvidencePart {
                    event,
                    byte: f.byte,
                },
                logical: sample.logical,
                kind: EvidenceKind::Cycle {
                    kind: sample.kind,
                    role,
                    status: f.status,
                },
                backing: f.backing,
                size: f.size,
                data: f.data,
            });
        }
        let fetch = Fetch {
            first,
            end: self.journal.records.len(),
        };
        if let Some((_, _, value)) = program {
            self.consume(at, Some(fetch), &[value]);
        } else if sample.kind == CycleKind::Fetch {
            self.shift(Some(fetch));
        }
    }

    // Only decode can consume these candidates. A redirect always reads the
    // target pair before the next Insn. Even the discarded reads on expired
    // DBcc and TRAPV are displaced by that pair (top-m68000/microprogram.json
    // forms 1291, 1388 and 1402). No lookup by PC, data, or current bank.
    fn shift(&mut self, newest: Option<Fetch>) {
        self.shadow.ir = self.shadow.irc;
        self.shadow.irc = newest;
    }

    /// The Z80 callback immediately precedes After, even for an indexed
    /// terminal opcode. Consume its receipt exactly once on that transfer.
    /// The 68000 callback follows Insn or exposes IRC at a dispatch phase.
    pub fn decode(&mut self, at: Time, event: DecodeEvent) {
        self.complete_through(at);
        match event {
            DecodeEvent::M68kWord { address, word } => {
                let Some(open) = &mut self.shadow.open else {
                    return;
                };
                if open.pc.wrapping_add(open.bytes) != address
                    || open.expected.is_some_and(|len| open.bytes >= len)
                {
                    return;
                }
                let origin = if open.bytes == 0 {
                    open.expected = Some(u32::from(listing::m68k_bytes(word)));
                    self.shadow.ir.take()
                } else {
                    self.shadow.irc
                };
                let origin = origin.filter(|fetch| {
                    self.journal
                        .records
                        .get(fetch.first)
                        .is_some_and(|row| row.logical == u64::from(address & 0x00ff_ffff))
                });
                self.consume(at, origin, &word.to_be_bytes());
            }
            DecodeEvent::Z80Byte {
                seq,
                address,
                value,
            } => {
                self.shadow.z80 = Some((seq, address, value));
            }
        }
    }

    // Some boards apply the effect before the CPU takes the result on
    // that same tick. The adapter verifies the transaction sequence and
    // passes the provisional row index. No retained row can be amended.
    pub(crate) fn decoded_z80(&mut self, at: Time, index: usize, address: u32, value: u8) {
        let Some(row) = self.journal.records.get_mut(index) else {
            return;
        };
        if row.part.event.at != at
            || row.part.event.producer != self.producer
            || row.logical != u64::from(address)
            || row.data != u32::from(value)
        {
            return;
        }
        let EvidenceKind::Cycle {
            kind, ref mut role, ..
        } = row.kind
        else {
            return;
        };
        *role = match kind {
            CycleKind::Fetch => CycleRole::Opcode,
            CycleKind::Read => CycleRole::Operand,
            _ => return,
        };
        self.consume(
            at,
            Some(Fetch {
                first: index,
                end: index + 1,
            }),
            &[value],
        );
    }

    fn consume(&mut self, at: Time, origin: Option<Fetch>, data: &[u8]) {
        let Some(mut open) = self.shadow.open else {
            return;
        };
        let (size, value) = match *data {
            [byte] => (Size::Byte, u32::from(byte)),
            [a, b] => (Size::Word, u32::from(u16::from_le_bytes([a, b]))),
            _ => unreachable!(),
        };
        let origin = origin.filter(|fetch| {
            let parts = &self.journal.records[fetch.first..fetch.end];
            let mut offset = 0;
            for part in parts {
                let end = offset + part.size as usize;
                if part.part.byte as usize != offset
                    || data.get(offset..end) != Some(&part.data.to_le_bytes()[..part.size as usize])
                {
                    return false;
                }
                offset = end;
            }
            offset == data.len()
        });
        let count = origin.map_or(1, |fetch| fetch.end - fetch.first);
        let Some(event) = self.key(at, count) else {
            self.shadow.open = None;
            return;
        };
        let logical = u64::from(open.pc);
        if let Some(fetch) = origin {
            for index in fetch.first..fetch.end {
                let part = self.journal.records[index];
                self.journal.records.push(EvidenceRecord {
                    part: EvidencePart {
                        event,
                        byte: open.bytes + part.part.byte,
                    },
                    logical,
                    kind: EvidenceKind::Instruction {
                        fetch: Some(part.part),
                    },
                    ..part
                });
            }
        } else {
            self.journal.records.push(EvidenceRecord {
                part: EvidencePart {
                    event,
                    byte: open.bytes,
                },
                logical,
                kind: EvidenceKind::Instruction { fetch: None },
                backing: EvidenceBacking::Unknown,
                size,
                data: value,
            });
        }
        open.bytes += size as u32;
        self.shadow.open = Some(open);
    }
}

const PAGE_BYTES: usize = 4096;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct PageKey {
    store: StoreId,
    number: u64,
    producer: ProducerId,
}

struct Page {
    key: PageKey,
    // Empty only during admission of a split event.
    flags: Option<Box<[CdlFlags; PAGE_BYTES]>>,
}

/// Opt-in, host-only CDL for one composition. Producer IDs never index a
/// legacy CPU mask. A write that modifies previously executed storage adds
/// `MODIFIED_CODE` to the writer's plane and thus to the store union.
pub struct SparseCdl<'a> {
    producers: &'a [ProducerDescriptor],
    stores: Cow<'a, [StoreDescriptor]>,
    planes: Cow<'a, [EvidencePlane]>,
    writable: Cow<'a, [StoreId]>,
    pages: Vec<Page>,
    ram_code_writes: u64,
    dropped: u64,
}

// Charge the full index even when sparse, plus the borrowed writable set.
// The family must fit all journal, staging and rollback data in the balance.
const _: () = assert!(SparseCdl::MAX_PAYLOAD_BYTES + MAX_VIEW_BYTES <= MAX_BYTES);

impl<'a> SparseCdl<'a> {
    /// Shared by all stores and producers. A high offset costs one page.
    pub const MAX_PAGES: usize = 1024;
    /// Maximum coverage payload including metadata, within the ADR-0084 budget.
    pub const MAX_PAYLOAD_BYTES: usize = size_of::<Self>()
        + MAX_STORES * size_of::<StoreId>()
        + Self::MAX_PAGES * (size_of::<Page>() + size_of::<[CdlFlags; PAGE_BYTES]>());
    /// Maximum number of bytes queried at a time, including across page edges.
    pub const MAX_READ_BYTES: usize = PAGE_BYTES;

    /// Use the composition's sorted dictionaries. `writable` lists the stores
    /// that accept hardware writes, independently of debugger edit/freeze policy.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for invalid dictionaries or an
    /// unsorted, repeated or unknown writable store.
    pub fn new(
        producers: &'a [ProducerDescriptor],
        stores: &'a [StoreDescriptor],
        planes: &'a [EvidencePlane],
        writable: &'a [StoreId],
    ) -> Result<Self, DebugError> {
        Self::with_stores(producers, Cow::Borrowed(stores), planes, writable)
    }

    pub(crate) fn with_stores(
        producers: &'a [ProducerDescriptor],
        stores: Cow<'a, [StoreDescriptor]>,
        planes: &'a [EvidencePlane],
        writable: &'a [StoreId],
    ) -> Result<Self, DebugError> {
        Self::with_dictionary(
            producers,
            stores,
            Cow::Borrowed(planes),
            Cow::Borrowed(writable),
        )
    }

    pub(crate) fn with_dictionary(
        producers: &'a [ProducerDescriptor],
        stores: Cow<'a, [StoreDescriptor]>,
        planes: Cow<'a, [EvidencePlane]>,
        writable: Cow<'a, [StoreId]>,
    ) -> Result<Self, DebugError> {
        EvidenceView::new(producers, &stores, &planes, &[], 0)?;
        if writable.len() > stores.len()
            || !writable.is_sorted_by(|a, b| a < b)
            || writable
                .iter()
                .any(|id| stores.binary_search_by_key(id, |s| s.id).is_err())
        {
            return Err(DebugError::InvalidTarget);
        }
        Ok(Self {
            producers,
            stores,
            planes,
            writable,
            pages: Vec::with_capacity(Self::MAX_PAGES),
            ram_code_writes: 0,
            dropped: 0,
        })
    }

    pub(crate) fn is_writable(&self, store: StoreId) -> bool {
        self.writable.binary_search(&store).is_ok()
    }

    pub(crate) fn view<'b>(
        &'b self,
        records: &'b [EvidenceRecord],
        dropped: u64,
    ) -> Result<EvidenceView<'b>, DebugError> {
        EvidenceView::new(self.producers, &self.stores, &self.planes, records, dropped)
    }

    /// Start an independent, opt-in RAM history using the same validated
    /// composition. The workspace supplies a fresh segment on every attach.
    #[must_use]
    pub fn overlays(
        &self,
        segment: top_host_api::evidence::ContinuitySegment,
    ) -> OverlayHistory<'a> {
        OverlayHistory::new(
            segment,
            self.producers,
            self.stores.clone(),
            self.planes.clone(),
            self.writable.clone(),
        )
    }

    /// Start an independent, opt-in transfer and writer provenance recorder
    /// using the same validated composition.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for an invalid provenance configuration.
    pub fn provenance(
        &self,
        segment: top_host_api::evidence::ContinuitySegment,
        cut: Time,
        config: top_host_api::provenance::ProvenanceConfig,
    ) -> Result<super::provenance::ProvenanceRecorder<'_>, DebugError> {
        let dictionary = self.view(&[], 0)?;
        super::provenance::ProvenanceRecorder::new(dictionary, segment, cut, config)
    }

    /// Apply a newly retained batch once, in semantic order. Supply all
    /// fragments of each event together, after discovery/replay is settled.
    /// A full directory drops the whole offending event, never an old page.
    ///
    /// # Errors
    /// Invalid evidence rejects the entire batch before changing any flags.
    pub fn retain(&mut self, records: &[EvidenceRecord]) -> Result<(), DebugError> {
        self.view(records, 0)?;
        for event in records.chunk_by(|a, b| a.part.event == b.part.event) {
            if !self.admit(event) {
                self.dropped = self.dropped.saturating_add(event.len() as u64);
                continue;
            }
            for row in event {
                if let Some(span) = classified_span(row) {
                    self.mark(row, span);
                }
            }
        }
        Ok(())
    }

    fn admit(&mut self, event: &[EvidenceRecord]) -> bool {
        let original_len = self.pages.len();
        for row in event {
            let Some(span) = classified_span(row) else {
                continue;
            };
            for number in page_number(span.start)..=page_number(span.end - 1) {
                let key = PageKey {
                    store: span.store,
                    number,
                    producer: row.part.event.producer,
                };
                if let Err(index) = self.pages.binary_search_by_key(&key, |p| p.key) {
                    if self.pages.len() == Self::MAX_PAGES {
                        if self.pages.len() != original_len {
                            self.pages.retain(|p| p.flags.is_some());
                        }
                        return false;
                    }
                    self.pages.insert(index, Page { key, flags: None });
                }
            }
        }
        true
    }

    fn mark(&mut self, row: &EvidenceRecord, span: PhysicalSpan) {
        let writable = self.is_writable(span.store);
        for offset in span.start..span.end {
            let flags = match row.kind {
                EvidenceKind::Instruction { .. } if row.part.byte == 0 && offset == span.start => {
                    CdlFlags::CODE
                }
                EvidenceKind::Instruction { .. } => CdlFlags::OPERAND,
                EvidenceKind::Cycle { kind, .. } if kind.is_write() => {
                    let prior = self.flags(span.store, None, offset);
                    CdlFlags::DATA_WRITE | modified_code(prior, writable, &mut self.ram_code_writes)
                }
                EvidenceKind::Cycle { .. } => CdlFlags::DATA_READ,
            };
            let key = PageKey {
                store: span.store,
                number: page_number(offset),
                producer: row.part.event.producer,
            };
            let index = self
                .pages
                .binary_search_by_key(&key, |p| p.key)
                .expect("admitted page");
            let page = self.pages[index]
                .flags
                .get_or_insert_with(|| Box::new([CdlFlags::NONE; PAGE_BYTES]));
            page[within_page(offset)] |= flags;
        }
    }

    fn flags(&self, store: StoreId, producer: Option<ProducerId>, offset: u64) -> CdlFlags {
        let key = (store, page_number(offset));
        let start = self
            .pages
            .partition_point(|p| (p.key.store, p.key.number) < key);
        self.pages[start..]
            .iter()
            .take_while(|p| (p.key.store, p.key.number) == key)
            .filter(|p| producer.is_none_or(|id| p.key.producer == id))
            .filter_map(|p| p.flags.as_ref())
            .fold(CdlFlags::NONE, |flags, page| {
                flags | page[within_page(offset)]
            })
    }

    /// Read one advertised producer plane, or the physical union for `None`.
    /// Untouched bytes return empty flags without allocating a page.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] for unknown stores, undeclared
    /// planes, oversized reads or ranges outside the physical byte length.
    pub fn read(
        &self,
        store: StoreId,
        producer: Option<ProducerId>,
        offset: u64,
        out: &mut [CdlFlags],
    ) -> Result<(), DebugError> {
        let index = self
            .stores
            .binary_search_by_key(&store, |s| s.id)
            .map_err(|_| DebugError::InvalidTarget)?;
        if out.len() > Self::MAX_READ_BYTES
            || offset
                .checked_add(out.len() as u64)
                .is_none_or(|end| end > self.stores[index].byte_len)
            || producer.is_some_and(|producer| {
                self.planes
                    .binary_search(&EvidencePlane { producer, store })
                    .is_err()
            })
        {
            return Err(DebugError::InvalidTarget);
        }
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.flags(store, producer, offset + i as u64);
        }
        Ok(())
    }

    pub(super) fn populated(&self) -> impl Iterator<Item = top_host_api::MdCdlPlane<'_>> {
        self.pages.iter().filter_map(|page| {
            Some(top_host_api::MdCdlPlane {
                producer: page.key.producer,
                store: page.key.store,
                start: page.key.number * PAGE_BYTES as u64,
                flags: page.flags.as_deref()?,
            })
        })
    }

    /// Number of resident producer pages across the composition.
    #[must_use]
    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    /// Fragments lost to page exhaustion, separate from upstream journal loss.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Count byte writes, including repeated writes of the same value.
    #[must_use]
    pub const fn ram_code_writes(&self) -> u64 {
        self.ram_code_writes
    }

    /// Release all pages and reset history on a clear or discontinuity.
    pub fn clear(&mut self) {
        self.pages.clear();
        self.dropped = 0;
        self.ram_code_writes = 0;
    }
}

fn page_number(offset: u64) -> u64 {
    offset / PAGE_BYTES as u64
}

fn within_page(offset: u64) -> usize {
    usize::try_from(offset % PAGE_BYTES as u64).expect("bounded page offset")
}

// The view already checked status, span, store, producer and provenance.
// Speculative fetches and operand reads alone are not executions or data.
fn classified_span(row: &EvidenceRecord) -> Option<PhysicalSpan> {
    let EvidenceBacking::Physical(span) = row.backing else {
        return None;
    };
    if let EvidenceKind::Cycle { kind, role, .. } = row.kind
        && !kind.is_write()
        && (kind == CycleKind::Fetch || role != CycleRole::Data)
    {
        return None;
    }
    Some(span)
}

#[cfg(test)]
mod staging_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PhysicalCdl, PhysicalCdlSpace};
    use alloc::vec;
    use core::num::NonZeroU8;
    use top_host_api::{
        AddressSpace, CdlConfig, Time, TraceCpuMask,
        evidence::{CycleStatus, EvidenceKey, EvidencePart, ProducerKind, Size},
    };

    const A: ProducerId = ProducerId(7);
    const B: ProducerId = ProducerId(9);
    const DMA: ProducerId = ProducerId(500);
    const RAM: StoreId = StoreId(1);
    const ROM: StoreId = StoreId(400);
    const CPU: ProducerDescriptor = ProducerDescriptor {
        id: A,
        name: "left",
        kind: ProducerKind::Cpu { isa: "test16" },
        source: None,
        space: AddressSpace(0),
        unit: NonZeroU8::MIN,
    };
    const PRODUCERS: [ProducerDescriptor; 3] = [
        CPU,
        ProducerDescriptor {
            id: B,
            name: "right",
            ..CPU
        },
        ProducerDescriptor {
            id: DMA,
            name: "copy",
            kind: ProducerKind::Dma,
            unit: NonZeroU8::new(2).unwrap(),
            ..CPU
        },
    ];
    const STORES: [StoreDescriptor; 2] = [
        StoreDescriptor {
            id: RAM,
            name: "scratch",
            byte_len: u64::MAX,
        },
        StoreDescriptor {
            id: ROM,
            name: "bank",
            byte_len: 32 << 20,
        },
    ];
    const PLANES: [EvidencePlane; 4] = [
        EvidencePlane {
            producer: A,
            store: RAM,
        },
        EvidencePlane {
            producer: A,
            store: ROM,
        },
        EvidencePlane {
            producer: B,
            store: RAM,
        },
        EvidencePlane {
            producer: DMA,
            store: RAM,
        },
    ];

    fn log() -> SparseCdl<'static> {
        SparseCdl::new(&PRODUCERS, &STORES, &PLANES, &[RAM]).unwrap()
    }

    fn cycle(
        producer: ProducerId,
        ordinal: u32,
        kind: CycleKind,
        store: StoreId,
        start: u64,
    ) -> EvidenceRecord {
        EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    producer,
                    at: Time::md(10),
                    ordinal,
                },
                byte: 0,
            },
            logical: 0x1000,
            kind: EvidenceKind::Cycle {
                kind,
                status: CycleStatus::Ok,
                role: CycleRole::Data,
            },
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store,
                start,
                end: start + 1,
            }),
            size: Size::Byte,
            data: 0x52,
        }
    }

    fn instruction(store: StoreId, start: u64, size: Size) -> EvidenceRecord {
        let row = cycle(A, 2, CycleKind::Fetch, store, start);
        let mut fetch = row.part;
        fetch.event.ordinal = 1;
        EvidenceRecord {
            kind: EvidenceKind::Instruction { fetch: Some(fetch) },
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store,
                start,
                end: start + size as u64,
            }),
            size,
            ..row
        }
    }

    fn read<const N: usize>(
        log: &SparseCdl<'_>,
        store: StoreId,
        producer: Option<ProducerId>,
        offset: u64,
    ) -> [CdlFlags; N] {
        let mut out = [CdlFlags::NONE; N];
        log.read(store, producer, offset, &mut out).unwrap();
        out
    }

    #[test]
    fn aliases_share_one_store_but_equal_offsets_and_same_isa_producers_stay_distinct() {
        let mut log = log();
        let alias = EvidenceRecord {
            logical: 0x9000,
            ..cycle(A, 3, CycleKind::Read, RAM, 7)
        };
        log.retain(&[
            instruction(RAM, 7, Size::Byte),
            alias,
            cycle(B, 0, CycleKind::Read, RAM, 7),
            cycle(A, 4, CycleKind::Read, ROM, 7),
        ])
        .unwrap();
        assert_eq!(log.pages(), 3);
        assert_eq!(
            read(&log, RAM, Some(A), 7),
            [CdlFlags::CODE | CdlFlags::DATA_READ]
        );
        assert_eq!(read(&log, RAM, Some(B), 7), [CdlFlags::DATA_READ]);
        assert_eq!(read(&log, RAM, Some(DMA), 7), [CdlFlags::NONE]);
        assert_eq!(read(&log, ROM, None, 7), [CdlFlags::DATA_READ]);
        assert_eq!(
            log.read(ROM, Some(B), 0, &mut []),
            Err(DebugError::InvalidTarget)
        );
    }

    #[test]
    fn later_dma_writes_count_each_operand_write_without_claiming_execution() {
        let mut log = log();
        let mut operand = instruction(RAM, 4096, Size::Byte);
        operand.part.byte = 1;
        log.retain(&[
            cycle(DMA, 0, CycleKind::Write, RAM, 4095),
            instruction(RAM, 4095, Size::Byte),
            operand,
            cycle(B, 0, CycleKind::Read, RAM, 4096),
        ])
        .unwrap();
        assert_eq!(log.ram_code_writes(), 0);
        let write = EvidenceRecord {
            size: Size::Word,
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store: RAM,
                start: 4096,
                end: 4098,
            }),
            ..cycle(DMA, 1, CycleKind::RmwWrite, RAM, 4096)
        };
        log.retain(&[write, cycle(DMA, 2, CycleKind::Write, RAM, 4096)])
            .unwrap();
        let modified = CdlFlags::DATA_WRITE | CdlFlags::MODIFIED_CODE;
        assert_eq!(
            read(&log, RAM, None, 4095),
            [
                CdlFlags::CODE | CdlFlags::DATA_WRITE,
                CdlFlags::OPERAND | CdlFlags::DATA_READ | modified,
                CdlFlags::DATA_WRITE,
            ]
        );
        assert_eq!(read(&log, RAM, Some(A), 4096), [CdlFlags::OPERAND]);
        assert_eq!(read(&log, RAM, Some(B), 4096), [CdlFlags::DATA_READ]);
        assert_eq!(read(&log, RAM, Some(DMA), 4096), [modified]);
        assert_eq!(log.ram_code_writes(), 2);
        log.clear();
        assert_eq!((log.pages(), log.ram_code_writes()), (0, 0));
        assert_eq!(read(&log, RAM, None, 4096), [CdlFlags::NONE]);
    }

    #[test]
    fn only_consumed_instructions_and_backed_data_classify_bytes() {
        let mut log = log();
        let mut rows = vec![cycle(A, 0, CycleKind::Fetch, RAM, 0)];
        for (ordinal, role) in [
            (1, CycleRole::Opcode),
            (2, CycleRole::Operand),
            (3, CycleRole::Dummy),
        ] {
            rows.push(EvidenceRecord {
                kind: EvidenceKind::Cycle {
                    kind: CycleKind::Read,
                    status: CycleStatus::Ok,
                    role,
                },
                ..cycle(A, ordinal, CycleKind::Read, RAM, 0)
            });
        }
        for (ordinal, backing) in [
            (4, EvidenceBacking::IgnoredWrite),
            (5, EvidenceBacking::Unbacked),
            (6, EvidenceBacking::Unknown),
        ] {
            rows.push(EvidenceRecord {
                backing,
                ..cycle(A, ordinal, CycleKind::Write, RAM, 0)
            });
        }
        log.retain(&rows).unwrap();
        assert_eq!((log.pages(), log.dropped()), (0, 0));

        // A physically committed dummy write is still a storage effect.
        let mut write = cycle(A, 7, CycleKind::Write, RAM, 0);
        write.kind = EvidenceKind::Cycle {
            kind: CycleKind::Write,
            status: CycleStatus::Ok,
            role: CycleRole::Dummy,
        };
        log.retain(&[write]).unwrap();
        assert_eq!(read(&log, RAM, None, 0), [CdlFlags::DATA_WRITE]);
    }

    #[test]
    fn high_banks_sparse_holes_and_last_byte_do_not_allocate_the_address_span() {
        let mut log = log();
        let high = (16 << 20) - 1;
        log.retain(&[
            instruction(ROM, high, Size::Long),
            cycle(A, 3, CycleKind::Write, ROM, high),
            cycle(B, 0, CycleKind::RmwRead, RAM, u64::MAX - 1),
        ])
        .unwrap();
        assert_eq!(log.pages(), 3);
        assert_eq!(
            read(&log, ROM, None, high),
            [
                CdlFlags::CODE | CdlFlags::DATA_WRITE,
                CdlFlags::OPERAND,
                CdlFlags::OPERAND,
                CdlFlags::OPERAND,
            ]
        );
        assert_eq!(log.ram_code_writes(), 0);
        assert_eq!(read(&log, RAM, None, u64::MAX - 1), [CdlFlags::DATA_READ]);
        assert_eq!(read(&log, RAM, None, 1 << 48), [CdlFlags::NONE; 4]);
        assert_eq!(read(&log, ROM, None, 0), [CdlFlags::NONE]);
        assert_eq!(log.pages(), 3);
    }

    #[test]
    fn invalid_storage_ranges_and_batches_leave_no_partial_coverage() {
        let empty = StoreDescriptor {
            byte_len: 0,
            ..STORES[0]
        };
        assert!(SparseCdl::new(&PRODUCERS, &[empty], &[], &[]).is_err());
        assert!(SparseCdl::new(&PRODUCERS, &[], &[], &[RAM]).is_err());
        let mut log = log();
        let mut out = [CdlFlags::CODE];
        let mut buffer = vec![CdlFlags::NONE; SparseCdl::MAX_READ_BYTES + 1];
        log.read(RAM, None, 1, &mut buffer[1..]).unwrap();
        for (store, offset) in [(StoreId(0), 0), (RAM, u64::MAX), (ROM, STORES[1].byte_len)] {
            assert_eq!(
                log.read(store, None, offset, &mut out),
                Err(DebugError::InvalidTarget)
            );
        }
        assert_eq!(out, [CdlFlags::CODE]);
        assert_eq!(
            log.read(RAM, None, 0, &mut buffer),
            Err(DebugError::InvalidTarget)
        );
        let valid = cycle(A, 0, CycleKind::Read, RAM, 0);
        let overflow = EvidenceRecord {
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store: RAM,
                start: u64::MAX,
                end: 0,
            }),
            ..valid
        };
        for bad in [overflow, cycle(B, 0, CycleKind::Write, ROM, 0)] {
            assert_eq!(log.retain(&[valid, bad]), Err(DebugError::InvalidTarget));
        }
        assert_eq!((log.pages(), log.dropped()), (0, 0));
    }

    #[test]
    fn shared_page_ceiling_refuses_complete_events_and_clear_restores_capacity() {
        let mut log = log();
        let limit = SparseCdl::MAX_PAGES;
        assert_eq!(limit, 1024);
        let rows: Vec<_> = (0..u32::try_from(limit - 1).unwrap())
            .map(|n| cycle(B, n, CycleKind::Read, RAM, u64::from(n) * 4096))
            .collect();
        log.retain(&rows).unwrap();
        assert_eq!(log.pages(), limit - 1);

        // Room for only the first of two new pages. Withdraw both fragments.
        let mut second = instruction(ROM, 0, Size::Byte);
        second.part.byte = 1;
        log.retain(&[instruction(RAM, 0, Size::Byte), second])
            .unwrap();
        assert_eq!((log.pages(), log.dropped()), (limit - 1, 2));
        assert_eq!(read(&log, RAM, Some(A), 0), [CdlFlags::NONE]);
        log.retain(&[cycle(DMA, 0, CycleKind::Write, RAM, 0)])
            .unwrap();
        assert_eq!((log.pages(), log.dropped()), (limit, 2));
        assert_eq!(read(&log, RAM, Some(DMA), 0), [CdlFlags::DATA_WRITE]);
        let refused = cycle(A, 3, CycleKind::Read, ROM, 0);
        log.retain(&[refused]).unwrap();
        assert_eq!((log.pages(), log.dropped()), (limit, 3));
        assert_eq!(read(&log, ROM, None, 0), [CdlFlags::NONE]);
        log.retain(&[cycle(DMA, 1, CycleKind::Read, RAM, 1)])
            .unwrap();
        assert_eq!(read(&log, RAM, Some(DMA), 1), [CdlFlags::DATA_READ]);
        assert_eq!(log.pages() * PAGE_BYTES, 4 * 1024 * 1024);
        let payload = core::mem::size_of_val(&log)
            + MAX_STORES * size_of::<StoreId>()
            + log.pages.capacity() * size_of::<Page>()
            + log.pages() * PAGE_BYTES;
        assert_eq!(payload, SparseCdl::MAX_PAYLOAD_BYTES);
        assert!(payload + MAX_VIEW_BYTES <= MAX_BYTES);
        log.clear();
        log.retain(&[refused]).unwrap();
        assert_eq!((log.pages(), log.dropped()), (1, 0));
        assert_eq!(read(&log, ROM, None, 0), [CdlFlags::DATA_READ]);
    }

    #[test]
    fn v1_projection_keeps_raw_cpu_flags_and_unrelated_mask_bits() {
        let space = AddressSpace(31);
        let mut legacy = PhysicalCdl::new(
            CdlConfig {
                cpus: TraceCpuMask::from_bits(0xa3),
            },
            &[PhysicalCdlSpace {
                space,
                len: 2,
                writable: true,
            }],
            0,
        );
        legacy.mark(space, 0, CdlFlags::CODE | CdlFlags::M68K, false);
        legacy.mark(space, 1, CdlFlags::OPERAND | CdlFlags::M68K, false);
        legacy.mark(space, 1, CdlFlags::DATA_WRITE | CdlFlags::Z80, true);
        let mut sparse = log();
        sparse
            .retain(&[
                instruction(RAM, 0, Size::Word),
                cycle(B, 0, CycleKind::Write, RAM, 1),
            ])
            .unwrap();
        assert_eq!(
            read(&sparse, RAM, None, 0).map(CdlFlags::bits),
            [0x01, 0x4a]
        );
        assert_eq!(legacy.config().cpus.bits(), 0xa3);
        assert_eq!(
            legacy
                .read(space, 0, 2)
                .unwrap()
                .iter()
                .map(|f| f.bits())
                .collect::<Vec<_>>(),
            [0x11, 0x7a]
        );
        assert_eq!(legacy.summary().ram_code_writes, 1);
    }
}

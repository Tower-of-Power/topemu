// SPDX-License-Identifier: MPL-2.0
//! Bounded, read-only physical debug evidence (ADR-0084). A view borrows a
//! single retained history. No dictionary key indexes a legacy CPU mask.

use super::{AddressSpace, DebugError, ProfileAddress, SourceId};
use alloc::{
    string::String,
    sync::{Arc, Weak},
    vec::Vec,
};
use core::num::NonZeroU8;
use top_bus::observe::InstructionStart;
pub use top_bus::observe::{
    EvidenceBacking, EvidenceKey, EvidenceKind, EvidencePart, EvidenceRecord, PhysicalSpan,
    ProducerId, StoreId,
};
pub use top_bus::{CycleKind, CycleRole, CycleStatus, Size};

pub const MAX_PRODUCERS: usize = 64;
pub const MAX_STORES: usize = 256;
pub const MAX_PLANES: usize = 1_024;
pub const MAX_RECORDS: usize = 32_768;
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_NAME_BYTES: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProducerKind {
    Cpu { isa: &'static str },
    Dma,
    Device,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProducerDescriptor {
    pub id: ProducerId,
    pub name: &'static str,
    pub kind: ProducerKind,
    /// Corresponding debugger source when exposed by the session.
    pub source: Option<SourceId>,
    pub space: AddressSpace,
    /// Bytes per logical address increment. Physical spans always count bytes.
    pub unit: NonZeroU8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoreDescriptor {
    pub id: StoreId,
    pub name: &'static str,
    pub byte_len: u64,
}

/// An explicitly supported pairing. An empty plane is still selectable.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct EvidencePlane {
    pub producer: ProducerId,
    pub store: StoreId,
}

/// One uninterrupted observation history in a debugger workspace (ADR-0086).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ContinuitySegment(pub u64);

/// One installation of an image, even when it restores identical bytes.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct OccurrenceId {
    pub segment: ContinuitySegment,
    /// Assigned in retained application order across the segment.
    pub ordinal: u64,
}

/// SHA-256 of the complete immutable image in increasing physical byte order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContentDigest(pub [u8; 32]);

/// Content can be unknown or shared. Only the occurrence identifies a load.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImageGeneration {
    pub occurrence: OccurrenceId,
    pub digest: Option<ContentDigest>,
}

/// A contiguous mapping within one generation. Construct from the dictionary
/// and the event-time window with [`EvidenceView::location_scope`].
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LocationScope {
    plane: EvidencePlane,
    cpu: Option<SourceId>,
    space: AddressSpace,
    occurrence: OccurrenceId,
    first: u64,
    end: u64,
    physical_start: u64,
    unit: NonZeroU8,
}

impl LocationScope {
    /// Debugger source of this CPU instance, if advertised by the composition.
    #[must_use]
    pub const fn cpu(self) -> Option<SourceId> {
        self.cpu
    }

    #[must_use]
    pub const fn plane(self) -> EvidencePlane {
        self.plane
    }

    #[must_use]
    pub const fn space(self) -> AddressSpace {
        self.space
    }

    #[must_use]
    pub const fn occurrence(self) -> OccurrenceId {
        self.occurrence
    }

    #[must_use]
    pub const fn unit(self) -> NonZeroU8 {
        self.unit
    }

    #[must_use]
    pub const fn physical_start(self) -> u64 {
        self.physical_start
    }

    /// Half-open window in producer address units.
    #[must_use]
    pub const fn logical(self) -> core::ops::Range<u64> {
        self.first..self.end
    }

    /// Never mask or wrap a PC into the window.
    #[must_use]
    pub fn at(self, logical: u64) -> Option<QualifiedLocation> {
        self.logical()
            .contains(&logical)
            .then_some(QualifiedLocation {
                scope: self,
                logical,
            })
    }
}

/// A logical address and its proven physical backing in one occurrence.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct QualifiedLocation {
    scope: LocationScope,
    logical: u64,
}

impl QualifiedLocation {
    #[must_use]
    pub const fn scope(self) -> LocationScope {
        self.scope
    }

    #[must_use]
    pub const fn logical(self) -> u64 {
        self.logical
    }

    /// Byte offset of the first lane. Construction bounds the whole window.
    #[must_use]
    pub fn physical_offset(self) -> u64 {
        self.scope.physical_start
            + (self.logical - self.scope.first) * u64::from(self.scope.unit.get())
    }
}

/// Maximum distinct windows per trace epoch or per CPU profile. Admission is
/// first-seen. Eviction from a rolling trace never renumbers the dictionary.
pub const MAX_INSTRUCTION_CONTEXTS: usize = 1024;

/// Complete event-time identity. Slot and selector are independent of the
/// physical byte base, even on boards with several identical cartridges.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct InstructionMapping {
    pub scope: LocationScope,
    pub slot: Option<u64>,
    pub bank: Option<u64>,
}

impl InstructionMapping {
    #[must_use]
    pub fn legacy_bank(self) -> Option<u16> {
        self.bank.and_then(|bank| u16::try_from(bank).ok())
    }
}

/// Keep the original callback and its sampled mapping together until retention.
/// This sidecar leaves the MD observer payload and Play unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MappedStart {
    pub start: InstructionStart,
    pub mapping: Option<InstructionMapping>,
}

/// A reference in one capture. LOST is distinct from an unqualified start.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ContextId(u16);

impl ContextId {
    /// Only trace rows can carry this marker. Never aggregate on it.
    pub const LOST: Self = Self(u16::MAX);

    #[must_use]
    pub const fn index(self) -> u16 {
        self.0
    }
}

/// The sorted index contains only IDs. Equality uses all mapping fields,
/// including the producer, logical window, physical base and occurrence.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ContextDictionary {
    rows: Vec<InstructionMapping>,
    sorted: Vec<ContextId>,
    dropped: u64,
}

impl ContextDictionary {
    #[must_use]
    pub fn get(&self, id: ContextId) -> Option<InstructionMapping> {
        self.rows.get(usize::from(id.0)).copied()
    }

    #[must_use]
    pub fn rows(&self) -> &[InstructionMapping] {
        &self.rows
    }

    /// Retained projections lost to capacity or an out-of-window PC.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    fn intern(&mut self, pc: u32, mapping: InstructionMapping) -> ContextId {
        if mapping.scope.at(u64::from(pc)).is_some() {
            match self
                .sorted
                .binary_search_by_key(&mapping, |id| self.rows[usize::from(id.0)])
            {
                Ok(index) => return self.sorted[index],
                Err(index) if self.rows.len() < MAX_INSTRUCTION_CONTEXTS => {
                    let id = ContextId(u16::try_from(self.rows.len()).expect("bounded dictionary"));
                    self.rows.push(mapping);
                    self.sorted.insert(index, id);
                    return id;
                }
                Err(_) => {}
            }
        }
        self.dropped = self.dropped.saturating_add(1);
        ContextId::LOST
    }

    /// Project once after withdrawal and replay. A full selector supersedes
    /// the compatibility field, even when it cannot fit in that field.
    #[must_use]
    pub fn project(&mut self, sample: MappedStart) -> ProfileAddress {
        let pc = sample.start.pc;
        if let Some(mapping) = sample.mapping {
            return self.project_mapping(pc, mapping);
        }
        ProfileAddress {
            pc,
            bank: sample.start.bank,
            context: None,
        }
    }

    /// Independently sampled location, for example a saved return site.
    #[must_use]
    pub fn project_mapping(&mut self, pc: u32, mapping: InstructionMapping) -> ProfileAddress {
        let context = self.intern(pc, mapping);
        ProfileAddress {
            pc,
            // Only an admitted mapping can attest to the bank at this PC.
            bank: self.get(context).and_then(InstructionMapping::legacy_bank),
            context: Some(context),
        }
    }
}

/// A transition proven by execution. An interrupt or exception supersedes
/// normal flow, even if its handler happens to have the predicted PC.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum EdgeKind {
    Call,
    Jump,
    Branch,
    Fallthrough,
    Return,
    ReturnMismatch,
    Interrupt,
    Exception,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct EdgeKey {
    pub origin: QualifiedLocation,
    pub destination: QualifiedLocation,
    pub kind: EdgeKind,
}

/// Link to a successful read fragment identified by the producer as an
/// input to a transfer. Its journal row can expire independently.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContributingRead(EvidencePart, ContinuitySegment);

impl ContributingRead {
    #[must_use]
    pub const fn segment(self) -> ContinuitySegment {
        self.1
    }

    #[must_use]
    pub const fn part(self) -> EvidencePart {
        self.0
    }
}

/// One resident aggregate. Times are the destination's execution edges.
/// Context belongs to the most recent traversal, including absent evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ObservedEdge {
    pub key: EdgeKey,
    pub count: u64,
    /// True once a further traversal could no longer be counted.
    pub saturated: bool,
    pub first: crate::Time,
    pub last: crate::Time,
    pub read: Option<ContributingRead>,
    pub delay_slot: Option<QualifiedLocation>,
}

/// Worst-case payload of one full view, including all referenced names.
/// Collectors must share the remaining byte budget with derived coverage.
pub const MAX_VIEW_BYTES: usize = MAX_PRODUCERS
    * (size_of::<ProducerDescriptor>() + 2 * MAX_NAME_BYTES)
    + MAX_STORES * (size_of::<StoreDescriptor>() + MAX_NAME_BYTES)
    + MAX_PLANES * size_of::<EvidencePlane>()
    + MAX_RECORDS * size_of::<EvidenceRecord>();
const _: () = assert!(MAX_VIEW_BYTES <= MAX_BYTES);

/// One contiguous installation in physical RAM. The bytes
/// belong only to this interval. A later write may leave several live pieces.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OverlayInstallation {
    /// Original executable window, including superseded bytes. Non-code
    /// stores have no CPU scope.
    pub scope: Option<crate::evidence::LocationScope>,
    pub generation: crate::evidence::ImageGeneration,
    pub span: crate::evidence::PhysicalSpan,
    pub bytes: alloc::vec::Vec<u8>,
    pub active: alloc::vec::Vec<crate::evidence::PhysicalSpan>,
    pub event: crate::evidence::EvidenceKey,
    /// Absent for a first observation without a captured writer.
    pub writer: Option<crate::provenance::TransferKind>,
    pub pc: Option<u64>,
    pub source: Option<crate::evidence::PhysicalSpan>,
    /// Reserved for an independently proven loader attribution.
    pub label: Option<alloc::string::String>,
}

/// A whole pinned storage occurrence with its physical labels at the cut.
/// Order labels by strictly increasing byte offset. Never resolve a label
/// through a logical window that may have changed since the observation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EvidenceImage {
    pub store: StoreId,
    pub generation: u64,
    pub writable: bool,
    pub bytes: Arc<[u8]>,
    pub labels: Arc<[(u64, String)]>,
}

/// Event-time metadata parallel to the retained fragments. A missing
/// occurrence or map is a loss, never an invitation to use the current bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EvidenceOrigin {
    pub generation: Option<u64>,
    pub mapping_revision: Option<u64>,
}

/// ADR-0085 inputs borrowed together in one stopped debugger operation.
pub struct EvidenceCut<'a> {
    pub view: EvidenceView<'a>,
    pub cut: crate::Time,
    pub mapping_revision: u64,
    pub symbol_revision: u64,
    pub origins: &'a [EvidenceOrigin],
    /// Strictly ordered by (store, generation).
    pub images: &'a [EvidenceImage],
    /// The session holds the sole strong reference across ordinary stops
    /// and edits. Drop it on history discontinuity or integrity admission.
    /// Readers must never retain a strong reference.
    pub access: Weak<()>,
}

/// Optional capability returned by [`crate::Probe::physical_evidence`].
pub trait PhysicalEvidence {
    /// Borrow the retained records at the current cut without running the machine.
    ///
    /// # Errors
    /// Return `Unavailable` while disabled or `Refused` under integrity policy.
    fn read(&self) -> Result<EvidenceView<'_>, DebugError>;

    /// Canonical mapping for a stopped logical memory inspection at this cut.
    /// Never use it to qualify historical events or queued instructions.
    ///
    /// # Errors
    /// Return `Unavailable` for unknown backing or generation and `Unsupported`
    /// if the session cannot prove the mapping.
    fn mapped_scope(&self, _source: SourceId, _logical: u64) -> Result<LocationScope, DebugError> {
        Err(DebugError::Unsupported)
    }

    /// Pin the selected images and lend the corresponding retained prefix.
    ///
    /// # Errors
    /// `Unsupported` for record-only adapters. Otherwise the same refusals as
    /// [`Self::read`]. A failure must leave the capture intact.
    fn freeze(&self) -> Result<EvidenceCut<'_>, DebugError> {
        Err(DebugError::Unsupported)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EvidenceView<'a> {
    producers: &'a [ProducerDescriptor],
    stores: &'a [StoreDescriptor],
    planes: &'a [EvidencePlane],
    records: &'a [EvidenceRecord],
    /// Count of lost fragments in this history, including staging overflow.
    pub dropped: u64,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME_BYTES
}

fn valid_fetch(origin: EvidenceKey, execution: EvidenceKey) -> bool {
    // Only the composition can order instants across clock domains.
    origin.producer == execution.producer
        && (origin.at.domain != execution.at.domain
            || (origin.at.edge, origin.ordinal) < (execution.at.edge, execution.ordinal))
}

impl<'a> EvidenceView<'a> {
    /// Borrow sorted, unique dictionaries and planes plus records in retained
    /// semantic order. Filtering never removes a dictionary entry.
    ///
    /// # Errors
    /// Returns `InvalidTarget` on overflow, malformed descriptors, undeclared
    /// backing, out-of-bounds fragments or invalid instruction provenance.
    pub fn new(
        producers: &'a [ProducerDescriptor],
        stores: &'a [StoreDescriptor],
        planes: &'a [EvidencePlane],
        records: &'a [EvidenceRecord],
        dropped: u64,
    ) -> Result<Self, DebugError> {
        let view = Self {
            producers,
            stores,
            planes,
            records,
            dropped,
        };
        if producers.len() > MAX_PRODUCERS
            || stores.len() > MAX_STORES
            || planes.len() > MAX_PLANES
            || records.len() > MAX_RECORDS
            || !producers.is_sorted_by(|a, b| a.id < b.id)
            || !stores.is_sorted_by(|a, b| a.id < b.id)
            || !planes.is_sorted_by(|a, b| a < b)
            || producers.iter().any(|p| {
                !valid_name(p.name)
                    || matches!(p.kind, ProducerKind::Cpu { isa } if !valid_name(isa))
            })
            || stores
                .iter()
                .any(|s| !valid_name(s.name) || s.byte_len == 0)
            || planes
                .iter()
                .any(|p| view.producer(p.producer).is_none() || view.store(p.store).is_none())
            || !records.iter().all(|record| view.valid_record(record))
        {
            return Err(DebugError::InvalidTarget);
        }
        Ok(view)
    }

    fn producer(&self, id: ProducerId) -> Option<&ProducerDescriptor> {
        let index = self.producers.binary_search_by_key(&id, |p| p.id).ok()?;
        self.producers.get(index)
    }

    fn store(&self, id: StoreId) -> Option<&StoreDescriptor> {
        let index = self.stores.binary_search_by_key(&id, |s| s.id).ok()?;
        self.stores.get(index)
    }

    fn valid_record(&self, record: &EvidenceRecord) -> bool {
        let producer = record.part.event.producer;
        let Some(descriptor) = self.producer(producer) else {
            return false;
        };
        let width = record.size as u32;
        if record.part.byte.checked_add(width).is_none()
            || record.data.checked_shr(width * 8).unwrap_or(0) != 0
        {
            return false;
        }
        match record.kind {
            EvidenceKind::Cycle { kind, status, .. } => {
                if matches!(record.backing, EvidenceBacking::Physical(_))
                    && (kind == CycleKind::Pin || status != CycleStatus::Ok)
                {
                    return false;
                }
            }
            EvidenceKind::Instruction { fetch } => {
                if !matches!(descriptor.kind, ProducerKind::Cpu { .. }) {
                    return false;
                }
                match fetch {
                    Some(origin)
                        if valid_fetch(origin.event, record.part.event)
                            && origin.byte.checked_add(width).is_some() => {}
                    None if record.backing == EvidenceBacking::Unknown => {}
                    _ => return false,
                }
            }
        }
        match record.backing {
            EvidenceBacking::Physical(PhysicalSpan { store, start, end }) => {
                start.checked_add(u64::from(width)) == Some(end)
                    && self.store(store).is_some_and(|s| end <= s.byte_len)
                    && self
                        .planes
                        .binary_search(&EvidencePlane { producer, store })
                        .is_ok()
            }
            EvidenceBacking::IgnoredWrite => {
                matches!(record.kind, EvidenceKind::Cycle { kind, .. } if kind.is_write())
            }
            EvidenceBacking::Unknown | EvidenceBacking::Unbacked => true,
        }
    }

    #[must_use]
    pub const fn producers(&self) -> &'a [ProducerDescriptor] {
        self.producers
    }

    #[must_use]
    pub const fn stores(&self) -> &'a [StoreDescriptor] {
        self.stores
    }

    #[must_use]
    pub const fn planes(&self) -> &'a [EvidencePlane] {
        self.planes
    }

    /// Bind one observed, linear window. The caller must split at every
    /// mapping or generation boundary, even between adjacent physical bytes.
    ///
    /// # Errors
    /// Returns `InvalidTarget` for undeclared planes, empty or out-of-store
    /// spans, incomplete address units or a wrapping logical window.
    pub fn location_scope(
        &self,
        producer: ProducerId,
        first: u64,
        span: PhysicalSpan,
        occurrence: OccurrenceId,
    ) -> Result<LocationScope, DebugError> {
        let plane = EvidencePlane {
            producer,
            store: span.store,
        };
        let descriptor = self.producer(producer).ok_or(DebugError::InvalidTarget)?;
        let store = self.store(span.store).ok_or(DebugError::InvalidTarget)?;
        let unit = u64::from(descriptor.unit.get());
        if self.planes.binary_search(&plane).is_err()
            || span.start >= span.end
            || span.end > store.byte_len
            || (span.end - span.start) % unit != 0
        {
            return Err(DebugError::InvalidTarget);
        }
        let end = first
            .checked_add((span.end - span.start) / unit)
            .ok_or(DebugError::InvalidTarget)?;
        Ok(LocationScope {
            plane,
            cpu: match descriptor.kind {
                ProducerKind::Cpu { .. } => descriptor.source,
                ProducerKind::Dma | ProducerKind::Device => None,
            },
            space: descriptor.space,
            occurrence,
            first,
            end,
            physical_start: span.start,
            unit: descriptor.unit,
        })
    }

    /// Check a location against this composition, including the full
    /// mapping window and the producer's logical address unit.
    #[must_use]
    pub fn contains_location(&self, location: QualifiedLocation) -> bool {
        let scope = location.scope();
        self.producer(scope.plane.producer)
            .is_some_and(|p| p.unit == scope.unit && p.space == scope.space)
            && self.planes.binary_search(&scope.plane).is_ok()
            && self.store(scope.plane.store).is_some_and(|store| {
                // LocationScope construction already proved this end fits.
                scope.physical_start + (scope.end - scope.first) * u64::from(scope.unit.get())
                    <= store.byte_len
            })
    }

    /// Identify a data read by its index in this validated view. The
    /// adapter supplies causality. Adjacency alone never establishes it.
    #[must_use]
    pub fn contributing_read(
        &self,
        index: usize,
        segment: ContinuitySegment,
    ) -> Option<ContributingRead> {
        let row = self.records.get(index)?;
        matches!(
            row.kind,
            EvidenceKind::Cycle {
                kind: CycleKind::Read | CycleKind::RmwRead | CycleKind::IoRead,
                role: CycleRole::Data,
                status: CycleStatus::Ok,
            }
        )
        .then_some(ContributingRead(row.part, segment))
    }

    /// Includes ignored writes, unknown origins and unbacked accesses.
    #[must_use]
    pub const fn records(&self) -> &'a [EvidenceRecord] {
        self.records
    }

    /// Iterate only actual physical fragments for this producer and store.
    ///
    /// # Errors
    /// Returns `InvalidTarget` for an unadvertised pair, even on an empty log.
    pub fn select(
        &self,
        plane: EvidencePlane,
    ) -> Result<impl Iterator<Item = &'a EvidenceRecord>, DebugError> {
        if self.planes.binary_search(&plane).is_err() {
            return Err(DebugError::InvalidTarget);
        }
        Ok(self.records.iter().filter(move |r| {
            r.part.event.producer == plane.producer
                && matches!(r.backing, EvidenceBacking::Physical(span) if span.store == plane.store)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CdlFlags, Time, TraceCpuMask};
    use alloc::vec::Vec;
    use top_bus::{Apply, Event, Flow, Observer, ProbeEvent, observe::emit_evidence};

    const LEFT: ProducerId = ProducerId(7);
    const RIGHT: ProducerId = ProducerId(9);
    const DMA: ProducerId = ProducerId(30);
    const ROM: StoreId = StoreId(1);
    const RAM: StoreId = StoreId(4);
    const CPU: ProducerDescriptor = ProducerDescriptor {
        id: LEFT,
        name: "left",
        kind: ProducerKind::Cpu { isa: "test16" },
        source: Some(SourceId(10)),
        space: AddressSpace(0),
        unit: NonZeroU8::MIN,
    };
    const PRODUCERS: [ProducerDescriptor; 3] = [
        CPU,
        ProducerDescriptor {
            id: RIGHT,
            name: "right",
            source: Some(SourceId(11)),
            space: AddressSpace(1),
            ..CPU
        },
        ProducerDescriptor {
            id: DMA,
            name: "copy",
            kind: ProducerKind::Dma,
            source: None,
            space: AddressSpace(2),
            unit: NonZeroU8::new(2).unwrap(),
        },
    ];
    const STORES: [StoreDescriptor; 2] = [
        StoreDescriptor {
            id: ROM,
            name: "program",
            byte_len: 256,
        },
        StoreDescriptor {
            id: RAM,
            name: "scratch",
            byte_len: 128,
        },
    ];
    const fn plane(producer: ProducerId, store: StoreId) -> EvidencePlane {
        EvidencePlane { producer, store }
    }
    const PLANES: [EvidencePlane; 4] = [
        plane(LEFT, ROM),
        plane(LEFT, RAM),
        plane(RIGHT, ROM),
        plane(DMA, RAM),
    ];

    #[derive(Default)]
    struct Capture {
        enabled: bool,
        rows: Vec<EvidenceRecord>,
    }

    impl Observer for Capture {
        type Reason = ();
        const ENABLED: bool = true;
        const PHYSICAL_EVIDENCE: bool = true;

        fn wants_physical_evidence(&self) -> bool {
            self.enabled
        }

        fn record_evidence(&mut self, record: &EvidenceRecord) {
            self.rows.push(*record);
        }

        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
            Flow::Continue
        }
    }

    impl PhysicalEvidence for Capture {
        fn read(&self) -> Result<EvidenceView<'_>, DebugError> {
            if !self.enabled {
                return Err(DebugError::Unavailable);
            }
            EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &self.rows, 0)
        }
    }

    fn cycle(
        producer: ProducerId,
        ordinal: u32,
        kind: CycleKind,
        backing: EvidenceBacking,
    ) -> EvidenceRecord {
        EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    producer,
                    at: Time::md(40),
                    ordinal,
                },
                byte: 0,
            },
            logical: 0xff,
            kind: EvidenceKind::Cycle {
                kind,
                status: CycleStatus::Ok,
                role: if kind == CycleKind::Fetch {
                    CycleRole::Opcode
                } else {
                    CycleRole::Data
                },
            },
            backing,
            size: Size::Byte,
            data: 0x52,
        }
    }

    fn byte(store: StoreId, start: u64) -> EvidenceBacking {
        EvidenceBacking::Physical(PhysicalSpan {
            store,
            start,
            end: start + 1,
        })
    }

    #[test]
    fn simultaneous_reads_keep_both_cpus_and_dma_distinct() {
        let mut capture = Capture {
            enabled: true,
            ..Capture::default()
        };
        for producer in [LEFT, RIGHT] {
            emit_evidence(&mut capture, || {
                cycle(producer, 0, CycleKind::Read, byte(ROM, 255))
            });
        }
        emit_evidence(&mut capture, || EvidenceRecord {
            logical: 3,
            size: Size::Word,
            data: 0x1234,
            ..cycle(
                DMA,
                0,
                CycleKind::Read,
                EvidenceBacking::Physical(PhysicalSpan {
                    store: RAM,
                    start: 6,
                    end: 8,
                }),
            )
        });
        let reader: &dyn PhysicalEvidence = &capture;
        let view = reader.read().unwrap();
        assert_eq!(view.records().len(), 3);
        assert_eq!(view.producers()[0].kind, view.producers()[1].kind);
        for pair in [plane(LEFT, ROM), plane(RIGHT, ROM), plane(DMA, RAM)] {
            let mut rows = view.select(pair).unwrap();
            let row = rows.next().unwrap();
            assert_eq!(row.part.event.producer, pair.producer);
            assert_eq!(row.part.event.at, Time::md(40));
            assert!(rows.next().is_none());
        }
    }

    #[test]
    fn split_prefetch_keeps_same_tick_origins_across_withdrawal() {
        let mut capture = Capture {
            enabled: true,
            ..Capture::default()
        };
        let first = cycle(LEFT, 0, CycleKind::Fetch, byte(ROM, 255));
        let second = EvidenceRecord {
            part: EvidencePart {
                byte: 1,
                ..first.part
            },
            backing: byte(RAM, 0),
            data: 0x73,
            ..first
        };
        for row in [first, second] {
            emit_evidence(&mut capture, || row);
        }
        // A second fetch at the same PC and edge sees a different bank.
        let other = cycle(LEFT, 1, CycleKind::Fetch, byte(ROM, 1));
        emit_evidence(&mut capture, || other);
        let mark = capture.rows.len();
        let execute = |capture: &mut Capture, fetch: EvidenceRecord| {
            emit_evidence(capture, || EvidenceRecord {
                part: EvidencePart {
                    event: EvidenceKey {
                        producer: LEFT,
                        at: Time::md(41),
                        ordinal: 0,
                    },
                    byte: fetch.part.byte,
                },
                kind: EvidenceKind::Instruction {
                    fetch: Some(fetch.part),
                },
                ..fetch
            });
        };
        execute(&mut capture, first);
        execute(&mut capture, second);
        capture.rows.truncate(mark);
        assert_eq!(capture.read().unwrap().records(), [first, second, other]);
        execute(&mut capture, first);
        execute(&mut capture, second);
        let view = capture.read().unwrap();
        assert_eq!(view.records().len(), 5);
        for (row, fetch) in view.records()[mark..].iter().zip([first, second]) {
            assert_eq!(
                row.kind,
                EvidenceKind::Instruction {
                    fetch: Some(fetch.part)
                }
            );
            assert_eq!((row.backing, row.data), (fetch.backing, fetch.data));
        }
        assert_eq!(view.select(plane(LEFT, RAM)).unwrap().count(), 2);
    }

    #[test]
    fn ignored_write_has_no_physical_effect_and_unsupported_pairs_fail() {
        let mut capture = Capture {
            enabled: true,
            ..Capture::default()
        };
        emit_evidence(&mut capture, || {
            cycle(LEFT, 0, CycleKind::Write, EvidenceBacking::IgnoredWrite)
        });
        let view = capture.read().unwrap();
        assert_eq!(view.records()[0].backing, EvidenceBacking::IgnoredWrite);
        assert_eq!(view.select(plane(LEFT, ROM)).unwrap().count(), 0);
        for pair in [
            plane(RIGHT, RAM),
            plane(ProducerId(0), ROM),
            plane(DMA, StoreId(0)),
        ] {
            assert!(matches!(view.select(pair), Err(DebugError::InvalidTarget)));
        }
    }

    #[test]
    fn rejects_invalid_spans_joins_dictionaries_and_excess_records() {
        let read = cycle(LEFT, 0, CycleKind::Read, byte(ROM, 255));
        let invalid = |rows: &[EvidenceRecord]| {
            assert!(matches!(
                EvidenceView::new(&PRODUCERS, &STORES, &PLANES, rows, 0),
                Err(DebugError::InvalidTarget)
            ));
        };
        invalid(&[EvidenceRecord {
            size: Size::Word,
            ..read
        }]);
        invalid(&[EvidenceRecord {
            backing: byte(ROM, 256),
            ..read
        }]);
        invalid(&[EvidenceRecord {
            backing: EvidenceBacking::IgnoredWrite,
            ..read
        }]);
        invalid(&[EvidenceRecord {
            kind: EvidenceKind::Instruction { fetch: None },
            ..read
        }]);
        for (size, data) in [(Size::Byte, 0x100), (Size::Word, 0x1_0000)] {
            invalid(&[EvidenceRecord {
                size,
                data,
                backing: EvidenceBacking::Unbacked,
                ..read
            }]);
        }
        for (kind, status) in [
            (CycleKind::Read, CycleStatus::OpenBus),
            (CycleKind::Write, CycleStatus::BusError),
            (CycleKind::Pin, CycleStatus::Ok),
        ] {
            invalid(&[EvidenceRecord {
                kind: EvidenceKind::Cycle {
                    kind,
                    status,
                    role: CycleRole::Data,
                },
                ..read
            }]);
        }
        invalid(&alloc::vec![read; MAX_RECORDS + 1]);
        assert!(EvidenceView::new(&[CPU, CPU], &STORES, &[], &[], 0).is_err());
        assert!(EvidenceView::new(&PRODUCERS, &STORES, &[PLANES[1], PLANES[0]], &[], 0).is_err());
    }

    #[test]
    fn instruction_links_require_an_earlier_fetch_from_the_same_cpu() {
        let fetch = cycle(LEFT, 1, CycleKind::Fetch, byte(ROM, 255));
        let instruction = |producer, edge, ordinal| EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    producer,
                    at: Time::md(edge),
                    ordinal,
                },
                byte: 0,
            },
            kind: EvidenceKind::Instruction {
                fetch: Some(fetch.part),
            },
            ..fetch
        };
        for row in [
            instruction(RIGHT, 41, 0),
            instruction(LEFT, 39, 2),
            instruction(LEFT, 40, 0),
            instruction(LEFT, 40, 1),
        ] {
            assert!(matches!(
                EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &[row], 0),
                Err(DebugError::InvalidTarget)
            ));
        }
        let rows = [fetch, instruction(LEFT, 40, 2)];
        assert!(EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &rows, 0).is_ok());
    }

    #[test]
    fn disabled_observer_never_resolves_or_receives_evidence() {
        struct Legacy;
        impl Observer for Legacy {
            type Reason = ();
            const ENABLED: bool = true;
            const CYCLE_BACKING: bool = true;

            fn event(&mut self, _: u8, _: &Event) {}
            fn apply(&mut self, _: u16, _: &Apply) {}
            fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
                Flow::Continue
            }
        }

        assert!(Legacy.wants_backing());
        assert!(!Legacy.wants_physical_evidence());
        emit_evidence(&mut Legacy, || panic!("legacy observer opted in"));
        let mut capture = Capture::default();
        emit_evidence(&mut capture, || panic!("disabled backing resolution"));
        assert!(capture.rows.is_empty());
        assert!(matches!(capture.read(), Err(DebugError::Unavailable)));
    }

    #[test]
    fn legacy_cdl_bytes_and_trace_masks_are_unchanged() {
        assert_eq!(size_of::<CdlFlags>(), 1);
        assert_eq!(
            [
                CdlFlags::CODE,
                CdlFlags::OPERAND,
                CdlFlags::DATA_READ,
                CdlFlags::DATA_WRITE,
                CdlFlags::M68K,
                CdlFlags::Z80,
                CdlFlags::MODIFIED_CODE,
                CdlFlags::TLCS900H,
            ]
            .map(CdlFlags::bits),
            [1, 2, 4, 8, 16, 32, 64, 128]
        );
        assert_eq!(
            [
                TraceCpuMask::M68K,
                TraceCpuMask::Z80,
                TraceCpuMask::TLCS900H,
                TraceCpuMask::M6507,
                TraceCpuMask::BOTH,
            ]
            .map(TraceCpuMask::bits),
            [1, 2, 4, 8, 3]
        );
        for raw in 0..=u8::MAX {
            assert_eq!(CdlFlags::from_bits(raw).bits(), raw);
            assert_eq!(TraceCpuMask::from_bits(raw).bits(), raw);
        }
    }
}

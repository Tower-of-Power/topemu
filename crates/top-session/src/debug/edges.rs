// SPDX-License-Identifier: MPL-2.0
//! Opt-in observed transfers (ADR-0084, ADR-0086). A pass journals only
//! executed phases. Aggregation and eviction happen once, after withdrawal
//! and replay are settled, independently of any rolling trace.

use super::SparseCdl;
use alloc::{borrow::Cow, collections::VecDeque, vec::Vec};
use top_core::Rewind;
use top_host_api::{
    DebugError, Time,
    evidence::{
        ContinuitySegment, EdgeKey, EdgeKind, EvidenceKey, EvidencePlane, EvidenceView, MAX_BYTES,
        MAX_PRODUCERS, MAX_VIEW_BYTES, ObservedEdge, ProducerDescriptor, ProducerId, ProducerKind,
        QualifiedLocation, StoreDescriptor,
    },
};
use top_probe::flow::{Flow, FlowEvent, Transfer, TransferKind};
use top_time::Timebase;

#[derive(Clone, Copy, Default)]
enum Phase {
    #[default]
    Idle,
    Running {
        origin: QualifiedLocation,
    },
    Finished {
        origin: QualifiedLocation,
    },
    Retired {
        origin: QualifiedLocation,
        transfer: Transfer,
        slot: Option<QualifiedLocation>,
    },
    InSlot {
        origin: QualifiedLocation,
        transfer: Transfer,
        slot: QualifiedLocation,
    },
    Handler {
        origin: QualifiedLocation,
        kind: EdgeKind,
    },
}

#[derive(Default)]
struct Source {
    last: Option<(u64, EvidenceKey)>,
    // The target may have been loaded into a register several instructions
    // ago. Keep its provenance within this producer's uninterrupted history.
    since: Option<EvidenceKey>,
    phase: Phase,
}

impl Source {
    fn advance(&mut self, event: FlowEvent, clock: &impl Timebase) -> bool {
        let previous = self.last.replace((event.sequence, event.key));
        let Some((sequence, key)) = previous else {
            return true;
        };
        sequence.checked_add(1) == Some(event.sequence) && precedes(key, event.key, clock)
    }
}

fn precedes(a: EvidenceKey, b: EvidenceKey, clock: &impl Timebase) -> bool {
    a.producer == b.producer
        && clock
            .cmp(a.at, b.at)
            .then(a.ordinal.cmp(&b.ordinal))
            .is_lt()
}

/// Host-only history for one uninterrupted composition. Construct only on
/// opt-in. Drop on detach. No data enters a machine image or stop predicate.
pub struct EdgeRecorder<'a> {
    producers: &'a [ProducerDescriptor],
    stores: Cow<'a, [StoreDescriptor]>,
    planes: Cow<'a, [EvidencePlane]>,
    segment: ContinuitySegment,
    first_segment: ContinuitySegment,
    cut: Time,
    sources: Vec<Source>,
    rows: VecDeque<ObservedEdge>,
    capacity: usize,
    journal: Vec<FlowEvent>,
    evicted: u64,
    lost: u64,
}

const _: () = assert!(
    EdgeRecorder::MAX_PAYLOAD_BYTES + SparseCdl::MAX_PAYLOAD_BYTES + MAX_VIEW_BYTES <= MAX_BYTES
);

impl<'a> EdgeRecorder<'a> {
    pub const MAX_EDGES: usize = 256;
    /// Maximum flow events across all producers in one pass. Adapters should
    /// split long runs at retained cuts before this limit (at most 192
    /// ordinary start/retire pairs, fewer with handler or gap events).
    pub const MAX_EVENTS: usize = 384;
    /// The dictionary is already charged to the physical view. Marks hold
    /// only the journal position, time and loss state during tie checks.
    pub const MAX_PAYLOAD_BYTES: usize = size_of::<Self>()
        + MAX_PRODUCERS * size_of::<Source>()
        + Self::MAX_EDGES * size_of::<ObservedEdge>()
        + Self::MAX_EVENTS * size_of::<FlowEvent>()
        + 2 * size_of::<usize>() // recorder and clock references
        + 3 * size_of::<EdgeMark>(); // live cursor and S/T marks

    /// Begin standalone observation at an exclusive cut. No existing records
    /// are replayed. When also staging physical events, use
    /// [`super::Stage::edge_recorder`] to check the combined byte budget.
    ///
    /// # Errors
    /// A zero capacity or one beyond the shared evidence budget is invalid.
    pub fn new(
        view: EvidenceView<'a>,
        segment: ContinuitySegment,
        cut: Time,
        capacity: usize,
    ) -> Result<Self, DebugError> {
        Self::with_stores(
            view.producers(),
            Cow::Borrowed(view.stores()),
            view.planes(),
            segment,
            cut,
            capacity,
        )
    }

    // Native cartridge sizes are session data, not static descriptors.
    pub(in crate::debug) fn with_stores(
        producers: &'a [ProducerDescriptor],
        stores: Cow<'a, [StoreDescriptor]>,
        planes: impl Into<Cow<'a, [EvidencePlane]>>,
        segment: ContinuitySegment,
        cut: Time,
        capacity: usize,
    ) -> Result<Self, DebugError> {
        if !(1..=Self::MAX_EDGES).contains(&capacity) {
            return Err(DebugError::InvalidTarget);
        }
        let planes = planes.into();
        EvidenceView::new(producers, &stores, &planes, &[], 0)?;
        Ok(Self {
            producers,
            stores,
            planes,
            segment,
            first_segment: segment,
            cut,
            sources: producers.iter().map(|_| Source::default()).collect(),
            rows: VecDeque::with_capacity(capacity),
            capacity,
            journal: Vec::with_capacity(Self::MAX_EVENTS),
            evicted: 0,
            lost: 0,
        })
    }

    /// Start a disposable observer journal at S. Dropping it discards the
    /// entire pass. On an unobserved run, call [`Self::discontinuity`] first.
    ///
    /// # Errors
    /// A different entry cut cannot continue this history.
    pub fn begin<'r, T: Timebase>(
        &'r mut self,
        from: Time,
        clock: &'r T,
    ) -> Result<EdgePass<'r, 'a, T>, DebugError> {
        if from != self.cut {
            return Err(DebugError::InvalidTarget);
        }
        self.journal.clear();
        Ok(EdgePass {
            recorder: self,
            clock,
            cursor: EdgeMark {
                len: 0,
                dropped: 0,
                last: from,
                invalid: false,
            },
        })
    }

    /// Reset at a fresh workspace segment on user load, rewind, edit,
    /// reconfiguration, or an interval without observation.
    pub fn discontinuity(&mut self, segment: ContinuitySegment, cut: Time) {
        self.segment = segment;
        self.first_segment = segment;
        self.cut = cut;
        self.sources.fill_with(Source::default);
        self.rows.clear();
        self.journal.clear();
        self.evicted = 0;
        self.lost = 0;
    }

    /// Oldest insertion first. Repeat visits do not change eviction order.
    #[must_use]
    pub fn edges(&self) -> impl ExactSizeIterator<Item = &ObservedEdge> {
        self.rows.iter()
    }

    #[must_use]
    pub const fn evicted(&self) -> u64 {
        self.evicted
    }

    /// Saturating total of lost journal events, flow breaks and rejected links.
    /// A sequence hole counts once regardless of its length.
    #[must_use]
    pub const fn lost(&self) -> u64 {
        self.lost
    }

    pub(in crate::debug) fn dictionary(&self) -> EvidenceView<'_> {
        EvidenceView::new(self.producers, &self.stores, &self.planes, &[], 0)
            .expect("validated immutable edge dictionary")
    }

    // An uninterrupted observer may still execute an installation from
    // before a transfer-ring clear. Other recorders keep a single segment.
    pub(in crate::debug) fn overlay_segments(
        &mut self,
        first: ContinuitySegment,
        current: ContinuitySegment,
    ) {
        self.first_segment = first;
        self.segment = current;
    }

    fn qualified(&self, producer: ProducerId, pc: QualifiedLocation) -> bool {
        pc.scope().plane().producer == producer
            && (self.first_segment..=self.segment).contains(&pc.scope().occurrence().segment)
            && self.dictionary().contains_location(pc)
    }

    // Also used for replay of an already retained, ordered physical prefix.
    // Speculative callbacks must go through the rewindable pass.
    pub(in crate::debug) fn apply(&mut self, event: FlowEvent, clock: &impl Timebase) {
        let producer = event.key.producer;
        let producers = self.producers;
        let Ok(index) = producers.binary_search_by_key(&producer, |p| p.id) else {
            self.lose(1);
            return;
        };
        let source = &mut self.sources[index];
        let mut phase = core::mem::take(&mut source.phase);
        // An unexpected start also proves a missing retirement or slot,
        // even if the adapter did not report a sequence hole.
        let interrupted = matches!(event.flow, Flow::Execute(_))
            && matches!(
                phase,
                Phase::Running { .. }
                    | Phase::InSlot { .. }
                    | Phase::Retired {
                        transfer: Transfer { delayed: true, .. },
                        slot: None,
                        ..
                    }
            );
        if !source.advance(event, clock) || interrupted {
            source.since = None;
            self.lose(1);
            phase = Phase::Idle;
        }
        let since = *self.sources[index].since.get_or_insert(event.key);
        let next = if matches!(producers[index].kind, ProducerKind::Cpu { .. }) {
            self.transition(event, &phase, since, clock)
        } else {
            None
        };
        if let Some(next) = next {
            self.sources[index].phase = next;
        } else {
            self.sources[index].since = None;
            self.lose(1);
        }
    }

    fn lose(&mut self, count: u64) {
        self.lost = self.lost.saturating_add(count);
    }

    fn transition(
        &mut self,
        event: FlowEvent,
        phase: &Phase,
        since: EvidenceKey,
        clock: &impl Timebase,
    ) -> Option<Phase> {
        let key = event.key;
        let valid = |pc| self.qualified(key.producer, pc);
        match (event.flow, *phase) {
            (Flow::Execute(pc), _) if valid(pc) => {
                self.complete(phase, pc, key.at);
                Some(Phase::Running { origin: pc })
            }
            (Flow::Interrupt(origin), _) if valid(origin) => Some(Phase::Handler {
                origin,
                kind: EdgeKind::Interrupt,
            }),
            (Flow::Exception, Phase::Running { origin } | Phase::InSlot { slot: origin, .. })
            | (
                Flow::ExceptionAfterRetire,
                Phase::Finished { origin }
                | Phase::Retired {
                    origin,
                    transfer: Transfer { delayed: false, .. },
                    ..
                }
                | Phase::Handler {
                    origin,
                    kind: EdgeKind::Exception,
                },
            ) => Some(Phase::Handler {
                origin,
                kind: EdgeKind::Exception,
            }),
            (Flow::Retire(None), Phase::Running { origin }) => Some(Phase::Finished { origin }),
            (Flow::Retire(Some(mut transfer)), Phase::Running { origin }) => {
                if let TransferKind::Return { expected: Some(pc) } = transfer.kind
                    && !valid(pc)
                {
                    return None;
                }
                if let Some(read) = transfer.read {
                    let sample = read.part().event;
                    if read.segment() != self.segment
                        || !precedes(since, sample, clock)
                        || !precedes(sample, key, clock)
                    {
                        // Lose only the optional attribution. The transition
                        // itself is proven independently by execution.
                        transfer.read = None;
                        self.lose(1);
                    }
                }
                Some(Phase::Retired {
                    origin,
                    transfer,
                    slot: None,
                })
            }
            (
                Flow::DelaySlot(slot),
                Phase::Retired {
                    origin,
                    transfer,
                    slot: None,
                },
            ) if transfer.delayed && valid(slot) => Some(Phase::InSlot {
                origin,
                transfer,
                slot,
            }),
            (
                Flow::Retire(None),
                Phase::InSlot {
                    origin,
                    transfer,
                    slot,
                },
            ) => Some(Phase::Retired {
                origin,
                transfer,
                slot: Some(slot),
            }),
            _ => None,
        }
    }

    fn complete(&mut self, phase: &Phase, destination: QualifiedLocation, at: Time) {
        let (origin, kind, read, delay_slot) = match *phase {
            Phase::Retired {
                origin,
                transfer,
                slot,
            } if transfer.delayed == slot.is_some() => (
                origin,
                transfer.kind.observed(destination),
                transfer.read,
                slot,
            ),
            Phase::Handler { origin, kind } => (origin, kind, None, None),
            _ => return,
        };
        let key = EdgeKey {
            origin,
            destination,
            kind,
        };
        if let Some(row) = self.rows.iter_mut().find(|row| row.key == key) {
            row.saturated |= row.count == u64::MAX;
            row.count = row.count.saturating_add(1);
            row.last = at;
            row.read = read;
            row.delay_slot = delay_slot;
            return;
        }
        if self.rows.len() == self.capacity {
            self.rows.pop_front();
            self.evicted = self.evicted.saturating_add(1);
        }
        self.rows.push_back(ObservedEdge {
            key,
            count: 1,
            saturated: false,
            first: at,
            last: at,
            read,
            delay_slot,
        });
    }
}

/// Checkpoint for the current pass only. Restore alongside the adapter's
/// producer-local counters before replay or after a disposable tie check.
#[derive(Clone, Copy)]
pub struct EdgeMark {
    len: usize,
    dropped: u64,
    last: Time,
    invalid: bool,
}

/// Private observations for a single call, published only by [`Self::retain`].
pub struct EdgePass<'r, 'a, T> {
    recorder: &'r mut EdgeRecorder<'a>,
    clock: &'r T,
    cursor: EdgeMark,
}

impl<T> Rewind for EdgePass<'_, '_, T> {
    type Mark = EdgeMark;

    fn mark(&mut self) -> Self::Mark {
        self.cursor
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.recorder.journal.truncate(mark.len);
        self.cursor = *mark;
    }
}

impl<T: Timebase> EdgePass<'_, '_, T> {
    pub(in crate::debug) fn dictionary(&self) -> EvidenceView<'_> {
        self.recorder.dictionary()
    }

    /// Feed actual effects in semantic order with composition ties resolved.
    /// Exclude future announcements and about-to-execute probes at the cut.
    /// Once full, discard the entire suffix and break all joins on retention.
    /// All timestamps must be live on the composition's timebase.
    pub fn observe(&mut self, event: FlowEvent) {
        self.cursor.invalid |= self.clock.cmp(self.cursor.last, event.key.at).is_gt();
        self.cursor.last = event.key.at;
        if self.recorder.journal.len() == EdgeRecorder::MAX_EVENTS {
            self.cursor.dropped = self.cursor.dropped.saturating_add(1);
        } else {
            self.recorder.journal.push(event);
            self.cursor.len = self.recorder.journal.len();
        }
    }

    /// Publish once after clean discovery or retained replay to exclusive T.
    ///
    /// # Errors
    /// Reject a reversed interval, out-of-order events or a phase outside
    /// `[S,T)` before changing any retained state.
    pub fn retain(self, until: Time) -> Result<(), DebugError> {
        let recorder = self.recorder;
        let order = self.clock.cmp(self.cursor.last, until);
        if self.cursor.invalid || order.is_gt() || (order.is_eq() && self.cursor.len != 0) {
            return Err(DebugError::InvalidTarget);
        }
        for i in 0..recorder.journal.len() {
            recorder.apply(recorder.journal[i], self.clock);
        }
        if self.cursor.dropped != 0 {
            recorder.lose(self.cursor.dropped);
            recorder.sources.fill_with(Source::default);
        }
        recorder.cut = until;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::num::NonZeroU8;
    use top_host_api::{
        AddressSpace,
        evidence::{
            CycleKind, CycleRole, CycleStatus, EvidenceBacking, EvidenceKind, EvidencePart,
            EvidencePlane, EvidenceRecord, OccurrenceId, PhysicalSpan, ProducerDescriptor, Size,
            StoreDescriptor, StoreId,
        },
    };
    use top_time::{DomainTimebase, Epoch};

    const A: ProducerId = ProducerId(7);
    const B: ProducerId = ProducerId(900);
    const SEGMENT: ContinuitySegment = ContinuitySegment(1);
    const CLOCK: DomainTimebase = DomainTimebase::new(Epoch::NTSC_CD);
    const CPU: ProducerDescriptor = ProducerDescriptor {
        id: A,
        name: "one",
        kind: ProducerKind::Cpu { isa: "test16" },
        source: None,
        space: AddressSpace(1),
        unit: NonZeroU8::MIN,
    };
    const STORE: StoreId = StoreId(1);
    const PRODUCERS: [ProducerDescriptor; 2] = [
        CPU,
        ProducerDescriptor {
            id: B,
            name: "two",
            ..CPU
        },
    ];
    const STORES: [StoreDescriptor; 1] = [StoreDescriptor {
        id: STORE,
        name: "ram",
        byte_len: 512,
    }];
    const PLANES: [EvidencePlane; 2] = [
        EvidencePlane {
            producer: A,
            store: STORE,
        },
        EvidencePlane {
            producer: B,
            store: STORE,
        },
    ];

    fn view(rows: &[EvidenceRecord]) -> EvidenceView<'_> {
        EvidenceView::new(&PRODUCERS, &STORES, &PLANES, rows, 0).unwrap()
    }

    fn location(cpu: ProducerId, address: u64, bank: u64, ordinal: u64) -> QualifiedLocation {
        view(&[])
            .location_scope(
                cpu,
                0,
                PhysicalSpan {
                    store: STORE,
                    start: bank,
                    end: bank + 256,
                },
                OccurrenceId {
                    segment: SEGMENT,
                    ordinal,
                },
            )
            .unwrap()
            .at(address)
            .unwrap()
    }

    fn pc(address: u64) -> QualifiedLocation {
        location(A, address, 0, 0)
    }

    fn recorder(capacity: usize) -> EdgeRecorder<'static> {
        EdgeRecorder::new(view(&[]), SEGMENT, Time::md(0), capacity).unwrap()
    }

    fn event(cpu: ProducerId, sequence: u64, at: u64, flow: Flow) -> FlowEvent {
        FlowEvent {
            key: EvidenceKey {
                producer: cpu,
                at: Time::md(at),
                ordinal: 0,
            },
            sequence,
            flow,
        }
    }

    fn transfer(kind: TransferKind) -> Flow {
        Flow::Retire(Some(Transfer {
            kind,
            delayed: false,
            read: None,
        }))
    }

    fn run(log: &mut EdgeRecorder<'_>, start: u64, steps: &[Flow]) {
        let mut pass = log.begin(Time::md(start), &CLOCK).unwrap();
        for (i, &flow) in steps.iter().enumerate() {
            let at = start + i as u64;
            pass.observe(event(A, at, at, flow));
        }
        pass.retain(Time::md(start + steps.len() as u64)).unwrap();
    }

    #[test]
    fn interleaved_cpus_and_indirect_targets_keep_qualified_counts() {
        let mut log = recorder(8);
        let mut pass = log.begin(Time::md(0), &CLOCK).unwrap();
        let other = location(B, 3, 0, 0);
        let call = transfer(TransferKind::Call);
        for (sequence, left, right) in [
            (0, Flow::Execute(pc(3)), Flow::Execute(other)),
            (1, call, transfer(TransferKind::Jump)),
            (2, Flow::Execute(pc(4)), Flow::Execute(location(B, 4, 0, 0))),
        ] {
            pass.observe(event(A, sequence, sequence, left));
            pass.observe(event(B, sequence, sequence, right));
        }
        pass.retain(Time::md(3)).unwrap();
        let bank = location(A, 4, 256, 0);
        let reload = location(A, 4, 0, 1);
        for (at, target) in [(3, bank), (7, reload), (11, pc(4))] {
            run(
                &mut log,
                at,
                &[
                    Flow::Retire(None),
                    Flow::Execute(pc(3)),
                    call,
                    Flow::Execute(target),
                ],
            );
        }
        assert_eq!((log.edges().len(), log.lost()), (4, 0));
        let first = log.rows[0];
        assert_eq!(
            first.key,
            EdgeKey {
                origin: pc(3),
                destination: pc(4),
                kind: EdgeKind::Call
            }
        );
        assert_eq!(
            (first.count, first.first, first.last),
            (2, Time::md(2), Time::md(14))
        );
        assert_eq!(log.rows[1].key.origin, other);
        assert_eq!(log.rows[1].key.destination, location(B, 4, 0, 0));
        assert_eq!(log.rows[2].key.destination, bank);
        assert_eq!(log.rows[3].key.destination, reload);
    }

    #[test]
    fn return_mismatch_uses_full_expectation_and_keeps_same_endpoints_separate() {
        let mut log = recorder(4);
        for (at, expected) in [(0, pc(10)), (4, location(A, 10, 256, 0))] {
            run(
                &mut log,
                at,
                &[
                    Flow::Execute(pc(8)),
                    transfer(TransferKind::Return {
                        expected: Some(expected),
                    }),
                    Flow::Execute(pc(10)),
                    Flow::Retire(None),
                ],
            );
        }
        assert_eq!(log.rows[0].key.kind, EdgeKind::Return);
        assert_eq!(log.rows[1].key.kind, EdgeKind::ReturnMismatch);
        assert_eq!(log.lost(), 0);
    }

    #[test]
    fn interrupt_supersedes_retired_call_and_exception_uses_faulting_pc() {
        let mut log = recorder(4);
        run(
            &mut log,
            0,
            &[
                Flow::Execute(pc(1)),
                transfer(TransferKind::Call),
                Flow::Interrupt(pc(5)),
                Flow::Execute(pc(20)),
                Flow::Exception,
                Flow::Execute(pc(40)),
            ],
        );
        assert_eq!(log.rows.len(), 2);
        assert_eq!(
            log.rows[0].key,
            EdgeKey {
                origin: pc(5),
                destination: pc(20),
                kind: EdgeKind::Interrupt
            }
        );
        assert_eq!(
            log.rows[1].key,
            EdgeKey {
                origin: pc(20),
                destination: pc(40),
                kind: EdgeKind::Exception
            }
        );
    }

    #[test]
    fn exception_after_retirement_supersedes_a_pending_target_across_cuts() {
        let mut log = recorder(2);
        run(
            &mut log,
            0,
            &[Flow::Execute(pc(1)), transfer(TransferKind::Jump)],
        );
        run(
            &mut log,
            2,
            &[Flow::ExceptionAfterRetire, Flow::Execute(pc(9))],
        );
        assert_eq!((log.rows.len(), log.lost()), (1, 0));
        assert_eq!(log.rows[0].key.kind, EdgeKind::Exception);
        assert_eq!(log.rows[0].key.origin, pc(1));
        assert_eq!(log.rows[0].key.destination, pc(9));
    }

    fn pointer_read() -> EvidenceRecord {
        EvidenceRecord {
            part: EvidencePart {
                event: event(A, 0, 1, Flow::Gap).key,
                byte: 0,
            },
            logical: 9,
            kind: EvidenceKind::Cycle {
                kind: CycleKind::Read,
                role: CycleRole::Data,
                status: CycleStatus::Ok,
            },
            backing: EvidenceBacking::Physical(PhysicalSpan {
                store: STORE,
                start: 9,
                end: 10,
            }),
            size: Size::Byte,
            data: 4,
        }
    }

    #[test]
    fn earlier_pointer_load_survives_retirement_but_not_a_gap() {
        let read = pointer_read();
        let jump = Flow::Retire(Some(Transfer {
            kind: TransferKind::Jump,
            delayed: false,
            read: view(&[read]).contributing_read(0, SEGMENT),
        }));
        let mut log = recorder(2);
        let mut pass = log.begin(Time::md(0), &CLOCK).unwrap();
        pass.observe(event(A, 0, 0, Flow::Execute(pc(1))));
        pass.observe(event(A, 1, 2, Flow::Retire(None)));
        pass.retain(Time::md(3)).unwrap();
        let mut pass = log.begin(Time::md(3), &CLOCK).unwrap();
        for (i, flow) in [
            Flow::Execute(pc(2)),
            jump,
            Flow::Execute(pc(4)),
            Flow::Gap,
            Flow::Execute(pc(3)),
            jump,
            Flow::Execute(pc(4)),
        ]
        .into_iter()
        .enumerate()
        {
            pass.observe(event(A, i as u64 + 2, i as u64 + 3, flow));
        }
        pass.retain(Time::md(10)).unwrap();
        assert_eq!(log.rows.len(), 2);
        assert_eq!(log.rows[0].key.origin, pc(2));
        assert_eq!(log.rows[0].read.unwrap().part(), read.part);
        assert_eq!(log.rows[1].key.origin, pc(3));
        assert_eq!(log.rows[1].read, None);
        assert_eq!(log.lost(), 2);
    }

    #[test]
    fn delay_slot_retires_before_target_and_retains_contributing_read() {
        let mut log = recorder(4);
        let read = pointer_read();
        let sample = view(&[read]).contributing_read(0, SEGMENT).unwrap();
        let delayed = Flow::Retire(Some(Transfer {
            kind: TransferKind::Branch,
            read: Some(sample),
            delayed: true,
        }));
        let mut pass = log.begin(Time::md(0), &CLOCK).unwrap();
        pass.observe(event(A, 0, 0, Flow::Execute(pc(1))));
        pass.observe(event(A, 1, 2, delayed));
        pass.observe(event(A, 2, 3, Flow::DelaySlot(pc(2))));
        pass.retain(Time::md(4)).unwrap();
        assert_eq!(log.edges().len(), 0);
        let mut pass = log.begin(Time::md(4), &CLOCK).unwrap();
        pass.observe(event(A, 3, 4, Flow::Retire(None)));
        pass.observe(event(A, 4, 5, Flow::Execute(pc(4))));
        pass.retain(Time::md(6)).unwrap();
        assert_eq!(log.rows.len(), 1);
        assert_eq!(
            log.rows[0].key,
            EdgeKey {
                origin: pc(1),
                destination: pc(4),
                kind: EdgeKind::Branch
            }
        );
        assert_eq!(log.rows[0].delay_slot, Some(pc(2)));
        assert_eq!(log.rows[0].read.unwrap().part(), read.part);
    }

    #[test]
    fn exception_in_delay_slot_cancels_the_delayed_jump() {
        let mut log = recorder(2);
        run(
            &mut log,
            0,
            &[
                Flow::Execute(pc(1)),
                Flow::Retire(Some(Transfer {
                    kind: TransferKind::Jump,
                    delayed: true,
                    read: None,
                })),
                Flow::DelaySlot(pc(2)),
                Flow::Exception,
                Flow::Execute(pc(9)),
            ],
        );
        assert_eq!((log.rows.len(), log.lost()), (1, 0));
        assert_eq!(log.rows[0].key.kind, EdgeKind::Exception);
        assert_eq!(log.rows[0].key.origin, pc(2));
        assert_eq!(log.rows[0].key.destination, pc(9));
    }

    #[test]
    fn mixed_clock_domains_order_events_by_the_composition_timebase() {
        use top_time::DomainId;

        let mut log = recorder(2);
        let mut pass = log.begin(Time::md(0), &CLOCK).unwrap();
        pass.observe(event(A, 0, 2, Flow::Execute(pc(1))));
        let mut other = event(B, 0, 1, Flow::Execute(location(B, 5, 0, 0)));
        // CD edge 1 falls between MD edges 3 and 4 on this timebase.
        other.key.at.domain = DomainId::Cd;
        pass.observe(other);
        pass.observe(event(A, 1, 4, transfer(TransferKind::Call)));
        pass.observe(event(A, 2, 5, Flow::Execute(pc(9))));
        pass.retain(Time::md(6)).unwrap();
        assert_eq!(log.rows[0].first, Time::md(5));
        assert_eq!(log.lost(), 0);
    }

    #[test]
    fn non_cpu_producer_cannot_supply_a_transfer() {
        let producers = [ProducerDescriptor {
            kind: ProducerKind::Dma,
            ..CPU
        }];
        let dictionary = EvidenceView::new(&producers, &STORES, &PLANES[..1], &[], 0).unwrap();
        let mut log = EdgeRecorder::new(dictionary, SEGMENT, Time::md(0), 2).unwrap();
        run(
            &mut log,
            0,
            &[
                Flow::Execute(pc(1)),
                transfer(TransferKind::Jump),
                Flow::Execute(pc(4)),
            ],
        );
        assert_eq!((log.edges().len(), log.lost()), (0, 3));
    }

    #[test]
    fn explicit_gap_sequence_hole_and_timeline_change_cancel_joins() {
        let mut log = recorder(4);
        let jump = transfer(TransferKind::Jump);
        run(
            &mut log,
            0,
            &[
                Flow::Execute(pc(1)),
                jump,
                Flow::Gap,
                Flow::Execute(pc(2)),
                jump,
            ],
        );
        let mut pass = log.begin(Time::md(5), &CLOCK).unwrap();
        pass.observe(event(A, 6, 6, Flow::Execute(pc(3))));
        pass.observe(event(A, 7, 7, jump));
        pass.retain(Time::md(8)).unwrap();
        assert_eq!((log.rows.len(), log.lost()), (0, 2));
        assert!(log.begin(Time::md(9), &CLOCK).is_err());
        log.discontinuity(ContinuitySegment(2), Time::md(8));
        run(&mut log, 8, &[Flow::Execute(pc(4))]);
        assert_eq!((log.rows.len(), log.lost()), (0, 1));
    }

    #[test]
    fn staged_future_retirement_waits_for_the_exclusive_cut() {
        use super::super::{Boundary, Stage};
        use top_core::ProbeEvent;
        use top_time::DomainId;

        let full = Stage::new(&PRODUCERS, &STORES, &PLANES, Stage::MAX_ROWS).unwrap();
        assert!(full.edge_recorder(SEGMENT, Time::md(0), 1).is_err());
        let mut stage =
            Stage::new(&PRODUCERS, &STORES, &PLANES, Stage::MAX_ROWS_WITH_EDGES).unwrap();
        let mut log = stage.edge_recorder(SEGMENT, Time::md(0), 1).unwrap();
        let mut source = stage.source(A).unwrap();
        source.probe(
            DomainId::Md,
            &ProbeEvent::Insn {
                master: 0,
                at: 1,
                pc: 7,
            },
        );
        source.probe(DomainId::Md, &ProbeEvent::InsnEnd { master: 0, at: 5 });
        source.finish(Time::md(5));
        assert_eq!(stage.boundaries().len(), 1);
        let mut pass = log.begin(Time::md(0), &CLOCK).unwrap();
        let Boundary::Start {
            key: start,
            pc: address,
        } = stage.boundaries()[0]
        else {
            panic!("missing start");
        };
        pass.observe(FlowEvent {
            key: start,
            sequence: 0,
            flow: Flow::Execute(pc(u64::from(address))),
        });
        pass.retain(Time::md(5)).unwrap();
        assert_eq!(log.edges().len(), 0);

        let mut source = stage.source(A).unwrap();
        source.probe(
            DomainId::Md,
            &ProbeEvent::Insn {
                master: 0,
                at: 5,
                pc: 9,
            },
        );
        let Boundary::End {
            key,
            start: Some(origin),
            ..
        } = stage.boundaries()[1]
        else {
            panic!("missing retirement");
        };
        assert_eq!(origin, start);
        let mut pass = log.begin(Time::md(5), &CLOCK).unwrap();
        pass.observe(FlowEvent {
            key,
            sequence: 1,
            flow: transfer(TransferKind::Jump),
        });
        let Boundary::Start { key, pc: target } = stage.boundaries()[2] else {
            panic!("missing target");
        };
        pass.observe(FlowEvent {
            key,
            sequence: 2,
            flow: Flow::Execute(pc(u64::from(target))),
        });
        pass.retain(Time::md(6)).unwrap();
        assert_eq!(
            log.rows[0].key,
            EdgeKey {
                origin: pc(7),
                destination: pc(9),
                kind: EdgeKind::Jump
            }
        );
        assert_eq!(log.rows[0].first, Time::md(5));
    }

    #[test]
    fn same_tick_ordinals_and_gaps_are_local_to_each_cpu() {
        let mut log = recorder(2);
        let mut pass = log.begin(Time::md(0), &CLOCK).unwrap();
        for cpu in [A, B] {
            let from = location(cpu, 1, 0, 0);
            let to = location(cpu, 2, 0, 0);
            for (ordinal, sequence, flow) in [
                (0, 0, Flow::Execute(from)),
                (3, 1, transfer(TransferKind::Jump)),
                (5, if cpu == A { 3 } else { 2 }, Flow::Execute(to)),
            ] {
                let mut row = event(cpu, sequence, 0, flow);
                row.key.ordinal = ordinal;
                pass.observe(row);
            }
        }
        pass.retain(Time::md(1)).unwrap();
        assert_eq!((log.rows.len(), log.lost()), (1, 1));
        assert_eq!(log.rows[0].key.origin.scope().plane().producer, B);
    }

    #[test]
    fn saturation_and_fifo_eviction_are_explicit() {
        assert!(EdgeRecorder::new(view(&[]), SEGMENT, Time::md(0), 0).is_err());
        assert!(
            EdgeRecorder::new(view(&[]), SEGMENT, Time::md(0), EdgeRecorder::MAX_EDGES + 1)
                .is_err()
        );
        let mut log = recorder(2);
        let jump = transfer(TransferKind::Jump);
        run(
            &mut log,
            0,
            &[
                Flow::Execute(pc(1)),
                jump,
                Flow::Execute(pc(2)),
                jump,
                Flow::Execute(pc(1)),
            ],
        );
        log.rows[0].count = u64::MAX - 1;
        run(&mut log, 5, &[jump, Flow::Execute(pc(2))]);
        assert_eq!(log.rows[0].count, u64::MAX);
        assert!(!log.rows[0].saturated);
        run(
            &mut log,
            7,
            &[jump, Flow::Execute(pc(1)), jump, Flow::Execute(pc(2))],
        );
        assert!(log.rows[0].saturated);
        assert_eq!(
            (log.rows[0].count, log.rows[0].last),
            (u64::MAX, Time::md(10))
        );
        run(&mut log, 11, &[jump, Flow::Execute(pc(3))]);
        assert_eq!((log.rows.len(), log.evicted()), (2, 1));
        assert_eq!(log.rows[0].key.destination, pc(1));
        assert_eq!(log.rows[1].key.destination, pc(3));
    }

    #[test]
    fn overflow_cancels_pending_transfer_before_resuming() {
        let mut log = recorder(2);
        let mut pass = log.begin(Time::md(0), &CLOCK).unwrap();
        let end = EdgeRecorder::MAX_EVENTS as u64;
        for i in 0..end {
            let flow = if i % 2 == 0 {
                Flow::Execute(pc(1))
            } else {
                transfer(TransferKind::Jump)
            };
            pass.observe(event(A, i, i, flow));
        }
        pass.observe(event(B, 0, end, Flow::Gap));
        pass.retain(Time::md(end + 1)).unwrap();
        let mut pass = log.begin(Time::md(end + 1), &CLOCK).unwrap();
        pass.observe(event(A, end, end + 1, Flow::Execute(pc(4))));
        pass.retain(Time::md(end + 2)).unwrap();
        assert_eq!((log.rows.len(), log.lost()), (1, 1));
        assert_eq!(log.rows[0].count, end / 2 - 1);
    }

    #[test]
    fn withdrawal_replay_and_equality_match_direct_execution_across_retirement() {
        let mut direct = recorder(1);
        let mut split = recorder(1);
        let steps = [
            Flow::Execute(pc(1)),
            transfer(TransferKind::Call),
            Flow::Execute(pc(2)),
            transfer(TransferKind::Jump),
            Flow::Execute(pc(3)),
        ];
        run(&mut direct, 0, &steps);
        run(&mut split, 0, &steps[..2]);
        let mut pass = split.begin(Time::md(2), &CLOCK).unwrap();
        let entry = pass.mark();
        pass.observe(event(B, 0, 1, Flow::Gap)); // invalid discovery before S
        for i in 0..=EdgeRecorder::MAX_EVENTS as u64 {
            pass.observe(event(A, i + 2, i + 2, Flow::Execute(pc(9))));
        }
        pass.rewind(&entry);
        pass.observe(event(A, 2, 2, steps[2]));
        pass.observe(event(A, 3, 3, steps[3]));
        let at_cut = pass.mark();
        pass.observe(event(A, 4, 4, steps[4]));
        pass.rewind(&at_cut);
        pass.retain(Time::md(4)).unwrap();
        assert_eq!(split.rows[0].key.kind, EdgeKind::Call);
        assert_eq!((split.evicted(), split.lost()), (0, 0));

        let mut failed = split.begin(Time::md(4), &CLOCK).unwrap();
        failed.observe(event(A, 4, 4, Flow::Gap));
        assert_eq!(failed.retain(Time::md(4)), Err(DebugError::InvalidTarget));
        run(&mut split, 4, &steps[4..]);
        assert_eq!(direct.rows, split.rows);
        assert_eq!((split.evicted(), split.lost()), (1, 0));
    }
}

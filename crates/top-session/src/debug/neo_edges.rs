// SPDX-License-Identifier: MPL-2.0
//! Neo Geo transfers share the physical CDL's consumed instruction rows.
//! Only row indices and stack decisions are speculative. Resolve generations
//! after CD installation receipts have been retained, never from a later map.
//! Stack callbacks can announce a future tick, including across a stop.

use super::evidence::EdgeRecorder;
use alloc::{borrow::Cow, vec::Vec};
use top_core::{
    InputKind, ProbeEvent, Time,
    observe::{StackBoundary, StackFlow},
};
use top_host_api::{
    CdlConfig, DebugError, NeoGeoEdges, TraceCpuMask,
    evidence::{
        ContinuitySegment, EvidenceBacking, EvidenceKey, EvidenceKind, EvidenceOrigin,
        EvidencePlane, EvidenceRecord, EvidenceView, OccurrenceId, ProducerDescriptor, ProducerId,
        QualifiedLocation, StoreDescriptor,
    },
};
use top_probe::flow::{Flow, FlowEvent, Transfer, TransferKind};
use top_time::Timebase;

const MAX_PHASES: usize = 16_384;
pub(crate) const BUDGET: usize =
    EdgeRecorder::MAX_PAYLOAD_BYTES + MAX_PHASES * size_of::<Event>() + 32 * 1024;

#[derive(Clone, Copy)]
enum Action {
    Consume,
    Ordinary,
    Call,
    Return,
    Interrupt,
    Exception,
    Trace,
    Reset,
}

#[derive(Clone, Copy)]
struct Event {
    at: u64,
    // Row index for Consume, committed next PC for a boundary.
    value: u32,
    order: u16,
    master: u8,
    action: Action,
}

#[derive(Default)]
struct Cpu {
    last: Option<QualifiedLocation>,
    target: Option<u32>,
    jump: bool,
    index_prefix: bool,
    sequence: u64,
}

struct Samples<'a> {
    domain: top_time::DomainId,
    rows: &'a [EvidenceRecord],
    // Cartridge pins use generation one throughout a continuous installation.
    overlays: Option<&'a [EvidenceOrigin]>,
    prior_ordinal: u64,
    segment: ContinuitySegment,
}

impl Samples<'_> {
    fn location(&self, view: EvidenceView<'_>, index: usize) -> Option<QualifiedLocation> {
        let row = &self.rows[index];
        let EvidenceBacking::Physical(span) = row.backing else {
            return None;
        };
        let ordinal = match self.overlays {
            Some(origins) => origins.get(index)?.generation?,
            None => 1,
        };
        // A queued RAM fetch may still refer to the previous segment.
        // Generation zero is immutable system ROM.
        if ordinal != 0 && ordinal <= self.prior_ordinal {
            return None;
        }
        let id = OccurrenceId {
            segment: self.segment,
            ordinal,
        };
        let pc = row.logical & 0xff_ffff;
        view.location_scope(row.part.event.producer, pc, span, id)
            .ok()?
            .at(pc)
    }
}

impl Cpu {
    fn consume(
        &mut self,
        view: EvidenceView<'_>,
        samples: &Samples<'_>,
        index: usize,
    ) -> Option<Flow> {
        let row = &samples.rows[index];
        let sound = row.part.event.producer == ProducerId(1);
        if row.part.byte != 0 {
            // Only DD/FD prefixes can precede an indexed JP. Immediate,
            // displacement and CB/ED bytes equal to E9 are not jumps.
            if sound && self.index_prefix {
                self.jump = row.data == 0xe9;
                self.index_prefix = matches!(row.data, 0xdd | 0xfd);
            }
            return None;
        }
        self.index_prefix = sound && matches!(row.data, 0xdd | 0xfd);
        self.jump = if sound {
            row.data == 0xe9
        } else {
            let [hi, lo, ..] = row.data.to_le_bytes();
            u16::from_be_bytes([hi, lo]) & 0xffc0 == 0x4ec0
        };
        self.last = samples.location(view, index);
        if self
            .target
            .take()
            .is_some_and(|pc| u64::from(pc) != row.logical & 0xff_ffff)
        {
            // A missing destination breaks the join, even at a later alias.
            self.sequence = self.sequence.checked_add(1)?;
        }
        Some(self.last.map_or(Flow::Gap, Flow::Execute))
    }

    fn flow(
        &mut self,
        event: Event,
        view: EvidenceView<'_>,
        samples: &Samples<'_>,
    ) -> Option<FlowEvent> {
        let flow = match event.action {
            Action::Consume => self.consume(view, samples, event.value as usize)?,
            Action::Reset => {
                self.target = None;
                self.last.take()?;
                Flow::Gap
            }
            action => {
                let origin = self.last?;
                let jump = core::mem::take(&mut self.jump);
                self.target = Some(event.value);
                match action {
                    Action::Interrupt => Flow::Interrupt(origin),
                    Action::Trace => Flow::ExceptionAfterRetire,
                    Action::Exception => Flow::Exception,
                    Action::Ordinary if !jump => {
                        self.target = None;
                        Flow::Retire(None)
                    }
                    Action::Call | Action::Return | Action::Ordinary => {
                        let kind = match action {
                            Action::Call => TransferKind::Call,
                            Action::Return => TransferKind::Return { expected: None },
                            _ => TransferKind::Jump,
                        };
                        Flow::Retire(Some(Transfer {
                            kind,
                            delayed: false,
                            read: None,
                        }))
                    }
                    Action::Consume | Action::Reset => unreachable!(),
                }
            }
        };
        let sequence = self.sequence;
        self.sequence = self.sequence.checked_add(1)?;
        Some(FlowEvent {
            key: EvidenceKey {
                producer: ProducerId(u16::from(event.master)),
                at: Time {
                    domain: samples.domain,
                    edge: event.at,
                },
                ordinal: u32::from(event.order),
            },
            sequence,
            flow,
        })
    }
}

// Do not keep feeding retirements for the last sampled opcode once
// the append-only physical journal fills. One gap breaks that CPU's join.
#[derive(Default, Clone, Copy)]
enum Receipt {
    #[default]
    Empty,
    Running,
    Finished,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Mark {
    receipts: [Receipt; 2],
    len: usize,
    scanned: usize,
    dropped: u64,
}

pub(crate) struct Log {
    recorder: EdgeRecorder<'static>,
    enabled: [bool; 2],
    cpus: [Cpu; 2],
    prior_ordinal: u64,
    segment: ContinuitySegment,
    through: Time,
    events: Vec<Event>,
    cursor: Mark,
    overflow: u64,
}

impl Log {
    pub(crate) fn new(
        config: CdlConfig,
        producers: &'static [ProducerDescriptor],
        stores: Cow<'static, [StoreDescriptor]>,
        planes: Cow<'static, [EvidencePlane]>,
        segment: ContinuitySegment,
        through: Time,
    ) -> Result<Self, DebugError> {
        Ok(Self {
            recorder: EdgeRecorder::with_stores(
                producers,
                stores,
                planes,
                segment,
                through,
                EdgeRecorder::MAX_EDGES,
            )?,
            enabled: [
                config.cpus.contains(TraceCpuMask::M68K),
                config.cpus.contains(TraceCpuMask::Z80),
            ],
            cpus: [Cpu::default(), Cpu::default()],
            prior_ordinal: 0,
            through,
            segment,
            events: Vec::with_capacity(MAX_PHASES),
            cursor: Mark::default(),
            overflow: 0,
        })
    }

    pub(crate) fn clear(&mut self) {
        self.segment.0 = self.segment.0.checked_add(1).expect("history exhausted");
        self.through.edge = 0;
        self.recorder.discontinuity(self.segment, self.through);
        self.cpus = [Cpu::default(), Cpu::default()];
        self.rewind(Mark::default());
        self.overflow = 0;
    }

    pub(crate) fn restart_overlays(
        &mut self,
        segment: ContinuitySegment,
        prior_ordinal: u64,
        cut: Time,
    ) {
        self.segment = segment;
        self.prior_ordinal = prior_ordinal;
        self.through = cut;
        self.recorder.restart_sources(segment, cut);
        self.cpus = [Cpu::default(), Cpu::default()];
        // Keep the scan position so old instructions cannot be replayed
        // under the new segment. Pending phases belonged to the old one.
        self.rewind(Mark {
            scanned: self.cursor.scanned,
            ..Mark::default()
        });
    }

    pub(crate) fn snapshot(&self) -> NeoGeoEdges {
        NeoGeoEdges {
            edges: self.recorder.edges().copied().collect(),
            evicted: self.recorder.evicted().saturating_add(self.overflow),
            lost: self.recorder.lost(),
        }
    }

    pub(crate) fn mark(&self) -> Mark {
        self.cursor
    }

    pub(crate) fn rewind(&mut self, mark: Mark) {
        self.events.truncate(mark.len);
        self.cursor = mark;
    }

    fn push(&mut self, master: u8, at: u64, action: Action, value: u32) {
        let cpu = usize::from(master);
        if !self.enabled[cpu] {
            return;
        }
        let receipt = &mut self.cursor.receipts[cpu];
        let action = match (action, *receipt) {
            (Action::Consume, _) => {
                *receipt = Receipt::Running;
                action
            }
            (_, Receipt::Empty) => return,
            (Action::Interrupt | Action::Trace, _)
            | (
                Action::Ordinary | Action::Exception | Action::Call | Action::Return,
                Receipt::Running,
            ) => {
                *receipt = Receipt::Finished;
                action
            }
            (Action::Reset, _) | (_, Receipt::Finished) => {
                *receipt = Receipt::Empty;
                Action::Reset
            }
        };
        if self.events.len() == MAX_PHASES {
            self.cursor.dropped = self.cursor.dropped.saturating_add(1);
            return;
        }
        let order = u16::try_from(self.events.len()).expect("bounded journal");
        self.events.push(Event {
            at,
            value,
            order,
            master,
            action,
        });
        self.cursor.len = self.events.len();
    }

    // Drain new samples before appending each decision. Same-tick ordering
    // then follows the CPU callbacks, even when execution resumes at a cut.
    fn collect(&mut self, rows: &[EvidenceRecord]) {
        for (index, row) in rows.iter().enumerate().skip(self.cursor.scanned) {
            let key = row.part.event;
            if matches!(row.kind, EvidenceKind::Instruction { .. })
                && (row.part.byte == 0 || key.producer == ProducerId(1))
            {
                let master = u8::try_from(key.producer.0).expect("CPU");
                self.push(
                    master,
                    key.at.edge,
                    Action::Consume,
                    u32::try_from(index).expect("bounded stage"),
                );
            }
        }
        self.cursor.scanned = rows.len();
    }

    pub(crate) fn probe(&mut self, event: &ProbeEvent, rows: &[EvidenceRecord]) {
        if let ProbeEvent::Accept {
            master,
            at,
            kind: InputKind::Reset,
        } = *event
        {
            self.collect(rows);
            self.push(master, at, Action::Reset, 0);
            if master == 0 {
                self.push(1, at, Action::Reset, 0);
            }
        }
    }

    pub(crate) fn boundary(&mut self, master: u8, event: StackBoundary, rows: &[EvidenceRecord]) {
        self.collect(rows);
        let action = match event.flow {
            StackFlow::Call { .. } => Action::Call,
            StackFlow::Return { .. } => Action::Return,
            StackFlow::Exception { vector: 9, .. } if master == 0 => Action::Trace,
            StackFlow::Exception { .. } => Action::Exception,
            StackFlow::Interrupt => Action::Interrupt,
            StackFlow::Ordinary => Action::Ordinary,
        };
        self.push(master, event.at, action, event.pc);
    }

    pub(crate) fn retain(
        &mut self,
        rows: &[EvidenceRecord],
        overlays: Option<&[EvidenceOrigin]>,
        cut: Time,
        clock: &impl Timebase,
    ) {
        self.collect(rows);
        let samples = Samples {
            domain: cut.domain,
            rows,
            overlays,
            prior_ordinal: self.prior_ordinal,
            segment: self.segment,
        };
        self.events
            .sort_unstable_by_key(|event| (event.at, event.order));
        let end = self.events.partition_point(|event| event.at < cut.edge);
        let mut events = &self.events[..end];
        while !events.is_empty() {
            let mut n = events.len().min(EdgeRecorder::MAX_EVENTS);
            while n > 0 && n < events.len() && events[n - 1].at == events[n].at {
                n -= 1;
            }
            if n == 0 {
                self.cursor.dropped = self.cursor.dropped.saturating_add(events.len() as u64);
                break;
            }
            let until = events.get(n).map_or(cut, |e| Time { edge: e.at, ..cut });
            let mut pass = self
                .recorder
                .begin(self.through, clock)
                .expect("continuous capture");
            for &event in &events[..n] {
                let cpu = &mut self.cpus[usize::from(event.master)];
                if let Some(flow) = cpu.flow(event, pass.dictionary(), &samples) {
                    pass.observe(flow);
                }
            }
            pass.retain(until).expect("ordered exclusive phases");
            self.through = until;
            events = &events[n..];
        }
        self.events.drain(..end);
        if self.cursor.dropped != 0 {
            self.overflow = self
                .overflow
                .saturating_add(core::mem::take(&mut self.cursor.dropped));
            self.events.clear();
            self.cursor.receipts = [Receipt::Empty; 2];
            for cpu in &mut self.cpus {
                *cpu = Cpu {
                    sequence: cpu.sequence.saturating_add(1),
                    ..Cpu::default()
                };
            }
        }
        for (order, event) in (0..).zip(&mut self.events) {
            event.order = order;
        }
        self.cursor.len = self.events.len();
    }
}

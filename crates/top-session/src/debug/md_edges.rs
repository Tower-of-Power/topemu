// SPDX-License-Identifier: MPL-2.0
//! Native MD observed transfers. Only consumed opcode bytes start an edge.
//! Stack callbacks supply the action that committed, including conditional
//! returns and exception entry. They cannot establish the target mapping.
//! Journal compact phases through discovery, then merge by hardware rank and
//! feed complete ticks to the shared recorder after retained replay.

use super::{
    evidence::{EdgeRecorder, SparseCdl},
    md_evidence::{CPUS, MAIN, PROGRAM, SOUND, SRAM},
};
use alloc::{borrow::Cow, collections::BTreeMap, string::String, sync::Arc, vec::Vec};
use top_core::{
    Md, MdRam, MdRamWrite, System, Time,
    observe::{MdCartByte, StackBoundary, StackFlow},
};
use top_host_api::{
    DebugError, MdEdgeCut,
    evidence::{
        ContinuitySegment, EvidenceBacking, EvidenceImage, EvidenceKey, EvidenceOrigin,
        EvidencePlane, EvidenceRecord, EvidenceView, MAX_BYTES, MAX_RECORDS, MAX_VIEW_BYTES,
        OccurrenceId, PhysicalSpan, QualifiedLocation, StoreDescriptor, StoreId,
    },
};
use top_probe::flow::{Flow, FlowEvent, Transfer, TransferKind};
use top_probe::{listing, symbols::Symbols};
use top_time::{DomainTimebase, Epoch};

const WORK: StoreId = StoreId(3);
const SOUND_RAM: StoreId = StoreId(4);
const PLANES: [EvidencePlane; 8] = [
    EvidencePlane {
        producer: MAIN,
        store: PROGRAM,
    },
    EvidencePlane {
        producer: MAIN,
        store: WORK,
    },
    EvidencePlane {
        producer: MAIN,
        store: SOUND_RAM,
    },
    EvidencePlane {
        producer: MAIN,
        store: SRAM,
    },
    EvidencePlane {
        producer: SOUND,
        store: PROGRAM,
    },
    EvidencePlane {
        producer: SOUND,
        store: WORK,
    },
    EvidencePlane {
        producer: SOUND,
        store: SOUND_RAM,
    },
    EvidencePlane {
        producer: SOUND,
        store: SRAM,
    },
];
const NO_SRAM: [EvidencePlane; 6] = [
    PLANES[0], PLANES[1], PLANES[2], PLANES[4], PLANES[5], PLANES[6],
];
// Only MD ticks participate. The CD epoch is never consulted.
const CLOCK: DomainTimebase = DomainTimebase::new(Epoch::NTSC_CD);
const MAX_PHASES: usize = 65_536;
const FIXED: usize = SparseCdl::MAX_PAYLOAD_BYTES
    + EdgeRecorder::MAX_PAYLOAD_BYTES
    + (MAX_VIEW_BYTES - MAX_RECORDS * size_of::<EvidenceRecord>())
    + MAX_PHASES * size_of::<Event>()
    + 32 * 1024; // CPU shadows, marks, descriptors and pending phases
pub(super) const ROW_LIMIT: usize = (MAX_BYTES - FIXED) / size_of::<EvidenceRecord>();
const _: () = assert!(ROW_LIMIT < MAX_RECORDS - 128);

#[derive(Clone, Copy)]
enum Action {
    Execute(StoreId),
    Consumed(StoreId),
    Write(StoreId),
    Ordinary,
    Jump,
    Call,
    Return,
    Interrupt,
    Exception,
    Trace,
    Gap,
    Reset,
}

#[derive(Clone, Copy)]
struct Event {
    at: u64,
    order: u32,
    pc: u32,
    offset: u32,
    master: u8,
    action: Action,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Mark {
    len: usize,
    dropped: u64,
    jump: [bool; 2],
}

#[derive(Default)]
pub(super) struct Pass {
    events: Vec<Event>,
    cursor: Mark,
}

impl Pass {
    pub fn mark(&self) -> Mark {
        self.cursor
    }

    pub fn rewind(&mut self, mark: Mark) {
        self.events.truncate(mark.len);
        self.cursor = mark;
    }

    fn push(&mut self, master: u8, at: u64, pc: u32, offset: u32, action: Action) {
        if self.events.len() == MAX_PHASES {
            self.cursor.dropped = self.cursor.dropped.saturating_add(1);
            return;
        }
        let order = u32::try_from(self.events.len()).expect("bounded phase journal");
        self.events.push(Event {
            at,
            order,
            pc,
            offset,
            master,
            action,
        });
        self.cursor.len = self.events.len();
    }

    pub fn write(&mut self, write: MdRamWrite) {
        let store = match write.storage {
            MdRam::Work => WORK,
            MdRam::Sound => SOUND_RAM,
        };
        self.push(
            write.master,
            write.at.edge,
            0,
            u32::from(write.offset),
            Action::Write(store),
        );
    }

    pub fn reset(&mut self, master: u8, at: u64) {
        self.cursor.jump[usize::from(master)] = false;
        self.push(master, at, 0, 0, Action::Reset);
    }

    // Fixed CPU-local RAM windows have no cartridge selector.
    fn ram(master: u8, addr: u32) -> Option<(StoreId, u32)> {
        match (master, addr) {
            (0, 0xe0_0000..=0xff_ffff) => Some((WORK, addr & 0xffff)),
            (1, 0..=0x3fff) => Some((SOUND_RAM, addr & 0x1fff)),
            _ => None,
        }
    }

    pub fn operand(&mut self, master: u8, at: u64, addr: u32) {
        // Sequential bytes (aligned words on 68000) enter a new page
        // only at offset zero. This also covers mirrored RAM and wrap.
        if addr & 0xff != 0 {
            return;
        }
        if let Some((store, offset)) = Self::ram(master, addr) {
            self.push(master, at, addr, offset, Action::Consumed(store));
        }
    }

    pub fn execute(&mut self, master: u8, at: u64, pc: u32, lane: MdCartByte, jump: bool) {
        self.cursor.jump[usize::from(master)] = jump;
        let (action, offset) = match lane {
            MdCartByte::Program { offset, .. } => (Action::Execute(PROGRAM), offset),
            MdCartByte::Sram(offset) => (Action::Execute(SRAM), offset),
            MdCartByte::Unknown => Self::ram(master, pc)
                .map_or((Action::Gap, 0), |(store, offset)| {
                    (Action::Execute(store), offset)
                }),
            _ => (Action::Gap, 0),
        };
        self.push(master, at, pc, offset, action);
    }

    pub fn index_jump(&mut self) {
        self.cursor.jump[1] = true;
    }

    pub fn boundary(&mut self, master: u8, event: StackBoundary) {
        let jump = core::mem::take(&mut self.cursor.jump[usize::from(master)]);
        let action = match event.flow {
            StackFlow::Call { .. } => Action::Call,
            StackFlow::Return { .. } => Action::Return,
            // Vector 9 arrives at a separate boundary after retirement.
            StackFlow::Exception { vector: 9, .. } if master == 0 => Action::Trace,
            StackFlow::Exception { .. } => Action::Exception,
            StackFlow::Interrupt => Action::Interrupt,
            StackFlow::Ordinary if jump => Action::Jump,
            StackFlow::Ordinary => Action::Ordinary,
        };
        self.push(master, event.at, event.pc, 0, action);
    }
}

// Do not label old code with a replacement image. Until range history is
// available, a write to an executed RAM page retires that store's entire
// previous image. Stack writes on untouched pages do not split a loop.
struct Images {
    work: [bool; 256],
    sound: [bool; 32],
    generations: [u64; 2],
    next: u64,
}

impl Images {
    fn new() -> Self {
        Self {
            work: [false; 256],
            sound: [false; 32],
            generations: [u64::from(WORK.0), u64::from(SOUND_RAM.0)],
            next: u64::from(SRAM.0) + 1,
        }
    }

    fn generation(&self, store: StoreId) -> u64 {
        match store {
            WORK => self.generations[0],
            SOUND_RAM => self.generations[1],
            _ => u64::from(store.0),
        }
    }

    fn observe(&mut self, event: Event) {
        let (store, write) = match event.action {
            Action::Execute(store) | Action::Consumed(store) => (store, false),
            Action::Write(store) => (store, true),
            _ => return,
        };
        let (pages, index) = match store {
            WORK => (self.work.as_mut_slice(), 0),
            SOUND_RAM => (self.sound.as_mut_slice(), 1),
            _ => return,
        };
        let page = (event.offset >> 8) as usize;
        if write && pages[page] {
            pages.fill(false);
            self.generations[index] = self.next;
            self.next = self.next.checked_add(1).expect("MD image IDs exhausted");
        } else if !write {
            pages[page] = true;
        }
    }
}

#[derive(Default)]
struct Cpu {
    last: Option<QualifiedLocation>,
    target: Option<u32>,
    sequence: u64,
    tick: Option<u64>,
    ordinal: u32,
}

impl Cpu {
    fn event(
        &mut self,
        event: Event,
        view: EvidenceView<'_>,
        segment: ContinuitySegment,
        images: &Images,
    ) -> Option<FlowEvent> {
        let producer = CPUS[usize::from(event.master)].id;
        let pc = u64::from(event.pc);
        let flow = match event.action {
            Action::Execute(store) => {
                let start = u64::from(event.offset);
                let span = PhysicalSpan {
                    store,
                    start,
                    end: start + 1,
                };
                let occurrence = OccurrenceId {
                    segment,
                    ordinal: images.generation(store),
                };
                let location = view
                    .location_scope(producer, pc, span, occurrence)
                    .ok()?
                    .at(pc)?;
                self.last = Some(location);
                if self.target.take().is_some_and(|target| target != event.pc) {
                    // A missing phase must not turn a later visit into a target.
                    self.sequence = self.sequence.checked_add(1)?;
                }
                Flow::Execute(location)
            }
            Action::Consumed(_) | Action::Write(_) => return None,
            Action::Reset | Action::Gap => {
                self.target = None;
                if self.last.take().is_none() && matches!(event.action, Action::Reset) {
                    return None;
                }
                Flow::Gap
            }
            action => {
                let origin = self.last?;
                self.target = (!matches!(action, Action::Ordinary)).then_some(event.pc);
                match action {
                    // Entry supersedes any transfer pending on this producer.
                    Action::Interrupt => Flow::Interrupt(origin),
                    Action::Exception => Flow::Exception,
                    Action::Trace => Flow::ExceptionAfterRetire,
                    Action::Ordinary => Flow::Retire(None),
                    Action::Call | Action::Return | Action::Jump => {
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
                    Action::Reset
                    | Action::Gap
                    | Action::Execute(_)
                    | Action::Consumed(_)
                    | Action::Write(_) => {
                        unreachable!()
                    }
                }
            }
        };
        self.ordinal = if self.tick == Some(event.at) {
            self.ordinal.checked_add(1)?
        } else {
            0
        };
        self.tick = Some(event.at);
        let sequence = self.sequence;
        self.sequence = sequence.checked_add(1)?;
        Some(FlowEvent {
            key: EvidenceKey {
                producer,
                at: Time::md(event.at),
                ordinal: self.ordinal,
            },
            sequence,
            flow,
        })
    }
}

// A flat author label has no bank identity. Pin it only at an observed
// main CPU fragment start with one physical destination across this cut.
// The evidence image has room for one display label per physical offset.
pub(super) fn cartridge_labels(
    records: &[EvidenceRecord],
    symbols: &Symbols,
) -> Arc<[(u64, String)]> {
    if symbols.is_empty() {
        return Arc::from([]);
    }
    let mut bindings = BTreeMap::new();
    for row in records {
        if row.part.event.producer != MAIN {
            continue;
        }
        let logical = row.logical + u64::from(row.part.byte);
        let Ok(pc) = u32::try_from(logical) else {
            continue;
        };
        let Some((name, 0)) = symbols.resolve(listing::Cpu::M68k, pc) else {
            continue;
        };
        if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
            continue;
        }
        let binding = match row.backing {
            EvidenceBacking::Physical(span) if span.store == PROGRAM => Some((span.start, name)),
            _ => None,
        };
        let prior = bindings.entry(pc).or_insert(binding);
        if *prior != binding {
            *prior = None;
        }
    }
    let mut labels = BTreeMap::new();
    for (offset, name) in bindings.into_values().flatten() {
        labels.entry(offset).or_insert_with(|| String::from(name));
    }
    labels.into_iter().collect::<Vec<_>>().into()
}

pub(super) struct Log {
    planes: Vec<EvidencePlane>,
    recorder: EdgeRecorder<'static>,
    segment: ContinuitySegment,
    through: Time,
    cpus: [Cpu; 2],
    images: Images,
    scratch: Pass,
    dropped: u64,
    ranks: [u8; 2],
}

impl Log {
    pub fn new(
        system: &System<Md>,
        cart: EvidenceView<'_>,
        epoch: u64,
    ) -> Result<Self, DebugError> {
        let mut stores = cart.stores().to_vec();
        let planes: &'static [EvidencePlane] = if stores.iter().any(|s| s.id == SRAM) {
            &PLANES
        } else {
            &NO_SRAM
        };
        for (id, name, bytes) in [
            (WORK, "Work RAM", system.work_ram()),
            (SOUND_RAM, "Sound RAM", system.sound_ram()),
        ] {
            stores.push(StoreDescriptor {
                id,
                name,
                byte_len: bytes.len() as u64,
            });
        }
        stores.sort_unstable_by_key(|s| s.id);
        let segment = ContinuitySegment(epoch);
        let through = system.cut();
        let recorder = EdgeRecorder::with_stores(
            &CPUS,
            Cow::Owned(stores),
            planes,
            segment,
            through,
            EdgeRecorder::MAX_EDGES,
        )?;
        let mut combined = cart.planes().to_vec();
        combined.extend_from_slice(planes);
        combined.sort_unstable();
        combined.dedup();
        Ok(Self {
            planes: combined,
            recorder,
            segment,
            through,
            cpus: [Cpu::default(), Cpu::default()],
            images: Images::new(),
            scratch: Pass {
                events: Vec::with_capacity(MAX_PHASES),
                cursor: Mark::default(),
            },
            dropped: 0,
            ranks: [system.debug_md_rank(0), system.debug_md_rank(1)],
        })
    }

    pub fn clear(&mut self) {
        self.segment.0 = self.segment.0.checked_add(1).expect("MD history exhausted");
        self.through = Time::md(0);
        self.recorder.discontinuity(self.segment, self.through);
        self.cpus = [Cpu::default(), Cpu::default()];
        self.images = Images::new();
        self.scratch.events.clear();
        self.scratch.cursor = Mark::default();
        self.dropped = 0;
    }

    pub fn begin(&mut self) -> Pass {
        Pass {
            events: core::mem::take(&mut self.scratch.events),
            cursor: self.scratch.cursor,
        }
    }

    pub fn discard(&mut self, mut pass: Pass) {
        pass.events.truncate(self.scratch.cursor.len);
        self.scratch.events = pass.events;
    }

    pub fn retain(&mut self, mut pass: Pass, cut: Time) {
        pass.events.sort_unstable_by_key(|e| {
            (
                e.at,
                self.ranks
                    .get(usize::from(e.master))
                    .copied()
                    .unwrap_or(u8::MAX),
                e.order,
            )
        });
        let end = pass.events.partition_point(|e| e.at < cut.edge);
        let mut events = &pass.events[..end];
        while !events.is_empty() {
            // Keep each hardware tick together across recorder chunks.
            let mut n = events.len().min(EdgeRecorder::MAX_EVENTS);
            while n > 0 && n < events.len() && events[n - 1].at == events[n].at {
                n -= 1;
            }
            if n == 0 {
                pass.cursor.dropped = pass.cursor.dropped.saturating_add(events.len() as u64);
                break;
            }
            let until = events.get(n).map_or(cut, |e| Time::md(e.at));
            let mut chunk = self
                .recorder
                .begin(self.through, &CLOCK)
                .expect("continuous MD cut");
            for &event in &events[..n] {
                self.images.observe(event);
                if matches!(event.action, Action::Consumed(_) | Action::Write(_)) {
                    continue;
                }
                let cpu = &mut self.cpus[usize::from(event.master)];
                if let Some(flow) = cpu.event(event, chunk.dictionary(), self.segment, &self.images)
                {
                    chunk.observe(flow);
                }
            }
            chunk.retain(until).expect("ordered retained MD phases");
            self.through = until;
            events = &events[n..];
        }
        pass.events.drain(..end);
        if pass.cursor.dropped != 0 {
            self.dropped = self.dropped.saturating_add(pass.cursor.dropped);
            pass.cursor.dropped = 0;
            pass.events.clear();
            // The discarded suffix may have replaced code in either RAM.
            for generation in &mut self.images.generations {
                *generation = self.images.next;
                self.images.next = self
                    .images
                    .next
                    .checked_add(1)
                    .expect("MD image IDs exhausted");
            }
            for cpu in &mut self.cpus {
                cpu.sequence = cpu.sequence.saturating_add(1);
                cpu.last = None;
                cpu.target = None;
            }
        }
        for (order, event) in (0..).zip(&mut pass.events) {
            event.order = order;
        }
        pass.cursor.len = pass.events.len();
        self.scratch = pass;
    }

    pub fn freeze<'a>(
        &'a self,
        system: &System<Md>,
        cart: EvidenceView<'a>,
        access: &Arc<()>,
        symbols: &Symbols,
    ) -> Result<MdEdgeCut<'a>, DebugError> {
        let dict = self.recorder.dictionary();
        let view = EvidenceView::new(
            dict.producers(),
            dict.stores(),
            dict.planes(),
            cart.records(),
            cart.dropped,
        )?;
        let mut images = Vec::new();
        for store in view.stores() {
            let bytes = match store.id {
                PROGRAM => system.debug_cart_rom(),
                SRAM => system.debug_cart_sram(),
                WORK => Some(system.work_ram()),
                SOUND_RAM => Some(system.sound_ram()),
                _ => None,
            }
            .ok_or(DebugError::Unavailable)?;
            images.push(EvidenceImage {
                store: store.id,
                generation: self.images.generation(store.id),
                writable: store.id != PROGRAM,
                bytes: Arc::from(bytes),
                labels: if store.id == PROGRAM {
                    cartridge_labels(view.records(), symbols)
                } else {
                    Arc::from([])
                },
            });
        }
        let origins = view
            .records()
            .iter()
            .map(|record| {
                let span = match record.backing {
                    EvidenceBacking::Physical(span) => Some(span),
                    _ => None,
                };
                EvidenceOrigin {
                    generation: span.map(|s| u64::from(s.store.0)),
                    mapping_revision: span.map(|s| {
                        MdEdgeCut::translation(
                            record.logical + u64::from(record.part.byte),
                            s.start,
                        )
                    }),
                }
            })
            .collect();
        let mut cut = MdEdgeCut {
            expansion_revision: None,
            view,
            cut: system.cut(),
            origins,
            images,
            access: Arc::downgrade(access),
            edges: Vec::new(),
            unavailable: 0,
            evicted: 0,
            lost: 0,
        };
        self.attach_edges(&mut cut);
        Ok(cut)
    }

    pub fn extend_svp<'a>(
        &'a self,
        system: &System<Md>,
        cut: &mut MdEdgeCut<'a>,
    ) -> Result<(), DebugError> {
        let dict = self.recorder.dictionary();
        cut.view = EvidenceView::new(
            cut.view.producers(),
            dict.stores(),
            &self.planes,
            cut.view.records(),
            cut.view.dropped,
        )?;
        for (store, bytes) in [(WORK, system.work_ram()), (SOUND_RAM, system.sound_ram())] {
            cut.images.push(EvidenceImage {
                store,
                generation: self.images.generation(store),
                writable: true,
                bytes: Arc::from(bytes),
                labels: Arc::from([]),
            });
        }
        cut.images.sort_unstable_by_key(|i| (i.store, i.generation));
        self.attach_edges(cut);
        Ok(())
    }

    fn attach_edges(&self, cut: &mut MdEdgeCut<'_>) {
        let current = |location: QualifiedLocation| {
            let scope = location.scope();
            scope.occurrence().ordinal == self.images.generation(scope.plane().store)
        };
        let edges: Vec<_> = self
            .recorder
            .edges()
            .filter(|e| current(e.key.origin) && current(e.key.destination))
            .copied()
            .collect();
        let unavailable = (self.recorder.edges().len() - edges.len()) as u64;
        cut.edges = edges;
        cut.unavailable = unavailable;
        cut.evicted = self.recorder.evicted().saturating_add(self.dropped);
        cut.lost = self.recorder.lost();
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Opt-in NGCD physical evidence and ordered CPU and DMA writers (ADR-0084).
//! CDL, trace, profiling and provenance share the bounded fetch prefix,
//! while writers keep rolling after that prefix fills. Only the observer's
//! rewindable journal sees discovery. Fold its accepted writes once at T.
//! DMA uses the same event time as `CdDma`. One start is atomic. Keep
//! contiguous linear ranges together, splitting on bank wrap, source lane
//! changes and forward dependencies. Each range links to its first iteration.
//! Decoder publications use raw stream byte addresses (LBA × 2352) when
//! known. A buffer clear or audio block has no data-sector address.
//! YM2610 sample fetches (RE-NG-22b) are a union of PCM RAM bytes, not rows.
//! Each one names the installation it read, from the rows staged before it.

mod loader;
mod overlays;
mod pixels;

pub(crate) use loader::vector as load_vector;

use super::{Grid, debug::STORAGE};
use crate::{
    OverlayHistory, ProvenanceRecorder, ProvenanceSlot,
    debug::neo::{NEO_M68K, NEO_M68K_SPACE, NEO_Z80, NEO_Z80_SPACE},
    debug::{neo_edges, ym2610::samples},
    evidence::{self, Fragment, Sample, Stage},
    neogeo::mapping,
};
use alloc::{borrow::Cow, boxed::Box, collections::VecDeque, sync::Arc, vec::Vec};
use core::cell::OnceCell;
use core::num::NonZeroU8;
use top_core::{
    InputKind, ProbeEvent, Rewind, Time,
    ngcd::NgcdDebugMemory,
    observe::{DecodeEvent, StackBoundary},
};
use top_host_api::{
    AddressSpace, CdlConfig, DebugError, NgcdOverlays, TraceCpuMask,
    evidence::{
        ContinuitySegment, EvidenceBacking, EvidenceCut, EvidenceImage, EvidenceKind,
        EvidenceOrigin, EvidencePlane, EvidenceRecord, EvidenceView, InstructionMapping, MAX_BYTES,
        MAX_RECORDS, OccurrenceId, PhysicalEvidence, PhysicalSpan, ProducerDescriptor, ProducerId,
        ProducerKind, StoreDescriptor, StoreId,
    },
    provenance::{
        MAX_PROVENANCE_RECORDS, ProvenanceConfig, ProvenanceView, TransferContext, TransferInput,
        TransferKind, TransferProvenance, TransferRange,
    },
};

const MAIN: ProducerId = ProducerId(0);
const SOUND: ProducerId = ProducerId(1);
const DMA: ProducerId = ProducerId(2);
const DECODER: ProducerId = ProducerId(3);
const YM2610: ProducerId = ProducerId(4);
const BUFFER: StoreDescriptor = StoreDescriptor {
    id: StoreId(11),
    name: "CD decoder RAM",
    byte_len: 0x1_0000,
};
const PRODUCERS: [ProducerDescriptor; 5] = [
    ProducerDescriptor {
        id: MAIN,
        name: "68000",
        kind: ProducerKind::Cpu { isa: "m68000" },
        source: Some(NEO_M68K),
        space: NEO_M68K_SPACE,
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: SOUND,
        name: "Z80",
        kind: ProducerKind::Cpu { isa: "z80" },
        source: Some(NEO_Z80),
        space: NEO_Z80_SPACE,
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: DMA,
        name: "CD DMA",
        kind: ProducerKind::Dma,
        source: None,
        space: NEO_M68K_SPACE,
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: DECODER,
        name: "CD decoder",
        kind: ProducerKind::Device,
        source: None,
        space: AddressSpace(11),
        unit: NonZeroU8::MIN,
    },
    ProducerDescriptor {
        id: YM2610,
        name: "YM2610 ADPCM-A",
        kind: ProducerKind::Device,
        source: None,
        space: AddressSpace(6),
        unit: NonZeroU8::MIN,
    },
];

const STORES: [StoreDescriptor; STORAGE.len() + 1] = {
    let mut stores = [BUFFER; STORAGE.len() + 1];
    let mut i = 0;
    while i < STORAGE.len() {
        let (_, name, store) = STORAGE[i];
        stores[i] = StoreDescriptor {
            id: store.cycle_store(),
            name,
            byte_len: store.cycle_len() as u64,
        };
        i += 1;
    }
    stores
};

const DMA_STORES: [NgcdDebugMemory; 6] = [
    NgcdDebugMemory::Program,
    NgcdDebugMemory::Palette,
    NgcdDebugMemory::Sprite,
    NgcdDebugMemory::Pcm,
    NgcdDebugMemory::Fix,
    NgcdDebugMemory::SoundRam,
];
const PLANE_COUNT: usize = STORAGE.len() + 1 + DMA_STORES.len() + 2;
const PLANES: [EvidencePlane; PLANE_COUNT] = {
    let mut planes = [EvidencePlane {
        producer: SOUND,
        store: NgcdDebugMemory::SoundRam.cycle_store(),
    }; PLANE_COUNT];
    let mut i = 0;
    while i < STORAGE.len() {
        planes[i] = EvidencePlane {
            producer: MAIN,
            store: STORES[i].id,
        };
        i += 1;
    }
    let mut j = 0;
    while j < DMA_STORES.len() {
        planes[i + 1 + j] = EvidencePlane {
            producer: DMA,
            store: DMA_STORES[j].cycle_store(),
        };
        j += 1;
    }
    planes[PLANE_COUNT - 2] = EvidencePlane {
        producer: DECODER,
        store: BUFFER.id,
    };
    planes[PLANE_COUNT - 1] = EvidencePlane {
        producer: YM2610,
        store: NgcdDebugMemory::Pcm.cycle_store(),
    };
    planes
};

// A full upstream ring covers every queryable writer even after a long
// field. Budget for the live ring and both ADR-0013 checkpoints.
const WRITES: usize = MAX_PROVENANCE_RECORDS;
// Include the filtered freeze, generation sidecar and two CPU start indexes.
// The immutable system ROM pin belongs to the ADR-0085 interchange budget.
const ROWS: usize = 14_000;
// One new installation per row at most, plus live images carried across CDL clears.
const INSTALLATIONS: usize = ROWS + OverlayHistory::MAX_IMAGES;
// Pay for the recorder and phase journal from the two stage allocations.
// Other consumers retain their usual capacity when edges are off.
const EDGE_ROWS: usize = ROWS
    - neo_edges::BUDGET.div_ceil(size_of::<EvidenceRecord>() + size_of::<evidence::Boundary>());
const _: () = assert!(EDGE_ROWS <= Stage::MAX_ROWS_WITH_EDGES);
const _: () = assert!(ROWS <= Stage::MAX_ROWS);
const _: () = assert!(ROWS <= u16::MAX as usize);
const _: () = assert!(
    3 * WRITES + 2 * ROWS + MAX_PROVENANCE_RECORDS + ProvenanceRecorder::MAX_PASS_TRANSFERS + 32
        <= MAX_RECORDS
);
const _: () = assert!(
    3 * WRITES * size_of::<TransferInput>()
        + ROWS
            * (2 * size_of::<EvidenceRecord>()
                + size_of::<evidence::Boundary>()
                + 2 * size_of::<EvidenceOrigin>()
                + size_of::<u16>()
                + size_of::<overlays::Writer>()
                + 2 * size_of::<(u64, usize)>())
        + INSTALLATIONS * size_of::<(OccurrenceId, PhysicalSpan)>()
        + OverlayHistory::MAX_RANGES * size_of::<crate::OverlayRange>()
        + OverlayHistory::MAX_PAYLOAD_BYTES
        + ProvenanceRecorder::MAX_PAYLOAD_BYTES
        + samples::BUDGET
        + 512 * 1024
        <= MAX_BYTES
);

fn range(span: PhysicalSpan, logical: Option<u64>) -> TransferRange {
    TransferRange {
        span,
        logical,
        generation: None,
    }
}

struct Pins {
    records: Vec<EvidenceRecord>,
    origins: Vec<EvidenceOrigin>,
    rom: [EvidenceImage; 1],
    // Index into the original stage, even when the freeze selects one CPU.
    starts: Vec<u16>,
}

struct Journal {
    loader: loader::Loader,
    edges: Option<neo_edges::Log>,
    images: overlays::Images,
    writers: Vec<overlays::Writer>,
    pins: OnceCell<Pins>,
    decoder: mapping::Shadow,
    missed_write: Option<usize>,
    stage: Stage<'static>,
    writes: VecDeque<TransferInput>,
    dropped: u64,
    evicted: u64,
    fetched: samples::Coverage,
}

impl Journal {
    fn prefix(
        segment: ContinuitySegment,
        cut: Time,
        config: Option<CdlConfig>,
    ) -> Result<(Stage<'static>, Option<neo_edges::Log>), DebugError> {
        let edges = config
            .map(|cpus| {
                neo_edges::Log::new(
                    cpus,
                    &PRODUCERS,
                    Cow::Borrowed(&STORES),
                    Cow::Borrowed(&PLANES),
                    segment,
                    cut,
                )
            })
            .transpose()?;
        let capacity = if edges.is_some() { EDGE_ROWS } else { ROWS };
        let stage = Stage::new(&PRODUCERS, &STORES, &PLANES, capacity)?;
        Ok((stage, edges))
    }

    fn new(
        segment: ContinuitySegment,
        ordinal: u64,
        cut: Time,
        config: Option<CdlConfig>,
    ) -> Result<Self, DebugError> {
        let (stage, edges) = Self::prefix(segment, cut, config)?;
        Ok(Self {
            loader: loader::Loader::Idle,
            images: overlays::Images::new(segment, ordinal)?,
            pins: OnceCell::new(),
            decoder: mapping::Shadow::default(),
            missed_write: None,
            writers: Vec::with_capacity(ROWS),
            stage,
            edges,
            writes: VecDeque::with_capacity(WRITES),
            evicted: 0,
            dropped: 0,
            fetched: samples::Coverage::default(),
        })
    }

    fn starts(&self, records: &[EvidenceRecord]) -> Vec<u16> {
        use evidence::Boundary;
        let mut starts = alloc::vec![u16::MAX; records.len()];
        for cpu in [MAIN, SOUND] {
            let mut boundaries = self
                .stage
                .boundaries()
                .iter()
                .enumerate()
                .filter_map(|(i, b)| {
                    let key = match b {
                        Boundary::Start { key, .. } | Boundary::End { key, .. } => key,
                    };
                    (key.producer == cpu).then_some(((key.at.edge, key.ordinal), i, b))
                })
                .peekable();
            let mut open = u16::MAX;
            for (record, start) in records.iter().zip(&mut starts) {
                let event = record.part.event;
                if event.producer != cpu {
                    continue;
                }
                while let Some((_, i, boundary)) =
                    boundaries.next_if(|(at, _, _)| *at < (event.at.edge, event.ordinal))
                {
                    open = match boundary {
                        Boundary::Start { .. } => u16::try_from(i).expect("bounded stage"),
                        Boundary::End { .. } => u16::MAX,
                    };
                }
                *start = open;
            }
        }
        starts
    }

    fn push(&mut self, input: &TransferInput) {
        if self.writes.len() == WRITES {
            self.writes.pop_front();
            self.evicted = self.evicted.saturating_add(1);
        }
        self.writes.push_back(*input);
    }

    fn miss(&mut self, before: usize, key: top_host_api::evidence::EvidenceKey) {
        if self.missed_write.is_some() {
            return;
        }
        // Invalidate before the entire atomic DMA, including any
        // strobes that fitted before the journal filled.
        let partial = self
            .stage
            .staged()
            .iter()
            .rev()
            .take_while(|r| {
                key.producer == DMA && r.part.event.producer == DMA && r.part.event.at == key.at
            })
            .count();
        self.missed_write = Some(before - partial);
    }

    fn extend_dma(&mut self, input: &TransferInput) -> bool {
        let Some(last) = self.writes.back_mut() else {
            return false;
        };
        // At most one main-bus start commits per edge. A forward copy
        // reading a prior write must find that writer at an earlier seq.
        if last.producer != DMA
            || last.at != input.at
            || last.context.source_before_seq != input.context.source_before_seq
            || last.destination.span.store != input.destination.span.store
            || last.destination.span.end != input.destination.span.start
        {
            return false;
        }
        match (&mut last.source, input.source) {
            (None, None) => {}
            (Some(prev), Some(next))
                if prev.span.store == next.span.store
                    && prev.span.end == next.span.start
                    && !last.destination.overlaps(next.span) =>
            {
                prev.span.end = next.span.end;
            }
            _ => return false,
        }
        last.destination.span.end = input.destination.span.end;
        true
    }

    fn retain(&mut self, slot: &mut ProvenanceSlot<'_>, cut: Time) -> Result<(), DebugError> {
        for cpu in [MAIN, SOUND] {
            self.stage.source(cpu).unwrap().finish(cut);
        }
        self.pins = OnceCell::new();
        self.images.retain(
            &self.stage,
            self.writes.make_contiguous(),
            &self.writers,
            self.missed_write.take(),
        );
        if let Some(log) = &mut self.edges {
            log.overlay_segments(self.images.first_segment(), self.images.segment());
            log.retain(
                self.stage.staged(),
                Some(&|i| self.images.occurrence(i)),
                cut,
                &Grid,
            );
        }
        self.writers.clear();
        slot.account_evicted_prefix(self.evicted, self.writes.len())?;
        slot.begin(slot.cut(), &Grid)?
            .ok_or(DebugError::Unavailable)?
            .retain_journal(cut, self.writes.make_contiguous(), self.dropped)?;
        self.dropped = 0;
        self.writes.clear();
        self.evicted = 0;
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Mark {
    loader: loader::Loader,
    edges: Option<neo_edges::Mark>,
    writers: usize,
    decoder: mapping::Shadow,
    missed_write: Option<usize>,
    stage: evidence::Mark,
    writes: VecDeque<TransferInput>,
    dropped: u64,
    evicted: u64,
}

pub(crate) struct Capture {
    edge_config: Option<CdlConfig>,
    slot: ProvenanceSlot<'static>,
    ordinal: u64,
    provenance: bool,
    analysis: bool,
    sound: bool,
    access: Option<Arc<()>>,
    stopped: Option<Box<NgcdOverlays>>,
    journal: Option<Box<Journal>>,
}

impl Capture {
    pub(super) fn new(cut: Time) -> Self {
        let view =
            EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &[], 0).expect("NGCD dictionary");
        Self {
            slot: ProvenanceSlot::new(view, cut).expect("validated dictionary"),
            journal: None,
            edge_config: None,
            analysis: false,
            sound: false,
            ordinal: 0,
            provenance: false,
            access: None,
            stopped: None,
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.journal.is_some()
    }

    fn release_journal(&mut self) {
        self.slot.set_config(None).expect("disable capture");
        self.journal = None;
        if self.stopped.is_none() {
            self.access = None;
        }
    }

    pub(crate) fn disable(&mut self) {
        self.edge_config = None;
        self.stopped = None;
        self.release_journal();
        self.analysis = false;
        self.sound = false;
        self.provenance = false;
    }

    fn attach(&mut self) -> Result<(), DebugError> {
        let segment = self
            .slot
            .recorder()
            .ok_or(DebugError::Unavailable)?
            .segment();
        self.journal = Some(Box::new(Journal::new(
            segment,
            self.ordinal,
            self.slot.cut(),
            self.edge_config,
        )?));
        // An independent stopped analysis still owns its frozen export.
        if self.stopped.is_none() {
            self.access = Some(Arc::new(()));
        }
        Ok(())
    }

    fn restart_provenance(&mut self) -> Result<(), DebugError> {
        if !self.analysis && !self.sound {
            return self.attach();
        }
        // Only the transfer ring restarted. Existing samples, installations
        // and their bytes still belong to the continuous observer.
        let segment = self
            .slot
            .recorder()
            .ok_or(DebugError::Unavailable)?
            .segment();
        let journal = self.journal.as_mut().ok_or(DebugError::Unavailable)?;
        journal.images.advance_segment(segment)?;
        journal.loader = loader::Loader::Idle;
        Ok(())
    }

    // Sound, trace and transfer provenance share one generation namespace.
    pub(crate) fn start_sound(&mut self, cut: Time) -> Result<(), DebugError> {
        if !self.enabled() {
            self.slot.advance_disabled_cut(cut);
            self.slot.set_config(Some(ProvenanceConfig::default()))?;
            self.attach()?;
        }
        self.sound = true;
        Ok(())
    }

    pub(crate) fn stop_sound(&mut self) {
        if self.sound && !self.analysis && !self.provenance {
            self.release_journal();
        }
        self.sound = false;
    }

    pub(crate) fn shadow(&self) -> Option<&mapping::Shadow> {
        Some(&self.journal.as_ref()?.decoder)
    }

    pub(crate) fn pcm_prefix(&self) -> Option<usize> {
        let journal = self.journal.as_ref()?;
        (journal.missed_write.is_none() && journal.images.continuous())
            .then(|| journal.stage.staged().len())
    }

    pub(crate) fn pcm_start(&self, prefix: usize, address: u32) -> Option<OccurrenceId> {
        let journal = self.journal.as_ref()?;
        journal
            .images
            .pcm_start(journal.stage.staged().get(..prefix)?, address)
    }

    /// Whether the evidence consumers run, not only the sound log.
    pub(crate) fn analyzing(&self) -> bool {
        self.analysis && self.enabled()
    }

    /// Name the installation behind each settled fetch, then keep the union
    /// for the CDL. Runs after [`Self::finish`] gave the rows their origins.
    pub(crate) fn fetched(&mut self, reads: &mut samples::Reads) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        journal
            .images
            .resolve_pcm(journal.stage.staged(), &mut reads.rows);
        if self.analysis {
            journal.fetched.fold(reads, YM2610, YM2610);
        }
    }

    pub(super) fn read_coverage(&self) -> Option<top_host_api::Ym2610ReadCoverage> {
        let journal = self.journal.as_ref().filter(|_| self.analysis)?;
        Some(journal.fetched.view())
    }

    pub(crate) fn mapping(&self, cpu: usize, edge: u64) -> Option<InstructionMapping> {
        let journal = self.journal.as_ref()?;
        journal.images.mapping(&journal.stage, cpu, edge)
    }

    pub(super) fn configure_edges(&mut self, config: Option<CdlConfig>) {
        self.edge_config = config;
        let Some(journal) = &mut self.journal else {
            return;
        };
        if journal.edges.take().is_some() && config.is_none() {
            journal.stage.grow(ROWS);
        }
    }

    pub(super) fn edges(&self) -> Option<top_host_api::NeoGeoEdges> {
        self.journal
            .as_ref()?
            .edges
            .as_ref()
            .map(neo_edges::Log::snapshot)
    }

    pub(super) fn analysis(
        &mut self,
        cut: Time,
        enabled: bool,
        restart_cdl: bool,
    ) -> Result<(), DebugError> {
        let stopping = self.analysis && !enabled;
        if enabled {
            self.stopped = None;
        }
        if enabled && !self.enabled() {
            self.slot.advance_disabled_cut(cut);
            self.slot.set_config(Some(ProvenanceConfig::default()))?;
            self.attach()?;
        } else if restart_cdl && (self.provenance || self.sound) {
            // Give the new CDL selection its full prefix budget without
            // changing the transfer sequence or the live installations.
            let journal = self.journal.as_mut().ok_or(DebugError::Unavailable)?;
            let segment = self
                .slot
                .recorder()
                .ok_or(DebugError::Unavailable)?
                .segment();
            journal.pins = OnceCell::new();
            // The edge cursor indexes this prefix and shares its row budget.
            (journal.stage, journal.edges) = Journal::prefix(segment, cut, self.edge_config)?;
            journal.images.restart_prefix();
            journal.fetched.clear();
            self.access = Some(Arc::new(()));
        } else if restart_cdl {
            self.slot.discontinuity(cut)?;
            self.attach()?;
        } else if stopping && self.enabled() {
            // Freeze at the analysis cut even when other subscribers keep
            // recording. The last release must not move this snapshot.
            self.stopped = Some(Box::new(self.overlays()?));
            if !self.sound && !self.provenance {
                self.release_journal();
            }
        }
        self.analysis = enabled;
        Ok(())
    }

    pub(crate) fn sync(&mut self, cut: Time) {
        if self.enabled() && self.slot.cut() != cut {
            self.reset(cut);
        } else {
            self.slot.advance_disabled_cut(cut);
        }
    }

    pub(crate) fn reset(&mut self, cut: Time) {
        self.stopped = None;
        self.access = None;
        if self.slot.discontinuity(cut).is_err() || (self.enabled() && self.attach().is_err()) {
            self.disable();
        }
    }

    pub(super) fn overlays(&self) -> Result<NgcdOverlays, DebugError> {
        if let (false, Some(history)) = (self.provenance, &self.stopped) {
            return Ok((**history).clone());
        }
        let journal = self.journal.as_ref().ok_or(DebugError::Unavailable)?;
        journal
            .images
            .snapshot(self.slot.cut(), journal.stage.view()?.dropped)
    }

    pub(super) fn freeze(
        &self,
        config: CdlConfig,
        rom: &[u8],
        symbol_revision: u64,
    ) -> Result<EvidenceCut<'_>, DebugError> {
        let journal = self.journal.as_ref().ok_or(DebugError::Unavailable)?;
        let pins = journal.pins.get_or_init(|| {
            let count = journal.stage.staged().len();
            let mut records = Vec::with_capacity(count);
            let mut origins = Vec::with_capacity(count);
            let selected = journal
                .stage
                .staged()
                .iter()
                .copied()
                .zip(journal.images.origins.iter().copied())
                .filter(|(row, _)| match row.part.event.producer {
                    MAIN => config.cpus.contains(TraceCpuMask::M68K),
                    SOUND => config.cpus.contains(TraceCpuMask::Z80),
                    _ => true,
                });
            for (record, origin) in selected {
                records.push(record);
                origins.push(origin);
            }
            Pins {
                starts: journal.starts(&records),
                records,
                origins,
                rom: [EvidenceImage {
                    store: overlays::ROM,
                    generation: 0,
                    writable: false,
                    bytes: Arc::from(rom),
                    labels: Arc::from([]),
                }],
            }
        });
        let cut = self.slot.cut();
        Ok(EvidenceCut {
            view: EvidenceView::new(
                &PRODUCERS,
                &STORES,
                &PLANES,
                &pins.records,
                journal.stage.view()?.dropped,
            )?,
            cut,
            mapping_revision: cut.edge,
            symbol_revision,
            origins: &pins.origins,
            images: &pins.rom,
            access: Arc::downgrade(self.access.as_ref().ok_or(DebugError::Unavailable)?),
        })
    }

    pub(super) fn cdl_pc(&self, index: usize) -> Option<top_host_api::NeoGeoProducerPc> {
        let journal = self.journal.as_ref()?;
        let start = *journal.pins.get()?.starts.get(index)?;
        let evidence::Boundary::Start { key, pc } =
            *journal.stage.boundaries().get(usize::from(start))?
        else {
            return None;
        };
        Some(top_host_api::NeoGeoProducerPc {
            pc,
            mapping: journal.images.mapping(
                &journal.stage,
                usize::from(key.producer.0),
                key.at.edge,
            ),
        })
    }

    pub(crate) fn decoder(&mut self) -> Option<&mut mapping::Shadow> {
        Some(&mut self.journal.as_mut()?.decoder)
    }

    pub(crate) fn qualify(&self, stage: &mut crate::debug::neo_analysis::Stage) {
        if let Some(journal) = &self.journal {
            stage.qualify(|cpu, edge| journal.images.mapping(&journal.stage, cpu, edge));
        }
    }

    pub(crate) fn mark(&mut self) -> Option<Mark> {
        let journal = self.journal.as_mut()?;
        Some(Mark {
            loader: journal.loader,
            stage: journal.stage.mark(),
            edges: journal.edges.as_ref().map(neo_edges::Log::mark),
            decoder: journal.decoder.clone(),
            writers: journal.writers.len(),
            missed_write: journal.missed_write,
            writes: journal.writes.clone(),
            evicted: journal.evicted,
            dropped: journal.dropped,
        })
    }

    pub(crate) fn rewind(&mut self, mark: &Mark) {
        let journal = self.journal.as_mut().unwrap();
        journal.loader = mark.loader;
        journal.stage.rewind(&mark.stage);
        if let (Some(log), Some(cursor)) = (&mut journal.edges, mark.edges) {
            log.rewind(cursor);
        }
        journal.writers.truncate(mark.writers);
        journal.decoder.clone_from(&mark.decoder);
        journal.missed_write = mark.missed_write;
        journal.writes.clear();
        journal.writes.extend(mark.writes.iter().copied());
        journal.evicted = mark.evicted;
        journal.dropped = mark.dropped;
    }

    pub(crate) fn load_entry(&mut self, pc: u32, a0: u32, program: &[u8]) {
        if let Some(journal) = &mut self.journal {
            journal.loader.enter(pc, a0, program);
        }
    }

    pub(crate) fn boundary(&mut self, master: u8, event: StackBoundary) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        if master == 0 {
            journal.loader.boundary(event);
        }
        if let Some(log) = &mut journal.edges {
            log.boundary(master, event, journal.stage.staged());
        }
    }

    pub(crate) fn probe(&mut self, event: &ProbeEvent) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        let (ProbeEvent::Insn { master, .. }
        | ProbeEvent::InsnEnd { master, .. }
        | ProbeEvent::Accept { master, .. }) = *event
        else {
            return;
        };
        // The register sample masks the PC to 24 bits. Keep the raw
        // instruction start authoritative even with register tracing on.
        if master == 0
            && (matches!(event, ProbeEvent::Accept { .. })
                || matches!(*event, ProbeEvent::Insn { pc, .. } if !(0xc0_0000..=0xcf_ffff).contains(&pc)))
        {
            journal.loader = loader::Loader::Idle;
        }
        if let Some(log) = &mut journal.edges {
            log.probe(event, journal.stage.staged());
        }
        // A board reset announces only MAIN, but replaces both CPUs.
        if matches!(
            event,
            ProbeEvent::Accept {
                master: 0,
                kind: InputKind::Reset,
                ..
            }
        ) {
            journal.stage.source(SOUND).unwrap().invalidate();
        }
        if let Some(mut source) = journal.stage.source(ProducerId(u16::from(master))) {
            source.probe(Time::ngcd(0).domain, event);
        }
    }

    pub(crate) fn decode(&mut self, at: Time, event: DecodeEvent) {
        let cpu = match event {
            DecodeEvent::M68kWord { .. } => MAIN,
            DecodeEvent::Z80Byte { .. } => SOUND,
        };
        if let Some(journal) = &mut self.journal {
            journal.stage.source(cpu).unwrap().decode(at, event);
        }
    }

    pub(crate) fn cycle(&mut self, seq: u32, parts: &[EvidenceRecord]) {
        self.sample(seq, parts, &[], 0, false);
    }

    pub(crate) fn sample(
        &mut self,
        seq: u32,
        parts: &[EvidenceRecord],
        origins: &[Option<(PhysicalSpan, u64)>],
        skipped: u64,
        source_lost: bool,
    ) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        let first = parts[0];
        let EvidenceKind::Cycle { kind, role, .. } = first.kind else {
            return;
        };
        let event = first.part.event;
        let before = journal.stage.staged().len();
        let mut source = journal.stage.source(event.producer).unwrap();
        let fragment = |row: EvidenceRecord| {
            let EvidenceKind::Cycle { status, .. } = row.kind else {
                unreachable!()
            };
            Fragment {
                byte: row.part.byte,
                size: row.size,
                data: row.data,
                status,
                backing: row.backing,
            }
        };
        let mut fragments = [fragment(first); 4];
        for (dst, row) in fragments.iter_mut().zip(parts).skip(1) {
            *dst = fragment(*row);
        }
        if skipped != 0 {
            source.skip_prefix(event, skipped);
        }
        source.cycle(
            event.at,
            Sample {
                seq,
                logical: first.logical,
                kind,
                role,
                fragments: &fragments[..parts.len()],
            },
        );
        if !kind.is_write() {
            return;
        }
        let key = source.last_key().expect("ordered NGCD write");
        let dma = event.producer == DMA;
        let mut pc = source.open_pc();
        if dma {
            pc = journal.stage.source(MAIN).unwrap().open_pc();
        }
        let admitted = journal.stage.staged().len() != before;
        journal.dropped = journal.dropped.saturating_add(skipped);
        for (i, row) in parts.iter().enumerate() {
            let EvidenceBacking::Physical(span) = row.backing else {
                continue;
            };
            let origin = origins.get(i).copied().flatten();
            let kind = match (dma, origin) {
                (false, _) => TransferKind::CpuWrite,
                (true, Some(_)) => TransferKind::DmaCopy,
                (true, None) => TransferKind::DmaFill,
            };
            if admitted {
                journal.writers.push(overlays::Writer {
                    index: before + i,
                    kind,
                    pc,
                    name: journal.loader.writer(event.producer, pc, row.logical),
                    source: origin.map(|(span, _)| span),
                });
            } else {
                journal.miss(before, key);
            }
            let input = TransferInput {
                producer: event.producer,
                at: event.at,
                kind,
                source: origin.map(|(span, logical)| range(span, Some(logical))),
                destination: range(span, Some(row.logical)),
                context: TransferContext {
                    event: Some(key),
                    pc: pc.map(u64::from),
                    channel: dma.then_some(0),
                    // A skipped writer supersedes every pre-DMA writer of
                    // this word. Keep the physical source but admit no
                    // earlier sequence. The dropped count explains why.
                    source_before_seq: source_lost.then_some(0),
                    location: None,
                },
            };
            if !dma || !journal.extend_dma(&input) {
                journal.push(&input);
            }
        }
    }

    pub(crate) fn buffer(&mut self, at: Time, sector: Option<(u16, Option<u32>)>) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        let (mut start, mut logical, mut remaining) = match sector {
            Some((header, lba)) => (
                u64::from(header.wrapping_sub(12)),
                lba.map(|n| u64::from(n) * 2352),
                2352,
            ),
            None => (0, None, BUFFER.byte_len),
        };
        while remaining != 0 {
            let len = remaining.min(BUFFER.byte_len - start);
            let span = PhysicalSpan {
                store: BUFFER.id,
                start,
                end: start + len,
            };
            journal.push(&TransferInput {
                producer: DECODER,
                at,
                kind: TransferKind::DeviceTransfer,
                source: None,
                destination: range(span, logical),
                context: TransferContext::default(),
            });
            logical = logical.map(|n| n + len);
            start = 0;
            remaining -= len;
        }
    }

    pub(crate) fn finish(&mut self, cut: Time, retained: bool) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        // The kernel restores the entry mark on error, so keep the prefix.
        if retained {
            if journal.retain(&mut self.slot, cut).is_err() {
                self.reset(cut);
            } else if let Some(last) = journal.images.last_ordinal() {
                self.ordinal = last;
            }
        }
    }
}

impl TransferProvenance for Capture {
    fn config(&self) -> Option<ProvenanceConfig> {
        self.slot.config().filter(|_| self.provenance)
    }

    fn set_config(&mut self, config: Option<ProvenanceConfig>) -> Result<(), DebugError> {
        if config.is_none() {
            self.provenance = false;
            if !self.analysis && !self.sound {
                self.release_journal();
            }
            return Ok(());
        }
        self.slot.set_config(config)?;
        self.provenance = true;
        self.restart_provenance()
    }

    fn clear(&mut self) -> Result<(), DebugError> {
        if !self.provenance {
            return Err(DebugError::Unavailable);
        }
        self.slot.clear()?;
        self.restart_provenance()
    }

    fn view(&self) -> Result<ProvenanceView<'_>, DebugError> {
        if !self.provenance {
            return Err(DebugError::Unavailable);
        }
        self.slot.view()
    }
}

impl PhysicalEvidence for Capture {
    fn read(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.journal
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .stage
            .view()
    }
}

/// Qualify only the word actually sampled. The vector overlay and upload
/// apertures can change before the 68000 consumes it.
pub(crate) fn opcode_mapping(row: &EvidenceRecord, segment: u64) -> Option<InstructionMapping> {
    let EvidenceBacking::Physical(span) = row.backing else {
        return None;
    };
    if row.size != top_core::Size::Word || segment == u64::MAX {
        return None;
    }
    let view = EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &[], 0).ok()?;
    let scope = view
        .location_scope(
            MAIN,
            row.logical,
            span,
            OccurrenceId {
                segment: ContinuitySegment(segment),
                ordinal: 1,
            },
        )
        .ok()?;
    Some(InstructionMapping {
        scope,
        bank: None,
        slot: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::evidence::{CycleKind, CycleRole, CycleStatus, Size};

    #[test]
    fn stopping_edges_returns_rows_without_invalidating_provenance() {
        let cut = Time::ngcd(0);
        let mut capture = Capture::new(cut);
        capture
            .set_config(Some(ProvenanceConfig::default()))
            .unwrap();
        capture.configure_edges(Some(CdlConfig::default()));
        capture.analysis(cut, true, true).unwrap();
        let token = Arc::downgrade(capture.access.as_ref().unwrap());
        let sample = Sample {
            seq: 1,
            logical: 0x30_0000,
            kind: CycleKind::Read,
            role: CycleRole::Data,
            fragments: &[Fragment {
                byte: 0,
                size: Size::Byte,
                data: 0,
                status: CycleStatus::Ok,
                backing: EvidenceBacking::Unbacked,
            }],
        };
        capture
            .journal
            .as_mut()
            .unwrap()
            .stage
            .source(MAIN)
            .unwrap()
            .cycle(cut, sample);
        capture.configure_edges(None);
        capture.analysis(cut, false, false).unwrap();
        assert!(token.upgrade().is_some());
        assert!(capture.edges().is_none());
        let mut source = capture
            .journal
            .as_mut()
            .unwrap()
            .stage
            .source(MAIN)
            .unwrap();
        for edge in 1..ROWS {
            source.cycle(Time::ngcd(edge as u64), sample);
        }
        let view = capture.read().unwrap();
        assert_eq!(view.records().len(), ROWS);
        assert_eq!(view.dropped, 0);
    }
}

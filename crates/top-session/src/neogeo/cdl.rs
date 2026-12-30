// SPDX-License-Identifier: MPL-2.0
//! Cartridge CDL v2. CPU effects precede both decode phases on a Neo Geo
//! tick. Keep the two 68000 queue entries and the Z80 result association in
//! the shared stage, then fold only the retained suffix into sparse pages.
//! The independent v1 logger continues to use its original spaces and flags.
//! YM2610 sample fetches (RE-NG-22b) are a union of V-ROM bytes, not rows.
//! They stay out of the sparse pages, which a long tune would exhaust.

use super::{
    NeoGeoSession,
    cycles::{PRODUCERS, dictionary},
    debug::STORAGE,
    mapping::Origins,
};
use crate::evidence::{Boundary, Fragment, Mark, Sample, Stage};
use crate::{
    SparseCdl,
    debug::{neo_edges, ym2610::samples},
};
use alloc::{borrow::Cow, collections::BTreeMap, string::String, sync::Arc, vec::Vec};
use core::cell::OnceCell;
use top_core::{
    ProbeEvent, Rewind, System, Time,
    neogeo::{NeoGeo, NeoGeoDebugMemory as Memory, prelude::*},
    observe::{DecodeEvent, StackBoundary},
};
use top_host_api::{
    CdlConfig, CdlFlags, DebugError, TraceCpuMask, Ym2610ReadCoverage,
    evidence::{
        ContinuitySegment, EvidenceBacking, EvidenceCut, EvidenceImage, EvidenceKind,
        EvidenceOrigin, EvidenceRecord, EvidenceView, MAX_BYTES, MAX_RECORDS, ProducerId, StoreId,
    },
};

// Leave room for both dictionaries, provisional fragments, stage shadows
// and ADR-0013 marks, even with raw cycle capture enabled independently.
// ADR-0085 image pins have their own 64 MiB interchange limit.
pub(super) const RAW_ROWS: usize = 8192;
const FIXED: usize = SparseCdl::MAX_PAYLOAD_BYTES
    + RAW_ROWS * size_of::<EvidenceRecord>()
    + Origins::budget(RAW_ROWS)
    + Origins::budget(0)
    + samples::BUDGET
    + 128 * 1024;
const ROW_BYTES: usize = size_of::<EvidenceRecord>()
    + size_of::<Boundary>()
    + size_of::<EvidenceOrigin>()
    + size_of::<(u32, u16)>();
const ROWS: usize = (MAX_BYTES - FIXED) / ROW_BYTES;
const _: () = assert!(ROWS + RAW_ROWS + 128 <= MAX_RECORDS);
const _: () = assert!(FIXED + ROWS * ROW_BYTES <= MAX_BYTES);

fn capacity(edges: bool) -> usize {
    if edges {
        ((MAX_BYTES - FIXED - neo_edges::BUDGET) / ROW_BYTES).min(Stage::MAX_ROWS_WITH_EDGES)
    } else {
        ROWS.min(Stage::MAX_ROWS)
    }
}

fn writable(memory: Memory) -> bool {
    matches!(
        memory,
        Memory::Work
            | Memory::SoundRam
            | Memory::Backup
            | Memory::CartRam
            | Memory::PvcRam
            | Memory::Card
            | Memory::Palette
    )
}

pub(crate) struct Log {
    pub(super) sparse: SparseCdl<'static>,
    stage: Stage<'static>,
    pub(super) origins: Origins,
    pub(super) edges: Option<neo_edges::Log>,
    grid: top_time::NeoGeoTimebase,
    enabled: [bool; 4],
    retained: usize,
    // At most two adjacent callbacks before physical_cycle_end.
    lanes: [Option<EvidenceRecord>; 2],
    sound: Option<(u32, usize)>,
    fetched: samples::Coverage,
    pins: OnceCell<Pins>,
}

#[derive(Clone)]
pub(crate) struct Checkpoint {
    stage: Mark,
    edges: Option<neo_edges::Mark>,
    origins: (usize, usize),
    sound: Option<(u32, usize)>,
}

impl Rewind for Log {
    type Mark = Checkpoint;

    fn mark(&mut self) -> Checkpoint {
        debug_assert!(self.lanes[0].is_none());
        Checkpoint {
            stage: self.stage.mark(),
            edges: self.edges.as_ref().map(neo_edges::Log::mark),
            origins: self.origins.mark(),
            sound: self.sound,
        }
    }

    fn rewind(&mut self, mark: &Checkpoint) {
        self.stage.rewind(&mark.stage);
        if let (Some(log), Some(cursor)) = (&mut self.edges, mark.edges) {
            log.rewind(cursor);
        }
        self.origins.rewind(mark.origins);
        self.sound = mark.sound;
        self.lanes = [None; 2];
    }
}

impl Log {
    pub(super) fn new(
        board: &System<NeoGeo>,
        config: CdlConfig,
        record: bool,
    ) -> Result<Self, DebugError> {
        let (stores, planes) = dictionary(board)?;
        let mut writes = Vec::new();
        for slot in 0..board.neogeo_slot_count() {
            for (_, _, memory) in STORAGE {
                if writable(memory) {
                    let id = memory.cycle_store(slot).expect("physical RAM");
                    if stores.iter().any(|s| s.id == id) {
                        writes.push(id);
                    }
                }
            }
        }
        writes.sort_unstable();
        writes.dedup();
        let edges = if record {
            Some(neo_edges::Log::new(
                config,
                &PRODUCERS,
                Cow::Owned(stores.clone()),
                Cow::Owned(planes.clone()),
                ContinuitySegment(1),
                board.cut(),
            )?)
        } else {
            None
        };
        let sparse = SparseCdl::with_dictionary(
            &PRODUCERS,
            Cow::Owned(stores),
            Cow::Owned(planes),
            Cow::Owned(writes),
        )?;
        let mut origins = Origins::default();
        let count = capacity(record);
        origins.reserve(count);
        Ok(Self {
            origins,
            sparse,
            stage: Stage::new(&PRODUCERS, &[], &[], count)?,
            edges,
            grid: board.neogeo_grid(),
            enabled: [
                config.cpus.contains(TraceCpuMask::M68K),
                config.cpus.contains(TraceCpuMask::Z80),
                true,
                true,
            ],
            retained: 0,
            lanes: [None; 2],
            sound: None,
            fetched: samples::Coverage::default(),
            pins: OnceCell::new(),
        })
    }

    pub(crate) fn clear(&mut self) {
        self.sparse.clear();
        self.stage.clear();
        if let Some(log) = &mut self.edges {
            log.clear();
        }
        self.origins.clear();
        self.retained = 0;
        self.lanes = [None; 2];
        self.sound = None;
        self.fetched.clear();
        self.pins = OnceCell::new();
    }

    pub(crate) fn boundary(&mut self, master: u8, event: StackBoundary) {
        if let Some(log) = &mut self.edges {
            log.boundary(master, event, self.stage.staged());
        }
    }

    pub(crate) fn probe(&mut self, event: &ProbeEvent) {
        if let Some(log) = &mut self.edges {
            log.probe(event, self.stage.staged());
        }
        let (ProbeEvent::Insn { master, .. }
        | ProbeEvent::InsnEnd { master, .. }
        | ProbeEvent::Accept { master, .. }) = *event
        else {
            return;
        };
        if self.enabled[usize::from(master)] {
            self.stage
                .source(ProducerId(u16::from(master)))
                .expect("CPU")
                .probe(self.grid.domain(), event);
        }
    }

    pub(crate) fn fragment(&mut self, row: &EvidenceRecord) {
        if self.enabled[usize::from(row.part.event.producer.0)] {
            self.lanes[usize::from(row.part.byte != 0)] = Some(*row);
        }
    }

    pub(crate) fn cycle(&mut self, seq: u32, pcs: [Option<top_host_api::NeoGeoProducerPc>; 2]) {
        let [Some(first), second] = core::mem::take(&mut self.lanes) else {
            return;
        };
        let EvidenceKind::Cycle { kind, role, .. } = first.kind else {
            return;
        };
        let event = first.part.event;
        let fragments = [first, second.unwrap_or(first)].map(|row| {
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
        });
        let count = 1 + usize::from(second.is_some());
        let index = self.stage.staged().len();
        self.stage.source(event.producer).expect("producer").cycle(
            event.at,
            Sample {
                seq,
                logical: first.logical,
                kind,
                role,
                fragments: &fragments[..count],
            },
        );
        let pc = pcs
            .get(usize::from(event.producer.0))
            .copied()
            .flatten()
            .filter(|_| kind != top_core::CycleKind::Fetch);
        self.origins.extend(self.stage.staged().len(), pc);
        if event.producer == PRODUCERS[1].id {
            // A dropped transfer must never qualify the previous byte.
            self.sound = (index < self.stage.staged().len()).then_some((seq, index));
        }
    }

    pub(crate) fn decode(
        &mut self,
        at: Time,
        event: DecodeEvent,
        pc: Option<top_host_api::NeoGeoProducerPc>,
    ) {
        match event {
            DecodeEvent::M68kWord { .. } if self.enabled[0] => {
                self.stage
                    .source(PRODUCERS[0].id)
                    .expect("68000")
                    .decode(at, event);
            }
            DecodeEvent::Z80Byte {
                seq,
                address,
                value,
            } => {
                if let Some((_, index)) = self
                    .sound
                    .take()
                    .filter(|&(sample, i)| sample == seq && i >= self.retained)
                {
                    self.stage
                        .source(PRODUCERS[1].id)
                        .expect("Z80")
                        .decoded_z80(at, index, address, value);
                }
            }
            DecodeEvent::M68kWord { .. } => {}
        }
        self.origins.extend(self.stage.staged().len(), pc);
    }

    pub(super) fn finish(&mut self, cut: Time, retained: bool) {
        // The core restores the entry mark on error. Discovery and tie
        // checks are already withdrawn before returning a retained cut.
        if retained {
            for cpu in &PRODUCERS[..2] {
                self.stage.source(cpu.id).expect("CPU").finish(cut);
            }
            let rows = self.stage.staged();
            self.sparse
                .retain(&rows[self.retained..])
                .expect("validated cartridge samples");
            if let Some(log) = &mut self.edges {
                log.retain(rows, None, cut, &self.grid);
            }
            self.retained = rows.len();
            self.pins = OnceCell::new();
        }
    }

    /// Add the settled sample fetches of a retained run.
    pub(crate) fn fetched(&mut self, reads: &samples::Reads) {
        if !reads.rows.is_empty() || reads.lost != 0 {
            self.fetched.fold(reads, PRODUCERS[2].id, PRODUCERS[3].id);
            self.pins = OnceCell::new();
        }
    }

    /// Sample bytes the YM2610 fetched. A cartridge image never changes, so
    /// they belong to generation 1, the only one the frozen images use.
    pub(super) fn coverage(&self) -> Ym2610ReadCoverage {
        let mut coverage = self.fetched.view();
        for range in &mut coverage.ranges {
            range.generation = Some(1);
        }
        coverage
    }

    /// The CPU flags, plus the sample bytes the YM2610 fetched.
    pub(super) fn read(
        &self,
        store: StoreId,
        producer: Option<ProducerId>,
        offset: u64,
        out: &mut [CdlFlags],
    ) -> Result<(), DebugError> {
        self.sparse.read(store, producer, offset, out)?;
        if self.fetched.stores(store) {
            for (at, flags) in (offset..).zip(out) {
                if self.fetched.contains(producer, store, at) {
                    *flags = flags.union(CdlFlags::DATA_READ);
                }
            }
        }
        Ok(())
    }

    pub(super) fn view(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.stage.cdl_view(&self.sparse)
    }

    pub(super) fn invalidate_pins(&mut self) {
        self.pins = OnceCell::new();
    }

    pub(super) fn freeze<'a>(
        &'a self,
        session: &NeoGeoSession,
    ) -> Result<EvidenceCut<'a>, DebugError> {
        let view = self.view()?;
        let pins = self
            .pins
            .get_or_init(|| Pins::new(session, view, self.enabled, &self.fetched));
        let access = session
            .debug
            .cart_access
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        Ok(EvidenceCut {
            view,
            cut: session.cut(),
            mapping_revision: session.cut().edge,
            symbol_revision: session.debug.symbol_revision,
            images: &pins.images,
            origins: &pins.origins,
            access: Arc::downgrade(access),
        })
    }
}

struct Pins {
    images: Vec<EvidenceImage>,
    origins: Vec<EvidenceOrigin>,
}

impl Pins {
    fn new(
        session: &NeoGeoSession,
        view: EvidenceView<'_>,
        enabled: [bool; 4],
        fetched: &samples::Coverage,
    ) -> Self {
        // A mapping sample is identified by its board tick. Each producer
        // samples at most once per tick. Queued instructions retain that
        // original revision even across Q1, Q5, slot and bank changes.
        let origins = view
            .records()
            .iter()
            .map(|row| {
                let sample = match row.kind {
                    EvidenceKind::Instruction { fetch } => fetch,
                    EvidenceKind::Cycle { .. } => Some(row.part),
                };
                EvidenceOrigin {
                    generation: matches!(row.backing, EvidenceBacking::Physical(_)).then_some(1),
                    mapping_revision: sample.map(|part| part.event.at.edge),
                }
            })
            .collect();
        let mut images = Vec::new();
        let mut labels_left = MAX_RECORDS;
        let mut remaining = 64 * 1024 * 1024;
        for store in view.stores() {
            if !view
                .records()
                .iter()
                .any(|r| matches!(r.backing, EvidenceBacking::Physical(s) if s.store == store.id))
            {
                continue;
            }
            let (slot, memory) = source(session, store.id).expect("installed store");
            let bytes = session.system.neogeo_debug_memory_at(slot, memory);
            if bytes.len() > remaining {
                // Missing pins are explicit unavailable-image losses in v2.
                continue;
            }
            remaining -= bytes.len();
            // One installed store per uninterrupted history. RAM is the
            // stopped image. CPU writes do not prove a new overlay load.
            images.push(EvidenceImage {
                store: store.id,
                generation: 1,
                writable: writable(memory),
                bytes: Arc::from(bytes),
                labels: labels(session, view, store.id, &mut labels_left),
            });
        }
        // The BIOS can select a cartridge without executing its header or
        // sound program. Pin mapped ROMs after giving observed stores priority.
        if let Some(cart) = session
            .debug
            .exec
            .obs
            .cart
            .as_deref()
            .filter(|_| !view.records().is_empty())
        {
            for mapping in cart.rom_windows(&session.system) {
                let plane = mapping.scope.plane();
                if !enabled[usize::from(plane.producer.0)]
                    || images.iter().any(|i| i.store == plane.store)
                {
                    continue;
                }
                let Some((slot, memory)) = source(session, plane.store) else {
                    continue;
                };
                let bytes = session.system.neogeo_debug_memory_at(slot, memory);
                if bytes.len() <= remaining {
                    remaining -= bytes.len();
                    images.push(EvidenceImage {
                        store: plane.store,
                        generation: 1,
                        writable: false,
                        bytes: Arc::from(bytes),
                        labels: Arc::from([]),
                    });
                }
            }
        }
        // Sample ROMs are large, so the programs above take the room first.
        for store in view.stores() {
            if !fetched.stores(store.id) || images.iter().any(|i| i.store == store.id) {
                continue;
            }
            let (slot, memory) = source(session, store.id).expect("installed store");
            let bytes = session.system.neogeo_debug_memory_at(slot, memory);
            if bytes.len() <= remaining {
                remaining -= bytes.len();
                images.push(EvidenceImage {
                    store: store.id,
                    generation: 1,
                    writable: writable(memory),
                    bytes: Arc::from(bytes),
                    labels: Arc::from([]),
                });
            }
        }
        images.sort_by_key(|image| image.store);
        Self { images, origins }
    }
}

fn source(session: &NeoGeoSession, store: StoreId) -> Option<(usize, Memory)> {
    for slot in 0..session.system.neogeo_slot_count() {
        for (_, _, memory) in STORAGE {
            if memory.cycle_store(slot) == Some(store) {
                return Some((usize::from(slot), memory));
            }
        }
    }
    None
}

// Only exact labels at observed addresses are eligible. Resolve aliases
// through the captured fragments, never through the stop-time bank.
fn labels(
    session: &NeoGeoSession,
    view: EvidenceView<'_>,
    store: StoreId,
    remaining: &mut usize,
) -> Arc<[(u64, String)]> {
    use top_probe::listing::Cpu;
    let mut names = BTreeMap::new();
    for row in view.records() {
        let EvidenceBacking::Physical(span) = row.backing else {
            continue;
        };
        if span.store != store || *remaining == 0 {
            continue;
        }
        let cpu = match row.part.event.producer {
            ProducerId(0) => Cpu::M68k,
            ProducerId(1) => Cpu::Z80,
            _ => continue,
        };
        for offset in span.start..span.end {
            let address = row.logical + u64::from(row.part.byte) + offset - span.start;
            let Ok(pc) = u32::try_from(address) else {
                continue;
            };
            let Some((name, 0)) = session.debug.symbols.resolve(cpu, pc) else {
                continue;
            };
            if !name.is_empty() && name.len() <= 256 && *remaining != 0 {
                names.entry(offset).or_insert_with(|| {
                    *remaining -= 1;
                    String::from(name)
                });
            }
        }
    }
    names.into_iter().collect::<Vec<_>>().into()
}

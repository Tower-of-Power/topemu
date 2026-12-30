// SPDX-License-Identifier: MPL-2.0
//! Cartridge 32X and Exact 32X CD physical coverage. The journal moves into the existing
//! debugger observer for a pass. Its rows are append-only until all rewind
//! marks are gone. Only the sorted exclusive prefix reaches the sparse planes.
//! Neither the queue shadows nor the frozen export enter machine state.

use super::{Arc, Box, CART_CPUS, CPUS, MarsDebugger, NativeSession, trace_cpus, trace_mask};
use crate::{
    debug::{evidence::SparseCdl, md_evidence},
    mdcd::debug::cdl as cd,
};
use alloc::{borrow::Cow, vec::Vec};
use core::{cell::OnceCell, num::NonZeroU8};
use top_core::{
    ProbeEvent, S32xCd, S32xProfile, System, Time,
    observe::{
        CycleReq, MdCartByte as Byte, MdOrigin, Sh2Latch, Sh2Origin, Sh2TraceEvent, Sh2TraceKind,
        mars::{ARRAY, BOOT, PAGE, PALETTE, PROGRAM, SDRAM, SOUND, SRAM, VECTOR, WORK},
    },
};
use top_host_api::{
    CdlConfig, DebugError,
    evidence::{
        CycleKind, CycleRole, CycleStatus, EvidenceBacking as Backing, EvidenceCut, EvidenceImage,
        EvidenceKey as Key, EvidenceKind as Kind, EvidenceOrigin, EvidencePart as Part,
        EvidencePlane, EvidenceRecord as Row, EvidenceView, MAX_BYTES, MAX_RECORDS, MAX_VIEW_BYTES,
        PhysicalEvidence, ProducerDescriptor, ProducerId, ProducerKind, Size, StoreDescriptor,
        StoreId,
    },
};

mod joint;

type Board<const PEER: bool> = S32xProfile<false, true, PEER>;

const fn sh_cpu(chip: usize, id: u16) -> ProducerDescriptor {
    ProducerDescriptor {
        id: ProducerId(id),
        name: CPUS[chip].name,
        kind: ProducerKind::Cpu { isa: "sh2" },
        source: Some(CPUS[chip].source),
        space: CPUS[chip].space,
        unit: NonZeroU8::MIN,
    }
}

pub(super) const SOURCES: [ProducerDescriptor; 4] = [
    md_evidence::CPUS[0],
    md_evidence::CPUS[1],
    sh_cpu(0, 3),
    sh_cpu(1, 4),
];
const JOINT: [ProducerDescriptor; 7] = [
    md_evidence::CD_PRODUCERS[0],
    md_evidence::CD_PRODUCERS[1],
    md_evidence::CD_PRODUCERS[2],
    md_evidence::CD_PRODUCERS[3],
    md_evidence::CD_PRODUCERS[4],
    sh_cpu(0, 6),
    sh_cpu(1, 7),
];

pub(crate) fn sh_producer(cd: bool, chip: usize) -> ProducerId {
    if cd {
        JOINT[chip + 5].id
    } else {
        SOURCES[chip + 2].id
    }
}

const STORES: [(StoreId, &str); 13] = [
    (PROGRAM, "Cartridge program"),
    (WORK, "Work RAM"),
    (SOUND, "Sound RAM"),
    (SRAM, "Parallel SRAM"),
    (SDRAM, "32X SDRAM"),
    (PAGE[0], "Framebuffer 0"),
    (PAGE[1], "Framebuffer 1"),
    (PALETTE, "32X palette"),
    (VECTOR, "68000 vector ROM"),
    (BOOT[0], "Master SH-2 boot ROM"),
    (BOOT[1], "Slave SH-2 boot ROM"),
    (ARRAY[0], "Master SH-2 data array"),
    (ARRAY[1], "Slave SH-2 data array"),
];

// SH save lanes are open on the native board. Aliases share a plane.
// SRAM is optional and its absence never renumbers another store.
const fn planes<const N: usize>(save: bool) -> [EvidencePlane; N] {
    let mut out = [EvidencePlane {
        producer: ProducerId(0),
        store: PROGRAM,
    }; N];
    let mut n = 0;
    let mut i = 0;
    while i < 4 {
        let mut j = 0;
        while j < STORES.len() {
            let store = STORES[j].0;
            let visible = match store {
                WORK | SOUND | VECTOR => i < 2,
                SRAM => save && i < 2,
                SDRAM => i >= 2,
                _ if j >= 9 => i == 2 + (j - 9) % 2,
                _ => true,
            };
            if visible {
                out[n] = EvidencePlane {
                    producer: SOURCES[i].id,
                    store,
                };
                n += 1;
            }
            j += 1;
        }
        i += 1;
    }
    assert!(out[N - 1].producer.0 > 0, "missing producer plane");
    out
}
const BASE: [EvidencePlane; 28] = planes(false);
const SAVE: [EvidencePlane; 30] = planes(true);
const RAM: &[StoreId] = &[
    PROGRAM, WORK, SOUND, SDRAM, PAGE[0], PAGE[1], PALETTE, ARRAY[0], ARRAY[1],
];
const WITH_SAVE: &[StoreId] = &[
    PROGRAM, WORK, SOUND, SRAM, SDRAM, PAGE[0], PAGE[1], PALETTE, ARRAY[0], ARRAY[1],
];

// Include the parallel origin vector and the live, S and T shadows. Whole
// images are pinned only on demand under the ADR-0085 export budget.
const LIMIT: usize = 24 * 1024;
const _: () = assert!(LIMIT + 256 <= MAX_RECORDS);
const _: () = assert!(LIMIT <= cd::LIMIT);
const _: () = assert!(
    SparseCdl::MAX_PAYLOAD_BYTES + MAX_VIEW_BYTES - (MAX_RECORDS - LIMIT) * size_of::<Row>()
        + LIMIT * (size_of::<EvidenceOrigin>() + size_of::<bool>())
        + 4 * size_of::<Mark>()
        <= MAX_BYTES
);

pub(super) struct Log {
    pub(super) config: CdlConfig,
    edges: bool,
    pub(super) sparse: SparseCdl<'static>,
    capture: Option<Box<Capture>>,
    history: History,
}

enum History {
    Cartridge(Cartridge),
    Joint {
        through: Option<Time>,
        pins: OnceCell<Result<cd::Pins, DebugError>>,
    },
}

struct Cartridge {
    writable: &'static [StoreId],
    retained: usize,
    dropped: u64,
    pending: super::TraceLoss,
    ranks: [u8; 4],
    pins: OnceCell<Result<cd::Pins, DebugError>>,
    settled: usize,
}

impl Log {
    fn new<const PEER: bool>(
        system: &System<Board<PEER>>,
        config: CdlConfig,
        edges: bool,
    ) -> Result<Self, DebugError> {
        let mut stores = Vec::new();
        for (id, name) in STORES {
            let byte_len = system.debug_mars_store(id).map_or(0, <[u8]>::len) as u64;
            if byte_len == 0 {
                if id == SRAM {
                    continue;
                }
                return Err(DebugError::Unsupported);
            }
            stores.push(StoreDescriptor { id, name, byte_len });
        }
        let save = stores.len() == STORES.len();
        let candidates = if save { WITH_SAVE } else { RAM };
        let writable = if system
            .debug_mars_mapper()
            .is_some_and(md_evidence::writable_program)
        {
            candidates
        } else {
            &candidates[1..]
        };
        let sparse = SparseCdl::with_stores(
            &SOURCES,
            Cow::Owned(stores),
            if save { &SAVE } else { &BASE },
            writable,
        )?;
        Ok(Self {
            config,
            edges,
            sparse,
            capture: Some(Capture::new(config, false, edges)),
            history: History::Cartridge(Cartridge {
                writable,
                retained: 0,
                dropped: 0,
                pending: super::TraceLoss::default(),
                ranks: [0, 1, 3, 4].map(|master| system.debug_mars_rank(master)),
                pins: OnceCell::new(),
                settled: 0,
            }),
        })
    }

    fn clear_prefix(&mut self) {
        self.sparse.clear();
        match &mut self.history {
            History::Cartridge(cart) => {
                cart.retained = 0;
                cart.dropped = 0;
                cart.pins.take();
                cart.settled = 0;
            }
            History::Joint { through, pins } => {
                *through = None;
                pins.take();
            }
        }
    }

    fn view(&self) -> Result<EvidenceView<'_>, DebugError> {
        let capture = self.capture.as_ref().ok_or(DebugError::Unavailable)?;
        let pass = &capture.run.journal;
        let History::Cartridge(cart) = &self.history else {
            return pass.view(&self.sparse);
        };
        self.sparse.view(
            &pass.records()[..cart.retained],
            cart.dropped.saturating_add(self.sparse.dropped()),
        )
    }

    fn commit(&mut self, mut capture: Box<Capture>, cut: u64) {
        let History::Cartridge(cart) = &mut self.history else {
            unreachable!()
        };
        let rows = &mut capture.run.journal.rows()[cart.retained..];
        // Filtered writes must retire shared code, but never enter the
        // selected CPU's coverage. Keep the speculative peer tail last.
        let group = |r: &Row| {
            let k = r.part.event;
            if k.at.edge >= cut {
                2
            } else {
                u8::from(
                    !SOURCES[usize::from(k.producer.0 - 1)]
                        .source
                        .is_some_and(|s| self.config.cpus.contains(trace_mask(s))),
                )
            }
        };
        rows.sort_unstable_by_key(|r| {
            let k = r.part.event;
            (
                group(r),
                k.at.edge,
                cart.ranks[usize::from(k.producer.0 - 1)],
                k.ordinal,
                r.part.byte,
            )
        });
        cart.settled = cart.retained + rows.partition_point(|r| group(r) < 2);
        let count = rows.partition_point(|r| group(r) == 0);
        let prefix = &rows[..count];
        self.sparse.retain(prefix).expect("validated 32X planes");
        cart.retained += count;
        cart.pins.take();
        // Peer lead stays private. Settle the preceding batch first so
        // continuous overflow cannot indefinitely hide earlier losses.
        cart.dropped = cart
            .dropped
            .saturating_add(capture.run.journal.take_losses());
        if cart.pending.last < cut {
            cart.dropped = cart
                .dropped
                .saturating_add(core::mem::take(&mut cart.pending).count);
        }
        let lost = core::mem::take(&mut capture.shadow.lost);
        if lost.last < cut {
            cart.dropped = cart.dropped.saturating_add(lost.count);
        } else {
            cart.pending.last = cart.pending.last.max(lost.last);
            cart.pending.count = cart.pending.count.saturating_add(lost.count);
        }
        self.capture = Some(capture);
    }
}

// One selected physical image per store in this capture. Mapping keys encode
// the sampled store and the translation of this byte-addressed window. A
// fetch and its instruction therefore agree across later bank changes.
fn origin(row: &Row) -> EvidenceOrigin {
    let Backing::Physical(span) = row.backing else {
        return EvidenceOrigin {
            generation: None,
            mapping_revision: None,
        };
    };
    let address = row.logical + u64::from(row.part.byte);
    let delta = address.wrapping_sub(span.start) & 0xffff_ffff;
    EvidenceOrigin {
        generation: Some(1),
        mapping_revision: Some((u64::from(span.store.0) << 32) | delta),
    }
}

impl<const PEER: bool> NativeSession<Board<PEER>> {
    pub(super) fn mars_pins(&self) -> Result<&cd::Pins, DebugError> {
        let log = self.mars_cdl()?;
        let view = log.view()?;
        let History::Cartridge(cart) = &log.history else {
            unreachable!()
        };
        cart.pins
            .get_or_init(|| {
                let images: Vec<_> = view
                    .stores()
                    .iter()
                    .map(|s| EvidenceImage {
                        store: s.id,
                        generation: 1,
                        writable: cart.writable.contains(&s.id),
                        bytes: Arc::from(
                            self.system.debug_mars_store(s.id).expect("installed store"),
                        ),
                        labels: Arc::from([]),
                    })
                    .collect();
                let mut origins: Vec<_> = view.records().iter().map(origin).collect();
                let pass = &log
                    .capture
                    .as_ref()
                    .ok_or(DebugError::Unavailable)?
                    .run
                    .journal;
                let rows = pass.records();
                let journal = crate::debug::md_overlays::Journal {
                    view,
                    private: &rows[cart.retained..cart.settled],
                    write_gaps: pass.write_gaps(),
                    sparse: &log.sparse,
                    cut: self.system.cut(),
                    epoch: self.staging.debugger.cdl_epoch,
                    stores: &[WORK, SOUND, SDRAM, ARRAY[0], ARRAY[1]],
                };
                let key = |k: Key| {
                    (
                        k.at.edge,
                        cart.ranks[usize::from(k.producer.0 - 1)],
                        k.ordinal,
                    )
                };
                let edge_current = if log.edges {
                    view.records()
                        .iter()
                        .map(|row| {
                            let Backing::Physical(span) = row.backing else {
                                return false;
                            };
                            pass.complete_writes(span.store)
                                && images
                                    .iter()
                                    .find(|image| image.store == span.store)
                                    .and_then(|image| {
                                        image.bytes.get(usize::try_from(span.start).ok()?)
                                    })
                                    .is_some_and(|&byte| u32::from(byte) == row.data)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let overlays = journal.resolve(
                    &mut origins,
                    |a, b| key(a).cmp(&key(b)),
                    |a, b| a.edge.cmp(&b.edge),
                    |_| None,
                )?;
                Ok(cd::Pins {
                    images,
                    origins,
                    overlays,
                    edge_current,
                })
            })
            .as_ref()
            .map_err(|&error| error)
    }
    pub(super) fn mars_cdl(&self) -> Result<&Log, DebugError> {
        self.admit_s32x_debug()?;
        self.staging
            .debugger
            .cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)
    }
}

impl<const PEER: bool> PhysicalEvidence for NativeSession<Board<PEER>> {
    fn read(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.mars_cdl()?.view()
    }

    fn freeze(&self) -> Result<EvidenceCut<'_>, DebugError> {
        let view = self.mars_cdl()?.view()?;
        let pins = self.mars_pins()?;
        let access = self
            .staging
            .debugger
            .access
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        Ok(EvidenceCut {
            view,
            cut: self.system.cut(),
            mapping_revision: 0,
            symbol_revision: 0,
            origins: &pins.origins,
            images: &pins.images,
            access: Arc::downgrade(access),
        })
    }
}

impl<M: top_state::Stateful, const CD: bool> MarsDebugger<M, CD> {
    pub(super) fn edge_cut<'a>(
        &self,
        adapter: &'a impl PhysicalEvidence,
    ) -> Result<top_host_api::MdEdgeCut<'a>, DebugError> {
        let log = self.cdl.as_ref().ok_or(DebugError::Unsupported)?;
        let edges = log
            .capture
            .as_ref()
            .and_then(|c| c.run.edges.as_ref())
            .ok_or(DebugError::Unsupported)?;
        let cut = adapter.freeze()?;
        let pins = match &log.history {
            History::Joint { pins, .. } => pins,
            History::Cartridge(cart) => &cart.pins,
        };
        let pins = pins
            .get()
            .ok_or(DebugError::Unavailable)?
            .as_ref()
            .map_err(|&error| error)?;
        edges.freeze(cut, self.cdl_epoch, &pins.edge_current)
    }

    fn renew_cdl(&mut self) {
        self.cdl_epoch = self
            .cdl_epoch
            .checked_add(1)
            .expect("CDL history exhausted");
        self.access = Some(Arc::new(()));
    }

    pub(super) fn configure_cdl<const PEER: bool>(
        &mut self,
        system: &System<Board<PEER>>,
        config: Option<CdlConfig>,
        edges: bool,
    ) -> Result<(), DebugError> {
        if let Some(config) = config {
            if !config.cpus.is_valid_for(trace_cpus(&CART_CPUS)) {
                return Err(DebugError::InvalidTarget);
            }
            if let Some(log) = &mut self.cdl {
                log.config = config;
                log.edges = edges;
                self.reset_cdl();
                return Ok(());
            }
            self.cdl = Some(Log::new(system, config, edges)?);
            self.renew_cdl();
        } else {
            // Frozen clients keep a weak lease until a new history starts.
            self.cdl = None;
        }
        Ok(())
    }

    pub(super) fn clear_live_cdl(&mut self, cut: Time) {
        if let Some(log) = &mut self.cdl {
            // The peer has already executed this suffix. Keep its receipts
            // and queue state, just as a live trace clear does.
            let capture = log.capture.as_mut().expect("between passes");
            let History::Cartridge(cart) = &log.history else {
                unreachable!()
            };
            if let Some(edges) = &mut capture.run.edges {
                edges.clear_prefix(&capture.run.journal.records()[..cart.retained]);
            }
            capture.run.journal.rows().drain(..cart.settled);
            capture.run.journal.clear_settled_gap(cut);
            log.clear_prefix();
            self.renew_cdl();
        }
    }

    pub(super) fn reset_cdl(&mut self) {
        self.access = None;
        if let Some(log) = &mut self.cdl {
            log.clear_prefix();
            if let History::Cartridge(cart) = &mut log.history {
                cart.pending = super::TraceLoss::default();
            }
            log.capture = None;
            log.capture = Some(Capture::new(log.config, CD, log.edges));
            self.renew_cdl();
        }
    }

    pub(super) fn edited_cdl(&mut self) {
        if self.cdl.is_some() {
            self.reset_cdl();
        }
    }

    pub(crate) fn begin_cdl(&mut self) {
        if let Some(log) = &mut self.cdl {
            *self.exec.obs.capture.get_mut() = log.capture.take();
        }
    }

    pub(crate) fn commit_cdl(&mut self, cut: u64) {
        if let Some(log) = &mut self.cdl {
            let capture = self
                .exec
                .obs
                .capture
                .get_mut()
                .take()
                .expect("active capture");
            log.commit(capture, cut);
        }
    }
}

#[derive(Clone, Copy)]
struct Word {
    address: u32,
    data: u16,
    lanes: [Byte; 2],
    fetch: Part,
}

type Pair = [Option<Word>; 2];

#[derive(Default, Clone, Copy)]
pub(super) struct Queue {
    // At most one outstanding IF per chip, including eight words of fill.
    incoming: [Option<Word>; 8],
    current: Pair,
    pending: Pair,
    older: Pair,
    target: Pair,
    last: Option<Key>,
}

impl Queue {
    fn control(&mut self, event: Sh2Origin) {
        match event {
            Sh2Origin::Flush => self.flush(),
            Sh2Origin::Latch {
                address,
                destination,
            } => self.latch(address, destination),
            Sh2Origin::Select { older, pending } => {
                if older {
                    self.current = core::mem::take(&mut self.older);
                }
                if pending {
                    self.current = core::mem::take(&mut self.pending);
                }
            }
            Sh2Origin::Redirect { slot } => {
                self.current = core::mem::take(&mut self.target);
                self.older.fill(None);
                if !slot {
                    self.pending.fill(None);
                }
            }
            // An array hit did not sample the external mapper. Discard
            // any old external fetch before the next instruction latch.
            Sh2Origin::Array {
                kind: CycleKind::Fetch,
                ..
            } => self.incoming.fill(None),
            Sh2Origin::Array { .. } | Sh2Origin::Cycle { .. } => {}
        }
    }

    pub(super) fn trace_origin(&mut self, producer: ProducerId, event: Sh2Origin) {
        let Sh2Origin::Cycle {
            address,
            kind: CycleKind::Fetch,
            size,
            data,
            at,
            lanes,
            status,
        } = event
        else {
            self.control(event);
            return;
        };
        if status != CycleStatus::Ok {
            self.incoming.fill(None);
            return;
        }
        let event = self.key(producer, at);
        let count = size as usize;
        let bytes = data.to_be_bytes();
        for (i, pair) in bytes[4 - count..].chunks_exact(2).enumerate() {
            let byte = u32::try_from(i * 2).expect("fetch lane");
            let address = address.wrapping_add(byte);
            self.incoming[(address as usize >> 1) & 7] = Some(Word {
                address,
                data: u16::from_be_bytes([pair[0], pair[1]]),
                lanes: [lanes[2 * i], lanes[2 * i + 1]],
                fetch: Part { event, byte },
            });
        }
    }

    pub(super) fn trace_lane(&mut self, trace: Sh2TraceEvent) -> Option<Byte> {
        let Sh2TraceKind::Instruction { word: Some(word) } = trace.kind else {
            return None;
        };
        let source = self.take(trace.pc, word);
        if trace.slot_target.is_some() {
            self.pending.fill(None);
            self.older.fill(None);
        }
        Some(source?.lanes[0])
    }

    fn flush(&mut self) {
        *self = Self {
            last: self.last,
            ..Self::default()
        };
    }

    fn key(&mut self, producer: ProducerId, at: u64) -> Key {
        let ordinal = self.last.filter(|k| k.at.edge == at).map_or(0, |k| {
            k.ordinal
                .checked_add(1)
                .expect("bounded SH phases per tick")
        });
        let key = Key {
            at: Time::md(at),
            producer,
            ordinal,
        };
        self.last = Some(key);
        key
    }

    fn latch(&mut self, address: u32, destination: Sh2Latch) {
        let i = (address as usize >> 1) & 6;
        let pair = [self.incoming[i], self.incoming[i + 1]];
        self.incoming.fill(None);
        match destination {
            Sh2Latch::Current => self.current = pair,
            Sh2Latch::Target => self.target = pair,
            Sh2Latch::Prefetch { discard, shift } => {
                if shift {
                    self.older = self.pending;
                }
                self.pending = if discard { [None; 2] } else { pair };
            }
        }
    }

    fn take(&mut self, address: u32, data: u16) -> Option<Word> {
        let word = self.current[(address as usize >> 1) & 1].take()?;
        (word.address == address && word.data == data).then_some(word)
    }
}

/// Adapter video backing, sampled when the device takes an MD cycle and held
/// until that same cycle completes. A later page swap cannot move it.
#[derive(Default, Clone, Copy)]
pub(super) struct VideoLanes(Option<(u8, u32, [Byte; 2])>);

impl VideoLanes {
    pub(super) fn sample(&mut self, cd: bool, req: &CycleReq, lanes: [Byte; 2]) {
        let lanes = if cd {
            lanes.map(S32xCd::adapter_byte)
        } else {
            lanes
        };
        self.0 = Some((req.master, req.seq, lanes));
    }

    pub(super) fn apply(&mut self, event: &mut MdOrigin) {
        let MdOrigin::Cartridge { req, lanes, .. } = event else {
            return;
        };
        if let Some((.., sampled)) = self
            .0
            .take_if(|&mut (cpu, seq, _)| (cpu, seq) == (req.master, req.seq))
        {
            *lanes = sampled;
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Shadow {
    sh: [Queue; 2],
    video: VideoLanes,
    lost: super::TraceLoss,
}

pub(crate) struct Mark(cd::Mark, Shadow);

pub(super) struct Capture {
    pub(super) run: cd::Run,
    cd: bool,
    config: CdlConfig,
    shadow: Shadow,
}

impl Capture {
    fn new(config: CdlConfig, cd: bool, edges: bool) -> Box<Self> {
        Box::new(Self {
            run: cd::Run::new(
                config,
                [crate::M68K, crate::Z80, crate::SUB_68K].map(trace_mask),
                LIMIT,
                cd,
                edges,
            ),
            cd,
            config,
            shadow: Shadow::default(),
        })
    }

    pub(super) fn mark(&self) -> Box<Mark> {
        Box::new(Mark(self.run.mark(), self.shadow))
    }

    pub(super) fn rewind(&mut self, mark: &Mark) {
        self.run.rewind(&mark.0);
        self.shadow = mark.1;
    }

    pub(super) fn wants(&self, master: u8) -> bool {
        super::Breakpoints::<false>::source(master)
            .is_some_and(|s| self.config.cpus.contains(trace_mask(s)))
    }

    pub(super) fn probe(&mut self, event: &ProbeEvent) {
        self.run.probe(event);
    }

    pub(super) fn bytes(&mut self, master: u8, address: u32, bytes: &[u8]) {
        self.run.instruction(master, address, bytes);
    }

    pub(super) fn video(&mut self, req: &CycleReq, lanes: [Byte; 2]) {
        self.shadow.video.sample(self.cd, req, lanes);
    }

    pub(super) fn md(&mut self, mut event: MdOrigin) {
        self.shadow.video.apply(&mut event);
        let master = match &event {
            MdOrigin::Cartridge { req, .. } => req.master,
            MdOrigin::MainByte { .. } | MdOrigin::OtherFetch => 0,
            _ => 1,
        };
        if self.cd {
            self.run.origin(event);
        } else {
            let enabled = self.wants(master)
                || matches!(event, MdOrigin::Cartridge { req, .. } if req.kind.is_write());
            let _ = self.run.journal.observe(event, enabled);
        }
    }

    fn admit(&mut self, count: usize, at: u64, writes: &[Byte]) -> bool {
        if self.run.journal.records().len() + count <= self.run.limit {
            return true;
        }
        self.run.journal.miss_writes(Time::md(at), writes);
        if self.cd {
            self.run.journal.lose_transfer(count);
            return false;
        }
        self.shadow.lost.count = self.shadow.lost.count.saturating_add(count as u64);
        self.shadow.lost.last = self.shadow.lost.last.max(at);
        false
    }

    pub(super) fn sh(&mut self, master: u8, event: Sh2Origin) {
        // Filtered writes can still supersede another CPU's code.
        let replacement = matches!(event,
            Sh2Origin::Cycle {kind, ..} | Sh2Origin::Array {kind, ..} if kind.is_write());
        if !self.wants(master) && !replacement {
            return;
        }
        let chip = usize::from(master - 3);
        let queue = &mut self.shadow.sh[chip];
        match event {
            Sh2Origin::Flush
            | Sh2Origin::Latch { .. }
            | Sh2Origin::Select { .. }
            | Sh2Origin::Redirect { .. } => {
                queue.control(event);
                if let Some(log) = &mut self.run.edges {
                    match event {
                        Sh2Origin::Flush => log.reset(master),
                        Sh2Origin::Redirect { slot: true } => log.redirect(master),
                        _ => {}
                    }
                }
            }
            Sh2Origin::Array {
                address,
                kind,
                size,
                data,
                at,
                index,
            } => {
                let base = u32::try_from(index).expect("4 KiB data array");
                let lanes = [0, 1, 2, 3].map(|i| Byte::Storage(ARRAY[chip], (base + i) & 4095));
                self.cycle(chip, address, kind, size, data, at, lanes, CycleStatus::Ok);
            }
            Sh2Origin::Cycle {
                address,
                kind,
                size,
                data,
                at,
                lanes,
                status,
            } => self.cycle(chip, address, kind, size, data, at, lanes, status),
        }
    }

    #[allow(clippy::too_many_arguments)] // The physical sample and its original logical transfer.
    fn cycle(
        &mut self,
        chip: usize,
        address: u32,
        kind: CycleKind,
        size: Size,
        data: u32,
        at: u64,
        lanes: [Byte; 4],
        status: CycleStatus,
    ) {
        let producer = sh_producer(self.cd, chip);
        let event = self.shadow.sh[chip].key(producer, at);
        let lanes = if self.cd {
            lanes.map(S32xCd::adapter_byte)
        } else {
            lanes
        };
        let count = size as usize;
        let writes = if kind.is_write() {
            &lanes[..count]
        } else {
            &[]
        };
        if !self.admit(count, at, writes) {
            if kind == CycleKind::Fetch {
                self.shadow.sh[chip].incoming.fill(None);
            }
            return;
        }
        let bytes = data.to_be_bytes();
        let data = &bytes[4 - count..];
        let role = if kind == CycleKind::Fetch {
            CycleRole::Opcode
        } else {
            CycleRole::Data
        };
        for (i, &value) in data.iter().enumerate() {
            let byte = u32::try_from(i).expect("transfer width");
            let part = Part { event, byte };
            self.run.journal.rows().push(Row {
                part,
                logical: u64::from(address),
                kind: Kind::Cycle { kind, role, status },
                backing: md_evidence::backing(lanes[i]),
                size: Size::Byte,
                data: u32::from(value),
            });
            if kind == CycleKind::Fetch && i & 1 == 0 && i + 1 < count {
                let address = address.wrapping_add(byte);
                self.shadow.sh[chip].incoming[(address as usize >> 1) & 7] = Some(Word {
                    address,
                    data: u16::from_be_bytes([value, data[i + 1]]),
                    lanes: [lanes[i], lanes[i + 1]],
                    fetch: part,
                });
            }
        }
    }

    pub(super) fn execute(&mut self, trace: Sh2TraceEvent) {
        let Sh2TraceKind::Instruction { word } = trace.kind else {
            return;
        };
        if !self.wants(trace.master) {
            return;
        }
        let Some(word) = word else {
            if let Some(log) = &mut self.run.edges {
                log.missing(trace.master);
            }
            return;
        };
        let chip = usize::from(trace.master - 3);
        let producer = sh_producer(self.cd, chip);
        let queue = &mut self.shadow.sh[chip];
        let event = queue.key(producer, trace.at);
        let source = queue.take(trace.pc, word);
        if trace.slot_target.is_some() {
            queue.pending.fill(None);
            queue.older.fill(None);
        }
        if !self.admit(2, trace.at, &[]) {
            if let Some(log) = &mut self.run.edges {
                log.missing(trace.master);
            }
            return;
        }
        if let Some(log) = &mut self.run.edges {
            log.sh(trace.master, event, trace.pc, word, trace.slot_target);
        }
        for (i, data) in word.to_be_bytes().into_iter().enumerate() {
            let byte = u32::from(i != 0);
            let fetch = source.map(|s| Part {
                byte: s.fetch.byte + byte,
                ..s.fetch
            });
            self.run.journal.rows().push(Row {
                part: Part { event, byte },
                logical: u64::from(trace.pc),
                kind: Kind::Instruction { fetch },
                size: Size::Byte,
                data: u32::from(data),
                backing: source.map_or(Backing::Unknown, |s| md_evidence::backing(s.lanes[i])),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discarded_identical_prefetch_never_replaces_the_original_fetch() {
        let mut capture = Capture::new(
            CdlConfig {
                cpus: super::super::SH_TRACE[0],
            },
            false,
            false,
        );
        let fetch = |store| Sh2Origin::Cycle {
            address: 0x20,
            kind: CycleKind::Fetch,
            size: Size::Long,
            data: 0x0009_0009,
            at: 7,
            lanes: [0, 1, 2, 3].map(|i| Byte::Storage(store, 0x20 + i)),
            status: CycleStatus::Ok,
        };
        capture.sh(3, fetch(BOOT[0]));
        capture.sh(
            3,
            Sh2Origin::Latch {
                address: 0x20,
                destination: Sh2Latch::Current,
            },
        );
        let mark = capture.mark();
        let execute = Sh2TraceEvent {
            master: 3,
            at: 7,
            pc: 0x22,
            slot_target: None,
            kind: Sh2TraceKind::Instruction { word: Some(9) },
        };
        capture.sh(3, Sh2Origin::Flush);
        capture.execute(execute);
        assert_eq!(capture.run.journal.records()[4].backing, Backing::Unknown);
        capture.rewind(&mark);
        capture.sh(3, fetch(ARRAY[0]));
        capture.sh(
            3,
            Sh2Origin::Latch {
                address: 0x20,
                destination: Sh2Latch::Prefetch {
                    discard: true,
                    shift: false,
                },
            },
        );
        capture.execute(execute);
        let rows = capture.run.journal.records();
        assert_eq!(rows.len(), 10);
        for i in 0..2 {
            assert_eq!(
                rows[8 + i].kind,
                Kind::Instruction {
                    fetch: Some(rows[2 + i].part)
                }
            );
            assert_eq!(rows[8 + i].backing, rows[2 + i].backing);
            assert_eq!(rows[8 + i].part.event.ordinal, 2);
        }
    }

    #[test]
    fn rewind_withdraws_overflow_and_the_entire_rejected_transfer() {
        let mut capture = Capture::new(
            CdlConfig {
                cpus: super::super::SH_TRACE[1],
            },
            false,
            false,
        );
        let sample = |size| Sh2Origin::Array {
            address: 0xc000_0000,
            index: 0,
            at: 42,
            data: 0,
            kind: CycleKind::Read,
            size,
        };
        capture.sh(4, sample(Size::Byte));
        let row = capture.run.journal.records()[0];
        capture.run.journal.rows().resize(LIMIT - 1, row);
        let mark = capture.mark();
        capture.sh(4, sample(Size::Long));
        assert_eq!(capture.run.journal.records().len(), LIMIT - 1);
        assert_eq!(capture.shadow.lost.count, 4);
        capture.rewind(&mark);
        capture.sh(4, sample(Size::Byte));
        assert_eq!(capture.run.journal.records().len(), LIMIT);
        assert_eq!(capture.shadow.lost.count, 0);
        assert_eq!(
            capture.run.journal.records()[LIMIT - 1].part.event.ordinal,
            1
        );
    }
}

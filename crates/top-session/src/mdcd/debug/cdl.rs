// SPDX-License-Identifier: MPL-2.0
//! Mega CD CPU and Word RAM device coverage. The observer owns the append-only pass only while
//! running. The sparse tables and pinned export are outside discovery/replay.

use super::{
    CD_BRAM_SPACE, PRG_RAM_SPACE, SRAM_SPACE, TRACE, WORD_RAM_SPACE, WORK_RAM_SPACE, Z80_RAM_SPACE,
    address_mask, slot_of,
};
use crate::debug::md_overlays::Journal;
pub(crate) use crate::debug::md_overlays::Pins;
use crate::{
    NativeSession, SparseCdl,
    debug::{
        cdl::summarize_space,
        expansion_edges,
        md_evidence::{
            self as md, BACKUP, BIOS, BRAM, CDC, MAIN, PCM, PRG, PROGRAM, SOUND, SRAM, STAMP, SUB,
            WORD, WORK, ZRAM,
        },
        svp::DSP,
        svp_evidence,
    },
};
use alloc::{boxed::Box, collections::BTreeMap, sync::Arc, vec, vec::Vec};
use core::cell::OnceCell;
use top_core::{
    InputKind, MdCd, ProbeEvent, System, Time,
    cartridge::Mapper,
    observe::{
        MdCartByte, MdOrigin,
        mcd::{WordAccess, WordView},
    },
};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSummary, DebugError, TraceCpuMask,
    evidence::{
        CycleStatus, EvidenceBacking, EvidenceCut, EvidenceImage, EvidenceKey, EvidenceKind,
        EvidenceOrigin, EvidencePlane, EvidenceRecord, EvidenceView, MAX_BYTES, MAX_RECORDS,
        MAX_VIEW_BYTES, PhysicalEvidence, ProducerDescriptor, ProducerId, StoreDescriptor, StoreId,
    },
};
use top_probe::listing;

// V1 addresses are session memory spaces. V2 store IDs are independent.
pub(super) const ROM_SPACE: AddressSpace = AddressSpace(2);
pub(super) const BIOS_SPACE: AddressSpace = AddressSpace(9);
pub(super) const PCM_SPACE: AddressSpace = AddressSpace(13);

const STORES: [(StoreId, AddressSpace, &str); 10] = [
    (PROGRAM, ROM_SPACE, "Cartridge program"),
    (WORK, WORK_RAM_SPACE, "Main Work RAM"),
    (ZRAM, Z80_RAM_SPACE, "Z80 Sound RAM"),
    (SRAM, SRAM_SPACE, "Parallel SRAM"),
    (BIOS, BIOS_SPACE, "Mega CD BIOS"),
    (PRG, PRG_RAM_SPACE, "Sub PRG RAM"),
    (BRAM, CD_BRAM_SPACE, "Internal BRAM"),
    (PCM, PCM_SPACE, "PCM RAM"),
    (BACKUP, SRAM_SPACE, "Backup RAM cartridge"),
    (WORD, WORD_RAM_SPACE, "Word RAM (physical)"),
];

/// Shared by the CD and Exact 32X CD captures. Keys keep native clocks,
/// including Sub and device edges between successive MD ticks.
pub(crate) trait CdBoard {
    fn compare(&self, a: Time, b: Time) -> core::cmp::Ordering;
    fn rank(&self, master: u8) -> u8;
    fn bytes(&self, store: StoreId) -> Option<&[u8]>;
    fn writable(&self, store: StoreId) -> bool;
    fn svp(&self) -> Option<top_core::SvpInspection<'_>> {
        None
    }

    fn order(&self, left: EvidenceKey, right: EvidenceKey) -> core::cmp::Ordering {
        let rank = |producer| {
            // Producer 7 is the slave SH-2 on 32X CD. On an SVP cartridge
            // the DSP changes after all CPU applications at a common tick.
            if producer == DSP.id && self.svp().is_some() {
                return 256;
            }
            u16::from(self.rank(match producer {
                MAIN => 0,
                SOUND => 1,
                SUB => 7,
                CDC => 8,
                STAMP => 9,
                ProducerId(6) => 3,
                ProducerId(7) => 4,
                _ => unreachable!("CD producer"),
            }))
        };
        self.compare(left.at, right.at)
            .then_with(|| rank(left.producer).cmp(&rank(right.producer)))
            .then_with(|| left.ordinal.cmp(&right.ordinal))
    }
}

impl CdBoard for System<MdCd> {
    fn svp(&self) -> Option<top_core::SvpInspection<'_>> {
        self.debug_svp()
    }
    fn compare(&self, a: Time, b: Time) -> core::cmp::Ordering {
        self.compare_cd_cuts(a, b).expect("MD and CD clocks")
    }
    fn rank(&self, master: u8) -> u8 {
        self.debug_md_rank(master)
    }
    fn bytes(&self, store: StoreId) -> Option<&[u8]> {
        match store {
            PROGRAM => self.debug_cart_rom(),
            WORK => Some(self.work_ram()),
            ZRAM => Some(self.sound_ram()),
            SRAM => self.debug_cart_sram(),
            BIOS => Some(self.debug_cd_bios()),
            PRG => Some(self.cd_prg_ram()),
            WORD => Some(self.debug_word_ram()),
            BRAM => Some(self.export_cd_bram()),
            PCM => Some(self.debug_pcm_ram()),
            BACKUP if matches!(self.cartridge_board().mapper, Mapper::CdBackup(_)) => {
                Some(self.export_save())
            }
            _ => None,
        }
    }

    fn writable(&self, store: StoreId) -> bool {
        match store {
            PROGRAM => md::writable_program(self.cartridge_board().mapper),
            BIOS => false,
            _ => true,
        }
    }
}

pub(crate) fn dictionary(
    system: &impl CdBoard,
    producers: &'static [ProducerDescriptor],
    extra: &[(StoreId, &'static str)],
    extra_planes: &[EvidencePlane],
) -> Result<SparseCdl<'static>, DebugError> {
    let mut stores = Vec::new();
    let mut planes = Vec::new();
    let mut writes = Vec::new();
    let chip = system.svp();
    for (store, name) in STORES
        .map(|(id, _, name)| (id, name))
        .into_iter()
        .chain(extra.iter().copied())
    {
        if store == PROGRAM && chip.is_some() {
            continue;
        }
        let Some(image) = system.bytes(store) else {
            continue;
        };
        stores.push(StoreDescriptor {
            id: store,
            name,
            byte_len: image.len() as u64,
        });
        if system.writable(store) {
            writes.push(store);
        }
        let owners: &[ProducerId] = match store {
            PRG => &[MAIN, SOUND, SUB, CDC],
            WORD => &[MAIN, SOUND, SUB, CDC, STAMP],
            BRAM | PCM => &[SUB],
            _ if store > WORD => &[],
            _ => &[MAIN, SOUND],
        };
        planes.extend(
            owners
                .iter()
                .map(|&producer| EvidencePlane { producer, store }),
        );
    }
    planes.extend(
        extra_planes
            .iter()
            .filter(|plane| stores.iter().any(|s| s.id == plane.store)),
    );
    let producers: &'static [_] = if let Some(chip) = chip {
        md::svp_stores(&chip, &mut stores, &mut planes);
        writes.extend_from_slice(md::SVP_WRITABLE);
        stores.sort_unstable_by_key(|store| store.id);
        &md::CD_WITH_SVP
    } else {
        producers
    };
    planes.sort_unstable();
    SparseCdl::with_dictionary(producers, stores.into(), planes.into(), writes.into())
}

#[derive(Clone, Copy)]
struct Open {
    pc: u32,
    pos: u32,
    limit: u32,
}

// Keep split-view transfers and stamp masks by their original cycle key.
// A fetch can be consumed after RET or even the mode has changed.
struct WordMapping {
    edge: u64,
    ordinal: u32,
    producer: ProducerId,
    masks: [u8; 2],
    packed: [u8; 2],
}

impl WordMapping {
    fn key(&self) -> (ProducerId, u64, u32) {
        (self.producer, self.edge, self.ordinal)
    }
}

// Reserve space for mappings in the same budget as the journal. Keep the
// existing headroom for shadows, marks and the dictionary.
pub(crate) const LIMIT: usize = (MAX_RECORDS - 128) * size_of::<EvidenceRecord>()
    / (size_of::<EvidenceRecord>() + size_of::<WordMapping>());
const _: () = assert!(SparseCdl::MAX_PAYLOAD_BYTES + MAX_VIEW_BYTES <= MAX_BYTES);

pub(crate) const EDGE_LIMIT: usize = 20 * 1024;
const _: () = assert!(
    EDGE_LIMIT <= LIMIT
        && SparseCdl::MAX_PAYLOAD_BYTES + MAX_VIEW_BYTES
            - (MAX_RECORDS - EDGE_LIMIT) * size_of::<EvidenceRecord>()
            + EDGE_LIMIT
                * (size_of::<WordMapping>() + size_of::<EvidenceOrigin>() + size_of::<bool>())
            + expansion_edges::BUDGET
            + 64 * 1024
            <= MAX_BYTES
);

pub(crate) struct Mark(
    md::Mark,
    [Option<Open>; 3],
    usize,
    bool,
    Option<expansion_edges::Mark>,
);

pub(crate) struct Run {
    masks: [TraceCpuMask; 3],
    config: CdlConfig,
    pub(crate) journal: md::Pass,
    pub(crate) edges: Option<Box<expansion_edges::Log>>,
    pub(crate) limit: usize,
    mappings: Vec<WordMapping>,
    sound_split: bool,
    open: [Option<Open>; 3],
}

impl Run {
    pub(crate) fn new(
        config: CdlConfig,
        masks: [TraceCpuMask; 3],
        limit: usize,
        cd: bool,
        edges: bool,
    ) -> Self {
        let limit = if edges { EDGE_LIMIT } else { limit };
        Self {
            config,
            masks,
            journal: md::Pass::empty(limit),
            edges: edges.then(Box::default),
            limit,
            mappings: Vec::with_capacity(if cd { limit } else { 0 }),
            sound_split: false,
            open: [None; 3],
        }
    }

    pub(crate) fn retain(
        &mut self,
        system: &impl CdBoard,
        sparse: &mut SparseCdl<'_>,
        included: impl Fn(ProducerId) -> bool,
    ) {
        self.mappings.sort_unstable_by_key(WordMapping::key);
        self.journal
            .retain_selected(|a, b| system.order(a, b), sparse, included);
    }

    pub fn mark(&self) -> Mark {
        Mark(
            self.journal.mark(),
            self.open,
            self.mappings.len(),
            self.sound_split,
            self.edges.as_ref().map(|log| log.mark()),
        )
    }

    pub fn rewind(&mut self, mark: &Mark) {
        self.journal.rewind(&mark.0);
        self.open = mark.1;
        self.mappings.truncate(mark.2);
        self.sound_split = mark.3;
        if let Some((log, cursor)) = self.edges.as_mut().zip(mark.4) {
            log.rewind(cursor);
        }
    }

    pub fn word(&mut self, access: &WordAccess) {
        let req = access.req;
        let miss = if req.kind.is_write() {
            MdCartByte::IgnoredWrite
        } else {
            MdCartByte::Unbacked
        };
        let lanes = access
            .lanes
            .map(|lane| lane.map_or(miss, |l| MdCartByte::Storage(WORD, l.offset)));
        let before = self.journal.records().len();
        self.origin(MdOrigin::Cartridge {
            req,
            at: access.at.edge,
            data: access.data,
            status: CycleStatus::Ok,
            lanes,
        });
        if matches!(access.view, WordView::Linear | WordView::Dma) {
            return;
        }
        if req.master == 1 && !req.kind.is_write() {
            // The bridge appends a Z80 read only when its role is known.
            self.sound_split = true;
        } else {
            self.remember(
                before,
                access.lanes.map(|lane| lane.map_or(0, |l| l.mask)),
                access.lanes.map(|lane| lane.map_or(0, |l| l.packed)),
            );
        }
    }

    fn remember(&mut self, before: usize, masks: [u8; 2], packed: [u8; 2]) {
        if let Some(first) = self.journal.records().get(before) {
            let key = first.part.event;
            self.mappings.push(WordMapping {
                edge: key.at.edge,
                ordinal: key.ordinal,
                producer: key.producer,
                masks,
                packed,
            });
        }
    }

    fn mapping(&self, row: &EvidenceRecord) -> Option<(u8, u8)> {
        if !matches!(row.backing, EvidenceBacking::Physical(span) if span.store == WORD) {
            return None;
        }
        let part = match row.kind {
            EvidenceKind::Instruction { fetch: Some(fetch) } => fetch,
            _ => row.part,
        };
        let key = part.event;
        let lookup = (key.producer, key.at.edge, key.ordinal);
        self.mappings
            .binary_search_by_key(&lookup, WordMapping::key)
            .ok()
            .map(|i| {
                let m = &self.mappings[i];
                let lane = part.byte as usize;
                (m.masks[lane], m.packed[lane])
            })
    }

    pub fn origin(&mut self, event: MdOrigin) {
        let enabled = match event {
            MdOrigin::SvpWord { .. } => self.config.cpus.contains(top_host_api::MD_SSP1601_TRACE),
            MdOrigin::Cartridge { req, .. } => {
                if req.master == 1 && !req.kind.is_write() {
                    self.sound_split = false;
                }
                // Keep replacement evidence even when the issuing CPU is
                // filtered. Device planes are independent of CPU selection.
                req.kind.is_write()
                    || matches!(req.master, 8 | 9)
                    || slot_of(req.master)
                        .is_some_and(|slot| self.config.cpus.contains(self.masks[slot]))
            }
            _ => true,
        };
        let before = self.journal.records().len();
        let finish = matches!(event, MdOrigin::SoundByte | MdOrigin::SoundEnd);
        let _ = self
            .journal
            .observe(event, enabled || md::shared_write(event));
        if finish && core::mem::take(&mut self.sound_split) {
            self.remember(before, [0xff; 2], [0; 2]);
        }
    }

    pub fn probe(&mut self, event: &ProbeEvent) {
        match *event {
            ProbeEvent::Insn { master, pc, .. } => {
                if let Some(slot) = slot_of(master) {
                    self.open[slot] = self.config.cpus.contains(self.masks[slot]).then_some(Open {
                        pc: pc & address_mask(slot),
                        pos: 0,
                        limit: u32::MAX,
                    });
                }
            }
            ProbeEvent::Accept {
                master,
                kind: InputKind::Reset | InputKind::Interrupt,
                ..
            } => {
                if master == 1 {
                    self.origin(MdOrigin::SoundEnd);
                }
                if let Some(log) = self
                    .edges
                    .as_mut()
                    .filter(|_| matches!(master, 0 | 1 | 3 | 4 | 7))
                {
                    log.reset(master);
                }
                self.journal.reset_cpu(master);
                self.close(master);
            }
            ProbeEvent::InsnEnd { master, .. } => self.close(master),
            _ => {}
        }
    }

    fn close(&mut self, master: u8) {
        if let Some(slot) = slot_of(master) {
            self.open[slot] = None;
        }
    }

    pub fn instruction(&mut self, master: u8, address: u32, data: &[u8]) {
        let Some(slot) = slot_of(master) else { return };
        let Some(open) = &mut self.open[slot] else {
            return;
        };
        let mask = address_mask(slot);
        if open.pos >= open.limit || address & mask != open.pc.wrapping_add(open.pos) & mask {
            return;
        }
        // The 68000 also announces lookahead words after the last operand.
        if slot != 1 && open.pos == 0 {
            let [hi, lo] = *data else { return };
            open.limit = u32::from(listing::m68k_bytes(u16::from_be_bytes([hi, lo])));
        }
        let before = self.journal.records().len();
        self.journal.instruction(master, open.pc, open.pos, data);
        if let Some(log) = self.edges.as_mut() {
            log.bytes(
                master,
                open.pos == 0,
                data,
                self.journal.records().get(before),
            );
        }
        open.pos = open.pos.saturating_add(if slot == 1 { 1 } else { 2 });
    }
}

pub(crate) struct Log {
    pub(super) sparse: SparseCdl<'static>,
    pub(super) run: Option<Box<Run>>,
    retained_cut: Time,
    frozen: OnceCell<Result<Pins, DebugError>>,
    initial_iram: Vec<u8>,
}

impl Log {
    pub(super) fn new(
        system: &System<MdCd>,
        config: CdlConfig,
        edges: bool,
    ) -> Result<Self, DebugError> {
        Ok(Self {
            sparse: dictionary(system, &md::CD_PRODUCERS, &[], &[])?,
            run: Some(Box::new(Run::new(config, TRACE, LIMIT, true, edges))),
            retained_cut: system.cut(),
            frozen: OnceCell::new(),
            initial_iram: Vec::new(),
        })
    }

    pub(super) fn seed(&mut self, system: &System<MdCd>) {
        if self.initial_iram.is_empty() {
            if let Some(chip) = system.debug_svp() {
                self.initial_iram.extend_from_slice(chip.iram);
            }
        }
    }

    pub(super) fn stopped(&self) -> &Run {
        self.run.as_deref().expect("returned observer journal")
    }

    pub(super) fn config(&self) -> CdlConfig {
        self.stopped().config
    }

    pub(super) fn view(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.stopped().journal.view(&self.sparse)
    }

    pub(super) fn has_gap(&self, cut: Time) -> bool {
        self.retained_cut != cut
    }

    pub(super) fn clear(&mut self, cut: Time) {
        self.retained_cut = cut;
        self.frozen.take();
        self.sparse.clear();
        self.initial_iram.clear();
        let run = self.run.as_deref_mut().expect("stopped");
        if let Some(edges) = &mut run.edges {
            **edges = expansion_edges::Log::default();
        }
        run.open = [None; 3];
        run.journal.clear();
        run.mappings.clear();
        run.sound_split = false;
    }

    pub(super) fn retain(&mut self, system: &System<MdCd>, mut run: Box<Run>) {
        self.frozen.take();
        let cpus = run.config.cpus;
        run.retain(system, &mut self.sparse, |producer| {
            if matches!(producer, CDC | STAMP) {
                return true;
            }
            cpus.contains(match producer {
                MAIN => TRACE[0],
                SOUND => TRACE[1],
                SUB => TRACE[2],
                id if id == DSP.id => top_host_api::MD_SSP1601_TRACE,
                _ => unreachable!("Mega CD CPU producer"),
            })
        });
        self.retained_cut = system.cut();
        self.run = Some(run);
    }

    pub(super) fn read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        let view = self.view()?;
        let store = view
            .stores()
            .iter()
            .find(|store| space_of(store.id) == Some(space))
            .ok_or(DebugError::InvalidTarget)?;
        if offset
            .checked_add(len as u64)
            .is_none_or(|end| end > store.byte_len)
        {
            return Err(DebugError::InvalidTarget);
        }
        let mut flags = vec![CdlFlags::NONE; len];
        let mut scratch = [CdlFlags::NONE; SparseCdl::MAX_READ_BYTES];
        for plane in view.planes().iter().filter(|p| p.store == store.id) {
            let cpu = match plane.producer {
                // The legacy map has no DSP attribution bit.
                id if id == DSP.id => continue,
                SOUND => CdlFlags::Z80,
                CDC | STAMP => CdlFlags::NONE,
                _ => CdlFlags::M68K,
            };
            let mut start = offset;
            for chunk in flags.chunks_mut(scratch.len()) {
                let part = &mut scratch[..chunk.len()];
                self.sparse
                    .read(store.id, Some(plane.producer), start, part)?;
                start += chunk.len() as u64;
                for (out, &byte) in chunk.iter_mut().zip(part.iter()) {
                    if !byte.is_empty() {
                        *out |= byte | cpu;
                    }
                }
            }
        }
        Ok(flags)
    }

    pub(super) fn summary(&self, epoch: u64) -> Result<CdlSummary, DebugError> {
        let mut spaces = Vec::new();
        for store in self.view()?.stores() {
            let Some(space) = space_of(store.id) else {
                continue;
            };
            let len = usize::try_from(store.byte_len).map_err(|_| DebugError::InvalidTarget)?;
            spaces.push(summarize_space(space, &self.read(space, 0, len)?));
        }
        Ok(CdlSummary {
            config: Some(self.config()),
            epoch,
            ram_code_writes: self.sparse.ram_code_writes(),
            spaces,
        })
    }
}

fn space_of(store: StoreId) -> Option<AddressSpace> {
    STORES.iter().find(|s| s.0 == store).map(|s| s.1)
}

fn still_current(system: &impl CdBoard, write: EvidenceKey, row: &EvidenceRecord) -> bool {
    // Reads sample before writes at the same instant. Instructions belong
    // to their fetch, even across a stop or a change of view.
    let sample = match row.kind {
        EvidenceKind::Instruction { fetch: Some(fetch) } => fetch.event,
        EvidenceKind::Cycle { kind, .. } if kind.is_write() => return write == row.part.event,
        _ => row.part.event,
    };
    system.compare(write.at, sample.at).is_lt()
}

fn portions(store: StoreId, mask: u8) -> impl Iterator<Item = u8> {
    // Only Word RAM can have two independent writers per byte.
    let lanes = if store == WORD {
        [0xf0, 0x0f]
    } else {
        [0xff, 0]
    };
    lanes.into_iter().filter(move |&lane| lane & mask != 0)
}

impl Pins {
    pub(crate) fn cd(
        system: &impl CdBoard,
        input: &Journal<'_>,
        run: &Run,
        cartridge: Option<svp_evidence::Pins>,
    ) -> Result<Self, DebugError> {
        let attached = cartridge.is_some();
        let mut snapshot = cartridge.unwrap_or_else(|| {
            let unknown = EvidenceOrigin {
                generation: None,
                mapping_revision: None,
            };
            svp_evidence::Pins {
                images: Vec::new(),
                origins: vec![unknown; input.view.records().len()],
            }
        });
        run.pin_cd(system, input.view, attached, &mut snapshot);
        let svp_evidence::Pins {
            images,
            mut origins,
        } = snapshot;
        let edge_current = if run.edges.is_some() {
            origins
                .iter()
                .map(|origin| origin.generation.is_some())
                .collect()
        } else {
            Vec::new()
        };
        let overlays = input.resolve(
            &mut origins,
            |a, b| system.order(a, b),
            |a, b| system.compare(a, b),
            |row| {
                run.mapping(row)
                    .and_then(|(mask, packed)| (mask != 0xff).then_some(packed))
            },
        )?;
        Ok(Self {
            images,
            origins,
            overlays,
            edge_current,
        })
    }
}

impl Run {
    // Preserve the SVP bindings at their journal positions while applying
    // Mega CD view and lane masks to the remaining stores.
    fn pin_cd(
        &self,
        system: &impl CdBoard,
        view: EvidenceView<'_>,
        attached: bool,
        pins: &mut svp_evidence::Pins,
    ) {
        let svp_evidence::Pins { images, origins } = pins;
        let journal = &self.journal;
        let cart = |store| attached && svp_evidence::cartridge(store);
        for store in view.stores().iter().filter(|store| !cart(store.id)) {
            let image = system.bytes(store.id).expect("installed store");
            images.push(EvidenceImage {
                store: store.id,
                generation: 0,
                writable: system.writable(store.id),
                bytes: Arc::from(image),
                labels: Arc::from([]),
            });
        }
        let mut latest = BTreeMap::new();
        for row in view.records().iter().chain(journal.excluded_writes()) {
            let (EvidenceBacking::Physical(span), EvidenceKind::Cycle { kind, .. }) =
                (row.backing, row.kind)
            else {
                continue;
            };
            if kind.is_write() && !cart(span.store) {
                let event = row.part.event;
                for lane in portions(span.store, self.mapping(row).map_or(0xff, |m| m.0)) {
                    let last = latest
                        .entry((span.store, span.start, lane))
                        .or_insert(event);
                    if system.order(*last, event).is_lt() {
                        *last = event;
                    }
                }
                let image = images
                    .iter_mut()
                    .find(|im| im.store == span.store)
                    .expect("declared store");
                image.generation += 1;
            }
        }
        for (row, origin) in view.records().iter().zip(origins) {
            if let EvidenceBacking::Physical(span) = row.backing {
                if cart(span.store) {
                    continue;
                }
                let image = images
                    .iter()
                    .find(|im| im.store == span.store)
                    .expect("declared store");
                let mapping = self.mapping(row).map(|m| m.0);
                let mask = mapping.unwrap_or(0xff);
                let current = journal.complete_writes(span.store)
                    && portions(span.store, mask).all(|lane| {
                        latest
                            .get(&(span.store, span.start, lane))
                            .is_none_or(|&write| still_current(system, write, row))
                    });
                let index = usize::try_from(span.start).expect("bounded store");
                // Dot bus bytes carry their pixel in the low four bits.
                let value = if row.part.event.producer == SUB && mask != 0xff {
                    (row.data & 15) << mask.trailing_zeros()
                } else {
                    row.data & u32::from(mask)
                };
                if current && u32::from(image.bytes[index] & mask) == value {
                    origin.generation = Some(image.generation);
                }
                // A split bank interleaves words, cell order swizzles them,
                // and dot addresses expand nibbles. No linear window applies.
                let logical = row.logical + u64::from(row.part.byte);
                let delta = span.start.wrapping_sub(logical);
                origin.mapping_revision = match mapping {
                    None => Some(delta),
                    Some(_) if row.part.event.producer == STAMP => {
                        Some((delta & 0x00ff_ffff_ffff_ffff) | (u64::from(mask) << 56))
                    }
                    Some(_) => None,
                };
            }
        }
        images.sort_unstable_by_key(|image| (image.store, image.generation));
    }
}

impl NativeSession<MdCd> {
    pub(super) fn cd_pins(&self) -> Result<&Pins, DebugError> {
        let log = self.cd_log()?;
        if log.has_gap(self.system.cut()) {
            return Err(DebugError::Unavailable);
        }
        let view = log.view()?;
        let epoch = self
            .staging
            .debug
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .cdl_epoch;
        let run = log.stopped();
        log.frozen
            .get_or_init(|| {
                let cartridge = if let Some(chip) = self.system.debug_svp() {
                    let svp = crate::debug::svp_view(self.system.cut(), Some(chip))?;
                    Some(svp_evidence::pins(
                        &log.sparse,
                        view,
                        &log.initial_iram,
                        &svp,
                        run.journal.writes(&self.system),
                    )?)
                } else {
                    None
                };
                Pins::cd(
                    &self.system,
                    &Journal {
                        view,
                        private: run.journal.excluded_writes(),
                        write_gaps: run.journal.write_gaps(),
                        sparse: &log.sparse,
                        cut: self.system.cut(),
                        epoch,
                        stores: &[WORK, ZRAM, PRG, WORD],
                    },
                    run,
                    cartridge,
                )
            })
            .as_ref()
            .map_err(|&error| error)
    }

    pub(super) fn cd_log(&self) -> Result<&Log, DebugError> {
        self.admit_debugger()?;
        self.staging
            .debug
            .as_ref()
            .and_then(|debug| debug.cdl.as_ref())
            .ok_or(DebugError::Unavailable)
    }
}

impl PhysicalEvidence for NativeSession<MdCd> {
    fn read(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.cd_log()?.view()
    }

    fn freeze(&self) -> Result<EvidenceCut<'_>, DebugError> {
        let log = self.cd_log()?;
        let pins = self.cd_pins()?;
        let view = log.view()?;
        let debug = self.staging.debug.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(EvidenceCut {
            view,
            cut: self.system.cut(),
            mapping_revision: self.system.debug_epoch(),
            symbol_revision: 0,
            origins: &pins.origins,
            images: &pins.images,
            access: Arc::downgrade(debug.cdl_access.as_ref().ok_or(DebugError::Unavailable)?),
        })
    }
}

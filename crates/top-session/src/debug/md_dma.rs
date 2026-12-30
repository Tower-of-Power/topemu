// SPDX-License-Identifier: MPL-2.0
//! Native MD VDP writer history. The sample latch, four FIFO receipts and
//! compact ring participate in the existing DMA observer's S/T marks. Only
//! retention updates the contiguous RE-CORE-14 view. No mapping is re-read.
//!
//! Model facts (high confidence, from the implemented VDP):
//! 1. R21:R22 advance as a word counter on the bus. R23 stays fixed, so
//!    crossing 64 KiB carries and crossing 128 KiB wraps within the bank.
//! 2. Copy latches one VRAM byte before its write. Fill has no memory source.
//! 3. A narrow VRAM word pops high then low, wide VRAM only low. Colour
//!    and scroll words commit together. Their physical masks come from the VDP.
//!
//! References: `crates/top-vdp/src/ports.rs:1152-1281,1450-1549`,
//! `crates/top-core/src/md/chips.rs:82-158,1722-1902`,
//! `crates/top-core/src/md/board.rs:2465-2519` (committed CPU RAM lanes),
//! `crates/top-core/src/md/scheduler.rs:1427-1467` (sample before change).
//! Unknown after mid-transfer attachment: the command and any queued origins.

mod assets;

use super::{
    DebugSession, M68K_SPACE, VDP,
    dma_fifo::DmaFifoLog,
    md_evidence::{CPUS, PROGRAM, SRAM},
};
use alloc::{boxed::Box, collections::VecDeque, sync::Arc, vec::Vec};
use core::num::NonZeroU8;
use top_core::{
    Md, MdRam, MdRamWrite, System, Time, VdpDmaKind, VdpFifoEvent as Event, VdpSpace,
    observe::MdCartByte,
};
use top_host_api::{
    DebugError, DmaDestSpace as Target, DmaKind, MdDmaLane as Lane, MdDmaProvenance, MdDmaRecord,
    MdWorkRamStage,
    evidence::{
        ContinuitySegment, EvidenceKey, EvidencePlane, PhysicalSpan, ProducerDescriptor,
        ProducerId, ProducerKind, StoreDescriptor, StoreId,
    },
    provenance::{
        ProvenanceConfig, ProvenanceCounters, ProvenanceView, TransferContext, TransferKind,
        TransferProvenance, TransferRange, TransferRecord,
    },
};

const DMA: ProducerId = ProducerId(3);
const WORK: StoreId = StoreId(3);
const VRAM: StoreId = StoreId(5);
const CRAM: StoreId = StoreId(6);
const VSRAM: StoreId = StoreId(7);
const PRODUCERS: [ProducerDescriptor; 3] = [
    CPUS[0],
    CPUS[1],
    ProducerDescriptor {
        id: DMA,
        name: "VDP DMA",
        kind: ProducerKind::Dma,
        source: Some(VDP),
        space: M68K_SPACE,
        unit: NonZeroU8::MIN,
    },
];

fn destination(space: VdpSpace) -> (Target, StoreId) {
    match space {
        VdpSpace::Vram => (Target::Vram, VRAM),
        VdpSpace::Cram => (Target::Cram, CRAM),
        VdpSpace::Vsram => (Target::Vsram, VSRAM),
    }
}

#[derive(Clone, Copy)]
struct Command {
    start: u64,
    pc: Option<u32>,
    source: u32,
    dest: u32,
    length: u32,
    beat: u32,
    increment: u8,
    kind: DmaKind,
}

#[derive(Clone, Copy)]
struct Backing {
    store: StoreId,
    offset: u32,
    bank: Option<u16>,
}

impl Backing {
    fn cart(byte: MdCartByte) -> Option<Self> {
        match byte {
            MdCartByte::Program { offset, bank } => Some(Self {
                store: PROGRAM,
                offset,
                bank,
            }),
            MdCartByte::Sram(offset) => Some(Self {
                store: SRAM,
                offset,
                bank: None,
            }),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Sample {
    at: u64,
    address: u32,
    bytes: [Option<Backing>; 2],
    before_seq: Option<u64>,
}

#[derive(Clone, Copy)]
enum Writer {
    Cpu { master: u8, pc: Option<u32> },
    Dma(Command),
}

#[derive(Clone, Copy)]
struct Receipt {
    writer: Writer,
    sample: Option<Sample>,
}

#[derive(Clone, Copy)]
enum Destination {
    Work(u32),
    Vdp(VdpSpace, [u8; 24]),
}

fn cpu_pc(pcs: [Option<u32>; 2], master: u8) -> Option<u32> {
    pcs.get(usize::from(master))
        .copied()
        .flatten()
        .map(|p| p & if master == 0 { 0xff_ffff } else { 0xffff })
}

#[derive(Clone, Copy)]
struct Row {
    writer: Writer,
    at: u64,
    sampled: Option<(u64, u32)>,
    source_before_seq: Option<u64>,
    backing: Option<Backing>,
    dest: Destination,
    offset: u32,
    lane: Lane,
    lanes: u8,
}

fn byte(store: StoreId, offset: u32, logical: Option<u64>) -> TransferRange {
    let start = u64::from(offset);
    TransferRange {
        span: PhysicalSpan {
            store,
            start,
            end: start + 1,
        },
        generation: None,
        logical,
    }
}

impl Row {
    fn transfer(&self, segment: ContinuitySegment, seq: u64) -> TransferRecord {
        let (producer, kind, pc, channel) = match self.writer {
            Writer::Cpu { master, pc } => (
                CPUS[usize::from(master)].id,
                TransferKind::CpuWrite,
                pc,
                None,
            ),
            Writer::Dma(cmd) => (
                DMA,
                if cmd.kind == DmaKind::Fill {
                    TransferKind::DmaFill
                } else {
                    TransferKind::DmaCopy
                },
                cmd.pc,
                Some(cmd.beat),
            ),
        };
        let at = Time::md(self.at);
        let source = self.backing.map(|b| {
            let logical = self
                .sampled
                .map(|(_, addr)| u64::from(addr) + u64::from(self.lane == Lane::Low));
            byte(b.store, b.offset, logical)
        });
        TransferRecord {
            seq,
            segment,
            at,
            producer,
            kind,
            source,
            destination: match self.dest {
                Destination::Work(address) => byte(WORK, self.offset, Some(u64::from(address))),
                Destination::Vdp(space, _) => byte(destination(space).1, self.offset, None),
            },
            context: TransferContext {
                // One VDP slot commits at most one entry per edge. The two
                // fragments of a word share that slot's key.
                event: (producer == DMA).then_some(EvidenceKey {
                    producer,
                    at,
                    ordinal: 0,
                }),
                pc: pc.map(u64::from),
                channel,
                source_before_seq: self.source_before_seq,
                location: None,
            },
        }
    }

    fn detail(
        &self,
        transfer: &TransferRecord,
        view: &ProvenanceView<'_>,
    ) -> Result<Option<MdDmaRecord>, DebugError> {
        let (Writer::Dma(cmd), Destination::Vdp(space, registers)) = (self.writer, &self.dest)
        else {
            return Ok(None);
        };
        let staging = if let Some(source) = transfer.source.filter(|s| s.span.store == WORK) {
            let writer =
                view.latest_writer(source.span, None, transfer.context.source_before_seq)?;
            Some(MdWorkRamStage {
                writer_seq: writer.map(|w| w.seq),
            })
        } else {
            None
        };
        let address = self.sampled.map(|(_, addr)| addr);
        let rollover_64k = match cmd.kind {
            DmaKind::Bus => address.is_some_and(|a| a & 0xffff == 0xfffe),
            DmaKind::Copy => address == Some(0xffff),
            DmaKind::Fill => false,
        };
        Ok(Some(MdDmaRecord {
            transfer: *transfer,
            kind: cmd.kind,
            target: destination(*space).0,
            asset: assets::classify(*space, self.offset, registers),
            staging,
            started_at: Time::md(cmd.start),
            source_start: (cmd.kind != DmaKind::Fill).then_some(cmd.source),
            destination_start: cmd.dest,
            increment: cmd.increment,
            length_beats: cmd.length,
            beat: cmd.beat,
            source_address: address,
            bank: self.backing.and_then(|b| b.bank),
            bus_time: self.sampled.map(|(at, _)| Time::md(at)),
            lane: self.lane,
            lanes: self.lanes,
            rollover_64k,
            rollover_128k: cmd.kind == DmaKind::Bus
                && address.is_some_and(|a| a & 0x1_ffff == 0x1_fffe),
        }))
    }
}

#[derive(Clone)]
pub(super) struct History {
    active: Option<Command>,
    sample: Option<Sample>,
    fifo: [Option<Receipt>; 4],
    rows: Arc<VecDeque<Row>>,
    capacity: usize,
    counters: ProvenanceCounters,
}

impl History {
    fn new(capacity: usize) -> Self {
        Self {
            active: None,
            sample: None,
            fifo: [None; 4],
            rows: Arc::new(VecDeque::with_capacity(capacity)),
            capacity,
            counters: ProvenanceCounters {
                capacity: capacity as u64,
                ..ProvenanceCounters::default()
            },
        }
    }

    fn beat(&mut self) -> Option<Receipt> {
        let sample = self.sample.take();
        let cmd = self.active.as_mut()?;
        let writer = Writer::Dma(*cmd);
        cmd.beat = cmd.beat.saturating_add(1);
        Some(Receipt { writer, sample })
    }

    fn latch(&mut self, event: Event) {
        match event {
            Event::DmaSample {
                address,
                work_offset,
                cart,
                at,
            } => {
                let bytes = work_offset.map_or_else(
                    || cart.map(Backing::cart),
                    |base| {
                        [base, base.wrapping_add(1)].map(|offset| {
                            Some(Backing {
                                store: WORK,
                                offset: u32::from(offset),
                                bank: None,
                            })
                        })
                    },
                );
                self.sample = Some(Sample {
                    at: at.edge,
                    address,
                    bytes,
                    // Freeze the Work RAM writer search before any same-edge
                    // CPU change or subsequent write during FIFO drain.
                    before_seq: work_offset.map(|_| self.counters.total_recorded),
                });
            }
            Event::CopyRead {
                address,
                offset,
                at,
            } => {
                let backing = Backing {
                    store: VRAM,
                    offset,
                    bank: None,
                };
                self.sample = Some(Sample {
                    at: at.edge,
                    address,
                    bytes: [Some(backing), None],
                    // FIFO writes may drain before CopyWrite. The next sequence
                    // at CopyRead excludes them even across a pass or eviction.
                    before_seq: Some(self.counters.total_recorded),
                });
            }
            _ => {}
        }
    }

    fn enqueue(&mut self, master: u8, pc: Option<u32>, queued: usize) {
        let receipt = match master {
            0 | 1 => Some(Receipt {
                writer: Writer::Cpu { master, pc },
                sample: None,
            }),
            2 => self.beat(),
            _ => None,
        };
        if queued == 4 {
            self.fifo.rotate_left(1);
        }
        self.fifo[queued.min(3)] = receipt;
    }

    pub(super) fn ram_write(&mut self, write: MdRamWrite, pcs: [Option<u32>; 2]) {
        if !matches!(write.storage, MdRam::Work) || usize::from(write.master) >= CPUS.len() {
            return;
        }
        let receipt = Receipt {
            writer: Writer::Cpu {
                master: write.master,
                pc: cpu_pc(pcs, write.master),
            },
            sample: None,
        };
        self.commit(
            Some(receipt),
            Destination::Work(write.address),
            u32::from(write.offset),
            write.lanes,
            if write.lanes == 3 {
                Lane::High
            } else {
                Lane::Byte
            },
            write.at,
        );
    }

    pub(super) fn observe(&mut self, event: Event, pcs: [Option<u32>; 2], queued: usize) {
        match event {
            Event::DmaStart {
                master,
                kind,
                source,
                dest_address,
                length_beats,
                increment,
                at,
                ..
            } => {
                self.sample = None;
                self.active = Some(Command {
                    start: at.edge,
                    pc: cpu_pc(pcs, master),
                    source,
                    dest: dest_address,
                    length: length_beats,
                    beat: 0,
                    increment,
                    kind: match kind {
                        VdpDmaKind::Bus => DmaKind::Bus,
                        VdpDmaKind::Fill => DmaKind::Fill,
                        VdpDmaKind::Copy => DmaKind::Copy,
                    },
                });
            }
            Event::DmaEnd { .. } => {
                self.active = None;
                self.sample = None;
            }
            Event::DmaSample { .. } | Event::CopyRead { .. } => self.latch(event),
            Event::Enqueue { master, .. } => self.enqueue(master, cpu_pc(pcs, master), queued),
            Event::Pop {
                space,
                registers,
                offset,
                lanes,
                entry_complete,
                at,
                ..
            } => {
                let receipt = self.fifo[0];
                if entry_complete {
                    self.fifo.rotate_left(1);
                    self.fifo[3] = None;
                }
                if let Some(space) = space {
                    let lane = if entry_complete && lanes == 1 {
                        Lane::Low
                    } else {
                        Lane::High
                    };
                    self.commit(
                        receipt,
                        Destination::Vdp(space, registers),
                        offset,
                        lanes,
                        lane,
                        at,
                    );
                }
            }
            Event::InternalCommit {
                space,
                registers,
                offset,
                lanes,
                suppressed,
                at,
                ..
            } => {
                let receipt = self.beat();
                if let Some(space) = space.filter(|_| !suppressed) {
                    let lane = if lanes == 3 { Lane::High } else { Lane::Byte };
                    self.commit(
                        receipt,
                        Destination::Vdp(space, registers),
                        offset,
                        lanes,
                        lane,
                        at,
                    );
                }
            }
            Event::FifoWait { .. } | Event::BusHold { .. } => {}
        }
    }

    fn commit(
        &mut self,
        receipt: Option<Receipt>,
        dest: Destination,
        offset: u32,
        lanes: u8,
        first: Lane,
        at: Time,
    ) {
        let Some(receipt) = receipt else {
            self.counters.gaps = self.counters.gaps.saturating_add(1);
            return;
        };
        let sample = receipt.sample;
        let width = if lanes == 3 { 2 } else { 1 };
        if self.counters.total_recorded.checked_add(width).is_none() {
            self.counters.dropped = self.counters.dropped.saturating_add(width);
            return;
        }
        let rows = Arc::make_mut(&mut self.rows);
        // Cloning a partially occupied deque at a rewind mark can trim capacity.
        rows.reserve_exact(self.capacity - rows.len());
        for i in 0..width {
            let lane = if i == 0 { first } else { Lane::Low };
            if rows.len() == self.capacity {
                rows.pop_front();
                self.counters.evicted += 1;
            }
            rows.push_back(Row {
                writer: receipt.writer,
                at: at.edge,
                sampled: sample.map(|s| (s.at, s.address)),
                source_before_seq: sample.and_then(|s| s.before_seq),
                backing: sample.and_then(|s| s.bytes[usize::from(lane == Lane::Low)]),
                dest: match dest {
                    Destination::Work(address) => Destination::Work(address + u32::from(i != 0)),
                    Destination::Vdp(..) => dest,
                },
                offset: offset + u32::from(i != 0),
                lane,
                lanes,
            });
            self.counters.total_recorded += 1;
        }
    }
}

pub(super) struct Log {
    pub(super) history: Box<History>,
    segment: ContinuitySegment,
    stores: Vec<StoreDescriptor>,
    planes: Vec<EvidencePlane>,
    records: Vec<TransferRecord>,
}

// Retained/S, replay/T and disposable ring plus the shared contiguous view.
// The existing sparse CDL and physical journal can be enabled simultaneously.
const _: () = {
    use top_host_api::{
        evidence::{MAX_BYTES, MAX_VIEW_BYTES},
        provenance::MAX_PROVENANCE_RECORDS,
    };
    let copies = 3 * MAX_PROVENANCE_RECORDS * size_of::<Row>() + 4 * size_of::<History>();
    let view = MAX_PROVENANCE_RECORDS * size_of::<TransferRecord>();
    assert!(
        copies
            + view
            + size_of::<Log>()
            + MAX_VIEW_BYTES
            + super::evidence::SparseCdl::MAX_PAYLOAD_BYTES
            <= MAX_BYTES
    );
};

impl Log {
    fn new(system: &System<Md>, segment: ContinuitySegment, capacity: usize) -> Self {
        let stores = [
            (
                PROGRAM,
                "Cartridge program",
                system.debug_cart_rom().map_or(0, <[u8]>::len),
            ),
            (WORK, "Work RAM", 0x1_0000),
            (VRAM, "VRAM", super::writers::VRAM_BYTES),
            (CRAM, "CRAM", super::writers::CRAM_BYTES),
            (VSRAM, "VSRAM", super::writers::VSRAM_BYTES),
            (
                SRAM,
                "Parallel SRAM",
                system.debug_cart_sram().map_or(0, <[u8]>::len),
            ),
        ]
        .into_iter()
        .filter(|&(_, _, len)| len != 0)
        .map(|(id, name, len)| StoreDescriptor {
            id,
            name,
            byte_len: len as u64,
        })
        .collect();
        let planes = PRODUCERS
            .into_iter()
            .flat_map(|p| {
                [WORK, VRAM, CRAM, VSRAM]
                    .into_iter()
                    .filter(move |&store| store != WORK || p.id != DMA)
                    .map(move |store| EvidencePlane {
                        producer: p.id,
                        store,
                    })
            })
            .collect();
        Self {
            history: Box::new(History::new(capacity)),
            segment,
            stores,
            planes,
            records: Vec::with_capacity(capacity),
        }
    }

    pub(super) fn reset(&mut self, segment: ContinuitySegment) {
        self.segment = segment;
        self.records.clear();
        *self.history = History::new(self.history.capacity);
    }

    pub(super) fn retain(&mut self, history: Box<History>) {
        if !Arc::ptr_eq(&history.rows, &self.history.rows) {
            self.records.clear();
            let first = history.counters.evicted;
            self.records.extend(
                history
                    .rows
                    .iter()
                    .zip(first..)
                    .map(|(row, seq)| row.transfer(self.segment, seq)),
            );
        }
        self.history = history;
    }

    fn view(&self, cut: Time) -> Result<ProvenanceView<'_>, DebugError> {
        ProvenanceView::new(
            &PRODUCERS,
            &self.stores,
            &self.planes,
            self.segment,
            cut,
            &self.records,
            self.history.counters,
        )
    }
}

impl super::DebugState {
    pub(super) fn reset_dma_history(&mut self) {
        let Some(fifo) = &mut self.dma_fifo else {
            return;
        };
        let Some(log) = &mut fifo.provenance else {
            return;
        };
        if let Some(next) = self.dma_segment.checked_add(1) {
            self.dma_segment = next;
            log.reset(ContinuitySegment(next));
        } else {
            fifo.provenance = None;
        }
    }
}

impl DebugSession {
    fn dma_log(&self) -> Result<&Log, DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        self.staging
            .debug
            .dma_fifo
            .as_ref()
            .and_then(|f| f.provenance.as_deref())
            .ok_or(DebugError::Unavailable)
    }

    // A speculative execution can move the device past the retained cut.
    // Never present earlier writers as current until the gap is withdrawn
    // or the next observed pass starts a fresh segment.
    fn retained_dma_log(&self) -> Result<&Log, DebugError> {
        let log = self.dma_log()?;
        if !log.records.is_empty() && self.staging.debug.observed_until != Some(self.cut()) {
            return Err(DebugError::Unavailable);
        }
        Ok(log)
    }

    pub(super) fn dma_history(&self) -> Result<MdDmaProvenance, DebugError> {
        let log = self.retained_dma_log()?;
        let view = log.view(self.cut())?;
        let records = log
            .history
            .rows
            .iter()
            .zip(view.records())
            .filter_map(|(row, transfer)| row.detail(transfer, &view).transpose())
            .collect::<Result<_, _>>()?;
        Ok(MdDmaProvenance {
            segment: view.segment(),
            cut: view.cut(),
            counters: view.counters(),
            records,
        })
    }
}

impl TransferProvenance for DebugSession {
    fn config(&self) -> Option<ProvenanceConfig> {
        Some(ProvenanceConfig {
            capacity: self.dma_log().ok()?.history.capacity,
        })
    }

    fn set_config(&mut self, config: Option<ProvenanceConfig>) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.is_pbc() {
            return Err(DebugError::Unsupported);
        }
        let debug = &mut self.staging.debug;
        if let Some(config) = config {
            if !config.is_valid() {
                return Err(DebugError::InvalidTarget);
            }
            let next = debug
                .dma_segment
                .checked_add(1)
                .ok_or(DebugError::Unavailable)?;
            let log = Log::new(&self.system, ContinuitySegment(next), config.capacity);
            debug.dma_segment = next;
            debug
                .dma_fifo
                .get_or_insert_with(|| DmaFifoLog::new(false))
                .provenance = Some(Box::new(log));
        } else if let Some(fifo) = &mut debug.dma_fifo {
            fifo.provenance = None;
            if !fifo.view_enabled() && debug.writers.is_none() {
                debug.dma_fifo = None;
            }
        }
        Ok(())
    }

    fn clear(&mut self) -> Result<(), DebugError> {
        self.dma_log()?;
        self.staging.debug.reset_dma_history();
        self.dma_log().map(|_| ())
    }

    fn view(&self) -> Result<ProvenanceView<'_>, DebugError> {
        self.retained_dma_log()?.view(self.cut())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::provenance::ChainStopReason;

    fn test_system() -> System<Md> {
        System::<Md>::power_on(
            top_core::Board::EARLY_NTSC,
            alloc::vec![0; 0x1000].into(),
            Box::new([]),
            core::num::NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn cpu_word(history: &mut History, edge: u64, pc: u32, value: u16) {
        history.observe(
            Event::Enqueue {
                master: 0,
                source: None,
                dest_space: Some(VdpSpace::Vram),
                dest_address: 0x300,
                code: 1,
                value,
                fifo_count: 1,
                at: Time::md(edge),
            },
            [Some(pc), None],
            0,
        );
        let [high, low] = value.to_be_bytes();
        for (offset, data, complete) in [(0x301, high, false), (0x300, low, true)] {
            history.observe(
                Event::Pop {
                    registers: [0; 24],
                    space: Some(VdpSpace::Vram),
                    offset,
                    lanes: 1,
                    value: u16::from(data),
                    entry_complete: complete,
                    fifo_count: u8::from(!complete),
                    at: Time::md(edge + 1 + u64::from(complete)),
                },
                [None; 2],
                1,
            );
        }
    }

    #[test]
    fn staging_uses_the_sample_writer_and_each_lane_uses_its_commit_layout() {
        use top_host_api::MdVdpAsset;

        let system = test_system();
        let mut log = Log::new(&system, ContinuitySegment(1), 8);
        let mut pass = log.history.clone();
        let store = |edge| MdRamWrite {
            master: 0,
            storage: MdRam::Work,
            address: 0xff_0020,
            offset: 0x20,
            lanes: 3,
            value: 0x1234,
            at: Time::md(edge),
        };
        pass.ram_write(store(1), [Some(0x100), None]);
        pass.observe(
            Event::DmaStart {
                master: 0,
                kind: VdpDmaKind::Bus,
                source: 0xff_0020,
                dest_space: Some(VdpSpace::Vram),
                dest_address: 0,
                length_beats: 1,
                increment: 2,
                at: Time::md(2),
            },
            [Some(0x108), None],
            0,
        );
        pass.observe(
            Event::DmaSample {
                address: 0xff_0020,
                work_offset: Some(0x20),
                cart: [MdCartByte::Unknown; 2],
                at: Time::md(3),
            },
            [None; 2],
            0,
        );
        pass.ram_write(store(3), [Some(0x110), None]);
        pass.observe(
            Event::Enqueue {
                master: 2,
                source: Some(0xff_0020),
                dest_space: Some(VdpSpace::Vram),
                dest_address: 0,
                code: 1,
                value: 0x1234,
                fifo_count: 1,
                at: Time::md(4),
            },
            [None; 2],
            0,
        );
        log.retain(pass);
        let mut pass = log.history.clone();
        for complete in [false, true] {
            let mut registers = [0; 24];
            registers[1] = 4;
            registers[2] = if complete { 8 } else { 0 };
            pass.observe(
                Event::Pop {
                    registers,
                    space: Some(VdpSpace::Vram),
                    offset: u32::from(!complete),
                    lanes: 1,
                    value: if complete { 0x34 } else { 0x12 },
                    entry_complete: complete,
                    fifo_count: u8::from(!complete),
                    at: Time::md(5 + u64::from(complete)),
                },
                [None; 2],
                1,
            );
        }
        log.retain(pass);

        let view = log.view(Time::md(7)).unwrap();
        for i in 0..2 {
            let transfer = &view.records()[4 + i];
            let row = log.history.rows[4 + i]
                .detail(transfer, &view)
                .unwrap()
                .unwrap();
            let MdVdpAsset::Vram { plane_a, .. } = row.asset else {
                unreachable!()
            };
            assert_eq!(plane_a, (i == 0).then_some(0));
            assert_eq!(row.staging.unwrap().writer_seq, Some(i as u64));
            let chain = view
                .trace_chain(transfer.destination.span, None, 4)
                .unwrap();
            assert_eq!(chain.hops[1].record.context.pc, Some(0x100));
        }
    }

    #[test]
    fn copy_chain_uses_the_writer_at_read_even_if_a_cpu_word_drains_before_commit() {
        let system = test_system();
        for capacity in [5, 3] {
            let mut log = Log::new(&system, ContinuitySegment(1), capacity);
            let mut pass = log.history.clone();
            cpu_word(&mut pass, 1, 0x100, 0x1122);
            pass.observe(
                Event::DmaStart {
                    master: 0,
                    kind: VdpDmaKind::Copy,
                    source: 0x300,
                    dest_space: Some(VdpSpace::Vram),
                    dest_address: 0x400,
                    length_beats: 1,
                    increment: 1,
                    at: Time::md(4),
                },
                [Some(0x108), None],
                0,
            );
            pass.observe(
                Event::CopyRead {
                    address: 0x300,
                    offset: 0x301,
                    at: Time::md(5),
                },
                [None; 2],
                0,
            );
            log.retain(pass);

            let mut pass = log.history.clone();
            cpu_word(&mut pass, 6, 0x110, 0x3344);
            pass.observe(
                Event::InternalCommit {
                    registers: [0; 24],
                    kind: VdpDmaKind::Copy,
                    space: Some(VdpSpace::Vram),
                    offset: 0x401,
                    lanes: 1,
                    value: 0x11,
                    suppressed: false,
                    at: Time::md(9),
                },
                [None; 2],
                0,
            );
            log.retain(pass);

            let view = log.view(Time::md(10)).unwrap();
            let source = byte(VRAM, 0x301, None).span;
            let latest = view.latest_writer(source, None, None).unwrap().unwrap();
            assert_eq!(latest.context.pc, Some(0x110));
            let chain = view
                .trace_chain(byte(VRAM, 0x401, None).span, None, 4)
                .unwrap();
            assert_eq!(chain.hops[0].record.context.source_before_seq, Some(2));
            if capacity == 5 {
                assert_eq!(chain.hops.len(), 2);
                assert_eq!(chain.hops[1].record.context.pc, Some(0x100));
                assert_eq!(chain.hops[1].record.seq, 0);
            } else {
                assert_eq!(chain.hops.len(), 1);
                assert_eq!(chain.stop, ChainStopReason::TruncatedByLoss);
            }
        }
    }
}

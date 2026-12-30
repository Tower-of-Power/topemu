// SPDX-License-Identifier: MPL-2.0
//! Cartridge 32X writer history. The existing observer journals strobes,
//! including private peer lead. Only the retained prefix updates read
//! receipts, writer order, FIFO drains or the public loss counters.
//!
//! Model facts (high confidence):
//! 1. `CHCR[11:10]` selects byte, word, long or a four-long block. The
//!    controller issues consecutive bus sequences, one read per write or
//!    all four reads first. A short last block still reads all four.
//! 2. Long video and system accesses split into two independently timed
//!    word strobes. Join each half at its actual sample, before slot reuse.
//! 3. FIFO metadata is software supplied. RV controls cartridge mapping.
//!    Neither proves a ROM source for a CPU push. Unknown after attach:
//!    any earlier writer and the source of a previously latched beat.
//! 4. Private SDRAM effects can run ahead of the other chip. Use observed
//!    application order for byte dependencies and tick order for publication.
//! 5. Autofill wraps inside a 256-word block. A replacement commits
//!    only the finished prefix. Inherited drains retain their byte mask
//!    but the queue holds no original producer identity.
//!
//! References: `crates/top-sh7604/src/dma.rs:85-112,402-443,473-500`,
//! `crates/top-core/src/x32/map.rs:276-315`,
//! `crates/top-core/src/x32/pair/peer.rs:153-176,277-335`,
//! `crates/top-core/src/x32/driver.rs:1887-1991`,
//! `crates/top-core/src/x32/video.rs:815-862,900-960`,
//! `crates/top-x32/src/dreq.rs:8-42,275-330`.

use super::{Box, MarsDebugger, NativeSession, TraceLoss, cdl::SOURCES};
use crate::debug::provenance::{ProvenancePass, ProvenanceRecorder};
use alloc::{collections::VecDeque, vec::Vec};
use top_core::{
    S32xProfile, Time,
    observe::{
        MarsFill, MarsTransfer as Beat,
        mars::{COMM, FIFO, PAGE, PALETTE, SDRAM},
    },
};
use top_host_api::{
    DebugError, MdMarsDrain, MdMarsProvenance, MdMarsWriter,
    evidence::{
        ContinuitySegment, EvidencePlane, EvidenceView, PhysicalSpan, ProducerDescriptor,
        ProducerId, ProducerKind, StoreDescriptor, StoreId,
    },
    provenance::{
        MAX_PROVENANCE_BYTES, MAX_PROVENANCE_RECORDS, ProvenanceConfig, ProvenanceView,
        TransferContext, TransferInput, TransferKind, TransferProvenance, TransferRange,
    },
};
use top_time::{DomainTimebase, Epoch};

// Only MD instants enter this timebase. No CD clock conversion is used.
const CLOCK: DomainTimebase = DomainTimebase::new(Epoch::NTSC_CD);
const VDP: ProducerId = ProducerId(7);
const PRODUCERS: [ProducerDescriptor; 7] = [
    SOURCES[0],
    SOURCES[1],
    SOURCES[2],
    SOURCES[3],
    ProducerDescriptor {
        id: ProducerId(5),
        name: "Master SH-2 DMAC",
        kind: ProducerKind::Dma,
        source: None,
        ..SOURCES[2]
    },
    ProducerDescriptor {
        id: ProducerId(6),
        name: "Slave SH-2 DMAC",
        kind: ProducerKind::Dma,
        source: None,
        ..SOURCES[3]
    },
    ProducerDescriptor {
        id: VDP,
        name: "32X VDP",
        kind: ProducerKind::Device,
        source: None,
        ..SOURCES[2]
    },
];
const STORES: [StoreDescriptor; 6] = [
    StoreDescriptor {
        id: SDRAM,
        name: "32X SDRAM",
        byte_len: 0x4_0000,
    },
    StoreDescriptor {
        id: PAGE[0],
        name: "Framebuffer 0",
        byte_len: 0x2_0000,
    },
    StoreDescriptor {
        id: PAGE[1],
        name: "Framebuffer 1",
        byte_len: 0x2_0000,
    },
    StoreDescriptor {
        id: PALETTE,
        name: "32X palette",
        byte_len: 512,
    },
    StoreDescriptor {
        id: FIFO,
        name: "DREQ0 FIFO",
        byte_len: 16,
    },
    StoreDescriptor {
        id: COMM,
        name: "32X COMM",
        byte_len: 16,
    },
];
const PLANES: [EvidencePlane; 34] = {
    let mut planes = [EvidencePlane {
        producer: ProducerId(0),
        store: FIFO,
    }; 34];
    let mut i = 0;
    let mut n = 0;
    while i < PRODUCERS.len() {
        let mut j = 0;
        while j < STORES.len() {
            let visible = if PRODUCERS[i].id.0 == VDP.0 {
                j == 1 || j == 2
            } else {
                !(j == 0 && i < 2 || j == 4 && (i == 2 || i == 3))
            };
            if visible {
                planes[n] = EvidencePlane {
                    producer: PRODUCERS[i].id,
                    store: STORES[j].id,
                };
                n += 1;
            }
            j += 1;
        }
        i += 1;
    }
    assert!(n == planes.len());
    planes
};

const LIMIT: usize = 256;
// A live clear can retain a full peer suffix plus the four inherited drains.
const JOURNAL: usize = LIMIT + 4;
// Two four-byte DMA writers, four CPU stores, a page drain and a wrapping fill.
const PER_TICK: usize = 16;
const _: () = assert!(
    ProvenanceRecorder::MAX_PAYLOAD_BYTES
        - (ProvenanceRecorder::MAX_PASS_TRANSFERS - PER_TICK) * size_of::<TransferInput>()
        + size_of::<Log>()
        + JOURNAL * size_of::<Entry>()
        + MAX_PROVENANCE_RECORDS * (size_of::<Detail>() + size_of::<MdMarsDrain>())
        + 4 * size_of::<Buffered>()
        + 3 * size_of::<Mark>()
        <= MAX_PROVENANCE_BYTES
);

#[derive(Clone, Copy)]
struct Strobe {
    beat: Beat,
    pc: Option<u32>,
    order: u64,
    last_drop: u64,
}

#[derive(Clone, Copy)]
struct PageWrite {
    at: u64,
    order: u64,
    store: StoreId,
    start: u32,
    len: u16,
    data: u16,
}

impl PageWrite {
    // Inherited buffer entries drain before bus accesses at the same tick.
    // Order zero is reserved for them. Observed strobes start at one.
    fn inherited(w: top_core::S32xBufferedView) -> Option<Self> {
        let [hi, lo] = w.data.to_be_bytes();
        let base = w.offset & 0x1_ffff;
        let (start, len, data) = if w.byte {
            (base, 1, u16::from(lo))
        } else if w.offset < 0x2_0000 || hi != 0 && lo != 0 {
            (base, 2, w.data)
        } else if hi != 0 {
            (base, 1, u16::from(hi))
        } else {
            (base + 1, 1, u16::from(lo))
        };
        (len == 2 || data != 0).then_some(Self {
            at: w.at,
            order: 0,
            store: PAGE[usize::from(w.page)],
            start,
            len,
            data,
        })
    }
}

/// Framebuffer writes that wait in the 32X VDP, oldest first.
pub(super) fn buffered(
    queue: [Option<top_core::S32xBufferedView>; 4],
) -> Vec<crate::debug::md_chains::Buffered> {
    queue
        .into_iter()
        .flatten()
        .filter_map(PageWrite::inherited)
        .map(|write| crate::debug::md_chains::Buffered {
            at: write.at,
            store: write.store,
            start: write.start,
            bytes: write.len,
        })
        .collect()
}

enum Entry {
    Bus(Strobe),
    Page(PageWrite),
}

impl Entry {
    fn key(&self) -> (u64, u64) {
        match self {
            Self::Bus(row) => (row.beat.at, row.order),
            Self::Page(row) => (row.at, row.order),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Mark {
    len: usize,
    order: u64,
    // Kept across cuts even after the loss counters have been published.
    last_drop: u64,
    pc: [Option<u32>; 5],
    loss: TraceLoss,
}

#[derive(Clone, Copy)]
struct Sample {
    beat: Beat,
    before: Option<u64>,
    order: u64,
    last_drop: u64,
}

#[derive(Clone, Copy)]
struct Detail {
    order: u64,
    store: StoreId,
    start: u32,
    len: u16,
    sampled: Option<u64>,
    unit: Option<top_core::observe::MarsDmaUnit>,
    data: u32,
}

impl Detail {
    fn covers(&self, store: StoreId, offset: u32) -> bool {
        self.store == store && offset.wrapping_sub(self.start) < u32::from(self.len)
    }
}

type Reads = [Option<Sample>; 2];

struct Buffered {
    row: Strobe,
    reads: Reads,
}

struct History {
    buffered: VecDeque<Buffered>,
    // Chip, request sequence modulo four, first/second word strobe.
    samples: [[Reads; 4]; 2],
    details: VecDeque<Detail>,
    drains: VecDeque<MdMarsDrain>,
    drains_evicted: u64,
    evicted_sdram_order: u64,
    capacity: usize,
}

fn producer(master: u8) -> ProducerId {
    match master {
        0 | 1 => SOURCES[usize::from(master)].id,
        _ => ProducerId(u16::from(master)),
    }
}

fn range(beat: &Beat, lane: u8, len: u8) -> TransferRange {
    let start = u64::from(beat.offset) + u64::from(lane);
    TransferRange {
        span: PhysicalSpan {
            store: beat.store,
            start,
            end: start + u64::from(len),
        },
        generation: None,
        logical: Some(u64::from(beat.address) + u64::from(lane)),
    }
}

// Position within the original aligned request, independent of address mode.
fn position(beat: &Beat) -> u8 {
    if beat.unit.is_some_and(|unit| unit.control & 0x800 != 0) {
        beat.address.to_le_bytes()[0] & 3
    } else {
        0
    }
}

impl History {
    fn sample(&mut self, row: &Strobe, before: u64) {
        let beat = row.beat;
        if beat.store == FIFO {
            if self.drains.len() == self.capacity {
                self.drains.pop_front();
                self.drains_evicted = self.drains_evicted.saturating_add(1);
            }
            self.drains.push_back(MdMarsDrain {
                edge: beat.at,
                producer: producer(beat.master),
                channel: beat.unit.map(|u| u.channel),
                offset: beat.offset.to_le_bytes()[0],
                word: u16::try_from(beat.data).expect("FIFO word"),
            });
        }
        if beat.unit.is_some() {
            let pair = &mut self.samples[usize::from(beat.master - 5)][beat.seq as usize & 3];
            pair[usize::from(position(&beat) / 2)] = Some(Sample {
                beat,
                before: Some(before),
                order: row.order,
                last_drop: row.last_drop,
            });
        }
    }

    fn reads(&self, beat: &Beat) -> Reads {
        let Some(unit) = beat.unit else {
            return [None; 2];
        };
        let distance = if unit.control & 0xc00 == 0xc00 { 4 } else { 1 };
        let seq = beat.seq.wrapping_sub(distance);
        self.samples[usize::from(beat.master - 5)][seq as usize & 3]
            .map(|s| s.filter(|r| r.beat.seq == seq && r.beat.unit == beat.unit))
    }

    // Find the last writer actually applied before this byte was read.
    // The detail ring mirrors published sequences, including this tick's
    // staged prefix. A peer can also have applied a still-unpublished write.
    // A chain cannot point forward, so exclude all older writers in that case.
    fn sdram_limit(
        &self,
        sample: &Sample,
        offset: u32,
        next: u64,
        pending: &[Entry],
    ) -> Option<u64> {
        let mut order = 0;
        let mut limit = 0;
        for (index, detail) in self.details.iter().rev().enumerate() {
            if detail.order < sample.order && detail.order > order && detail.covers(SDRAM, offset) {
                order = detail.order;
                limit = next - index as u64;
            }
        }
        if pending.iter().any(|entry| {
            let Entry::Bus(row) = entry else { return false };
            let beat = &row.beat;
            row.order > order
                && row.order < sample.order
                && beat.store == SDRAM
                && beat.write
                && offset.wrapping_sub(beat.offset) < beat.size as u32
        }) {
            return None;
        }
        // A lost, later-applied peer may have superseded a retained
        // writer. Without that evidence it is unsafe to name the older one.
        if order <= self.evicted_sdram_order.max(sample.last_drop) {
            return Some(0);
        }
        Some(limit)
    }

    fn source(&self, reads: &Reads, pos: u8, next: u64, pending: &[Entry]) -> Option<(Sample, u8)> {
        reads.iter().flatten().find_map(|sample| {
            let mut sample = *sample;
            let read = sample.beat;
            let index = pos.checked_sub(position(&read))?;
            if read.lanes & (1 << index) == 0 {
                return None;
            }
            let offset = read.offset + u32::from(index);
            if read.store == SDRAM {
                sample.before = self.sdram_limit(&sample, offset, next, pending);
            } else if sample.last_drop != 0 {
                // Board samples use commit order, including delayed page drains.
                // Only a writer observed after the loss can restore attribution.
                let before = sample.before.expect("board sample");
                let writer = self.details.iter().rev().enumerate().find(|(i, detail)| {
                    next - *i as u64 <= before && detail.covers(read.store, offset)
                });
                if writer.is_none_or(|(_, detail)| detail.order <= sample.last_drop) {
                    sample.before = Some(0);
                }
            }
            Some((sample, index))
        })
    }

    fn detail(&mut self, detail: Detail) {
        if self.details.len() == self.capacity {
            let old = self.details.pop_front().expect("full history");
            if old.store == SDRAM {
                self.evicted_sdram_order = self.evicted_sdram_order.max(old.order);
            }
        }
        self.details.push_back(detail);
    }

    fn page(&mut self, pass: &mut ProvenancePass<'_, '_, DomainTimebase>, row: &PageWrite) {
        let kind = if row.order == 0 {
            pass.note_gap();
            TransferKind::Unknown
        } else {
            TransferKind::DmaFill
        };
        let start = u64::from(row.start);
        pass.observe(TransferInput {
            at: Time::md(row.at),
            producer: VDP,
            kind,
            source: None,
            destination: TransferRange {
                span: PhysicalSpan {
                    store: row.store,
                    start,
                    end: start + u64::from(row.len),
                },
                generation: None,
                logical: None,
            },
            context: TransferContext::default(),
        })
        .expect("physical VDP write");
        self.detail(Detail {
            order: row.order,
            store: row.store,
            start: row.start,
            len: row.len,
            sampled: None,
            unit: None,
            data: u32::from(row.data),
        });
    }

    fn write(
        &mut self,
        pass: &mut ProvenancePass<'_, '_, DomainTimebase>,
        row: &Strobe,
        reads: &Reads,
        next_seq: u64,
        pending: &[Entry],
    ) -> u64 {
        let beat = &row.beat;
        let dma = beat.master >= 5;
        let mut count = 0;
        let mut lanes = beat.lanes;
        while lanes != 0 {
            let lane = u8::try_from(lanes.trailing_zeros()).expect("four lanes");
            let seq = next_seq + count;
            let source = self.source(reads, position(beat) + lane, seq, pending);
            let mut len = 1;
            while lanes & (1 << (lane + len)) != 0 {
                let next = self.source(reads, position(beat) + lane + len, seq, pending);
                if source.map(|(s, i)| (s.order, s.before, i + len))
                    != next.map(|(s, i)| (s.order, s.before, i))
                {
                    break;
                }
                len += 1;
            }
            lanes &= !(((1 << len) - 1) << lane);
            if dma && source.is_none_or(|(s, _)| s.before.is_none()) {
                pass.note_gap();
            }
            pass.observe(TransferInput {
                at: Time::md(beat.commit),
                producer: producer(beat.master),
                kind: if dma {
                    TransferKind::DmaCopy
                } else {
                    TransferKind::CpuWrite
                },
                source: source.map(|(s, i)| range(&s.beat, i, len)),
                destination: range(beat, lane, len),
                context: TransferContext {
                    channel: beat.unit.map(|u| u32::from(u.channel)),
                    source_before_seq: source.map(|(s, _)| s.before.unwrap_or(0)),
                    pc: row.pc.map(u64::from),
                    ..TransferContext::default()
                },
            })
            .expect("physical 32X writer");
            self.detail(Detail {
                order: row.order,
                store: beat.store,
                start: beat.offset + u32::from(lane),
                len: u16::from(len),
                sampled: source.map(|(s, _)| s.beat.at),
                unit: beat.unit,
                data: (beat.data >> (8 * (beat.size as u8 - lane - len)))
                    & (u32::MAX >> (8 * (4 - len))),
            });
            count += 1;
        }
        count
    }
}

pub(super) struct Log {
    recorder: ProvenanceRecorder<'static>,
    history: History,
    rows: Vec<Entry>,
    cursor: Mark,
    needs_queue: bool,
}

impl Log {
    fn new(segment: u64, cut: Time, config: ProvenanceConfig) -> Result<Self, DebugError> {
        let view = EvidenceView::new(&PRODUCERS, &STORES, &PLANES, &[], 0)?;
        let recorder = ProvenanceRecorder::with_pass_limit(
            view,
            ContinuitySegment(segment),
            cut,
            config,
            PER_TICK,
        )?;
        Ok(Self {
            recorder,
            needs_queue: true,
            rows: Vec::with_capacity(JOURNAL),
            cursor: Mark::default(),
            history: History {
                buffered: VecDeque::with_capacity(4),
                samples: [[[None; 2]; 4]; 2],
                capacity: config.capacity,
                details: VecDeque::with_capacity(config.capacity),
                drains: VecDeque::with_capacity(config.capacity),
                drains_evicted: 0,
                evicted_sdram_order: 0,
            },
        })
    }

    pub(super) fn pc(&mut self, master: u8, pc: u32) {
        if let Some(slot) = self.cursor.pc.get_mut(usize::from(master)) {
            *slot = Some(pc);
        }
    }

    fn reserve(&mut self, at: u64, slots: usize) -> bool {
        // A dropped peer effect can precede a read with an earlier tick.
        // Stamp each receipt with the last loss in application order.
        self.cursor.order += 1;
        if self.rows.len() + slots > LIMIT {
            self.cursor.last_drop = self.cursor.order;
            self.cursor.loss.last = self.cursor.loss.last.max(at);
            self.cursor.loss.count = self.cursor.loss.count.saturating_add(1);
            return false;
        }
        true
    }

    pub(super) fn fill(&mut self, fill: MarsFill) {
        let words = u16::try_from(fill.words).expect("at most 256 fill words");
        let first = words.min(256 - (fill.start & 255));
        if !self.reserve(fill.at, 1 + usize::from(first != words)) {
            return;
        }
        let order = self.cursor.order;
        self.cursor.order += u64::from(first != words);
        for (start, count, ordinal) in [
            (fill.start, first, order),
            (fill.start & 0xff00, words - first, self.cursor.order),
        ] {
            if count != 0 {
                self.rows.push(Entry::Page(PageWrite {
                    at: fill.at,
                    order: ordinal,
                    store: PAGE[usize::from(fill.page)],
                    start: u32::from(start) * 2,
                    len: count * 2,
                    data: fill.data,
                }));
            }
        }
    }

    pub(super) fn observe(&mut self, beat: Beat) {
        if !self.reserve(beat.at, 1) {
            return;
        }
        let pc = self
            .cursor
            .pc
            .get(usize::from(beat.master))
            .copied()
            .flatten();
        self.rows.push(Entry::Bus(Strobe {
            beat,
            pc,
            order: self.cursor.order,
            last_drop: self.cursor.last_drop,
        }));
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            len: self.rows.len(),
            ..self.cursor
        }
    }

    pub(super) fn rewind(&mut self, mark: Mark) {
        self.rows.truncate(mark.len);
        self.cursor = mark;
    }

    fn commit(&mut self, cut: Time) {
        // The resolver already applies board ties in hardware order.
        self.rows.sort_unstable_by_key(Entry::key);
        let mut count = 0;
        loop {
            let drain = self
                .history
                .buffered
                .front()
                .map_or(u64::MAX, |b| b.row.beat.commit);
            let edge = self.rows.get(count).map_or(drain, |r| r.key().0.min(drain));
            if edge >= cut.edge {
                break;
            }
            let mut before = self.recorder.counters().total_recorded;
            let from = self.recorder.cut();
            let mut pass = self.recorder.begin(from, &CLOCK).expect("retained cut");
            // devices::advance drains before the next bus sample on this tick.
            if drain == edge {
                let b = self.history.buffered.pop_front().expect("due page write");
                before = before.saturating_add(self.history.write(
                    &mut pass,
                    &b.row,
                    &b.reads,
                    before,
                    &self.rows[count..],
                ));
            }
            while let Some(entry) = self.rows.get(count).filter(|r| r.key().0 == edge) {
                let row = match entry {
                    Entry::Page(page) => {
                        self.history.page(&mut pass, page);
                        before = before.saturating_add(1);
                        count += 1;
                        continue;
                    }
                    Entry::Bus(row) => row,
                };
                if row.beat.write {
                    let reads = self.history.reads(&row.beat);
                    if row.beat.commit > edge {
                        self.history
                            .buffered
                            .push_back(Buffered { row: *row, reads });
                    } else {
                        before = before.saturating_add(self.history.write(
                            &mut pass,
                            row,
                            &reads,
                            before,
                            &self.rows[count + 1..],
                        ));
                    }
                } else {
                    self.history.sample(row, before);
                }
                count += 1;
            }
            pass.retain(Time::md(edge + 1)).expect("ordered strobes");
        }
        self.rows.drain(..count);
        let from = self.recorder.cut();
        let mut pass = self.recorder.begin(from, &CLOCK).expect("retained cut");
        let dropped = if self.cursor.loss.count != 0 && self.cursor.loss.last < cut.edge {
            pass.note_gap();
            core::mem::take(&mut self.cursor.loss).count
        } else {
            0
        };
        pass.retain_journal(cut, &[], dropped)
            .expect("exclusive retained cut");
    }
}

impl<M: top_state::Stateful, const CD: bool> MarsDebugger<M, CD> {
    pub(crate) fn reset_dma(&mut self, cut: Time) {
        self.new_dma_segment(cut);
        if let Some(log) = self.dma.as_mut() {
            log.rows.clear();
            log.cursor = Mark::default();
        }
    }

    // Live clear keeps already-applied peer work beyond the public cut.
    // Rebuild inherited drains from the hardware queue on the next pass.
    fn clear_dma(&mut self, cut: Time) {
        self.new_dma_segment(cut);
        if let Some(log) = self.dma.as_mut() {
            log.rows.retain(|entry| entry.key().1 != 0);
        }
    }

    fn new_dma_segment(&mut self, cut: Time) {
        let Some(log) = self.dma.as_mut() else { return };
        let Some(next) = self.dma_segment.checked_add(1) else {
            self.dma = None;
            return;
        };
        self.dma_segment = next;
        log.recorder
            .discontinuity(ContinuitySegment(next), cut)
            .expect("fresh segment");
        log.history.samples = [[[None; 2]; 4]; 2];
        log.history.buffered.clear();
        log.history.details.clear();
        log.history.drains.clear();
        log.history.drains_evicted = 0;
        log.history.evicted_sdram_order = 0;
        log.needs_queue = true;
    }

    pub(crate) fn begin_dma(
        &mut self,
        cut: Time,
        phase: top_host_api::ExecutionPhase,
        queue: impl FnOnce() -> [Option<top_core::S32xBufferedView>; 4],
    ) {
        if phase != top_host_api::ExecutionPhase::Speculative {
            if self
                .dma
                .as_ref()
                .is_some_and(|log| log.recorder.cut() != cut)
            {
                self.reset_dma(cut);
            }
            if let Some(log) = self.dma.as_mut().filter(|log| log.needs_queue) {
                log.rows.extend(
                    queue()
                        .into_iter()
                        .flatten()
                        .filter_map(PageWrite::inherited)
                        .map(Entry::Page),
                );
                log.needs_queue = false;
            }
            self.exec.obs.dma = self.dma.take();
        }
    }

    pub(crate) fn commit_dma(&mut self, cut: Time) {
        if let Some(mut log) = self.exec.obs.dma.take() {
            log.commit(cut);
            self.dma = Some(log);
        }
    }
}

impl<const PEER: bool> NativeSession<S32xProfile<false, true, PEER>> {
    fn mars_log(&self) -> Result<&Log, DebugError> {
        self.admit_s32x_debug()?;
        self.staging
            .debugger
            .dma
            .as_deref()
            .ok_or(DebugError::Unavailable)
    }

    pub(super) fn mars_history(&self) -> Result<MdMarsProvenance, DebugError> {
        let view = TransferProvenance::view(self)?;
        let history = &self.mars_log()?.history;
        let records = view
            .records()
            .iter()
            .zip(&history.details)
            .map(|(transfer, detail)| MdMarsWriter {
                transfer: *transfer,
                sampled_at: detail.sampled.map(Time::md),
                control: detail.unit.map(|unit| unit.control),
                request: detail.unit.map(|unit| unit.request),
                data: detail.data,
            })
            .collect();
        Ok(MdMarsProvenance {
            segment: view.segment(),
            cut: view.cut(),
            counters: view.counters(),
            records,
            drains: history.drains.iter().copied().collect(),
            drains_evicted: history.drains_evicted,
        })
    }
}

impl<const PEER: bool> TransferProvenance for NativeSession<S32xProfile<false, true, PEER>> {
    fn config(&self) -> Option<ProvenanceConfig> {
        Some(self.mars_log().ok()?.recorder.config())
    }

    fn set_config(&mut self, config: Option<ProvenanceConfig>) -> Result<(), DebugError> {
        self.admit_s32x_debug()?;
        let cut = self.cut();
        let debug = &mut self.staging.debugger;
        if let Some(config) = config {
            let next = debug
                .dma_segment
                .checked_add(1)
                .ok_or(DebugError::Unavailable)?;
            debug.dma = Some(Box::new(Log::new(next, cut, config)?));
            debug.dma_segment = next;
        } else {
            debug.dma = None;
        }
        Ok(())
    }

    fn clear(&mut self) -> Result<(), DebugError> {
        TransferProvenance::view(self)?;
        self.staging.debugger.clear_dma(self.system.cut());
        self.mars_log().map(|_| ())
    }

    fn view(&self) -> Result<ProvenanceView<'_>, DebugError> {
        let recorder = &self.mars_log()?.recorder;
        if self.cut() != recorder.cut() {
            return Err(DebugError::Unavailable);
        }
        recorder.view()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::{Size, observe::MarsDmaUnit};

    fn log() -> Log {
        Log::new(1, Time::md(0), ProvenanceConfig::default()).unwrap()
    }

    fn push(at: u64) -> Beat {
        Beat {
            at,
            commit: at,
            master: 0,
            seq: 0,
            address: 0xa1_5112,
            store: FIFO,
            offset: 0,
            size: Size::Word,
            lanes: 3,
            write: true,
            data: 0x005a,
            unit: None,
        }
    }

    fn sdram_write(at: u64, data: u32) -> Beat {
        Beat {
            master: 3,
            store: SDRAM,
            address: 0x0600_0000,
            data,
            ..push(at)
        }
    }

    fn peer_read(at: u64, data: u32) -> Beat {
        Beat {
            master: 6,
            seq: 1,
            address: 0x2600_0000,
            write: false,
            unit: Some(MarsDmaUnit {
                channel: 1,
                control: 0x5601,
                request: 0,
            }),
            ..sdram_write(at, data)
        }
    }

    fn copy_to_palette(at: u64, data: u32) -> Beat {
        Beat {
            store: PALETTE,
            address: 0x2000_4200,
            seq: 2,
            write: true,
            ..peer_read(at, data)
        }
    }

    #[test]
    fn peer_read_follows_applied_sdram_write_across_ticks_and_cuts() {
        for write_at in [3, 4] {
            let mut log = log();
            log.observe(sdram_write(1, 0x1111));
            log.observe(sdram_write(write_at, 0x2222));
            log.observe(peer_read(3, 0x2222));
            log.commit(Time::md(4));
            // The leading write at tick four is still private at this cut.
            assert_eq!(
                log.recorder.records().len(),
                if write_at == 3 { 2 } else { 1 }
            );
            log.observe(copy_to_palette(5, 0x2222));
            log.commit(Time::md(6));
            let writer = log.recorder.records()[2];
            assert_eq!(writer.context.source_before_seq, Some(2));
            let chain = log
                .recorder
                .trace_chain(writer.destination.span, None, 3)
                .unwrap();
            assert_eq!(chain.hops[1].record.at, Time::md(write_at));
            assert_eq!(chain.hops[1].record.producer, ProducerId(3));
            assert!(!log.recorder.counters().has_loss());
        }
    }

    #[test]
    fn peer_read_excludes_overwrites_applied_after_the_sample() {
        for overwrite_at in [2, 3, 4] {
            let mut log = log();
            log.observe(sdram_write(1, 0x1111));
            log.observe(peer_read(3, 0x1111));
            log.observe(sdram_write(overwrite_at, 0x2222));
            log.observe(copy_to_palette(5, 0x1111));
            log.commit(Time::md(6));
            let writer = log.recorder.records()[2];
            assert_eq!(writer.context.source_before_seq, Some(1));
            let chain = log
                .recorder
                .trace_chain(writer.destination.span, None, 3)
                .unwrap();
            assert_eq!(chain.hops[1].record.seq, 0);
        }
    }

    #[test]
    fn mixed_sdram_word_tracks_each_byte_separately() {
        let mut log = log();
        log.observe(sdram_write(1, 0x1111));
        log.observe(Beat {
            size: Size::Byte,
            lanes: 1,
            ..sdram_write(4, 0x22)
        });
        log.observe(peer_read(3, 0x2211));
        log.observe(copy_to_palette(5, 0x2211));
        log.commit(Time::md(6));
        let records = log.recorder.records();
        assert_eq!(records.len(), 4);
        for (index, seq) in [(2, 1), (3, 0)] {
            let chain = log
                .recorder
                .trace_chain(records[index].destination.span, None, 3)
                .unwrap();
            assert_eq!(chain.hops[1].record.seq, seq);
        }
    }

    #[test]
    fn forward_peer_dependency_cannot_name_an_older_writer() {
        let mut log = log();
        log.observe(sdram_write(1, 0x1111));
        log.observe(sdram_write(5, 0x2222));
        log.observe(peer_read(3, 0x2222));
        log.observe(copy_to_palette(4, 0x2222));
        log.commit(Time::md(5));
        let writer = log.recorder.records()[1];
        assert_eq!(writer.context.source_before_seq, Some(0));
        assert_eq!(log.recorder.counters().gaps, 1);
        log.commit(Time::md(6));
        let chain = log
            .recorder
            .trace_chain(writer.destination.span, None, 3)
            .unwrap();
        assert_eq!(chain.hops.len(), 1);
        assert_eq!(
            chain.stop,
            top_host_api::provenance::ChainStopReason::TruncatedByLoss
        );
    }

    fn page_word(at: u64, offset: u32) -> Beat {
        Beat {
            address: 0x84_0000 + offset,
            store: PAGE[1],
            offset,
            data: 0x1111,
            ..push(at)
        }
    }

    fn copy_page(log: &mut Log, at: u64, offset: u32, data: u32) {
        log.observe(Beat {
            store: PAGE[1],
            address: 0x2400_0000 + offset,
            offset,
            ..peer_read(at, data)
        });
        log.observe(Beat {
            store: SDRAM,
            address: 0x0600_0000,
            ..copy_to_palette(at + 1, data)
        });
    }

    #[test]
    fn completed_and_replaced_fills_supersede_only_the_committed_words() {
        for (words, offset, expected) in [(4, 2, VDP), (2, 0, VDP), (2, 2, ProducerId(1))] {
            let mut log = log();
            log.observe(page_word(1, offset));
            let mark = log.mark();
            let fill = MarsFill {
                at: 2,
                page: true,
                start: 0xff,
                words,
                data: 0x2222,
            };
            log.fill(fill);
            log.rewind(mark);
            log.fill(fill);
            log.commit(Time::md(2));
            assert_eq!(log.recorder.records().len(), 1);
            copy_page(
                &mut log,
                3,
                offset,
                if expected == VDP { 0x2222 } else { 0x1111 },
            );
            log.commit(Time::md(5));
            let records = log.recorder.records();
            assert_eq!(records.len(), 4);
            assert_eq!(records[1].destination.span.start, 0x1fe);
            assert_eq!(records[2].destination.span.start, 0);
            assert_eq!(records[2].destination.span.end, (words - 1) * 2);
            assert_eq!(records[2].kind, TransferKind::DmaFill);
            let chain = log
                .recorder
                .trace_chain(records[3].destination.span, None, 3)
                .unwrap();
            assert_eq!(chain.hops[1].record.producer, expected);
            assert!(!log.recorder.counters().has_loss());
        }
    }

    #[test]
    fn inherited_drain_supersedes_only_the_md_byte_it_changes() {
        use top_host_api::ExecutionPhase::Retained;
        let mut debug = MarsDebugger::<top_core::S32xMachine> {
            dma: Some(Box::new(log())),
            dma_segment: 1,
            ..MarsDebugger::default()
        };
        let drain = top_core::S32xBufferedView {
            at: 2,
            page: true,
            offset: 0x2_0000,
            data: 0x0022,
            byte: false,
        };
        debug.begin_dma(Time::md(0), Retained, || [Some(drain), None, None, None]);
        let active = debug.exec.obs.dma.as_mut().unwrap();
        active.observe(page_word(1, 0));
        copy_page(active, 2, 0, 0x1122);
        debug.commit_dma(Time::md(4));
        let recorder = &debug.dma.as_ref().unwrap().recorder;
        assert_eq!(recorder.counters().gaps, 1);
        assert_eq!(recorder.records()[1].destination.span.start, 1);
        for (start, expected) in [(0, ProducerId(1)), (1, VDP)] {
            let span = PhysicalSpan {
                store: SDRAM,
                start,
                end: start + 1,
            };
            let chain = recorder.trace_chain(span, None, 3).unwrap();
            assert_eq!(chain.hops[1].record.producer, expected);
        }
    }

    #[test]
    fn live_clear_keeps_unpublished_peer_work_and_restore_discards_it() {
        for restore in [false, true] {
            let mut debug = MarsDebugger::<top_core::S32xMachine> {
                dma: Some(Box::new(log())),
                dma_segment: 1,
                ..MarsDebugger::default()
            };
            let active = debug.dma.as_mut().unwrap();
            active.observe(sdram_write(1, 0x1111));
            active.observe(sdram_write(4, 0x2222));
            active.observe(peer_read(3, 0x2222));
            active.commit(Time::md(3));
            assert_eq!(active.recorder.records().len(), 1);
            if restore {
                debug.reset_dma(Time::md(3));
            } else {
                debug.clear_dma(Time::md(3));
            }
            let active = debug.dma.as_mut().unwrap();
            assert!(active.recorder.records().is_empty());
            assert_eq!(active.recorder.segment(), ContinuitySegment(2));
            active.observe(copy_to_palette(5, 0x2222));
            active.commit(Time::md(6));
            let records = active.recorder.records();
            if restore {
                assert_eq!(records.len(), 1);
                assert!(records[0].source.is_none());
                assert_eq!(active.recorder.counters().gaps, 1);
            } else {
                assert_eq!(records.len(), 2);
                assert_eq!(records[0].at, Time::md(4));
                assert_eq!(records[1].context.source_before_seq, Some(1));
                assert!(!active.recorder.counters().has_loss());
            }
        }
    }

    #[test]
    fn segment_boundary_counts_only_inherited_writes_that_have_drained() {
        use top_host_api::ExecutionPhase::Retained;
        let mut debug = MarsDebugger::<top_core::S32xMachine> {
            dma: Some(Box::new(log())),
            dma_segment: 1,
            ..MarsDebugger::default()
        };
        let queued = |at| top_core::S32xBufferedView {
            at,
            page: false,
            offset: 0,
            data: 0,
            byte: false,
        };
        debug.begin_dma(Time::md(0), Retained, || {
            [
                Some(queued(1)),
                Some(top_core::S32xBufferedView {
                    byte: true,
                    ..queued(2)
                }),
                Some(top_core::S32xBufferedView {
                    offset: 0x2_0000,
                    ..queued(3)
                }),
                None,
            ]
        });
        let active = debug.exec.obs.dma.as_mut().unwrap();
        active.observe(Beat {
            master: 3,
            store: PAGE[0],
            commit: 9,
            ..push(1)
        });
        debug.commit_dma(Time::md(4));
        let first = debug.dma.as_ref().unwrap();
        assert_eq!(first.recorder.counters().gaps, 1);
        assert_eq!(first.history.buffered.len(), 1);

        debug.reset_dma(Time::md(4));
        debug.begin_dma(Time::md(4), Retained, || {
            [9, 10, 11, 12].map(|at| Some(queued(at)))
        });
        debug.commit_dma(Time::md(9));
        assert_eq!(debug.dma.as_ref().unwrap().recorder.counters().gaps, 0);
        for (start, end, gaps) in [(9, 10, 1), (10, 13, 4), (13, 14, 4)] {
            debug.begin_dma(Time::md(start), Retained, || {
                panic!("duplicate queue snapshot")
            });
            debug.commit_dma(Time::md(end));
            let log = debug.dma.as_ref().unwrap();
            assert_eq!(log.recorder.records().len() as u64, gaps);
            assert!(
                log.recorder
                    .records()
                    .iter()
                    .all(|r| r.producer == VDP && r.kind == TransferKind::Unknown)
            );
            assert_eq!(log.recorder.counters().gaps, gaps);
        }
    }

    #[test]
    fn buffered_masked_lane_keeps_the_fifo_writer_at_sample_time() {
        let mut log = log();
        let unit = MarsDmaUnit {
            channel: 0,
            control: 0x44e1,
            request: 0,
        };
        log.pc(0, 0x200);
        log.observe(push(1));
        let pop = Beat {
            master: 5,
            seq: u32::MAX,
            address: 0x2000_4012,
            write: false,
            unit: Some(unit),
            ..push(2)
        };
        log.observe(pop);
        log.commit(Time::md(3));
        log.pc(0, 0x300);
        log.observe(Beat {
            data: 0xaabb,
            ..push(3)
        });
        log.observe(Beat {
            at: 4,
            commit: 39,
            seq: 0,
            address: 0x2402_0100,
            store: PAGE[1],
            offset: 0x100,
            write: true,
            lanes: 2,
            ..pop
        });
        log.commit(Time::md(39));
        assert_eq!(log.recorder.records().len(), 2);
        log.commit(Time::md(40));
        let writer = &log.recorder.records()[2];
        assert_eq!(writer.at, Time::md(39));
        assert_eq!(writer.destination.span.start, 0x101);
        assert_eq!(writer.source.unwrap().span.start, 1);
        assert_eq!(writer.context.source_before_seq, Some(1));
        let chain = log
            .recorder
            .trace_chain(writer.destination.span, None, 4)
            .unwrap();
        assert_eq!(chain.hops[1].record.context.pc, Some(0x200));
        assert_eq!(log.history.details[2].data, 0x5a);
    }

    #[test]
    fn deferred_overflow_blocks_pre_loss_writers_in_application_order() {
        for dropped_at in [258, 260] {
            let mut log = log();
            log.observe(sdram_write(1, 0x1111));
            fill_journal(&mut log, 2);
            log.observe(sdram_write(dropped_at, 0x2222));
            log.commit(Time::md(257));
            assert!(!log.recorder.counters().has_loss());

            // The peer overwrite can have a later tick than this read.
            log.observe(peer_read(259, 0x2222));
            log.observe(copy_to_palette(260, 0x2222));
            log.commit(Time::md(261));
            let copy = log.recorder.records()[1];
            assert_eq!(copy.context.source_before_seq, Some(0));
            let chain = log
                .recorder
                .trace_chain(copy.destination.span, None, 3)
                .unwrap();
            assert_eq!(chain.hops.len(), 1);
            assert_eq!(log.recorder.counters().gaps, 1);
            assert_eq!(log.recorder.counters().dropped, 1);
        }
    }

    fn fill_journal(log: &mut Log, start: u64) {
        // Reads on the other chip consume space without changing the source.
        for at in start..start + (LIMIT - log.rows.len()) as u64 {
            log.observe(Beat {
                master: 5,
                seq: u32::try_from(at).unwrap(),
                ..peer_read(at, 0)
            });
        }
    }

    #[test]
    fn pre_loss_sample_survives_publication_of_the_gap() {
        let mut log = log();
        log.observe(sdram_write(1, 0x1111));
        log.observe(peer_read(2, 0x1111));
        fill_journal(&mut log, 3);
        log.observe(sdram_write(258, 0x2222));
        log.commit(Time::md(259));
        log.observe(copy_to_palette(260, 0x1111));
        log.commit(Time::md(261));
        assert_eq!(log.recorder.records()[1].context.source_before_seq, Some(1));
        assert_eq!(log.recorder.counters().gaps, 1);
    }

    #[test]
    fn fifo_attribution_resumes_after_a_fresh_push() {
        let mut log = log();
        log.observe(push(1));
        fill_journal(&mut log, 2);
        log.observe(push(258));
        log.commit(Time::md(257));
        for at in [259, 262] {
            log.observe(Beat {
                store: FIFO,
                address: 0x2000_4012,
                ..peer_read(at, 0x5a)
            });
            log.observe(copy_to_palette(at + 1, 0x5a));
            log.observe(push(at + 2));
        }
        log.commit(Time::md(265));
        let records = log.recorder.records();
        assert_eq!(records[1].context.source_before_seq, Some(0));
        assert_eq!(records[3].context.source_before_seq, Some(3));
        assert_eq!(log.recorder.counters().gaps, 1);
    }

    #[test]
    fn two_pending_drops_bound_each_sample_independently() {
        let mut log = log();
        log.observe(sdram_write(1, 0x1111));
        fill_journal(&mut log, 2);
        log.observe(sdram_write(258, 0x2222));
        log.commit(Time::md(257));
        log.observe(peer_read(259, 0x2222));
        log.observe(copy_to_palette(260, 0x2222));
        log.observe(sdram_write(261, 0x3333));
        log.observe(peer_read(262, 0x3333));
        fill_journal(&mut log, 263);
        log.observe(sdram_write(515, 0x4444));
        log.commit(Time::md(515));
        assert_eq!(log.recorder.counters().dropped, 0);
        log.observe(copy_to_palette(515, 0x3333));
        log.observe(peer_read(516, 0x4444));
        log.observe(copy_to_palette(517, 0x4444));
        log.commit(Time::md(518));
        let records = log.recorder.records();
        assert_eq!(records[1].context.source_before_seq, Some(0));
        assert_eq!(records[3].context.source_before_seq, Some(3));
        assert_eq!(records[4].context.source_before_seq, Some(0));
        assert_eq!(log.recorder.counters().dropped, 2);
        assert_eq!(log.recorder.counters().gaps, 1);
    }

    #[test]
    fn discovery_and_equality_withdraw_strobes_and_losses() {
        let mut log = log();
        log.observe(push(1));
        let entry = log.mark();
        for at in 2..=LIMIT as u64 + 2 {
            log.observe(push(at));
        }
        assert_eq!(log.cursor.loss.count, 2);
        log.rewind(entry);
        assert_eq!(log.cursor.last_drop, 0);
        log.commit(Time::md(2));
        assert_eq!(log.recorder.records().len(), 1);
        assert!(!log.recorder.counters().has_loss());
        let mark = log.mark();
        log.observe(push(2));
        log.rewind(mark);
        for at in 2..=LIMIT as u64 + 2 {
            log.observe(push(at));
        }
        log.commit(Time::md(LIMIT as u64 + 2));
        assert_eq!(log.recorder.counters().dropped, 0);
        log.commit(Time::md(LIMIT as u64 + 3));
        let counters = log.recorder.counters();
        assert_eq!(counters.evicted, 1);
        assert_eq!(counters.dropped, 1);
        assert_eq!(counters.gaps, 1);
    }
}

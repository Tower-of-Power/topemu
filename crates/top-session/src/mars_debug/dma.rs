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
//!
//! References: `crates/top-sh7604/src/dma.rs:85-112,402-443,473-500`,
//! `crates/top-core/src/x32/map.rs:276-315`,
//! `crates/top-x32/src/dreq.rs:8-42,275-330`.

use super::{Box, MarsDebugger, NativeSession, TraceLoss, cdl::SOURCES};
use crate::debug::provenance::{ProvenancePass, ProvenanceRecorder};
use alloc::{collections::VecDeque, vec::Vec};
use top_core::{
    S32xProfile, Time,
    observe::{
        MarsTransfer as Beat,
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
const PRODUCERS: [ProducerDescriptor; 6] = [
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
const PLANES: [EvidencePlane; 32] = {
    let mut planes = [EvidencePlane {
        producer: ProducerId(0),
        store: FIFO,
    }; 32];
    let mut i = 0;
    let mut n = 0;
    while i < PRODUCERS.len() {
        let mut j = 0;
        while j < STORES.len() {
            if !(j == 0 && i < 2 || j == 4 && (i == 2 || i == 3)) {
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
// At most two fragments per master at one tick (a split long source).
const PER_TICK: usize = 16;
const _: () = assert!(
    ProvenanceRecorder::MAX_PAYLOAD_BYTES
        - (ProvenanceRecorder::MAX_PASS_TRANSFERS - PER_TICK) * size_of::<TransferInput>()
        + size_of::<Log>()
        + LIMIT * size_of::<Strobe>()
        + MAX_PROVENANCE_RECORDS * (size_of::<Detail>() + size_of::<MdMarsDrain>())
        + 4 * size_of::<Buffered>()
        + 3 * size_of::<Mark>()
        <= MAX_PROVENANCE_BYTES
);

#[derive(Clone, Copy)]
struct Strobe {
    beat: Beat,
    pc: Option<u32>,
    order: usize,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Mark {
    len: usize,
    pc: [Option<u32>; 5],
    loss: TraceLoss,
}

#[derive(Clone, Copy)]
struct Sample {
    beat: Beat,
    before: u64,
}

#[derive(Clone, Copy)]
struct Detail {
    sampled: Option<u64>,
    unit: Option<top_core::observe::MarsDmaUnit>,
    data: u32,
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
    fn sample(&mut self, beat: Beat, before: u64) {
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
            pair[usize::from(position(&beat) / 2)] = Some(Sample { beat, before });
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

    fn source(reads: &Reads, pos: u8) -> Option<(Sample, u8)> {
        reads.iter().flatten().find_map(|&sample| {
            let read = sample.beat;
            let index = pos.checked_sub(position(&read))?;
            (read.lanes & (1 << index) != 0).then_some((sample, index))
        })
    }

    fn write(
        &mut self,
        pass: &mut ProvenancePass<'_, '_, DomainTimebase>,
        row: &Strobe,
        reads: &Reads,
    ) -> u64 {
        let beat = &row.beat;
        let dma = beat.master >= 5;
        let mut count = 0;
        let mut lanes = beat.lanes;
        while lanes != 0 {
            let lane = u8::try_from(lanes.trailing_zeros()).expect("four lanes");
            let source = Self::source(reads, position(beat) + lane);
            let mut len = 1;
            while lanes & (1 << (lane + len)) != 0 {
                let next = Self::source(reads, position(beat) + lane + len);
                if source.map(|(s, i)| (s.beat.at, i + len)) != next.map(|(s, i)| (s.beat.at, i)) {
                    break;
                }
                len += 1;
            }
            lanes &= !(((1 << len) - 1) << lane);
            if dma && source.is_none() {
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
                    source_before_seq: source.map(|(s, _)| s.before),
                    pc: row.pc.map(u64::from),
                    ..TransferContext::default()
                },
            })
            .expect("physical 32X writer");
            if self.details.len() == self.capacity {
                self.details.pop_front();
            }
            self.details.push_back(Detail {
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
    rows: Vec<Strobe>,
    cursor: Mark,
    ranks: [u8; 7],
}

impl Log {
    fn new(
        segment: u64,
        cut: Time,
        config: ProvenanceConfig,
        ranks: [u8; 7],
    ) -> Result<Self, DebugError> {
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
            ranks,
            rows: Vec::with_capacity(LIMIT),
            cursor: Mark::default(),
            history: History {
                buffered: VecDeque::with_capacity(4),
                samples: [[[None; 2]; 4]; 2],
                capacity: config.capacity,
                details: VecDeque::with_capacity(config.capacity),
                drains: VecDeque::with_capacity(config.capacity),
                drains_evicted: 0,
            },
        })
    }

    pub(super) fn pc(&mut self, master: u8, pc: u32) {
        if let Some(slot) = self.cursor.pc.get_mut(usize::from(master)) {
            *slot = Some(pc);
        }
    }

    pub(super) fn observe(&mut self, beat: Beat) {
        if self.rows.len() == LIMIT {
            self.cursor.loss.last = self.cursor.loss.last.max(beat.at);
            self.cursor.loss.count = self.cursor.loss.count.saturating_add(1);
            return;
        }
        let pc = self
            .cursor
            .pc
            .get(usize::from(beat.master))
            .copied()
            .flatten();
        self.rows.push(Strobe {
            beat,
            pc,
            order: self.rows.len(),
        });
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
        self.rows.sort_unstable_by_key(|r| {
            let b = &r.beat;
            (b.at, b.write, self.ranks[usize::from(b.master)], r.order)
        });
        let mut count = 0;
        loop {
            let drain = self
                .history
                .buffered
                .front()
                .map_or(u64::MAX, |b| b.row.beat.commit);
            let edge = self.rows.get(count).map_or(drain, |r| r.beat.at.min(drain));
            if edge >= cut.edge {
                break;
            }
            let mut before = self.recorder.counters().total_recorded;
            let from = self.recorder.cut();
            let mut pass = self.recorder.begin(from, &CLOCK).expect("retained cut");
            // devices::advance drains before the next bus sample on this tick.
            if drain == edge {
                let b = self.history.buffered.pop_front().expect("due page write");
                before = before.saturating_add(self.history.write(&mut pass, &b.row, &b.reads));
            }
            while let Some(row) = self.rows.get(count).filter(|r| r.beat.at == edge) {
                if row.beat.write {
                    let reads = self.history.reads(&row.beat);
                    if row.beat.commit > edge {
                        self.history
                            .buffered
                            .push_back(Buffered { row: *row, reads });
                    } else {
                        before = before.saturating_add(self.history.write(&mut pass, row, &reads));
                    }
                } else {
                    self.history.sample(row.beat, before);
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
            self.history.samples = [[[None; 2]; 4]; 2];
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
        let Some(log) = self.dma.as_mut() else { return };
        let Some(next) = self.dma_segment.checked_add(1) else {
            self.dma = None;
            return;
        };
        self.dma_segment = next;
        log.recorder
            .discontinuity(ContinuitySegment(next), cut)
            .expect("fresh segment");
        log.rows.clear();
        log.cursor = Mark::default();
        log.history.samples = [[[None; 2]; 4]; 2];
        log.history.buffered.clear();
        log.history.details.clear();
        log.history.drains.clear();
        log.history.drains_evicted = 0;
    }

    pub(crate) fn begin_dma(&mut self, cut: Time, phase: top_host_api::ExecutionPhase) {
        if phase != top_host_api::ExecutionPhase::Speculative {
            if self
                .dma
                .as_ref()
                .is_some_and(|log| log.recorder.cut() != cut)
            {
                self.reset_dma(cut);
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
            let ranks = [0, 1, 2, 3, 4, 5, 6].map(|master| self.system.debug_mars_rank(master));
            debug.dma = Some(Box::new(Log::new(next, cut, config, ranks)?));
            debug.dma_segment = next;
        } else {
            debug.dma = None;
        }
        Ok(())
    }

    fn clear(&mut self) -> Result<(), DebugError> {
        self.mars_log()?;
        self.staging.debugger.reset_dma(self.system.cut());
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
        Log::new(
            1,
            Time::md(0),
            ProvenanceConfig::default(),
            [0, 1, 2, 3, 4, 5, 6],
        )
        .unwrap()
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
    fn discovery_and_equality_withdraw_strobes_and_losses() {
        let mut log = log();
        log.observe(push(1));
        let entry = log.mark();
        for at in 2..=LIMIT as u64 + 2 {
            log.observe(push(at));
        }
        assert_eq!(log.cursor.loss.count, 2);
        log.rewind(entry);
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

// SPDX-License-Identifier: MPL-2.0
//! Opt-in bus-contention / IRQ-latency telemetry for stand-alone MD (M4-2).
//! Host-only session metadata: never serialized, disabled by default, and
//! retained strictly from retained passes after any provisional discovery
//! or tie-check rewinds (the `dma_fifo` pattern). Speculative or rewound
//! passes never duplicate waits, IRQ records, or totals.

use super::{M68K, Z80};
use alloc::{collections::VecDeque, vec::Vec};
use core::cell::RefCell;
use top_core::{
    Apply, BusIrqEvent, BusWaitCategory, Event, Flow, IrqSource as CoreIrqSource, Observer,
    ProbeEvent, Rewind, Time,
};
use top_host_api::{
    BusContentionTotals, BusIrqSnapshot, BusIrqView, BusWaitEvent, IrqLatencyRecord, IrqSource,
    MAX_BUS_WAIT_EVENTS, MAX_IRQ_RECORDS, PendingIrq, SourceId, WaitCategory,
};

#[derive(Clone, Default)]
struct LiveState {
    pending: [Option<PendingIrq>; 4],
    dma_hold_since: Option<Time>,
    /// Most recent completed DMA hold `(start_edge, end_edge)` so a 68000
    /// cycle posted during the hold and granted on/after release still
    /// attributes its wait to `WaitCategory::DmaHold`.
    last_dma_hold: Option<(u64, u64)>,
    busreq_since: Option<Time>,
}

pub(super) struct Pass {
    live: LiveState,
    totals: BusContentionTotals,
    waits: Vec<BusWaitEvent>,
    irqs: Vec<IrqLatencyRecord>,
}

fn source_index(source: IrqSource) -> usize {
    match source {
        IrqSource::M68kVint => 0,
        IrqSource::M68kHint => 1,
        IrqSource::M68kExt => 2,
        IrqSource::Z80Int => 3,
    }
}

fn host_source(source: CoreIrqSource) -> IrqSource {
    match source {
        CoreIrqSource::M68kVint => IrqSource::M68kVint,
        CoreIrqSource::M68kHint => IrqSource::M68kHint,
        CoreIrqSource::M68kExt => IrqSource::M68kExt,
        CoreIrqSource::Z80Int => IrqSource::Z80Int,
    }
}

fn host_category(category: BusWaitCategory) -> WaitCategory {
    match category {
        BusWaitCategory::DmaHold => WaitCategory::DmaHold,
        BusWaitCategory::Z80Bank => WaitCategory::Z80Bank,
        BusWaitCategory::BusReq => WaitCategory::BusReq,
        BusWaitCategory::VdpFifo => WaitCategory::VdpFifo,
        BusWaitCategory::Refresh => WaitCategory::Refresh,
        BusWaitCategory::Arbitration => WaitCategory::Arbitration,
    }
}

impl Pass {
    fn record(&mut self, event: BusIrqEvent) {
        match event {
            BusIrqEvent::Wait { .. }
            | BusIrqEvent::BankStolen { .. }
            | BusIrqEvent::DmaHold { .. }
            | BusIrqEvent::BusReq { .. } => self.record_wait_or_hold(event),
            BusIrqEvent::IrqAssert { .. }
            | BusIrqEvent::IrqAck { .. }
            | BusIrqEvent::IrqDeassert { .. } => self.record_irq(event),
        }
    }

    fn record_wait_or_hold(&mut self, event: BusIrqEvent) {
        match event {
            BusIrqEvent::Wait {
                master,
                category,
                ticks,
                request,
                grant,
                at,
            } => {
                let source: SourceId = match master {
                    0 => M68K,
                    1 => Z80,
                    _ => return,
                };
                let category = host_category(category);
                let breakdown = if master == 0 {
                    &mut self.totals.m68k
                } else {
                    &mut self.totals.z80
                };
                let mut record = |category, request_edge, grant_edge, wait_ticks| {
                    breakdown.add(category, wait_ticks);
                    self.waits.push(BusWaitEvent {
                        source,
                        category,
                        wait_ticks,
                        request_edge,
                        grant_edge,
                        at,
                    });
                };
                // A main-bus grant can span arbitration both before and after a hold.
                let on_main = matches!(
                    (master, category),
                    (0, WaitCategory::Arbitration | WaitCategory::BusReq)
                        | (1, WaitCategory::Z80Bank)
                );
                if on_main
                    && let Some((start, end)) = self
                        .live
                        .dma_hold_since
                        .map(|s| (s.edge, grant))
                        .or(self.live.last_dma_hold)
                {
                    let lo = request.max(start);
                    let hi = grant.min(end);
                    if lo < hi {
                        if request < lo {
                            record(category, request, lo, lo - request);
                        }
                        record(WaitCategory::DmaHold, lo, hi, hi - lo);
                        if hi < grant {
                            record(category, hi, grant, grant - hi);
                        }
                        return;
                    }
                }
                record(category, request, grant, ticks);
            }
            BusIrqEvent::BankStolen { ticks, at } => {
                // Bank-stolen clocks delay 68000 execution and are totaled
                // separately from per-master Z80Bank grant delays
                // (`BusContentionTotals::bank_stolen_ticks`).
                self.totals.bank_stolen_ticks = self.totals.bank_stolen_ticks.saturating_add(ticks);
                self.totals.bank_stolen_count = self.totals.bank_stolen_count.saturating_add(1);
                self.waits.push(BusWaitEvent {
                    source: M68K,
                    category: WaitCategory::Z80Bank,
                    wait_ticks: ticks,
                    request_edge: at.edge.saturating_sub(ticks),
                    grant_edge: at.edge,
                    at,
                });
            }
            BusIrqEvent::DmaHold { held, at } => {
                if held {
                    if self.live.dma_hold_since.is_none() {
                        self.live.dma_hold_since = Some(at);
                    }
                } else if let Some(start) = self.live.dma_hold_since.take() {
                    self.totals.dma_hold_count = self.totals.dma_hold_count.saturating_add(1);
                    self.live.last_dma_hold = Some((start.edge, at.edge));
                    self.totals.dma_hold_ticks = self
                        .totals
                        .dma_hold_ticks
                        .saturating_add(at.edge.saturating_sub(start.edge));
                }
            }
            BusIrqEvent::BusReq { asserted, at } => {
                if asserted {
                    if self.live.busreq_since.is_none() {
                        self.live.busreq_since = Some(at);
                    }
                } else if let Some(start) = self.live.busreq_since.take() {
                    self.totals.busreq_hold_count = self.totals.busreq_hold_count.saturating_add(1);
                    self.totals.busreq_hold_ticks = self
                        .totals
                        .busreq_hold_ticks
                        .saturating_add(at.edge.saturating_sub(start.edge));
                }
            }
            _ => unreachable!(),
        }
    }

    fn record_irq(&mut self, event: BusIrqEvent) {
        match event {
            BusIrqEvent::IrqAssert {
                source,
                level,
                masked,
                at,
            } => {
                let source = host_source(source);
                let slot = &mut self.live.pending[source_index(source)];
                if slot.is_none() {
                    *slot = Some(PendingIrq {
                        source,
                        level,
                        asserted_at: at,
                        masked,
                    });
                    self.totals.irqs_asserted = self.totals.irqs_asserted.saturating_add(1);
                    if masked {
                        self.totals.irqs_masked = self.totals.irqs_masked.saturating_add(1);
                    }
                }
            }
            BusIrqEvent::IrqAck { source, level, at } => {
                let source = host_source(source);
                let slot = &mut self.live.pending[source_index(source)];
                let pending = slot.take();
                self.totals.irqs_acknowledged = self.totals.irqs_acknowledged.saturating_add(1);
                let (asserted_at, masked, latency) = match pending {
                    Some(p) => (
                        p.asserted_at,
                        p.masked,
                        Some(at.edge.saturating_sub(p.asserted_at.edge)),
                    ),
                    // Acknowledgement without a sampled assertion (the line
                    // predates tracking or rose and was taken between
                    // entries): latency is unknown.
                    None => (at, false, None),
                };
                self.irqs.push(IrqLatencyRecord {
                    seq: 0,
                    source,
                    level,
                    asserted_at,
                    ended_at: Some(at),
                    latency_ticks: latency,
                    acknowledged: true,
                    masked,
                });
            }
            BusIrqEvent::IrqDeassert { source, level, at } => {
                let _ = level;
                let source = host_source(source);
                let slot = &mut self.live.pending[source_index(source)];
                if let Some(p) = slot.take() {
                    self.totals.irqs_missed = self.totals.irqs_missed.saturating_add(1);
                    self.irqs.push(IrqLatencyRecord {
                        seq: 0,
                        source,
                        level: p.level,
                        asserted_at: p.asserted_at,
                        ended_at: Some(at),
                        latency_ticks: Some(at.edge.saturating_sub(p.asserted_at.edge)),
                        acknowledged: false,
                        masked: p.masked,
                    });
                }
            }
            _ => unreachable!(),
        }
    }
}

pub(super) struct BusIrqLog {
    epoch: u64,
    totals: BusContentionTotals,
    waits: VecDeque<BusWaitEvent>,
    irqs: VecDeque<IrqLatencyRecord>,
    dropped_waits: u64,
    dropped_irqs: u64,
    next_seq: u64,
    live: LiveState,
}

impl BusIrqLog {
    pub(super) fn new() -> Self {
        Self {
            epoch: 0,
            totals: BusContentionTotals::default(),
            waits: VecDeque::new(),
            irqs: VecDeque::new(),
            dropped_waits: 0,
            dropped_irqs: 0,
            next_seq: 0,
            live: LiveState::default(),
        }
    }

    /// Clear retained records and totals, bumping the epoch. Live pending
    /// state survives so an in-flight hold or assertion still closes.
    pub(super) fn clear(&mut self, new_epoch: u64) {
        self.epoch = new_epoch;
        self.totals = BusContentionTotals::default();
        self.waits.clear();
        self.irqs.clear();
        self.dropped_waits = 0;
        self.dropped_irqs = 0;
        self.next_seq = 0;
    }

    /// Timeline discontinuity (load/reset/rewind/integrity): records,
    /// totals, and live pending state all reset.
    pub(super) fn discontinuity(&mut self, new_epoch: u64) {
        self.clear(new_epoch);
        self.live = LiveState::default();
    }

    pub(super) fn forget_pending(&mut self) {
        self.live = LiveState::default();
    }

    pub(super) fn view(&self) -> BusIrqView {
        let mut pending: Vec<PendingIrq> = self.live.pending.into_iter().flatten().collect();
        pending.sort_by_key(|p| p.asserted_at.edge);
        BusIrqView {
            enabled: true,
            totals: self.totals,
            snapshot: BusIrqSnapshot {
                dma_held: self.live.dma_hold_since.is_some(),
                dma_hold_since: self.live.dma_hold_since,
                busreq_asserted: self.live.busreq_since.is_some(),
                busreq_since: self.live.busreq_since,
                pending_irqs: pending,
            },
            waits: self.waits.iter().copied().collect(),
            irqs: self.irqs.iter().copied().collect(),
            dropped_waits: self.dropped_waits,
            dropped_irqs: self.dropped_irqs,
            epoch: self.epoch,
        }
    }

    pub(super) fn begin(&mut self) -> Pass {
        Pass {
            live: self.live.clone(),
            totals: self.totals,
            waits: Vec::new(),
            irqs: Vec::new(),
        }
    }

    #[allow(clippy::unused_self)]
    pub(super) fn discard(&mut self, _pass: Pass) {}

    pub(super) fn retain(&mut self, pass: Pass) {
        self.live = pass.live;
        self.totals = pass.totals;
        for mut record in pass.irqs {
            record.seq = self.next_seq;
            self.next_seq = self.next_seq.wrapping_add(1);
            if self.irqs.len() >= MAX_IRQ_RECORDS {
                self.irqs.pop_front();
                self.dropped_irqs = self.dropped_irqs.saturating_add(1);
            }
            self.irqs.push_back(record);
        }
        for wait in pass.waits {
            if self.waits.len() >= MAX_BUS_WAIT_EVENTS {
                self.waits.pop_front();
                self.dropped_waits = self.dropped_waits.saturating_add(1);
            }
            self.waits.push_back(wait);
        }
    }
}

pub(super) struct BusIrqMark<M> {
    base: M,
    live: LiveState,
    totals: BusContentionTotals,
    waits_len: usize,
    irqs_len: usize,
}

pub(super) struct BusIrqObserver<'a, O> {
    base: &'a mut O,
    pass: RefCell<&'a mut Pass>,
}

impl<'a, O> BusIrqObserver<'a, O> {
    pub(super) fn new(base: &'a mut O, pass: &'a mut Pass) -> Self {
        Self {
            base,
            pass: pass.into(),
        }
    }
}

impl<O: Rewind> Rewind for BusIrqObserver<'_, O> {
    type Mark = BusIrqMark<O::Mark>;

    fn mark(&mut self) -> Self::Mark {
        let pass = self.pass.get_mut();
        BusIrqMark {
            base: self.base.mark(),
            live: pass.live.clone(),
            totals: pass.totals,
            waits_len: pass.waits.len(),
            irqs_len: pass.irqs.len(),
        }
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.base.rewind(&mark.base);
        let pass = self.pass.get_mut();
        pass.live = mark.live.clone();
        pass.totals = mark.totals;
        pass.waits.truncate(mark.waits_len);
        pass.irqs.truncate(mark.irqs_len);
    }
}

impl<O: Observer> Observer for BusIrqObserver<'_, O> {
    type Reason = O::Reason;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = O::BUS_PROBES;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const VDP_DMA_FIFO: bool = O::VDP_DMA_FIFO;
    const VDP_RASTER: bool = O::VDP_RASTER;
    fn wants_vdp_raster(&self) -> bool {
        self.base.wants_vdp_raster()
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.base.md_vdp_raster(event);
    }
    const BUS_IRQ_TELEMETRY: bool = true;
    const MD_RAM_WRITES: bool = O::MD_RAM_WRITES;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;
    const MD_EVENTS: bool = O::MD_EVENTS;
    const RULE_EVENTS: bool = O::RULE_EVENTS;

    fn md_bus_irq(&self, event: BusIrqEvent) {
        self.pass.borrow_mut().record(event);
        self.base.md_bus_irq(event);
    }

    fn wants_vdp_fifo(&self) -> bool {
        self.base.wants_vdp_fifo()
    }
    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.base.md_vdp_fifo(event);
    }

    fn md_ram_write(&mut self, write: top_core::MdRamWrite) {
        self.base.md_ram_write(write);
    }

    fn md_stack(&mut self, master: u8, event: top_core::observe::StackBoundary, bank: u16) {
        self.base.md_stack(master, event, bank);
    }

    fn md_finish(
        &mut self,
        from: Time,
        until: Time,
        stop: impl FnMut(u16, Time, u64, u16, Self::Reason),
    ) -> Time {
        self.base.md_finish(from, until, stop)
    }

    fn audio_stem(&mut self, stem: top_core::AudioStem, at: Time, level: [i16; 2]) {
        self.base.audio_stem(stem, at, level);
    }

    fn md_fact(&self, fact: top_core::observe::ObservationFact) {
        self.base.md_fact(fact);
    }

    fn md_announced_handler(&self, fact: &top_core::observe::ObservationFact) {
        self.base.md_announced_handler(fact);
    }

    fn md_instruction(&self, master: u8, start: top_core::observe::InstructionStart) {
        self.base.md_instruction(master, start);
    }

    fn md_bytes(&self, master: u8, addr: u32, bytes: &[u8]) {
        self.base.md_bytes(master, addr, bytes);
    }

    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.base.wants_pc_registers(master, pc)
    }

    fn md_registers(&mut self, regs: Option<top_core::observe::RegisterSample>) {
        self.base.md_registers(regs);
    }

    fn event(&mut self, master: u8, event: &Event) {
        self.base.event(master, event);
    }

    fn apply(&mut self, resource: u16, event: &Apply) {
        self.base.apply(resource, event);
    }

    fn reserve(&mut self, resource: u16, reservation: &top_core::Reservation) {
        self.base.reserve(resource, reservation);
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.base.probe(event, resumed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_probe::Mux;

    fn assert_irq(at: u64, masked: bool) -> BusIrqEvent {
        BusIrqEvent::IrqAssert {
            source: CoreIrqSource::M68kVint,
            level: 6,
            masked,
            at: Time::md(at),
        }
    }

    #[test]
    fn observer_rewind_rolls_back_totals_records_and_pending() {
        let mut log = BusIrqLog::new();
        let mut pass = log.begin();
        let mut mux = Mux::default();
        let mut observer = BusIrqObserver::new(&mut mux, &mut pass);
        observer.md_bus_irq(BusIrqEvent::Wait {
            master: 0,
            category: BusWaitCategory::Arbitration,
            ticks: 12,
            request: 0,
            grant: 12,
            at: Time::md(12),
        });
        observer.md_bus_irq(assert_irq(20, true));
        let mark = observer.mark();
        observer.md_bus_irq(BusIrqEvent::IrqAck {
            source: CoreIrqSource::M68kVint,
            level: 6,
            at: Time::md(50),
        });
        observer.md_bus_irq(BusIrqEvent::DmaHold {
            held: true,
            at: Time::md(60),
        });
        observer.rewind(&mark);
        log.retain(pass);
        let view = log.view();
        assert_eq!(view.totals.m68k.arbitration_ticks, 12);
        assert_eq!(view.totals.irqs_acknowledged, 0);
        assert_eq!(view.totals.dma_hold_count, 0);
        assert!(view.irqs.is_empty());
        assert_eq!(view.snapshot.pending_irqs.len(), 1);
        assert!(view.snapshot.pending_irqs[0].masked);
        assert!(!view.snapshot.dma_held);
    }

    #[test]
    fn arbitration_only_charges_the_overlap_with_a_dma_hold() {
        let mut log = BusIrqLog::new();
        let mut pass = log.begin();
        for (held, edge) in [(true, 20), (false, 40)] {
            pass.record(BusIrqEvent::DmaHold {
                held,
                at: Time::md(edge),
            });
        }
        for (master, category) in [
            (0, BusWaitCategory::Arbitration),
            (0, BusWaitCategory::BusReq),
            (1, BusWaitCategory::Z80Bank),
        ] {
            pass.record(BusIrqEvent::Wait {
                master,
                category,
                request: 10,
                grant: 45,
                ticks: 35,
                at: Time::md(45),
            });
        }
        log.retain(pass);
        let view = log.view();
        assert_eq!(view.totals.m68k.dma_hold_ticks, 40);
        assert_eq!(view.totals.m68k.arbitration_ticks, 15);
        assert_eq!(view.totals.m68k.busreq_ticks, 15);
        assert_eq!(view.totals.z80.dma_hold_ticks, 20);
        assert_eq!(view.totals.z80.z80_bank_ticks, 15);
        assert_eq!(view.waits.len(), 9);
        for event in view.waits {
            assert_eq!(event.grant_edge - event.request_edge, event.wait_ticks);
        }
    }

    #[test]
    fn missed_irq_and_hold_durations_finalize() {
        let mut log = BusIrqLog::new();
        let mut pass = log.begin();
        pass.record(BusIrqEvent::DmaHold {
            held: true,
            at: Time::md(10),
        });
        pass.record(assert_irq(20, false));
        pass.record(BusIrqEvent::IrqDeassert {
            source: CoreIrqSource::M68kVint,
            level: 6,
            at: Time::md(35),
        });
        pass.record(BusIrqEvent::DmaHold {
            held: false,
            at: Time::md(70),
        });
        log.retain(pass);
        let view = log.view();
        assert_eq!(view.totals.dma_hold_ticks, 60);
        assert_eq!(view.totals.irqs_missed, 1);
        assert_eq!(view.irqs.len(), 1);
        assert_eq!(view.irqs[0].latency_ticks, Some(15));
        assert!(!view.irqs[0].acknowledged);
        assert!(view.snapshot.pending_irqs.is_empty());
    }
}

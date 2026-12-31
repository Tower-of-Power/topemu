// SPDX-License-Identifier: MPL-2.0
//! Opt-in VDP DMA/FIFO telemetry and FIFO-provenance shadow for stand-alone
//! MD (M4-1). Host-only session metadata: never serialized, disabled by
//! default, and retained strictly from retained passes after any
//! provisional discovery or tie-check rewinds (the `trace`/`cdl` pattern).
//!
//! The shadow FIFO mirrors the hardware 4-entry ring: CPU data-port
//! enqueues push the issuing instruction's PC, bus-DMA beats push
//! `Dma { beat }`, and pops resolve the front origin. Entries that were
//! already queued when tracking started shadow as `Unknown`.

use super::{M68K, VDP, Z80};
use super::{md_chains, md_dma, writers::VdpCommit};
use alloc::{boxed::Box, collections::VecDeque, vec::Vec};
use core::cell::RefCell;
use top_core::{
    Apply, Event, Flow, Observer, ProbeEvent, Rewind, Time, VdpDmaKind, VdpFifoEvent, VdpSpace,
    observe::InputKind,
};
use top_host_api::{
    DmaDestSpace, DmaFifoView, DmaKind, DmaTransferRecord, FifoSnapshot, FifoWaitRecord,
    MAX_DMA_FIFO_TRANSFERS, MAX_DMA_FIFO_WAITS, SourceId, WriterOrigin,
};

const DMA_MASTER: u8 = 2;

#[derive(Clone, Copy)]
struct FifoOrigin {
    origin: WriterOrigin,
    source: SourceId,
}

#[derive(Clone)]
struct ActiveDma {
    kind: DmaKind,
    source_start: u32,
    dest_start: u32,
    dest_space: Option<DmaDestSpace>,
    length_beats: u32,
    beats_done: u64,
    next_beat: u64,
    bus_hold_ticks: u64,
    started_at: Time,
}

impl ActiveDma {
    fn record(&self, seq: u64, completed: bool, ended_at: Option<Time>) -> DmaTransferRecord {
        DmaTransferRecord {
            seq,
            kind: self.kind,
            source: self.source_start,
            dest_space: self.dest_space,
            dest_address: self.dest_start,
            length_beats: self.length_beats,
            beats_done: self.beats_done,
            completed,
            bus_hold_ticks: self.bus_hold_ticks,
            started_at: self.started_at,
            ended_at,
        }
    }
}

#[derive(Clone, Default)]
struct LiveState {
    history: Option<Box<md_dma::History>>,
    fifo: VecDeque<FifoOrigin>,
    pcs: [Option<u32>; 2],
    active: Option<ActiveDma>,
    hold_start: Option<Time>,
}

pub(super) struct Pass {
    track_writers: bool,
    view_enabled: bool,
    live: LiveState,
    chains: Option<Box<md_chains::Pass>>,
    commits: Vec<(VdpCommit, WriterOrigin, SourceId)>,
    waits: Vec<FifoWaitRecord>,
    finished: Vec<ActiveDma>,
    finished_ends: Vec<(bool, Option<Time>)>,
}

impl Pass {
    fn push_fifo(&mut self, origin: WriterOrigin, source: SourceId) {
        if self.live.fifo.len() >= 4 {
            self.live.fifo.pop_front();
        }
        self.live.fifo.push_back(FifoOrigin { origin, source });
    }

    #[allow(clippy::too_many_lines)] // One arm per event kind keeps application order obvious.
    fn record(&mut self, event: VdpFifoEvent) {
        if let Some(chains) = &mut self.chains {
            chains.vdp(event);
        }
        if let Some(history) = &mut self.live.history {
            history.observe(event, self.live.pcs, self.live.fifo.len());
        }
        match event {
            VdpFifoEvent::DmaSample { .. } | VdpFifoEvent::CopyRead { .. } => {}
            VdpFifoEvent::Enqueue { master, .. } => {
                if master == DMA_MASTER {
                    let beat = self.live.active.as_mut().map_or(0, |active| {
                        let beat = active.next_beat;
                        active.next_beat += 1;
                        active.beats_done += 1;
                        beat
                    });
                    self.push_fifo(WriterOrigin::Dma { beat }, VDP);
                } else {
                    let index = usize::from(master);
                    let pc = self.live.pcs.get(index).copied().flatten();
                    let mask = if master == 0 { 0xff_ffff } else { 0xffff };
                    let origin = pc.map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction {
                        pc: pc & mask,
                    });
                    let source = if master == 0 { M68K } else { Z80 };
                    self.push_fifo(origin, source);
                }
            }
            VdpFifoEvent::Pop {
                space,
                offset,
                lanes,
                value,
                entry_complete,
                at,
                ..
            } => {
                let origin = if entry_complete {
                    self.live.fifo.pop_front().unwrap_or(FifoOrigin {
                        origin: WriterOrigin::Unknown,
                        source: VDP,
                    })
                } else {
                    self.live.fifo.front().copied().unwrap_or(FifoOrigin {
                        origin: WriterOrigin::Unknown,
                        source: VDP,
                    })
                };
                if let Some(space) = space.filter(|_| self.track_writers) {
                    self.commits.push((
                        VdpCommit {
                            space,
                            offset,
                            lanes,
                            value,
                            at,
                        },
                        origin.origin,
                        origin.source,
                    ));
                }
            }
            VdpFifoEvent::DmaStart {
                kind,
                source,
                dest_space,
                dest_address,
                length_beats,
                at,
                ..
            } => {
                if let Some(previous) = self.live.active.take().filter(|_| self.view_enabled) {
                    self.finished.push(previous);
                    self.finished_ends.push((false, None));
                }
                self.live.active = Some(ActiveDma {
                    kind: match kind {
                        VdpDmaKind::Bus => DmaKind::Bus,
                        VdpDmaKind::Fill => DmaKind::Fill,
                        VdpDmaKind::Copy => DmaKind::Copy,
                    },
                    source_start: source,
                    dest_start: dest_address,
                    dest_space: dest_space.map(|space| match space {
                        VdpSpace::Vram => DmaDestSpace::Vram,
                        VdpSpace::Cram => DmaDestSpace::Cram,
                        VdpSpace::Vsram => DmaDestSpace::Vsram,
                    }),
                    length_beats,
                    beats_done: 0,
                    next_beat: 0,
                    bus_hold_ticks: 0,
                    started_at: at,
                });
            }
            VdpFifoEvent::DmaEnd {
                kind: _,
                completed,
                at,
            } => {
                if let Some(mut active) = self.live.active.take().filter(|_| self.view_enabled) {
                    if let Some(start) = self.live.hold_start.take()
                        && active.kind == DmaKind::Bus
                    {
                        active.bus_hold_ticks = active
                            .bus_hold_ticks
                            .saturating_add(at.edge.saturating_sub(start.edge));
                    }
                    self.finished.push(active);
                    self.finished_ends.push((completed, Some(at)));
                }
            }
            VdpFifoEvent::InternalCommit {
                kind,
                space,
                offset,
                lanes,
                value,
                suppressed,
                at,
                ..
            } => {
                let _ = kind;
                let beat = self.live.active.as_mut().map_or(0, |active| {
                    let beat = active.next_beat;
                    active.next_beat += 1;
                    active.beats_done += 1;
                    beat
                });
                if let Some(space) = space.filter(|_| self.track_writers && !suppressed) {
                    self.commits.push((
                        VdpCommit {
                            space,
                            offset,
                            lanes,
                            value,
                            at,
                        },
                        WriterOrigin::Dma { beat },
                        VDP,
                    ));
                }
            }
            VdpFifoEvent::FifoWait { master, ticks, at } => {
                if !self.view_enabled {
                    return;
                }
                self.waits.push(FifoWaitRecord {
                    source: if master == 0 { M68K } else { Z80 },
                    wait_ticks: ticks,
                    at,
                });
            }
            VdpFifoEvent::BusHold { held, at } => {
                if held {
                    self.live.hold_start = Some(at);
                } else if let Some(start) = self.live.hold_start.take()
                    && let Some(active) = &mut self.live.active
                    && active.kind == DmaKind::Bus
                {
                    active.bus_hold_ticks = active
                        .bus_hold_ticks
                        .saturating_add(at.edge.saturating_sub(start.edge));
                }
            }
        }
    }
}

pub(super) struct DmaFifoLog {
    pub(super) provenance: Option<Box<md_dma::Log>>,
    /// Lent by the transfer-chain recorder for one run.
    pub(super) chains: Option<Box<md_chains::Pass>>,
    pub(super) track_writers: bool,
    view_enabled: bool,
    epoch: u64,
    transfers: VecDeque<DmaTransferRecord>,
    waits: VecDeque<FifoWaitRecord>,
    dropped_transfers: u64,
    dropped_waits: u64,
    next_seq: u64,
    live: LiveState,
    needs_sync: bool,
    /// Commits from retained passes awaiting application to `Writers`
    /// by the session (drained in `apply_pending_writers`).
    pub(super) pending_commits: Vec<(VdpCommit, WriterOrigin, SourceId)>,
}

impl DmaFifoLog {
    pub(super) fn new(view_enabled: bool) -> Self {
        Self {
            provenance: None,
            chains: None,
            track_writers: false,
            view_enabled,
            epoch: 0,
            transfers: VecDeque::new(),
            waits: VecDeque::new(),
            dropped_transfers: 0,
            dropped_waits: 0,
            next_seq: 0,
            live: LiveState::default(),
            needs_sync: true,
            pending_commits: Vec::new(),
        }
    }

    pub(super) const fn view_enabled(&self) -> bool {
        self.view_enabled
    }

    pub(super) fn set_view_enabled(&mut self, enabled: bool) {
        self.view_enabled = enabled;
    }

    /// Rebuild the shadow from the device FIFO at this cut: queued entries
    /// predate tracking and shadow as `Unknown` (M4-1). If a DMA is already
    /// in flight at `cut`, the resumed active snapshot is approximate:
    /// `beats_done` starts from `0` and `remaining` resets from the current
    /// length register.
    pub(super) fn sync(&mut self, cut: Time, view: &top_core::FifoView) {
        self.live.fifo.clear();
        for _ in 0..view.count.min(4) {
            self.live.fifo.push_back(FifoOrigin {
                origin: WriterOrigin::Unknown,
                source: VDP,
            });
        }
        self.live.pcs = [None; 2];
        self.live.hold_start = None;
        self.live.active = synced_active(cut, view);
        self.needs_sync = false;
    }

    pub(super) const fn needs_sync(&self) -> bool {
        self.needs_sync
    }

    /// Clear retained records and counters, bumping the epoch. The live
    /// shadow survives so attribution continues across a history clear.
    pub(super) fn clear(&mut self, new_epoch: u64) {
        self.epoch = new_epoch;
        self.next_seq = 0;
        self.transfers.clear();
        self.waits.clear();
        self.dropped_transfers = 0;
        self.dropped_waits = 0;
        self.pending_commits.clear();
    }

    /// Timeline discontinuity (load/reset/rewind/integrity): records and
    /// the live shadow both reset; the shadow resyncs at the next run.
    pub(super) fn discontinuity(&mut self, new_epoch: u64) {
        self.clear(new_epoch);
        self.live = LiveState::default();
        self.needs_sync = true;
    }

    pub(super) fn view(
        &self,
        cut: Time,
        device: &top_core::FifoView,
        continuous: bool,
    ) -> DmaFifoView {
        // Read live registers at the requested cut, including paused and speculative cuts.
        // Preserve the original start and beat count only across observed intervals.
        let current = synced_active(cut, device);
        let active = if continuous && !self.needs_sync {
            self.live.active.as_ref()
        } else {
            current.as_ref()
        };
        let mut transfers: Vec<DmaTransferRecord> = self.transfers.iter().copied().collect();
        if let Some(active) = active {
            transfers.push(active.record(u64::MAX, false, None));
        }
        DmaFifoView {
            enabled: self.view_enabled,
            snapshot: FifoSnapshot {
                occupancy: device.count,
                active_kind: current.as_ref().map(|a| a.kind),
                active_remaining: current.as_ref().map(|a| a.length_beats),
                active_source: current.as_ref().map(|a| a.source_start),
                active_dest: current.as_ref().map(|a| a.dest_start),
            },
            transfers,
            waits: self.waits.iter().copied().collect(),
            dropped_transfers: self.dropped_transfers,
            dropped_waits: self.dropped_waits,
            epoch: self.epoch,
        }
    }

    pub(super) fn begin(&mut self) -> Pass {
        let mut live = self.live.clone();
        live.history = self.provenance.as_ref().map(|log| log.history.clone());
        Pass {
            track_writers: self.track_writers,
            view_enabled: self.view_enabled,
            live,
            chains: self.chains.take(),
            commits: Vec::new(),
            waits: Vec::new(),
            finished: Vec::new(),
            finished_ends: Vec::new(),
        }
    }

    pub(super) fn discard(&mut self, pass: Pass) {
        if let Some(mut chains) = pass.chains {
            chains.discard();
            self.chains = Some(chains);
        }
    }

    /// Fold a retained pass into the log. Its VDP commits queue in
    /// `pending_commits` for the session to apply to `Writers`.
    pub(super) fn retain(&mut self, pass: Pass) {
        self.live = pass.live;
        self.chains = pass.chains;
        if let (Some(log), Some(history)) = (&mut self.provenance, self.live.history.take()) {
            log.retain(history);
        }
        self.pending_commits.extend(pass.commits);
        if !self.view_enabled {
            return;
        }
        for (active, (completed, ended_at)) in pass.finished.into_iter().zip(pass.finished_ends) {
            let seq = self.next_seq;
            self.next_seq = self.next_seq.wrapping_add(1);
            if self.transfers.len() >= MAX_DMA_FIFO_TRANSFERS {
                self.transfers.pop_front();
                self.dropped_transfers = self.dropped_transfers.saturating_add(1);
            }
            self.transfers
                .push_back(active.record(seq, completed, ended_at));
        }
        for wait in pass.waits {
            if self.waits.len() >= MAX_DMA_FIFO_WAITS {
                self.waits.pop_front();
                self.dropped_waits = self.dropped_waits.saturating_add(1);
            }
            self.waits.push_back(wait);
        }
    }
}

fn synced_active(cut: Time, view: &top_core::FifoView) -> Option<ActiveDma> {
    use top_core::DmaPhase;
    let kind = match view.dma_phase {
        DmaPhase::Bus => DmaKind::Bus,
        DmaPhase::AwaitFillWord | DmaPhase::Fill => DmaKind::Fill,
        DmaPhase::CopyRead | DmaPhase::CopyWrite => DmaKind::Copy,
        _ => return None,
    };
    let length = match view.dma_length {
        0 => 65_536,
        n => u32::from(n),
    };
    // With M5 clear only CD1 selects the destination.
    let code = if view.registers[1] & 4 == 0 {
        (view.code & 2) | 1
    } else {
        view.code & 15
    };
    Some(ActiveDma {
        kind,
        source_start: view.source_address,
        dest_start: view.address,
        dest_space: match code {
            1 => Some(DmaDestSpace::Vram),
            3 => Some(DmaDestSpace::Cram),
            5 => Some(DmaDestSpace::Vsram),
            _ => None,
        },
        length_beats: length,
        beats_done: 0,
        next_beat: 0,
        bus_hold_ticks: 0,
        started_at: cut,
    })
}

pub(super) struct DmaFifoMark<M> {
    base: M,
    live: LiveState,
    chains: Option<md_chains::Mark>,
    commits_len: usize,
    waits_len: usize,
    finished_len: usize,
}

pub(super) struct DmaFifoObserver<'a, O> {
    base: &'a mut O,
    pass: RefCell<&'a mut Pass>,
}

impl<'a, O> DmaFifoObserver<'a, O> {
    pub(super) fn new(base: &'a mut O, pass: &'a mut Pass) -> Self {
        Self {
            base,
            pass: pass.into(),
        }
    }
}

impl<O: Rewind> Rewind for DmaFifoObserver<'_, O> {
    type Mark = DmaFifoMark<O::Mark>;

    fn mark(&mut self) -> Self::Mark {
        let pass = self.pass.get_mut();
        DmaFifoMark {
            base: self.base.mark(),
            live: pass.live.clone(),
            chains: pass.chains.as_deref().map(md_chains::Pass::mark),
            commits_len: pass.commits.len(),
            waits_len: pass.waits.len(),
            finished_len: pass.finished.len(),
        }
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.base.rewind(&mark.base);
        let pass = self.pass.get_mut();
        pass.live = mark.live.clone();
        if let Some((chains, mark)) = pass.chains.as_mut().zip(mark.chains.as_ref()) {
            chains.rewind(mark);
        }
        pass.commits.truncate(mark.commits_len);
        pass.waits.truncate(mark.waits_len);
        pass.finished.truncate(mark.finished_len);
        pass.finished_ends.truncate(mark.finished_len);
    }
}

impl<O: Observer> Observer for DmaFifoObserver<'_, O> {
    type Reason = O::Reason;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = O::BUS_PROBES;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const VDP_DMA_FIFO: bool = true;
    const VDP_RASTER: bool = O::VDP_RASTER;
    fn wants_vdp_raster(&self) -> bool {
        self.base.wants_vdp_raster()
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.base.md_vdp_raster(event);
    }
    const BUS_IRQ_TELEMETRY: bool = O::BUS_IRQ_TELEMETRY;
    const MD_RAM_WRITES: bool = true;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;
    const MD_EVENTS: bool = O::MD_EVENTS;
    const RULE_EVENTS: bool = O::RULE_EVENTS;

    fn wants_vdp_fifo(&self) -> bool {
        true
    }

    fn md_vdp_fifo(&self, event: VdpFifoEvent) {
        self.pass.borrow_mut().record(event);
        self.base.md_vdp_fifo(event);
    }
    fn wants_bus_irq(&self) -> bool {
        self.base.wants_bus_irq()
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        self.base.md_bus_irq(event);
    }

    fn md_ram_write(&mut self, write: top_core::MdRamWrite) {
        let pass = self.pass.get_mut();
        let live = &mut pass.live;
        if let Some(history) = &mut live.history {
            history.ram_write(write, live.pcs);
        }
        if let Some(chains) = &mut pass.chains {
            chains.ram_write(write);
        }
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

    // Call sites must gate on wants_physical_evidence() to keep inactive play free of capture work.
    const PHYSICAL_EVIDENCE: bool = true;
    fn wants_physical_evidence(&self) -> bool {
        let pass = self.pass.borrow();
        pass.live.history.is_some()
            || pass.chains.is_some()
            || (O::PHYSICAL_EVIDENCE && self.base.wants_physical_evidence())
    }
    fn md_origin(&mut self, origin: top_core::observe::MdOrigin) {
        if let Some(chains) = &mut self.pass.get_mut().chains {
            chains.origin(&origin);
        }
        self.base.md_origin(origin);
    }
    fn md_bytes(&self, master: u8, addr: u32, bytes: &[u8]) {
        if let Some(chains) = &mut self.pass.borrow_mut().chains {
            chains.bytes(master, addr, bytes);
        }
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
        let pass = self.pass.get_mut();
        if let Some(chains) = &mut pass.chains {
            chains.probe(event);
        }
        match *event {
            ProbeEvent::Insn { master, pc, .. } => {
                if let Some(slot) = pass.live.pcs.get_mut(usize::from(master)) {
                    *slot = Some(pc);
                }
            }
            ProbeEvent::InsnEnd { master, .. }
            | ProbeEvent::Accept {
                master,
                kind: InputKind::Interrupt | InputKind::Reset,
                ..
            } => {
                if let Some(slot) = pass.live.pcs.get_mut(usize::from(master)) {
                    *slot = None;
                }
            }
            _ => {}
        }
        self.base.probe(event, resumed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_probe::Mux;

    fn pop(at: u64) -> VdpFifoEvent {
        VdpFifoEvent::Pop {
            registers: [0; 24],
            space: Some(VdpSpace::Vram),
            offset: 0x21,
            lanes: 1,
            value: 0xaa,
            entry_complete: true,
            fifo_count: 0,
            at: Time::md(at),
        }
    }

    #[test]
    fn writer_only_passes_skip_history_and_sequences_restart_per_epoch() {
        let transfer = |log: &mut DmaFifoLog| {
            let mut pass = log.begin();
            pass.record(VdpFifoEvent::DmaStart {
                master: 0,
                kind: VdpDmaKind::Bus,
                source: 0x400,
                dest_space: Some(VdpSpace::Vram),
                dest_address: 0x100,
                length_beats: 4,
                increment: 2,
                at: Time::md(4),
            });
            pass.record(VdpFifoEvent::DmaEnd {
                kind: VdpDmaKind::Bus,
                completed: true,
                at: Time::md(8),
            });
            log.retain(pass);
        };
        let mut log = DmaFifoLog::new(false);
        transfer(&mut log);
        assert!(log.transfers.is_empty());
        assert_eq!(log.next_seq, 0);
        log.set_view_enabled(true);
        transfer(&mut log);
        transfer(&mut log);
        assert_eq!(log.transfers[1].seq, 1);
        log.clear(1);
        transfer(&mut log);
        assert_eq!(log.transfers[0].seq, 0);
    }

    #[test]
    fn observer_rewind_truncates_staged_commits_and_transfers() {
        let mut log = DmaFifoLog::new(true);
        log.track_writers = true;
        let mut pass = log.begin();
        let mut mux = Mux::default();
        let mut observer = DmaFifoObserver::new(&mut mux, &mut pass);
        observer.md_vdp_fifo(VdpFifoEvent::Enqueue {
            master: 0,
            source: None,
            dest_space: Some(VdpSpace::Vram),
            dest_address: 0x20,
            code: 1,
            value: 0xaabb,
            fifo_count: 1,
            at: Time::md(1),
        });
        observer.md_vdp_fifo(pop(2));
        let mark = observer.mark();
        observer.md_vdp_fifo(pop(3));
        observer.md_vdp_fifo(VdpFifoEvent::DmaStart {
            master: 0,
            kind: VdpDmaKind::Bus,
            source: 0x400,
            dest_space: Some(VdpSpace::Vram),
            dest_address: 0x100,
            length_beats: 4,
            increment: 2,
            at: Time::md(4),
        });
        observer.rewind(&mark);
        let _ = &observer;
        log.retain(pass);
        assert_eq!(
            log.pending_commits.len(),
            1,
            "only the pre-mark pop commits"
        );
        assert!(log.transfers.is_empty(), "the rewound start must vanish");
        assert_eq!(log.live.fifo.len(), 0);
    }
}

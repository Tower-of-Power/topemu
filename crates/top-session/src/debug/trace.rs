// SPDX-License-Identifier: MPL-2.0
//! Opt-in bounded dual-CPU instruction trace logger for stand-alone MD.
//!
//! Host-only session metadata: never serialized into savestates, disabled (`None`)
//! by default for zero Play overhead, and retained strictly from `ExecutionPhase::Retained`
//! passes after any provisional discovery or tie-check rewinds.

use super::md_evidence::Opcode as Lane;
use super::{M68K, Z80, md_evidence::Shadow};
use alloc::{collections::VecDeque, string::String, vec::Vec};
use core::cell::{Cell, RefCell};
use top_core::{
    Apply, AudioStem, Event, Flow, MasterSlot, Md, MdRamWrite, Observer, ProbeEvent, Reservation,
    Rewind, System, Time,
    observe::{InputKind, InstructionStart, ObservationFact, RegisterSample, StackBoundary},
};
use top_host_api::{
    MAX_TRACE_BYTES, SourceId, TraceConfig, TraceCpuMask, TraceEntry, TraceLogView, TraceRegisters,
    evidence::{ContextDictionary, ContextId, EvidenceView, MappedStart},
};
use top_probe::{
    listing::{self, Cpu},
    symbols::Symbols,
    trace::{TraceRecord, TraceRegisterSnapshot},
};

const M68K_MAX_BYTES: u8 = 10;
const Z80_MAX_BYTES: u8 = 4;

#[derive(Clone, Copy, Debug)]
struct CarryTarget {
    seq: u64,
    pc: u32,
    lane: Option<Lane>,
    len: u8,
    expected: Option<u8>,
    bytes: [u8; MAX_TRACE_BYTES],
    dirty: bool,
}

#[derive(Clone, Copy)]
struct StagedActive {
    ord: u32,
    bytes: [u8; MAX_TRACE_BYTES],
    len: u8,
    expected: Option<u8>,
    pc: u32,
    lane: Option<Lane>,
}

#[derive(Clone, Copy, Debug)]
struct StagedEntry {
    cut: Time,
    master: u8,
    pass_ord: u32,
    pc: u32,
    lane: Option<Lane>,
    bytes: [u8; MAX_TRACE_BYTES],
    len: u8,
    expected: Option<u8>,
    registers: Option<TraceRegisters>,
}

#[derive(Clone, Copy, Debug)]
enum ActiveSlot {
    /// Entry started in an earlier retained pass (stored in `TraceLog::entries`).
    Carry(CarryTarget),
    /// Entry started during this pass (index into `Pass::entries`).
    Staged {
        index: usize,
        pc: u32,
        lane: Option<Lane>,
        len: u8,
        expected: Option<u8>,
        bytes: [u8; MAX_TRACE_BYTES],
    },
}

pub(super) struct Pass {
    svp: super::svp::Trace,
    mask: u8,
    entries: Vec<StagedEntry>,
    active: [Option<ActiveSlot>; 2],
    finished_carry: [Option<CarryTarget>; 2],
    pending_regs: [Option<RegisterSample>; 2],
    shadow: Shadow,
}

impl Pass {
    const fn wants_master(&self, master: u8) -> bool {
        match master {
            0 => self.mask & TraceCpuMask::M68K.bits() != 0,
            1 => self.mask & TraceCpuMask::Z80.bits() != 0,
            _ => false,
        }
    }

    fn record_insn(&mut self, master: u8, pc: u32, at: u64, capture_regs: bool) {
        if !self.wants_master(master) {
            return;
        }
        let m = usize::from(master);
        if let Some(ActiveSlot::Carry(carry)) = self.active[m]
            && carry.dirty
        {
            self.finished_carry[m] = Some(carry);
        }
        let mask = pc_mask(master);
        let masked_pc = pc & mask;
        let registers = if capture_regs {
            self.pending_regs[m].take().map(convert_registers)
        } else {
            None
        };
        let index = self.entries.len();
        let pass_ord = u32::try_from(index).unwrap_or(u32::MAX);
        self.entries.push(StagedEntry {
            cut: Time::md(at),
            master,
            pass_ord,
            pc: masked_pc,
            lane: None,
            bytes: [0; MAX_TRACE_BYTES],
            len: 0,
            expected: None,
            registers,
        });
        self.active[m] = Some(ActiveSlot::Staged {
            index,
            pc: masked_pc,
            lane: None,
            len: 0,
            expected: None,
            bytes: [0; MAX_TRACE_BYTES],
        });
    }

    fn end_insn(&mut self, master: u8) {
        let m = usize::from(master);
        if m >= 2 {
            return;
        }
        if let Some(ActiveSlot::Carry(carry)) = self.active[m]
            && carry.dirty
        {
            self.finished_carry[m] = Some(carry);
        }
        self.active[m] = None;
    }

    fn record_bytes(&mut self, master: u8, addr: u32, incoming: &[u8]) {
        let m = usize::from(master);
        let Some(slot) = self.active.get_mut(m).and_then(Option::as_mut) else {
            return;
        };
        let max_len = max_bytes(master);
        let mask = pc_mask(master);
        match slot {
            ActiveSlot::Carry(carry) => {
                if carry.len == 0 && addr & mask == carry.pc {
                    carry.lane = self.shadow.opcode(master, carry.pc, incoming);
                }
                if append_bytes(
                    master,
                    mask,
                    max_len,
                    carry.pc,
                    &mut carry.bytes,
                    &mut carry.len,
                    &mut carry.expected,
                    addr,
                    incoming,
                ) {
                    carry.dirty = true;
                }
            }
            ActiveSlot::Staged {
                index,
                pc,
                lane,
                len,
                expected,
                bytes,
            } => {
                if *len == 0 && addr & mask == *pc {
                    *lane = self.shadow.opcode(master, *pc, incoming);
                }
                if append_bytes(
                    master, mask, max_len, *pc, bytes, len, expected, addr, incoming,
                ) && let Some(entry) = self.entries.get_mut(*index)
                {
                    entry.lane = *lane;
                    entry.bytes = *bytes;
                    entry.len = *len;
                    entry.expected = *expected;
                }
            }
        }
    }
}

/// Entries a pass keeps beyond the real capacity so that a rollback never needs an evicted one.
pub(super) const PASS_HEADROOM: usize = 64;

/// The retained trace ring and counters shared by the CPU collectors.
pub(crate) struct TraceBuffer {
    config: TraceConfig,
    pub(crate) entries: VecDeque<TraceEntry>,
    md_lanes: VecDeque<MdLane>,
    md_contexts: RefCell<ContextDictionary>,
    total_recorded: u64,
    dropped: u64,
    epoch: u64,
    next_seq: u64,
}

// The lane leaves with its start. The dictionary lives for the full epoch.
// Only a retained receipt can fill in the context, including a late Z80 read.
struct MdLane {
    opcode: Option<Lane>,
    context: Cell<Option<ContextId>>,
}

fn lane_bank(lane: Option<Lane>) -> Option<u16> {
    match lane? {
        (top_core::observe::MdCartByte::Program { bank, .. }, _) => bank,
        _ => None,
    }
}

impl TraceBuffer {
    pub(crate) fn record_md(&mut self, lane: Option<Lane>, mut entry: TraceEntry) {
        if self.md_lanes.len() == self.config.capacity {
            self.md_lanes.pop_front();
        }
        self.md_lanes.push_back(MdLane {
            opcode: lane,
            context: Cell::new(None),
        });
        entry.bank = lane_bank(lane);
        self.record(entry);
    }

    pub(crate) fn md_byte(
        &self,
        seq: u64,
        board: top_probe::md::Board,
    ) -> Option<top_host_api::MdTraceByte> {
        let index = usize::try_from(seq.checked_sub(self.entries.front()?.seq)?).ok()?;
        let entry = self.entries.get(index)?;
        if entry.seq != seq {
            return None;
        }
        super::md_symbols::trace_byte(board, entry, self.md_lanes.get(index)?.opcode)
    }

    pub(crate) fn new(config: TraceConfig, epoch: u64, next_seq: u64) -> Self {
        Self {
            config,
            entries: VecDeque::new(),
            md_lanes: VecDeque::new(),
            md_contexts: RefCell::default(),
            total_recorded: 0,
            dropped: 0,
            epoch,
            next_seq,
        }
    }

    pub(crate) const fn config(&self) -> TraceConfig {
        self.config
    }

    pub(crate) const fn next_seq(&self) -> u64 {
        self.next_seq
    }

    pub(crate) fn reconfigure(&mut self, config: TraceConfig, new_epoch: u64) -> bool {
        if self.config == config {
            return false;
        }
        self.config = config;
        self.clear(new_epoch);
        if self.entries.capacity() > config.capacity {
            self.entries.shrink_to(config.capacity);
        }
        true
    }

    pub(crate) fn clear(&mut self, new_epoch: u64) {
        self.entries.clear();
        self.md_lanes.clear();
        *self.md_contexts.get_mut() = ContextDictionary::default();
        self.total_recorded = 0;
        self.dropped = 0;
        self.epoch = new_epoch;
    }

    pub(crate) fn bind_md(
        &self,
        pins: &super::md_overlays::Pins,
        view: EvidenceView<'_>,
        md_time: impl Fn(Time) -> Time,
    ) {
        super::md_overlays::qualify(
            &self
                .entries
                .iter()
                .zip(self.md_lanes.iter().map(|lane| &lane.context)),
            &mut self.md_contexts.borrow_mut(),
            pins,
            view,
            md_time,
        );
    }

    pub(crate) fn view(&self) -> TraceLogView {
        let mut entries: Vec<_> = self.entries.iter().copied().collect();
        for (entry, lane) in entries.iter_mut().zip(&self.md_lanes) {
            entry.context = lane.context.get().or(entry.context);
        }
        TraceLogView {
            contexts: self.md_contexts.borrow().clone(),
            config: Some(self.config),
            entries,
            total_recorded: self.total_recorded,
            dropped: self.dropped,
            epoch: self.epoch,
        }
    }

    pub(super) fn md_entry_mut(
        &mut self,
        seq: u64,
    ) -> Option<(&mut TraceEntry, &mut Option<Lane>, &mut ContextDictionary)> {
        let oldest = self.entries.front()?.seq;
        let offset = usize::try_from(seq.wrapping_sub(oldest)).ok()?;
        let entry = self.entries.get_mut(offset)?;
        (entry.seq == seq).then_some((
            entry,
            &mut self.md_lanes.get_mut(offset)?.opcode,
            self.md_contexts.get_mut(),
        ))
    }

    pub(crate) fn record(&mut self, mut entry: TraceEntry) {
        entry.seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        self.total_recorded = self.total_recorded.saturating_add(1);
        if self.entries.len() == self.config.capacity {
            self.entries.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.entries.push_back(entry);
    }

    /// A command-local ring with spare room, so a short speculative suffix can be undone
    /// without having evicted older entries.
    pub(super) fn pass(config: TraceConfig, next_seq: u64) -> Self {
        let mut spare = config;
        spare.capacity = config.capacity.saturating_add(PASS_HEADROOM);
        Self::new(spare, 0, next_seq)
    }

    /// Counters that [`Self::rollback`] restores. Settles the ring at its real size first
    /// (`real` is the capacity the pass will publish with).
    pub(super) fn checkpoint(&mut self, real: usize) -> (u64, u64, u64) {
        while self.entries.len() > real {
            self.entries.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        (self.total_recorded, self.dropped, self.next_seq)
    }

    /// Undo up to [`PASS_HEADROOM`] entries recorded since the checkpoint.
    pub(super) fn rollback(&mut self, (recorded, dropped, next_seq): (u64, u64, u64)) {
        let added = self.total_recorded.saturating_sub(recorded);
        for _ in 0..added.min(self.entries.len() as u64) {
            self.entries.pop_back();
        }
        self.total_recorded = recorded;
        self.dropped = dropped;
        self.next_seq = next_seq;
    }

    /// Settle at the real capacity before publishing the pass.
    pub(super) fn settle(&mut self, real: usize) {
        self.checkpoint(real);
    }

    /// Append the retained command journal, including entries it already evicted.
    pub(super) fn append(&mut self, mut pass: Self) {
        let room = self.config.capacity - pass.entries.len();
        let evicted = self.entries.len().saturating_sub(room);
        self.entries.drain(..evicted);
        self.entries.append(&mut pass.entries);
        self.next_seq = pass.next_seq;
        self.total_recorded = self.total_recorded.saturating_add(pass.total_recorded);
        self.dropped = self
            .dropped
            .saturating_add(pass.dropped)
            .saturating_add(evicted as u64);
    }
}

/// Receives only retained starts. A command-local journal keeps the raw
/// mappings through replay, so rollback never has to undo dictionary IDs.
pub(super) struct MappedTrace {
    ring: TraceBuffer,
    contexts: ContextDictionary,
}

impl MappedTrace {
    pub(super) fn new(config: TraceConfig, epoch: u64) -> Self {
        Self {
            ring: TraceBuffer::new(config, epoch, 0),
            contexts: ContextDictionary::default(),
        }
    }

    pub(super) const fn config(&self) -> TraceConfig {
        self.ring.config()
    }

    pub(super) fn record(
        &mut self,
        source: SourceId,
        sample: MappedStart,
        bytes: [u8; MAX_TRACE_BYTES],
        len: u8,
        registers: Option<TraceRegisters>,
    ) {
        let address = self.contexts.project(sample);
        self.ring.record(TraceEntry {
            seq: 0,
            cut: sample.start.at,
            source,
            pc: address.pc,
            bank: address.bank,
            context: address.context,
            bytes,
            len,
            registers: registers.filter(|_| self.config().capture_registers),
            snes: None,
        });
    }

    /// Only the last open start for this source can consume bytes. A
    /// cleared or evicted start is never resurrected by a late result.
    pub(super) fn decoded(
        &mut self,
        source: SourceId,
        start: Time,
        offset: u8,
        bytes: &[u8],
        mapping: Option<top_host_api::evidence::InstructionMapping>,
    ) {
        let Some(entry) = self
            .ring
            .entries
            .iter_mut()
            .rev()
            .find(|row| row.source == source)
        else {
            return;
        };
        if entry.cut != start || entry.len != offset {
            return;
        }
        if let Some(mapping) = mapping {
            let address = self.contexts.project_mapping(entry.pc, mapping);
            entry.context = address.context;
            entry.bank = address.bank;
        }
        let start = usize::from(offset);
        if let Some(dest) = entry.bytes.get_mut(start..start + bytes.len()) {
            dest.copy_from_slice(bytes);
            entry.len += u8::try_from(bytes.len()).expect("bounded trace");
        }
    }

    pub(super) fn has_history(&self) -> bool {
        self.ring.total_recorded != 0 || self.ring.dropped != 0
    }

    pub(super) fn lose(&mut self, count: u64) {
        self.ring.dropped = self.ring.dropped.saturating_add(count);
    }

    pub(super) fn clear(&mut self, epoch: u64) {
        self.ring.clear(epoch);
        self.contexts = ContextDictionary::default();
    }

    pub(super) fn view(&self) -> TraceLogView {
        TraceLogView {
            contexts: self.contexts.clone(),
            ..self.ring.view()
        }
    }
}

pub(super) struct TraceLog {
    svp: super::svp::Mappings,
    pub(super) ring: TraceBuffer,
    shadow: Shadow,
    in_flight: [Option<CarryTarget>; 2],
    scratch: Vec<StagedEntry>,
}

impl TraceLog {
    pub(super) fn new(config: TraceConfig, epoch: u64, next_seq: u64) -> Self {
        Self {
            ring: TraceBuffer::new(config, epoch, next_seq),
            svp: super::svp::Mappings::default(),
            shadow: Shadow::default(),
            in_flight: [None; 2],
            scratch: Vec::new(),
        }
    }

    pub(super) const fn config(&self) -> TraceConfig {
        self.ring.config()
    }

    pub(super) const fn next_seq(&self) -> u64 {
        self.ring.next_seq()
    }

    pub(super) fn reconfigure(&mut self, config: TraceConfig, epoch: u64) -> bool {
        if self.ring.reconfigure(config, epoch) {
            self.svp = super::svp::Mappings::default();
            self.in_flight = [None; 2];
            self.shadow = Shadow::default();
            true
        } else {
            false
        }
    }

    pub(super) fn clear(&mut self, epoch: u64) {
        self.ring.clear(epoch);
        self.svp = super::svp::Mappings::default();
        self.shadow = Shadow::default();
        self.in_flight = [None; 2];
    }

    pub(super) fn invalidate_origins(&mut self) {
        self.svp.open = None;
        self.shadow = Shadow::default();
        self.in_flight = [None; 2];
    }

    pub(super) fn discontinuity(&mut self, epoch: u64) {
        self.clear(epoch);
    }

    pub(super) fn view(&self) -> TraceLogView {
        self.ring.view()
    }

    pub(super) fn begin(&mut self) -> Pass {
        let mut entries = core::mem::take(&mut self.scratch);
        entries.clear();
        Pass {
            svp: super::svp::Trace::default(),
            mask: self.config().cpus.bits(),
            entries,
            active: self.in_flight.map(|c| c.map(ActiveSlot::Carry)),
            finished_carry: [None; 2],
            pending_regs: [None; 2],
            shadow: self.shadow,
        }
    }

    pub(super) fn discard(&mut self, mut pass: Pass) {
        pass.entries.clear();
        self.restore_scratch(pass.entries);
    }

    pub(super) fn retain(&mut self, mut pass: Pass, system: &System<Md>) {
        self.shadow = pass.shadow;
        // 1. Apply any carry-over byte completions for instructions that began in an earlier pass.
        for carry in pass.finished_carry.into_iter().flatten() {
            self.apply_carry(carry);
        }
        let mut next_in_flight: [Option<CarryTarget>; 2] = [None; 2];
        let mut staged_active: [Option<StagedActive>; 2] = [None; 2];
        for m in 0..2 {
            match pass.active[m] {
                Some(ActiveSlot::Carry(carry)) => {
                    let master = u8::try_from(m).expect("CPU slot");
                    next_in_flight[m] = Some(self.retain_carry(carry, master, system));
                }
                Some(ActiveSlot::Staged {
                    index,
                    pc,
                    lane,
                    len,
                    expected,
                    bytes,
                }) => {
                    if let Some(entry) = pass.entries.get_mut(index) {
                        staged_active[m] = Some(StagedActive {
                            ord: entry.pass_ord,
                            lane,
                            bytes,
                            len,
                            expected,
                            pc,
                        });
                        let master = entry.master;
                        top_up_bytes(
                            |address| md_top_up_peek(system, master, address),
                            master,
                            entry.pc,
                            &mut entry.bytes,
                            &mut entry.len,
                            entry.expected,
                        );
                    }
                }
                None => {}
            }
        }

        // 2. Sort the retained pass chronologically across both CPUs (M68K ranks before Z80 on equal ticks).
        pass.entries
            .sort_unstable_by_key(|e| (e.cut.edge, e.master, e.pass_ord));

        // 3. Assign monotonic sequence numbers and append to the bounded ring buffer.
        let mut merge = pass.svp.merge(
            &mut self.svp,
            self.ring.epoch,
            system.debug_svp().map_or(0, |chip| chip.cart.len() as u64),
        );
        for staged in pass.entries.drain(..) {
            merge(&mut self.ring, Some(staged.cut.edge));
            let seq = self.ring.next_seq();
            let m = usize::from(staged.master);
            if let Some(active) = staged_active[m]
                && active.ord == staged.pass_ord
            {
                next_in_flight[m] = Some(CarryTarget {
                    seq,
                    pc: active.pc,
                    lane: active.lane,
                    len: active.len,
                    expected: active.expected,
                    bytes: active.bytes,
                    dirty: false,
                });
            }
            self.ring.record_md(
                staged.lane,
                TraceEntry {
                    context: None,
                    snes: None,
                    seq,
                    cut: staged.cut,
                    source: if staged.master == 0 { M68K } else { Z80 },
                    pc: staged.pc,
                    bank: None,
                    bytes: staged.bytes,
                    len: staged.len,
                    registers: staged.registers,
                },
            );
        }
        merge(&mut self.ring, None);
        drop(merge);
        self.in_flight = next_in_flight;
        self.restore_scratch(pass.entries);
    }

    fn retain_carry(
        &mut self,
        mut carry: CarryTarget,
        master: u8,
        system: &System<Md>,
    ) -> CarryTarget {
        if carry.dirty {
            self.apply_carry(carry);
            carry.dirty = false;
        }
        if let Some((entry, _, _)) = self.ring.md_entry_mut(carry.seq) {
            top_up_bytes(
                |address| md_top_up_peek(system, master, address),
                master,
                entry.pc,
                &mut entry.bytes,
                &mut entry.len,
                carry.expected,
            );
        }
        carry
    }

    fn apply_carry(&mut self, carry: CarryTarget) {
        if let Some((entry, lane, _)) = self.ring.md_entry_mut(carry.seq) {
            *lane = carry.lane;
            entry.bank = lane_bank(carry.lane);
            entry.bytes = carry.bytes;
            entry.len = carry.len;
        }
    }

    fn restore_scratch(&mut self, mut buf: Vec<StagedEntry>) {
        if buf.capacity() > 32_768 {
            buf.shrink_to(4_096);
        }
        self.scratch = buf;
    }
}

#[derive(Clone, Copy)]
pub(super) struct TraceMark<M> {
    svp: usize,
    base: M,
    entries_len: usize,
    active: [Option<ActiveSlot>; 2],
    finished_carry: [Option<CarryTarget>; 2],
    pending_regs: [Option<RegisterSample>; 2],
    shadow: Shadow,
}

pub(super) struct TraceObserver<'a, O, const REGISTERS: bool> {
    base: &'a mut O,
    pass: RefCell<&'a mut Pass>,
}

impl<'a, O, const REGISTERS: bool> TraceObserver<'a, O, REGISTERS> {
    pub(super) fn new(base: &'a mut O, pass: &'a mut Pass) -> Self {
        Self {
            base,
            pass: pass.into(),
        }
    }
}

impl<O: Rewind, const REGISTERS: bool> Rewind for TraceObserver<'_, O, REGISTERS> {
    type Mark = TraceMark<O::Mark>;

    fn mark(&mut self) -> Self::Mark {
        let pass = self.pass.get_mut();
        TraceMark {
            base: self.base.mark(),
            svp: pass.svp.mark(),
            entries_len: pass.entries.len(),
            active: pass.active,
            finished_carry: pass.finished_carry,
            pending_regs: pass.pending_regs,
            shadow: pass.shadow,
        }
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.base.rewind(&mark.base);
        let pass = self.pass.get_mut();
        pass.svp.rewind(mark.svp);
        pass.entries.truncate(mark.entries_len);
        pass.active = mark.active;
        pass.finished_carry = mark.finished_carry;
        pass.pending_regs = mark.pending_regs;
        pass.shadow = mark.shadow;
        for slot in pass.active.into_iter().flatten() {
            if let ActiveSlot::Staged {
                index,
                lane,
                len,
                expected,
                bytes,
                ..
            } = slot
                && let Some(entry) = pass.entries.get_mut(index)
            {
                entry.lane = lane;
                entry.bytes = bytes;
                entry.len = len;
                entry.expected = expected;
            }
        }
    }
}

impl<O: Observer, const REGISTERS: bool> Observer for TraceObserver<'_, O, REGISTERS> {
    type Reason = O::Reason;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = O::BUS_PROBES;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const VDP_DMA_FIFO: bool = O::VDP_DMA_FIFO;
    fn wants_vdp_fifo(&self) -> bool {
        self.base.wants_vdp_fifo()
    }
    const VDP_RASTER: bool = O::VDP_RASTER;
    fn wants_vdp_raster(&self) -> bool {
        self.base.wants_vdp_raster()
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.base.md_vdp_raster(event);
    }
    const BUS_IRQ_TELEMETRY: bool = O::BUS_IRQ_TELEMETRY;
    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.base.md_vdp_fifo(event);
    }
    fn wants_bus_irq(&self) -> bool {
        self.base.wants_bus_irq()
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        self.base.md_bus_irq(event);
    }
    const MD_RAM_WRITES: bool = O::MD_RAM_WRITES;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;
    const MD_EVENTS: bool = O::MD_EVENTS;
    const RULE_EVENTS: bool = O::RULE_EVENTS || REGISTERS;
    const MD_BYTES: bool = true;
    const PHYSICAL_EVIDENCE: bool = true;
    fn md_origin(&mut self, event: top_core::observe::MdOrigin) {
        let pass = self.pass.get_mut();
        if pass.mask & top_host_api::MD_SSP1601_TRACE.bits() != 0 {
            pass.svp.observe(event);
        }
        let _ = pass.shadow.observe(event, None);
    }

    fn md_ram_write(&mut self, write: MdRamWrite) {
        self.base.md_ram_write(write);
    }

    fn md_stack(&mut self, master: u8, event: StackBoundary, bank: u16) {
        self.base.md_stack(master, event, bank);
    }

    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        if REGISTERS && self.pass.borrow().wants_master(master) {
            return true;
        }
        self.base.wants_pc_registers(master, pc)
    }

    fn md_registers(&mut self, regs: Option<RegisterSample>) {
        if REGISTERS && let Some(sample) = regs {
            let slot = match sample {
                RegisterSample::M68k { .. } => 0,
                RegisterSample::Z80(_) => 1,
            };
            self.pass.get_mut().pending_regs[slot] = Some(sample);
        }
        self.base.md_registers(regs);
    }

    fn md_finish(
        &mut self,
        from: Time,
        until: Time,
        stop: impl FnMut(u16, Time, u64, u16, Self::Reason),
    ) -> Time {
        self.base.md_finish(from, until, stop)
    }

    fn audio_stem(&mut self, stem: AudioStem, at: Time, level: [i16; 2]) {
        self.base.audio_stem(stem, at, level);
    }

    fn md_fact(&self, fact: ObservationFact) {
        self.base.md_fact(fact);
    }

    fn md_announced_handler(&self, fact: &ObservationFact) {
        self.base.md_announced_handler(fact);
    }

    fn md_instruction(&self, master: u8, start: InstructionStart) {
        self.base.md_instruction(master, start);
    }

    fn md_bytes(&self, master: u8, addr: u32, bytes: &[u8]) {
        self.pass.borrow_mut().record_bytes(master, addr, bytes);
        self.base.md_bytes(master, addr, bytes);
    }

    fn event(&mut self, master: u8, event: &Event) {
        self.base.event(master, event);
    }

    fn apply(&mut self, resource: u16, event: &Apply) {
        self.base.apply(resource, event);
    }

    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        self.base.reserve(resource, reservation);
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        let pass = self.pass.get_mut();
        match *event {
            ProbeEvent::Insn { master, pc, at } => {
                pass.record_insn(master, pc, at, REGISTERS);
            }
            ProbeEvent::InsnEnd { master, .. } => pass.end_insn(master),
            ProbeEvent::Accept {
                master,
                kind: InputKind::Interrupt | InputKind::Reset,
                ..
            } => {
                pass.shadow.reset_cpu(master);
                pass.end_insn(master);
            }
            _ => {}
        }
        self.base.probe(event, resumed)
    }
}

fn md_top_up_peek(system: &System<Md>, master: u8, address: u32) -> Option<u8> {
    // A banked window can change after the queue filled. Leave a
    // partial row until the CPU supplies the actual remaining bytes.
    if (master == 1 && address >= 0x8000)
        || (master == 0
            && address <= 0x7f_ffff
            && !system
                .cartridge_board()
                .is_ok_and(|b| b.mapper == top_core::cartridge::Mapper::Linear))
    {
        return None;
    }
    system.debug_byte(master_slot(master), address)
}

const fn master_slot(master: u8) -> MasterSlot {
    if master == 0 {
        MasterSlot::M68000
    } else {
        MasterSlot::Z80
    }
}

const fn pc_mask(master: u8) -> u32 {
    if master == 0 { 0x00ff_ffff } else { 0xffff }
}

const fn max_bytes(master: u8) -> u8 {
    if master == 0 {
        M68K_MAX_BYTES
    } else {
        Z80_MAX_BYTES
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn append_bytes(
    master: u8,
    mask: u32,
    max_len: u8,
    pc: u32,
    buf: &mut [u8; MAX_TRACE_BYTES],
    len: &mut u8,
    expected: &mut Option<u8>,
    addr: u32,
    incoming: &[u8],
) -> bool {
    if master == 0
        && *len == 0
        && (addr & mask) == pc
        && let [hi, lo] = *incoming
    {
        *expected = Some(listing::m68k_bytes(u16::from_be_bytes([hi, lo])).min(max_len));
    }
    let cap = expected.unwrap_or(max_len).min(max_len);
    if *len >= cap {
        return false;
    }
    if (addr & mask) != pc.wrapping_add(u32::from(*len)) & mask {
        return false;
    }
    let used = usize::from(*len);
    let copied = incoming.len().min(usize::from(cap).saturating_sub(used));
    if copied == 0 {
        return false;
    }
    buf[used..used + copied].copy_from_slice(&incoming[..copied]);
    *len += u8::try_from(copied).expect("bounded trace instruction bytes");
    true
}

/// Opportunistically fill remaining bytes of an instruction still in-flight at a stop
/// cut using side-effect-free `peek` reads, without crossing into the next instruction.
pub(crate) fn top_up_bytes(
    peek: impl Fn(u32) -> Option<u8>,
    master: u8,
    pc: u32,
    buf: &mut [u8; MAX_TRACE_BYTES],
    len: &mut u8,
    mut expected: Option<u8>,
) {
    let (mask, max_len) = (pc_mask(master), max_bytes(master));
    if master == 0 && expected.is_none() && *len >= 2 {
        expected = Some(listing::m68k_bytes(u16::from_be_bytes([buf[0], buf[1]])).min(max_len));
    }
    if master == 1
        && *len > 0
        && let Some(row) = listing::decode(Cpu::Z80, pc, &buf[..usize::from(*len)])
    {
        *len = u8::try_from(row.bytes.len()).expect("Z80 instruction bytes <= 4");
        buf[usize::from(*len)..].fill(0);
        return;
    }
    let mut cap = expected.unwrap_or(max_len).min(max_len);
    while *len < cap {
        let addr = pc.wrapping_add(u32::from(*len)) & mask;
        let Some(byte) = peek(addr) else {
            break;
        };
        buf[usize::from(*len)] = byte;
        *len += 1;
        if master == 0 && expected.is_none() && *len == 2 {
            let decoded_len =
                listing::m68k_bytes(u16::from_be_bytes([buf[0], buf[1]])).min(max_len);
            expected = Some(decoded_len);
            cap = decoded_len;
        }
        if master == 1
            && let Some(row) = listing::decode(Cpu::Z80, pc, &buf[..usize::from(*len)])
        {
            *len = u8::try_from(row.bytes.len()).expect("Z80 instruction bytes <= 4");
            break;
        }
    }
    buf[usize::from(*len)..].fill(0);
}

pub(crate) const fn convert_registers(sample: RegisterSample) -> TraceRegisters {
    match sample {
        RegisterSample::M68k {
            data, address, sr, ..
        } => TraceRegisters::M68k {
            d: data,
            a: address,
            sr,
        },
        RegisterSample::Z80(z) => TraceRegisters::Z80 {
            af: z.pairs[0],
            bc: z.pairs[1],
            de: z.pairs[2],
            hl: z.pairs[3],
            ix: z.ix,
            iy: z.iy,
            sp: z.sp,
            i: z.i,
            r: z.r,
            iff1: z.iff1,
            iff2: z.iff2,
            im: z.im,
        },
    }
}

/// Format a host-API [`TraceEntry`] using `top-probe::trace` and the session's symbols.
#[must_use]
pub(super) fn format_entry(entry: &TraceEntry, symbols: &Symbols) -> Option<String> {
    if entry.cut.domain != top_host_api::DomainId::Md {
        return None;
    }
    if entry.source == top_host_api::MD_SSP1601.source {
        let instruction = super::svp::decode(entry).unwrap_or_else(|| "<incomplete>".into());
        let bytes = entry
            .instruction_bytes()
            .iter()
            .map(|b| alloc::format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        return Some(alloc::format!(
            "@{} SSP1601 {:04X}  {bytes}  {instruction}",
            entry.cut.edge,
            entry.pc
        ));
    }
    let cpu = match entry.source {
        M68K => Cpu::M68k,
        Z80 => Cpu::Z80,
        _ => return None,
    };
    let registers = entry.registers.and_then(|regs| match regs {
        TraceRegisters::M68k { d, a, sr } => Some(TraceRegisterSnapshot::M68k { d, a, sr }),
        TraceRegisters::Z80 {
            af,
            bc,
            de,
            hl,
            ix,
            iy,
            sp,
            i,
            r,
            iff1,
            iff2,
            im,
        } => Some(TraceRegisterSnapshot::Z80 {
            af,
            bc,
            de,
            hl,
            ix,
            iy,
            sp,
            i,
            r,
            iff1,
            iff2,
            im,
        }),
        TraceRegisters::Tlcs900h { .. }
        | TraceRegisters::Mos6502 { .. }
        | TraceRegisters::W65c816 { .. }
        | TraceRegisters::Huc6280 { .. }
        | TraceRegisters::Spc700 { .. }
        | TraceRegisters::V810 { .. }
        | TraceRegisters::GbaArm { .. } => None,
    });
    let record = TraceRecord {
        seq: entry.seq,
        cut: entry.cut,
        cpu,
        pc: entry.pc,
        bytes: entry.instruction_bytes(),
        registers,
    };
    Some(top_probe::trace::format_line(&record, symbols))
}

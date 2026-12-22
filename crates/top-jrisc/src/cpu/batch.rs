// SPDX-License-Identifier: MPL-2.0
//! Bounded execution of the canonical pipeline between board events.
//!
//! The order at an active edge is the one in `tick_inner`. After a blocked
//! issue, only a producer's retirement, a memory phase or fetch can change
//! the decision. Skip to the next such edge, preserving the divider even at
//! cuts inside an otherwise quiet span.

use alloc::{boxed::Box, vec, vec::Vec};

use super::{
    Cpu,
    pipeline::{DIVIDER, EXTERNAL, LATE, LOCAL},
};
use crate::decode::{Decoded, decode};
use crate::state::{Divide, IMASK, Immediate, Memory, NO_REG, Redirect, ResultLatch, STEP};
use crate::{Kind, State, Variant, Width};

/// What ended a local execution window. The reported tick is still unprocessed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalStop {
    /// The exclusive limit has been reached.
    Deadline,
    /// The core is stopped. Its ordinary idle or drain path applies.
    Stopped,
    SingleStep,
    /// A possibly eligible interrupt, pending IRQ clear or IRQ stack transfer.
    Interrupt,
    /// A latched CPUINT needs board delivery.
    CpuInterrupt,
    /// A gateway request is pending or ready, or instruction fetch left SRAM.
    Gateway,
    /// A posted request is holding the pipe with no remaining internal work.
    WaitingGateway,
    /// A due transfer needs a device on the local bus.
    Device,
    /// A due write targets the core's control registers.
    ControlWrite,
    /// The matrix unit owns the issue pipeline.
    Matrix,
    /// The restored writeback queue contains a hole.
    Pipeline,
}

/// SRAM rows written during a window, relative to the core's SRAM base.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DirtySram {
    groups: u32,
    rows: [u64; 32],
}

impl DirtySram {
    const fn new() -> Self {
        Self {
            groups: 0,
            rows: [0; 32],
        }
    }

    fn mark(&mut self, row: u32) -> bool {
        let group = row / 64;
        self.groups |= 1 << group;
        let bits = &mut self.rows[group as usize & 31];
        let bit = 1 << (row % 64);
        let first = *bits & bit == 0;
        *bits |= bit;
        first
    }

    /// The board can skip SRAM synchronization when this set is empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.groups == 0
    }

    /// Unique written row indices in ascending order.
    pub fn rows(&self) -> impl Iterator<Item = u32> + '_ {
        set_bits(u64::from(self.groups)).flat_map(move |group| {
            set_bits(self.rows[group as usize & 31]).map(move |bit| group * 64 + bit)
        })
    }
}

fn set_bits(mut bits: u64) -> impl Iterator<Item = u32> {
    core::iter::from_fn(move || {
        if bits == 0 {
            return None;
        }
        let bit = bits.trailing_zeros();
        bits &= bits - 1;
        Some(bit)
    })
}

/// The exclusive tick reached and the SRAM rows to mirror before resuming.
#[derive(Clone, Debug, Eq, PartialEq)]
#[must_use]
pub struct LocalRun {
    pub now: u64,
    pub stop: LocalStop,
    pub dirty: DirtySram,
    /// Issued opcodes, with MOVEI counted at its first word.
    #[cfg(feature = "jag-play-stats")]
    pub instructions: u64,
}

/// Reusable undo storage for one speculative window.
#[derive(Default)]
pub struct LocalUndo {
    scalars: Option<LocalScalars>,
    registers: Vec<(u8, u32)>,
    registers_seen: u64,
    rows: Vec<(usize, u32)>,
}

// Only fields that a local window can change. Register and SRAM writes
// are journaled separately. MMULT can start inside a window but never
// advances there, so entry always has an empty matrix continuation.
struct LocalScalars {
    now: u64,
    pc: u32,
    flags: u32,
    hidata: u32,
    remain: u32,
    acc: i64,
    mac_chain: bool,
    old_bank: Option<u8>,
    words: [u16; 4],
    words_ready: u8,
    refill: u8,
    redirect: Option<Redirect>,
    immediate: Option<Immediate>,
    results: [Option<ResultLatch>; 8],
    divider: Option<Divide>,
    local: Option<Memory>,
    external: [Option<Memory>; 2],
    gateway_discard: bool,
}

impl LocalScalars {
    fn capture(st: &State) -> Self {
        Self {
            now: st.now,
            pc: st.pc,
            flags: st.flags,
            hidata: st.hidata,
            remain: st.remain,
            acc: st.acc,
            mac_chain: st.mac_chain,
            old_bank: st.old_bank,
            words: st.words,
            words_ready: st.words_ready,
            refill: st.refill,
            redirect: st.redirect,
            immediate: st.immediate,
            results: st.results,
            divider: st.divider,
            local: st.local,
            external: st.external,
            gateway_discard: st.gateway.is_some_and(|gateway| gateway.discard),
        }
    }

    fn restore(self, st: &mut State) {
        st.now = self.now;
        st.pc = self.pc;
        st.flags = self.flags;
        st.hidata = self.hidata;
        st.remain = self.remain;
        st.acc = self.acc;
        st.mac_chain = self.mac_chain;
        st.old_bank = self.old_bank;
        st.words = self.words;
        st.words_ready = self.words_ready;
        st.refill = self.refill;
        st.redirect = self.redirect;
        st.immediate = self.immediate;
        st.results = self.results;
        st.divider = self.divider;
        st.local = self.local;
        st.external = self.external;
        if let Some(gateway) = &mut st.gateway {
            gateway.discard = self.gateway_discard;
        }
        st.matrix = None;
    }
}

#[cfg(feature = "jag-play-stats")]
impl LocalUndo {
    /// Scalar checkpoint and the retained register and SRAM journal payload.
    #[must_use]
    pub fn payload_bytes(&self) -> Option<(usize, usize)> {
        self.scalars.as_ref().map(|scalars| {
            (
                core::mem::size_of_val(scalars),
                core::mem::size_of_val(self.rows.as_slice())
                    + core::mem::size_of_val(self.registers.as_slice()),
            )
        })
    }
}

const SRAM_ROWS: usize = 2048;

type DecodedRow = [Option<(u16, Decoded)>; 2];

// Allocate on first batched issue. Single-tick callers and restored CPU
// continuations start cold, without copying a large derived table.
pub(super) struct DecodeCache(Option<Box<[DecodedRow]>>);

impl DecodeCache {
    pub(super) const fn new() -> Self {
        Self(None)
    }

    pub(super) fn invalidate(&mut self, row: usize) {
        if let Some(rows) = &mut self.0 {
            rows[row & (SRAM_ROWS - 1)] = [None; 2];
        }
    }

    fn instruction(&mut self, variant: Variant, address: u32, word: u16) -> Decoded {
        let offset = address - variant.sram_base();
        let row = (offset >> 2) as usize & (SRAM_ROWS - 1);
        let rows = self.0.get_or_insert_with(|| {
            vec![[None; 2]; (variant.sram_size() >> 2) as usize].into_boxed_slice()
        });
        let half = &mut rows[row][((offset >> 1) & 1) as usize];
        if let Some((cached_word, inst)) = *half
            && cached_word == word
        {
            return inst;
        }
        // An older word may still be in the fetch queue after an SRAM write.
        let inst = decode(variant, word);
        *half = Some((word, inst));
        inst
    }
}

impl Cpu {
    /// Advance without board callbacks through the exclusive core tick `until`.
    ///
    /// The caller must fence IRQ assertions, accesses to this core's SRAM and
    /// control ports, host-local port reservations and requested observations.
    /// Any such event at `until` is handled using the ordinary tick path.
    /// For other stops, resume the board's ordinary tick and delivery path.
    /// An external operand can enter the pipe here. Posting and servicing
    /// its request are handled by the ordinary tick at the boundary.
    /// For an already posted request, the caller also fences its response.
    /// The dirty rows hold their final values in SRAM at the returned tick.
    pub fn run_local(&mut self, until: u64) -> LocalRun {
        self.run_local_inner::<false, false>(until, &mut LocalUndo::default())
    }

    /// Run in a board-certified span, stopping at an external PC even
    /// before the refill delay, since it can change bus arbitration.
    pub fn run_local_fenced(&mut self, until: u64) -> LocalRun {
        self.run_local_inner::<true, false>(until, &mut LocalUndo::default())
    }

    /// Identify a boundary requiring the board before opening a window.
    /// This does no clock, register or SRAM work and allocates no undo data.
    pub fn local_stop_now(&mut self) -> Option<LocalStop> {
        if let Some(stop) = self
            .local_entry_stop()
            .or_else(|| self.local_boundary(None))
        {
            return Some(stop);
        }
        if !self.gateway_quiet() {
            return None;
        }
        if !self.running() {
            return Some(LocalStop::WaitingGateway);
        }
        if self
            .fetch_address_unblocked()
            .is_some_and(|address| self.own_sram(address))
        {
            return None;
        }
        if self.st.words_ready == 0 {
            return Some(LocalStop::WaitingGateway);
        }
        if self.st.immediate.is_some() {
            return None;
        }
        let bank = self.active_bank();
        let inst = decode(self.variant(), self.st.words[0]);
        (!self.can_issue::<true>(inst, bank, NO_REG)).then_some(LocalStop::WaitingGateway)
    }

    /// Run like `run_local_fenced` and retain the data needed for replay.
    pub fn run_local_reversible(&mut self, until: u64, undo: &mut LocalUndo) -> LocalRun {
        let early = if self.now() >= until {
            Some(LocalStop::Deadline)
        } else {
            self.local_stop_now()
        };
        if let Some(stop) = early {
            undo.scalars = None;
            return self.empty_run(stop);
        }
        undo.rows.clear();
        undo.registers.clear();
        undo.registers_seen = 0;
        undo.scalars = Some(LocalScalars::capture(&self.st));
        self.run_local_inner::<true, true>(until, undo)
    }

    fn empty_run(&self, stop: LocalStop) -> LocalRun {
        LocalRun {
            now: self.now(),
            stop,
            dirty: DirtySram::new(),
            #[cfg(feature = "jag-play-stats")]
            instructions: 0,
        }
    }

    /// Rewind the most recent reversible window on this core. The decoded
    /// table and undo storage remain allocated for the next window.
    pub fn undo_local(&mut self, undo: &mut LocalUndo) {
        let Some(scalars) = undo.scalars.take() else {
            return;
        };
        scalars.restore(&mut self.st);
        self.pipeline.valid = false;
        for (reg, value) in undo.registers.drain(..) {
            self.set_register(reg >> 5, reg & 31, value);
        }
        for (row, value) in undo.rows.drain(..) {
            self.st.sram[row & (SRAM_ROWS - 1)] = value;
            self.decoded.invalidate(row);
        }
    }

    /// Advance a parked gateway clock to its next board event. Calling
    /// this requires a `LocalStop::WaitingGateway` proof and no intervening
    /// host access, IRQ or gateway response.
    pub fn advance_gateway_wait_clocks(&mut self, clocks: u64) {
        debug_assert!(self.gateway_waiting());
        self.st.now += clocks;
    }

    fn gateway_waiting(&self) -> bool {
        self.st
            .gateway
            .is_some_and(|gateway| gateway.response.is_none())
    }

    fn gateway_quiet(&self) -> bool {
        self.gateway_waiting()
            && self.pipeline.count == 0
            && self.pipeline.units & (LOCAL | DIVIDER | LATE) == 0
            && (!self.running() || self.st.refill == 0)
    }

    fn run_local_inner<const FENCE: bool, const REVERSIBLE: bool>(
        &mut self,
        until: u64,
        undo: &mut LocalUndo,
    ) -> LocalRun {
        #[cfg(feature = "jag-play-stats")]
        {
            self.local_instructions = 0;
        }
        let initial_region = FENCE.then(|| self.own_sram(self.pc()));
        let mut dirty = DirtySram::new();
        let stop = if self.now() >= until {
            LocalStop::Deadline
        } else if let Some(stop) = self.local_stop_now() {
            stop
        } else {
            loop {
                match self.local_frontier::<REVERSIBLE>(initial_region, &mut dirty, undo) {
                    Err(stop) => break stop,
                    Ok(changed) => {
                        self.st.now += 1;
                        if self.now() >= until {
                            break LocalStop::Deadline;
                        }
                        if !changed {
                            if self.gateway_quiet() {
                                break LocalStop::WaitingGateway;
                            }
                            self.skip_blocked_clocks(until);
                            if self.now() >= until {
                                break LocalStop::Deadline;
                            }
                        }
                    }
                }
            }
        };
        LocalRun {
            now: self.now(),
            stop,
            dirty,
            #[cfg(feature = "jag-play-stats")]
            instructions: self.local_instructions,
        }
    }

    fn local_entry_stop(&mut self) -> Option<LocalStop> {
        if self.st.cpu_irq {
            return Some(LocalStop::CpuInterrupt);
        }
        if self.st.ctrl & STEP != 0 {
            return Some(LocalStop::SingleStep);
        }
        if !self.running() && !self.gateway_waiting() {
            return Some(LocalStop::Stopped);
        }
        // FLAGS writes fence the window. ALU and control reads cannot enable
        // a masked interrupt. Defer the full interrupt interlock if armed.
        if self.irq_cleared != 0
            || (!self.pipeline.valid && self.irq_stack_pending())
            || (self.st.flags & IMASK == 0 && self.enabled_irqs() != 0)
        {
            return Some(LocalStop::Interrupt);
        }
        // A restored queue can contain a hole. Keep the ordinary path
        // until its continuations again admit packed writeback.
        (!self.pipeline.prepare(&self.st)).then_some(LocalStop::Pipeline)
    }

    fn local_boundary(&self, initial_region: Option<bool>) -> Option<LocalStop> {
        if self.st.matrix.is_some() {
            return Some(LocalStop::Matrix);
        }
        let requesting = self.st.gateway.is_none();
        if (!requesting && !self.gateway_waiting())
            || initial_region.is_some_and(|sram| sram != self.own_sram(self.pc()))
            || (requesting
                && ((self.pipeline.units & EXTERNAL != 0
                    && self.st.external[0].is_some_and(|memory| self.operand_ready(memory)))
                    || self
                        .fetch_address_unblocked()
                        .is_some_and(|address| !self.own_sram(address))))
        {
            return Some(LocalStop::Gateway);
        }
        if self.pipeline.units & LOCAL != 0
            && let Some(memory) = self.st.local.filter(|memory| self.operand_ready(*memory))
        {
            if self.local_device(memory.address) {
                return Some(LocalStop::Device);
            }
            if memory.kind == Kind::Write && self.control_offset(memory.address).is_some() {
                return Some(LocalStop::ControlWrite);
            }
        }
        None
    }

    fn local_frontier<const REVERSIBLE: bool>(
        &mut self,
        initial_region: Option<bool>,
        dirty: &mut DirtySram,
        undo: &mut LocalUndo,
    ) -> Result<bool, LocalStop> {
        if let Some(stop) = self.local_boundary(initial_region) {
            return Err(stop);
        }
        let local = if self.pipeline.units & LOCAL == 0 {
            None
        } else {
            self.st.local.filter(|memory| self.operand_ready(*memory))
        };
        if self.pipeline.units & DIVIDER != 0 {
            self.advance_divider();
        }
        if let Some(memory) = local {
            self.st.local = None;
            self.pipeline.update_units(&self.st);
            if memory.kind == Kind::Write && self.own_sram(memory.address) {
                let row = (memory.address - self.variant().sram_base()) >> 2;
                self.record_write::<REVERSIBLE>(row, dirty, undo);
                if memory.width == Width::Phrase && self.own_sram(memory.address + 4) {
                    self.record_write::<REVERSIBLE>(row + 1, dirty, undo);
                }
            }
            let data = self.service_local(memory);
            self.finish_memory(memory, data);
        }

        let retiring = self.ready_result::<true>();
        let retiring_reg = retiring.map_or(NO_REG, |slot| {
            let register = self.st.results[slot].map_or(NO_REG, |r| r.register);
            self.commit_local::<REVERSIBLE>(slot, undo);
            register
        });
        let late_operand = self.pipeline.units & LATE != 0 && self.read_indexed_store(None);
        let running = self.running();
        let progressed = if !running {
            false
        } else if self.pipeline.units & LOCAL != 0 && self.flags_store_pending() {
            // A pending FLAGS store holds issue before its transfer edge.
            false
        } else if self.st.refill != 0 {
            self.st.refill -= 1;
            self.st.refill == 0
        } else if self.st.immediate.is_some() {
            let consumed = self.st.words_ready != 0;
            self.continue_immediate(None);
            if retiring.is_none()
                && let Some(slot) = self.ready_result::<true>()
            {
                self.commit_local::<REVERSIBLE>(slot, undo);
            }
            consumed
        } else if self.st.words_ready != 0
            && !late_operand
            && (retiring.is_none() || self.ready_result::<true>().is_none())
        {
            let bank = self.active_bank();
            let word = self.st.words[0];
            let address = self.debug_fetch_address(self.pc());
            let variant = self.variant();
            let inst = if self.own_sram(address) {
                self.decoded.instruction(variant, address, word)
            } else {
                decode(variant, word)
            };
            let issued = self.can_issue::<true>(inst, bank, retiring_reg)
                && self.issue::<false>(inst, bank, word, None, None);
            #[cfg(feature = "jag-play-stats")]
            {
                self.local_instructions += u64::from(issued);
            }
            issued
        } else {
            false
        };

        // A data transfer owns the same port that would replenish prefetch.
        let mut fetched = false;
        if running
            && local.is_none()
            && let Some(address) = self.fetch_address_unblocked()
            && self.own_sram(address)
        {
            let row = ((address - self.variant().sram_base()) >> 2) as usize;
            self.deliver_pair(address, self.st.sram[row & 2047]);
            fetched = true;
        }
        Ok(progressed || retiring.is_some() || late_operand || local.is_some() || fetched)
    }

    fn commit_local<const REVERSIBLE: bool>(&mut self, slot: usize, undo: &mut LocalUndo) {
        if REVERSIBLE && let Some(latch) = self.st.results[slot] {
            let bit = Self::register_bit(latch.register);
            if bit & !undo.registers_seen != 0 {
                undo.registers_seen |= bit;
                undo.registers
                    .push((latch.register, self.register(latch.register)));
            }
        }
        self.commit(slot);
    }

    fn record_write<const REVERSIBLE: bool>(
        &self,
        row: u32,
        dirty: &mut DirtySram,
        undo: &mut LocalUndo,
    ) {
        if dirty.mark(row) && REVERSIBLE {
            let index = row as usize & (SRAM_ROWS - 1);
            undo.rows.push((index, self.st.sram[index]));
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a nonzero refill bounds skipped ticks to fewer than three"
    )]
    fn skip_blocked_clocks(&mut self, until: u64) {
        let now = self.now();
        let mut wake = until;
        let refilling = self.running() && self.st.refill != 0 && !self.flags_store_pending();
        if refilling {
            // The final decrement can fetch immediately, in the same tick.
            wake = wake.min(now + u64::from(self.st.refill - 1));
        } else if self.st.gateway.is_none()
            && self
                .fetch_address_unblocked()
                .is_some_and(|address| !self.own_sram(address))
        {
            // The previous tick may have lowered the refill count or
            // consumed the word that made an external fetch eligible.
            return;
        }
        wake = wake.min(self.pipeline.earliest);
        if self.pipeline.units & DIVIDER != 0
            && let Some(divider) = self.st.divider
        {
            wake = wake.min(divider.result.ready);
        }
        if self.pipeline.units & (LOCAL | EXTERNAL) != 0 {
            let waiting = self.st.gateway.is_some();
            let first = self.st.external[0].filter(|memory| !waiting || memory.late_read);
            let queued_late = self.st.external[1].filter(|memory| memory.late_read);
            for memory in [self.st.local, first, queued_late].into_iter().flatten() {
                let lead = if memory.late_read { 2 } else { 0 };
                wake = wake.min(memory.ready.saturating_sub(lead));
            }
        }
        let elapsed = wake.saturating_sub(now);
        if elapsed != 0 {
            if refilling {
                self.st.refill -= elapsed as u8;
            }
            // The divider checks readiness at the last clock it processes.
            self.st.now = wake - 1;
            if self.pipeline.units & DIVIDER != 0 {
                self.advance_divider_by(elapsed);
            }
            self.st.now = wake;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{GO, ResultLatch};

    #[test]
    fn restored_writeback_hole_stops_before_mutating_state() {
        let mut original = Cpu::new(Variant::Gpu);
        original.st.ctrl |= GO;
        original.st.results[2] = Some(ResultLatch {
            register: 3,
            value: 42,
            ..ResultLatch::default()
        });
        let mut restored = Cpu::from_state(original.state()).unwrap();
        let run = restored.run_local(40);
        assert_eq!((run.now, run.stop), (0, LocalStop::Pipeline));
        assert_eq!(restored.state(), original.state());
    }
}

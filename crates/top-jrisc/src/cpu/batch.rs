// SPDX-License-Identifier: MPL-2.0
//! Bounded execution of the canonical pipeline between board events.
//!
//! The order at an active edge is the one in `tick_inner`. After a blocked
//! issue, only a producer's retirement, a memory phase or fetch can change
//! the decision. Skip to the next such edge, preserving the divider even at
//! cuts inside an otherwise quiet span.

use alloc::{boxed::Box, vec, vec::Vec};

use super::Cpu;
use crate::decode::{Decoded, decode};
use crate::state::{IMASK, NO_REG, STEP};
use crate::{Continuation, Kind, Variant, Width};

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
#[derive(Clone, Debug, Eq, PartialEq)]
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

/// Undo record for one speculative window, containing only scalar state and
/// the first overwritten value of each written SRAM row.
pub struct LocalUndo {
    scalars: Continuation,
    irq_cleared: u8,
    rows: Vec<(usize, u32)>,
}

#[cfg(feature = "jag-play-stats")]
impl LocalUndo {
    /// Scalar checkpoint payload and the retained SRAM journal payload.
    #[must_use]
    pub fn payload_bytes(&self) -> (usize, usize) {
        (
            core::mem::size_of::<Continuation>() + 1,
            core::mem::size_of_val(self.rows.as_slice()),
        )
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
    /// The dirty rows hold their final values in SRAM at the returned tick.
    pub fn run_local(&mut self, until: u64) -> LocalRun {
        self.run_local_inner::<false>(until, &mut Vec::new())
    }

    /// Run under the `run_local` contract and record enough state to rewind.
    /// Stop at an external PC even while its refill delay is still pending,
    /// since the PC can then change the core's board arbitration rank.
    pub fn run_local_reversible(&mut self, until: u64) -> (LocalRun, LocalUndo) {
        let mut undo = LocalUndo {
            scalars: self.st.continuation(),
            irq_cleared: self.irq_cleared,
            rows: Vec::new(),
        };
        let run = self.run_local_inner::<true>(until, &mut undo.rows);
        (run, undo)
    }

    /// Rewind a reversible window on the same core before committing any
    /// board effects from it. Its decoded cache remains available.
    pub fn undo_local(&mut self, undo: LocalUndo) {
        self.st.restore_continuation(undo.scalars);
        self.irq_cleared = undo.irq_cleared;
        for (row, value) in undo.rows {
            self.st.sram[row & (SRAM_ROWS - 1)] = value;
            self.decoded.invalidate(row);
        }
    }

    fn run_local_inner<const REVERSIBLE: bool>(
        &mut self,
        until: u64,
        undo: &mut Vec<(usize, u32)>,
    ) -> LocalRun {
        #[cfg(feature = "jag-play-stats")]
        {
            self.local_instructions = 0;
        }
        let mut dirty = DirtySram::new();
        let stop = if self.now() >= until {
            LocalStop::Deadline
        } else if let Some(stop) = self.local_entry_stop() {
            stop
        } else {
            loop {
                match self.local_frontier::<REVERSIBLE>(&mut dirty, undo) {
                    Err(stop) => break stop,
                    Ok(changed) => {
                        self.st.now += 1;
                        if self.now() >= until {
                            break LocalStop::Deadline;
                        }
                        if !changed {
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

    fn local_entry_stop(&self) -> Option<LocalStop> {
        if self.st.cpu_irq {
            return Some(LocalStop::CpuInterrupt);
        }
        if self.st.ctrl & STEP != 0 {
            return Some(LocalStop::SingleStep);
        }
        if !self.running() {
            return Some(LocalStop::Stopped);
        }
        // FLAGS writes fence the window. ALU and control reads cannot enable
        // a masked interrupt. Defer the full interrupt interlock if armed.
        if self.irq_cleared != 0
            || self.irq_stack_pending()
            || (self.st.flags & IMASK == 0 && self.enabled_irqs() != 0)
        {
            return Some(LocalStop::Interrupt);
        }
        // Ordinary issue, commit and memory service preserve a packed queue.
        self.st
            .results
            .iter()
            .skip_while(|slot| slot.is_some())
            .any(Option::is_some)
            .then_some(LocalStop::Pipeline)
    }

    fn local_frontier<const REVERSIBLE: bool>(
        &mut self,
        dirty: &mut DirtySram,
        undo: &mut Vec<(usize, u32)>,
    ) -> Result<bool, LocalStop> {
        if self.st.matrix.is_some() {
            return Err(LocalStop::Matrix);
        }
        if self.st.gateway.is_some()
            || self.st.external[0].is_some_and(|memory| self.operand_ready(memory))
            || self
                .fetch_address_unblocked()
                .is_some_and(|address| !self.own_sram(address))
            || ((REVERSIBLE || self.st.words_ready != 0) && !self.own_sram(self.pc()))
        {
            return Err(LocalStop::Gateway);
        }
        let local = self.st.local.filter(|memory| self.operand_ready(*memory));
        if let Some(memory) = local {
            if self.local_device(memory.address) {
                return Err(LocalStop::Device);
            }
            if memory.kind == Kind::Write && self.control_offset(memory.address).is_some() {
                return Err(LocalStop::ControlWrite);
            }
        }

        self.advance_divider();
        if let Some(memory) = local {
            self.st.local = None;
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
            self.commit(slot);
            register
        });
        let late_operand = self.read_indexed_store(None);
        let progressed = if self.flags_store_pending() {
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
                self.commit(slot);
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
            let inst = self.decoded.instruction(variant, address, word);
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
        if local.is_none()
            && let Some(address) = self.fetch_address_unblocked()
            && self.own_sram(address)
        {
            let row = ((address - self.variant().sram_base()) >> 2) as usize;
            self.deliver_pair(address, self.st.sram[row & 2047]);
            fetched = true;
        }
        Ok(progressed || retiring.is_some() || late_operand || local.is_some() || fetched)
    }

    fn record_write<const REVERSIBLE: bool>(
        &self,
        row: u32,
        dirty: &mut DirtySram,
        undo: &mut Vec<(usize, u32)>,
    ) {
        if dirty.mark(row) && REVERSIBLE {
            let index = row as usize & (SRAM_ROWS - 1);
            undo.push((index, self.st.sram[index]));
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a nonzero refill bounds skipped ticks to fewer than three"
    )]
    fn skip_blocked_clocks(&mut self, until: u64) {
        let now = self.now();
        let mut wake = until;
        let refilling = self.st.refill != 0 && !self.flags_store_pending();
        if refilling {
            // The final decrement can fetch immediately, in the same tick.
            wake = wake.min(now + u64::from(self.st.refill - 1));
        } else if self
            .fetch_address_unblocked()
            .is_some_and(|address| !self.own_sram(address))
        {
            // The previous tick may have lowered the refill count or
            // consumed the word that made an external fetch eligible.
            return;
        }
        for result in self
            .st
            .results
            .iter()
            .take_while(|slot| slot.is_some())
            .flatten()
        {
            wake = wake.min(result.ready);
        }
        if let Some(divider) = self.st.divider {
            wake = wake.min(divider.result.ready);
        }
        let queued_late = self.st.external[1].filter(|memory| memory.late_read);
        for memory in [self.st.local, self.st.external[0], queued_late]
            .into_iter()
            .flatten()
        {
            let lead = if memory.late_read { 2 } else { 0 };
            wake = wake.min(memory.ready.saturating_sub(lead));
        }
        let elapsed = wake.saturating_sub(now);
        if elapsed != 0 {
            if refilling {
                self.st.refill -= elapsed as u8;
            }
            // The divider checks readiness at the last clock it processes.
            self.st.now = wake - 1;
            self.advance_divider_by(elapsed);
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

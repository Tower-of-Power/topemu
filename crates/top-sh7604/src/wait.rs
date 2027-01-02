// SPDX-License-Identifier: MPL-2.0
//! A wait loop advanced in one step to just before the event that ends it.
//!
//! A game that waits for its next field reads a flag over and over, and often
//! counts the passes in memory. Every pass is the same until an interrupt,
//! another bus master or a timer changes something. This module proves that a
//! pass repeats, moves the core a whole number of passes ahead and lets the
//! phase loop of `master.rs`, the model it stands in for, run the rest.
//!
//! #### Guard
//!
//! All of these hold, or nothing is skipped:
//!
//! 1. The core stood at the same loop head, after the same branch, twice in
//!    one call of `run`. Its state was the same both times, except for times,
//!    which all moved by the same span, and the counter of rule 4.
//! 2. A walk over the instructions in the cache, on a copy of the registers,
//!    comes back to the loop head. It meets only register forms, branches,
//!    loads and at most one store. The instructions and bus cycles it counts
//!    are those that the measured passes retired and requested, so each
//!    fetch and each cached load of a pass hits.
//! 3. A load either hits the cache or goes around it through the 001 alias.
//!    The value of the second kind is not known here. Only the branch that
//!    closes the loop may depend on it, since that branch was just taken.
//! 4. The store writes `cell + constant` back to the cached cell it was
//!    loaded from. The constant comes from ADD #imm. No address, test, branch
//!    or other load depends on the cell, and its bytes overlap no instruction
//!    and no other operand of the pass. Addresses are compared by bits 28-0,
//!    so an alias of the cell counts as the cell.
//! 5. A register that a pass reads before it writes has its old value again
//!    at the end of the pass. A register that holds the counter at the loop
//!    head is written before it is read.
//! 6. [`Bus::holds_until`] vouched for every operand at the first of the two
//!    times, so its answer covers the measured passes too, and no on-chip DMA
//!    transfer is due since then. The same answer says that the bus was idle
//!    at the loop head, so no cycle of a pass waits for the pass before it.
//!
//! The skip ends before the lowest of those answers, the bound of the call,
//! the bound of the bus and the next interrupt arbitration, which covers the
//! pins and every on-chip interrupt source. An on-chip event without an
//! interrupt cannot be seen from inside the loop, because on-chip addresses
//! fail rule 3, and the peripherals advance by time and not by pass.
//!
//! At least one measured span stays before that bound and before the end of
//! the step budget. Its passes run on the model. They store the counter
//! through the bus and rewrite the request and operand latches, so the caller
//! finds the state, the memory and the bus of a run without skips.
//!
//! The skip is a proved fast path (`docs/process/FAST-PATHS.md`). It is off
//! until [`Sh7604::set_wait_skip`] turns it on, and while the bus observes
//! the core. The tests are in `tests/fold/wait.rs`.
use super::{
    Bus, Decoded, I, Memory, Operand, ProcessorTime, SH2_TICKS, Scalars, Sh7604, Size, cache,
};
use crate::isa::{self, Load};
use alloc::boxed::Box;
use top_bus::Hold;

/// The most instructions in one pass.
const LONGEST: u32 = 24;
/// The most operands in one pass, without the counter.
const OPERANDS: usize = 8;
/// The longest sequence of passes that can repeat as a whole.
const PERIOD: u8 = 8;
/// How many passes of a refused loop go by before it is looked at again.
const REST: u16 = 64;

/// Derived from the run in progress; never saved.
pub(super) struct Waits {
    /// The loop head under measurement.
    mark: Option<Mark>,
    /// Nothing more can be skipped before this tick.
    settled: u64,
    refused: [Refusal; 8],
}
struct Mark {
    /// The branch that led to the loop head.
    from: u32,
    steps: u32,
    retired: u64,
    /// Passes since the mark.
    passes: u8,
    /// Passes after which the mark moves on, if the state did not repeat.
    reach: u8,
    /// The lowest answer of the bus about the operands.
    held: u64,
    pass: Pass,
    state: Scalars,
}
#[derive(Clone, Copy)]
struct Refusal {
    head: u32,
    left: u16,
}

impl Waits {
    fn new() -> Box<Self> {
        Box::new(Self {
            mark: None,
            settled: 0,
            refused: [Refusal { head: 0, left: 0 }; 8],
        })
    }
    /// A measurement does not outlive a call: the pins can change after it.
    pub fn restart(&mut self) {
        self.mark = None;
        self.settled = 0;
    }
    fn refuse(&mut self, head: u32) {
        self.mark = None;
        self.refused[slot_of(head)] = Refusal { head, left: REST };
    }
    /// Whether `head` was refused not long ago. Counts the pass.
    fn rests(&mut self, head: u32) -> bool {
        let entry = &mut self.refused[slot_of(head)];
        let rests = entry.head == head && entry.left != 0;
        if rests {
            entry.left -= 1;
            self.mark = None;
        }
        rests
    }
}
fn slot_of(head: u32) -> usize {
    (head as usize >> 1) & 7
}

/// What the walk knows about a register.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    /// The copy of the registers holds it.
    Known,
    /// It depends on a value read around the cache.
    Held,
    /// The cell as loaded in this pass, plus this much.
    Count(u32),
}

/// One pass, as the walk found it.
struct Pass {
    instructions: u32,
    cycles: u32,
    operands: [(u32, Size); OPERANDS],
    used: usize,
    store: Option<Operand>,
    /// Added to the cell in each pass.
    constant: u32,
    /// The registers at the end of the pass.
    values: [Value; 16],
}

/// The address as the chip puts it out.
fn external(address: u32) -> u32 {
    address & 0x1fff_ffff
}
fn overlap(a: (u32, Size), b: (u32, Size)) -> bool {
    let [(a, a_len), (b, b_len)] = [a, b].map(|(at, size)| (external(at), size as u32));
    a < b + b_len && b < a + a_len
}
fn aligned(op: &Operand) -> bool {
    op.address & (op.size as u32 - 1) == 0
}

/// What a register form reads and writes, as register masks.
struct Form {
    reads: u16,
    writes: u16,
    reads_t: bool,
    writes_t: bool,
}
/// The forms that the walk follows. The others end it.
fn form(op: I, word: u16) -> Option<Form> {
    let n = 1_u16 << (word >> 8 & 15);
    let m = 1_u16 << (word >> 4 & 15);
    let (reads, writes, writes_t) = match op {
        I::Nop => (0, 0, false),
        I::MovImm | I::Movt => (0, n, false),
        I::Mov
        | I::SwapB
        | I::SwapW
        | I::Neg
        | I::Not
        | I::Extub
        | I::Extuw
        | I::Extsb
        | I::Extsw => (m, n, false),
        I::Add | I::Sub | I::And | I::Or | I::Xor | I::Xtrct => (n | m, n, false),
        I::AddImm | I::Shll2 | I::Shll8 | I::Shll16 | I::Shlr2 | I::Shlr8 | I::Shlr16 => {
            (n, n, false)
        }
        I::Shll | I::Shal | I::Shlr | I::Shar | I::Rotl | I::Rotr => (n, n, true),
        I::Tst | I::Eq | I::Hs | I::Hi | I::Ge | I::Gt | I::Str => (n | m, 0, true),
        I::Pz | I::Pl => (n, 0, true),
        I::EqImm | I::Tsti => (1, 0, true),
        I::Andi | I::Ori | I::Xori => (1, 1, false),
        I::Clrt | I::Sett => (0, 0, true),
        _ => return None,
    };
    Some(Form {
        reads,
        writes,
        reads_t: matches!(op, I::Movt),
        writes_t,
    })
}

impl Memory {
    /// Whether the record of the last request is the same but for the token,
    /// the time and the data, which each request renews.
    fn repeats(&self, next: &Self) -> bool {
        let Self {
            active,
            grant,
            open_wait,
            req,
            fill,
            beat,
            way,
            original,
            size,
        } = self;
        let last = top_bus::StampedCycle {
            seq: next.req.seq,
            data: next.req.data,
            request: next.req.request,
            ..*req
        };
        (active, grant, open_wait, fill, beat, way, original, size)
            == (
                &next.active,
                &next.grant,
                &next.open_wait,
                &next.fill,
                &next.beat,
                &next.way,
                &next.original,
                &next.size,
            )
            && last == next.req
    }
}

impl Scalars {
    /// Whether `next` is this state one span later. The caller compares the
    /// sixteen registers, which can hold the counter. The pattern names every
    /// field, so that a new one has to be placed here.
    #[allow(clippy::too_many_lines)]
    fn repeats(&self, next: &Self) -> bool {
        let span = next.now.wrapping_sub(self.now);
        // A latched time either stayed or moved with the pass.
        let moved = |from: u64, to: u64| to == from || to.wrapping_sub(from) == span;
        let latched = |from: Option<u64>, to: Option<u64>| match (from, to) {
            (Some(from), Some(to)) => moved(from, to),
            (from, to) => from == to,
        };
        let Self {
            // Written by a save.
            behaviour_rev: _,
            class_id: _,
            class_rev: _,
            interlocks,
            stalls,
            break_after,
            dma_fault_seen,
            asynchronous_entry,
            vector_gap,
            // Operand and bus latches: a pass that changes them writes them
            // again, and nothing reads them across an instruction boundary.
            latch: _,
            values: _,
            last_bus: _,
            fetch_pair,
            maskable_entry,
            queue_mask,
            pending_mask,
            discard,
            regs,
            cache,
            // They advance by time, and the walk rejects on-chip operands.
            peripherals: _,
            id_sample,
            id_level,
            ma_start,
            ma_level,
            nmi_ready,
            shared_ex,
            target_pair,
            pending_pair,
            older_pair,
            older_addr,
            older_mask,
            pending_addr,
            now: _,
            stage,
            mem,
            // The caller checks the number of requests.
            seq: _,
            slot,
            word,
            operand,
            slots,
            external_slots,
            queue_addr,
            queue,
            vector,
            stack_pc,
            stack_sr,
            reset_id,
            reset_base,
            fetch_addr,
            irq_defer,
            nmi_seen,
            nmi_accepted,
            break_accepted,
            qualified,
            filter,
            left_power_on_reset,
        } = self;
        let flags = |s: &Self| {
            [
                s.break_after,
                s.dma_fault_seen,
                s.asynchronous_entry,
                s.vector_gap,
                s.fetch_pair,
                s.maskable_entry,
                s.discard,
                s.irq_defer,
                s.left_power_on_reset,
            ]
        };
        // A branch leaves the core at the instruction boundary, after its slot,
        // or at the edge that refills the queue.
        let (now, then) = (stage.properties(), next.stage.properties());
        [
            *break_after,
            *dma_fault_seen,
            *asynchronous_entry,
            *vector_gap,
            *fetch_pair,
            *maskable_entry,
            *discard,
            *irq_defer,
            *left_power_on_reset,
        ] == flags(next)
            && (now.idle && then.idle || now.refill && then.refill)
            && isa::Registers {
                r: next.regs.r,
                ..*regs
            } == next.regs
            && (*queue, *queue_addr, *queue_mask) == (next.queue, next.queue_addr, next.queue_mask)
            && (*pending_pair, *pending_addr, *pending_mask)
                == (next.pending_pair, next.pending_addr, next.pending_mask)
            && (*older_pair, *older_addr, *older_mask)
                == (next.older_pair, next.older_addr, next.older_mask)
            && (*target_pair, *slot, *fetch_addr) == (next.target_pair, next.slot, next.fetch_addr)
            && (*word, *operand, *slots, *external_slots, *stalls)
                == (
                    next.word,
                    next.operand,
                    next.slots,
                    next.external_slots,
                    next.stalls,
                )
            && (*id_level, *ma_level, *qualified) == (next.id_level, next.ma_level, next.qualified)
            && latched(*id_sample, next.id_sample)
            && latched(*shared_ex, next.shared_ex)
            && moved(*ma_start, next.ma_start)
            && (interlocks.load, interlocks.multiplier_free)
                == (next.interlocks.load, next.interlocks.multiplier_free)
            && (*vector, *stack_pc, *stack_sr, *reset_id, *reset_base)
                == (
                    next.vector,
                    next.stack_pc,
                    next.stack_sr,
                    next.reset_id,
                    next.reset_base,
                )
            && (*nmi_ready, *nmi_seen, *nmi_accepted, *break_accepted)
                == (
                    next.nmi_ready,
                    next.nmi_seen,
                    next.nmi_accepted,
                    next.break_accepted,
                )
            && (filter.since, filter.raw, filter.pending, filter.settled)
                == (
                    next.filter.since,
                    next.filter.raw,
                    next.filter.pending,
                    next.filter.settled,
                )
            && mem.repeats(&next.mem)
            && cache.ccr == next.cache.ccr
            && cache.lru == next.cache.lru
            && cache.tags == next.cache.tags
    }
}

impl Sh7604 {
    /// Skip wait loops on a bus that answers [`Bus::holds_until`]. The result
    /// of a run does not change. It takes effect only with the fast paths on.
    pub fn set_wait_skip(&mut self, enabled: bool) {
        if enabled != self.waits.is_some() {
            self.waits = enabled.then(Waits::new);
        }
    }
    #[must_use]
    pub fn wait_skip(&self) -> bool {
        self.waits.is_some()
    }

    /// The branch at `from` has run. Skip the passes that follow if it closed
    /// a wait loop. Returns the steps left.
    #[inline]
    pub(super) fn after_branch<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &B,
        until: u64,
        steps: u32,
        from: u32,
    ) -> u32 {
        if B::OBSERVED
            || B::COUNT_STEPS
            || B::CACHED_READS
            || B::SH2_TRACE
            || cfg!(feature = "phase-measurement")
            || self.waits.is_none()
            || from.wrapping_sub(self.s.regs.pc) > 2 * LONGEST
        {
            return steps;
        }
        let Some(mut waits) = self.waits.take() else {
            return steps;
        };
        let left = self.close_loop(&mut waits, bus, until, steps, from);
        self.waits = Some(waits);
        left
    }

    #[inline(never)]
    fn close_loop<B: Bus<ProcessorTime>>(
        &mut self,
        waits: &mut Waits,
        bus: &B,
        until: u64,
        steps: u32,
        from: u32,
    ) -> u32 {
        let s = &self.s;
        let head = s.regs.pc;
        if s.now < waits.settled || waits.rests(head) {
            return steps;
        }
        // A level can still be on its way through the comparator, and the
        // samples of the next passes would not be those of the last.
        if steps == 0
            || s.mem.active
            || s.slot.is_some()
            || s.now.saturating_sub(s.filter.since) < 5 * u64::from(SH2_TICKS)
        {
            waits.mark = None;
            return steps;
        }
        let Some(mark) = waits.mark.as_mut().filter(|mark| mark.from == from) else {
            self.measure(waits, bus, from, steps, 1);
            return steps;
        };
        mark.passes += 1;
        if !self.repeated(mark) {
            // The first pass can differ from the rest, and passes of two
            // lengths can alternate. Measure again, over twice the passes.
            if mark.passes >= mark.reach {
                let reach = mark.reach * 2;
                if reach > PERIOD {
                    waits.refuse(head);
                } else {
                    self.measure(waits, bus, from, steps, reach);
                }
            }
            return steps;
        }
        let bound = until
            .min(bus.until())
            .min(bus.boundary_horizon())
            .min(self.irq_horizon)
            .min(mark.held);
        let left = if self.dma_due(mark.state.now, bound) {
            steps
        } else {
            self.skip(mark, bound, steps)
        };
        waits.settled = bound;
        waits.mark = None;
        left
    }

    /// Put the mark at the current loop head, or refuse the loop. Most loops
    /// count or copy, and the walk tells before the state is kept.
    fn measure<B: Bus<ProcessorTime>>(
        &self,
        waits: &mut Waits,
        bus: &B,
        from: u32,
        steps: u32,
        reach: u8,
    ) {
        let now = self.s.now;
        let found = self.walk_pass(from).and_then(|pass| {
            let held = pass.operands[..pass.used]
                .iter()
                .map(|&(at, size)| (at, size, Hold::Read))
                .chain(pass.store.map(|op| (op.address, op.size, Hold::Count)))
                .map(|(at, size, hold)| bus.holds_until(now, external(at), size, hold))
                .min()
                .unwrap_or(u64::MAX);
            (held > now).then_some((pass, held))
        });
        if let Some((pass, held)) = found {
            waits.mark = Some(Mark {
                from,
                steps,
                retired: self.retired,
                passes: 0,
                reach,
                held,
                pass,
                state: self.s,
            });
        } else {
            waits.refuse(self.s.regs.pc);
        }
    }

    /// Whether the passes since `mark` were those of the walk and left the
    /// state that they found.
    fn repeated(&self, mark: &Mark) -> bool {
        let (s, pass) = (&self.s, &mark.pass);
        let passes = u32::from(mark.passes);
        self.retired.wrapping_sub(mark.retired) == u64::from(pass.instructions * passes)
            && s.seq.wrapping_sub(mark.state.seq) == pass.cycles * passes
            && mark.state.repeats(s)
            && (0..16).all(|i| {
                mark.state.regs.r[i] == s.regs.r[i] || matches!(pass.values[i], Value::Count(_))
            })
    }

    /// Repeat the measured span as often as it fits before `bound` and into
    /// the budget, less one.
    fn skip(&mut self, mark: &Mark, bound: u64, steps: u32) -> u32 {
        let (before, pass) = (&mark.state, &mark.pass);
        let s = &mut self.s;
        let span = s.now - before.now;
        let spent = mark.steps - steps;
        if span == 0 || spent == 0 {
            return steps;
        }
        let fits = bound.saturating_sub(s.now) / span;
        let Ok(times) = u32::try_from(fits.min(u64::from(steps / spent)).saturating_sub(1)) else {
            return steps;
        };
        if times == 0 {
            return steps;
        }
        let passes = times.wrapping_mul(u32::from(mark.passes));
        let ahead = u64::from(times) * span;
        // A latched time that the pass renews moves with it.
        let shift = |was: u64, is: u64| if was == is { is } else { is + ahead };
        s.id_sample = s
            .id_sample
            .map(|at| shift(before.id_sample.unwrap_or(at), at));
        s.shared_ex = s
            .shared_ex
            .map(|at| shift(before.shared_ex.unwrap_or(at), at));
        s.ma_start = shift(before.ma_start, s.ma_start);
        s.now += ahead;
        s.seq = s
            .seq
            .wrapping_add(times.wrapping_mul(s.seq.wrapping_sub(before.seq)));
        self.retired = self
            .retired
            .wrapping_add(u64::from(times) * self.retired.wrapping_sub(mark.retired));
        if let Some(op) = pass.store
            && let Some(way) = s.cache.lookup(op.address)
        {
            let index = cache::index(way, op.address);
            let cell = cache::get(&self.data, index, op.size)
                .wrapping_add(pass.constant.wrapping_mul(passes));
            cache::put(&mut self.code_lines, &mut self.data, index, op.size, cell);
            // The registers are those that the last skipped pass left.
            let loaded = isa::sign(cell.wrapping_sub(pass.constant), op.size);
            for (register, value) in s.regs.r.iter_mut().zip(&pass.values) {
                if let Value::Count(added) = value {
                    *register = loaded.wrapping_add(*added);
                }
            }
        }
        #[cfg(feature = "fold-coverage")]
        {
            self.fold_coverage.wait_skips += 1;
            self.fold_coverage.wait_passes += u64::from(passes);
        }
        steps - times * spent
    }

    /// The pass that starts at the current instruction, if it is one that can
    /// repeat.
    fn walk_pass(&self, from: u32) -> Option<Pass> {
        let pass = self.walk(from, None)?;
        // Now that the cell is known, follow it through the pass.
        match pass.store {
            Some(cell) => self.walk(from, Some(cell)),
            None => Some(pass),
        }
    }

    /// The instruction that a cached fetch at `pc` delivers.
    fn cached_word(&self, pc: u32) -> Option<u16> {
        let word = u16::try_from(self.cached(pc, Size::Word)?).ok()?;
        let mask = self
            .fetch_mask
            .map_or(0, |mask| (mask.word)(mask.key, pc & !3));
        Some(word ^ mask)
    }
    /// The value of a cached read that hits. The LRU stays as it is.
    fn cached(&self, address: u32, size: Size) -> Option<u32> {
        if address >> 29 != 0 {
            return None;
        }
        let way = self.s.cache.lookup(address)?;
        Some(cache::get(&self.data, cache::index(way, address), size))
    }

    /// Follow one pass on a copy of the registers.
    #[allow(clippy::too_many_lines)]
    fn walk(&self, from: u32, cell: Option<Operand>) -> Option<Pass> {
        let start = &self.s.regs;
        if self.s.cache.ccr & 1 == 0 || self.s.peripherals.ubc.enabled() {
            return None;
        }
        let mut regs = *start;
        let mut pass = Pass {
            instructions: 0,
            cycles: 0,
            operands: [(0, Size::Byte); OPERANDS],
            used: 0,
            store: None,
            constant: 0,
            values: [Value::Known; 16],
        };
        let mut t_held = false;
        let mut slot: Option<u32> = None;
        // Registers read before the pass wrote them, and those it wrote.
        let (mut inherited, mut written) = (0_u16, 0_u16);
        let mut counting = false;
        let known = |values: &[Value; 16], mask: u16| {
            (0..16).all(|i| mask & 1 << i == 0 || values[i] == Value::Known)
        };
        for _ in 0..LONGEST {
            let pc = regs.pc;
            let decoded = Decoded::new(self.cached_word(pc)?);
            let (op, word) = (decoded.op, decoded.word);
            if cell.is_some_and(|cell| overlap((cell.address, cell.size), (pc, Size::Word))) {
                return None;
            }
            pass.instructions += 1;
            let in_slot = slot.is_some();
            let mut after = slot.take().unwrap_or(pc.wrapping_add(2));
            if isa::branch(op) {
                let target = if matches!(op, I::Jmp | I::Jsr | I::Braf | I::Bsrf) {
                    1 << (word >> 8 & 15)
                } else {
                    0
                };
                if in_slot || !known(&pass.values, target) {
                    return None;
                }
                inherited |= target & !written;
                if t_held && matches!(op, I::Bt | I::Bf | I::Bts | I::Bfs) {
                    if pc != from {
                        return None;
                    }
                    // It was taken to get here.
                    regs.sr = regs.sr & !1 | u32::from(matches!(op, I::Bt | I::Bts));
                }
                (after, slot, _) = regs.branch_flow(op, word, self.config.isa.untaken_slot);
            } else if let Some(load) = Load::decode(op) {
                let sources = load.sources(word);
                if !known(&pass.values, sources) {
                    return None;
                }
                inherited |= sources & !written;
                let base = if in_slot {
                    after.wrapping_add(2)
                } else {
                    pc.wrapping_add(4)
                };
                let operand = load.address(&regs, word, base);
                if !aligned(&operand) {
                    return None;
                }
                let place = (operand.address, operand.size);
                let count = cell.filter(|cell| overlap((cell.address, cell.size), place));
                let value = if let Some(cell) = count {
                    if counting || place != (cell.address, cell.size) {
                        return None;
                    }
                    counting = true;
                    Value::Count(0)
                } else {
                    *pass.operands.get_mut(pass.used)? = place;
                    pass.used += 1;
                    if operand.address >> 29 == 1 {
                        pass.cycles += 1;
                        Value::Held
                    } else {
                        Value::Known
                    }
                };
                let data = if value == Value::Held {
                    0
                } else {
                    self.cached(operand.address, operand.size)?
                };
                let moved = regs.r;
                load.postincrement(&mut regs, word, operand.address);
                for (i, was) in moved.iter().enumerate() {
                    written |= u16::from(regs.r[i] != *was) << i;
                }
                load.writeback(&mut regs, word, data);
                let dest = load.destination(word);
                written |= 1 << dest;
                pass.values[dest] = value;
            } else if isa::store(op) {
                let (address, data) = isa::store_registers(op, word);
                if pass.store.is_some() || !known(&pass.values, address) {
                    return None;
                }
                inherited |= (address | 1 << data) & !written;
                let was = regs.r;
                let operand = regs.store_operand(op, word);
                regs.predecrement(op, word, operand.address);
                // A push moves its pointer on, so the pass cannot repeat.
                if regs.r != was || !aligned(&operand) {
                    return None;
                }
                self.cached(operand.address, operand.size)?;
                if let Some(cell) = cell {
                    let Value::Count(constant) = pass.values[data] else {
                        return None;
                    };
                    if (operand.address, operand.size) != (cell.address, cell.size) {
                        return None;
                    }
                    pass.constant = constant;
                }
                pass.cycles += 1;
                pass.store = Some(operand);
            } else {
                let form = form(op, word)?;
                let n = usize::from(word >> 8 & 15);
                let m = usize::from(word >> 4 & 15);
                let reads = |value: fn(&Value) -> bool| {
                    (0..16).any(|i| form.reads & 1 << i != 0 && value(&pass.values[i]))
                };
                let value = if reads(|value| matches!(value, Value::Count(_))) {
                    match (op, pass.values[n], pass.values[m]) {
                        (I::AddImm, Value::Count(added), _) => {
                            Value::Count(added.wrapping_add(isa::sign(word.into(), Size::Byte)))
                        }
                        (I::Mov, _, count) => count,
                        _ => return None,
                    }
                } else if reads(|value| *value == Value::Held) || form.reads_t && t_held {
                    Value::Held
                } else {
                    Value::Known
                };
                inherited |= form.reads & !written;
                written |= form.writes;
                regs.register_effect(op, word);
                for (i, register) in pass.values.iter_mut().enumerate() {
                    if form.writes & 1 << i != 0 {
                        *register = value;
                    }
                }
                if form.writes_t {
                    t_held = value == Value::Held;
                }
            }
            regs.pc = after;
            if slot.is_none() && after == start.pc {
                let repeats = (0..16).all(|i| {
                    inherited & 1 << i == 0
                        || pass.values[i] == Value::Known && regs.r[i] == start.r[i]
                });
                return repeats.then_some(pass);
            }
        }
        None
    }
}

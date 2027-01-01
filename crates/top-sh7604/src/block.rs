// SPDX-License-Identifier: MPL-2.0
//! Cached block interpreter for code that runs inside the cache.
//!
//! A block is a run of decoded instructions whose look-ahead fetches all fall
//! into one cache line. Its clocks, its step budget and the slots that an
//! operand access shares with the next EX follow from the instruction pair
//! and the half of the longword it sits in, so they are worked out when the
//! block is built. The rules are those of the stage machine in the parent
//! module and its references; nothing here adds to the timing model.
//!
//! What a block may contain: the one-slot register forms, plain memory loads,
//! the branches, and a delay slot that holds one of the first two. Everything
//! else ends the block before the instruction, and the stage machine runs it.
//! A load that misses, is misaligned or leaves the cached space does the same.
//! Plain stores go to `drain_stores`, which makes the ordinary bus request.
//! No bus call is made inside a block.
//!
//! Validity (ADR-0095 §3.2). A block holds the bytes of its line and the pairs
//! that were already in the instruction queue. Entry compares both with the
//! present ones, after the tag lookup the fetch itself would make. A store
//! into the line, a fill, a purge, a write to either cache array and a host
//! write therefore need no hook here. A new fetch mask drops every block.
//!
//! Cuts. A block is entered only if its longest path ends before the run's
//! bound, the bus bound and the interrupt horizon, and inside the step budget.
//! No cut can then fall inside it, and the phase loop takes the remainder.
//! State is written back at every exit as the phase loop would leave it.
//!
//! The table is derived. It is neither saved nor hashed.

use super::{CacheControl, I, Operand, ProcessorTime, Sh7604, cache};
use crate::isa::{Load, branch};
use crate::pipeline::{Decoded, Interlocks};
use alloc::boxed::Box;
use top_block::{BlockExit, FallbackReason};
use top_bus::{Bus, Stop};
use top_time::SH2_TICKS;

const TICK: u64 = SH2_TICKS as u64;
/// Blocks in the table. It is indexed by the address of the first instruction.
const BLOCKS: usize = 1024;
/// The queued second half, the next longword, and a line up to the branch in
/// its last longword.
const OPS: usize = 10;
/// Six are in use. Eight let an index be masked instead of checked.
const PAIRS: usize = 8;
/// Clocks that no path through one block reaches: nine loads, a delayed
/// branch with its slot, and the demand fetch and ID of a branch target.
const SPAN: u64 = 32 * TICK;
/// The same for the step budget.
const STEPS: u32 = 48;
/// Stands for the ID sample that was latched before the first block.
const LATCHED: u64 = u64::MAX;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind {
    Register,
    Load,
    /// BT and BF.
    Branch,
    /// BT/S and BF/S.
    Delayed,
    /// The unconditional branches. Their EX fetches nothing.
    Jump,
}

#[derive(Clone, Copy)]
struct Op {
    kind: Kind,
    /// EX fetches the longword after this one.
    fetch: bool,
    /// EX shares the slot of the preceding load's MA.
    shares: bool,
}

#[derive(Clone, Copy)]
struct Block {
    /// The bytes of the line, compared as they lie in the array.
    raw: u128,
    pc: u32,
    /// The longword that holds `pc`, as the decoder received it.
    head: u32,
    /// The one after it, for a block that starts in a second half.
    next: u32,
    len: u8,
    /// The block ended at the limit of its line.
    continues: bool,
    ops: [Op; OPS],
    /// The longwords from the one that holds `pc`.
    pairs: [[Decoded; 2]; PAIRS],
}

/// The line that the block at `pc` fetches from.
#[inline]
fn line(pc: u32) -> u32 {
    pc.wrapping_add(4 + (pc & 2)) & !15
}

impl Block {
    fn build(pc: u32, raw: u128, head: u32, next: u32, code: &[[Decoded; 2]]) -> Self {
        let half = usize::from(pc & 2 != 0);
        let line = line(pc);
        let mut pairs = [Decoded::pair(head); PAIRS];
        if half != 0 {
            pairs[1] = Decoded::pair(next);
        }
        let mut addr = (pc & !3).wrapping_add(4);
        for (i, pair) in pairs.iter_mut().enumerate().skip(1) {
            if i > half && addr & !15 == line {
                *pair = code[((addr >> 2) & 3) as usize];
            }
            addr = addr.wrapping_add(4);
        }
        let mut block = Self {
            raw,
            pc,
            head,
            next,
            len: 0,
            continues: false,
            ops: [Op {
                kind: Kind::Register,
                fetch: false,
                shares: false,
            }; OPS],
            pairs,
        };
        let mut interlocks = Interlocks::EMPTY;
        let mut after_load = false;
        let mut at = pc;
        for k in 0..OPS {
            let place = half + k;
            let first = place & 1 == 0;
            let decoded = block.pairs[place >> 1][place & 1];
            let kind = match decoded.op {
                I::Bt | I::Bf => Kind::Branch,
                I::Bts | I::Bfs => Kind::Delayed,
                op if branch(op) => Kind::Jump,
                _ if decoded.register_only => Kind::Register,
                _ if decoded.can_drain => Kind::Load,
                _ => break,
            };
            let fetch = first && kind != Kind::Jump;
            if fetch && at.wrapping_add(4) & !15 != line {
                block.continues = true;
                break;
            }
            if matches!(kind, Kind::Delayed | Kind::Jump) {
                let slot = place + 1;
                if !block.pairs[slot >> 1][slot & 1].can_drain {
                    break;
                }
            }
            let hazard = interlocks.load_hazard(decoded, false);
            block.ops[k] = Op {
                kind,
                fetch,
                shares: after_load && !hazard && (!first || kind == Kind::Jump),
            };
            block.len += 1;
            after_load = kind == Kind::Load;
            if kind == Kind::Jump {
                break;
            }
            at = at.wrapping_add(2);
        }
        block
    }

    fn first(&self) -> &Decoded {
        &self.pairs[0][usize::from(self.pc & 2 != 0)]
    }

    /// Whether the first instruction depends on the result of the load before
    /// it.
    fn hazard(&self, load: Option<u8>) -> bool {
        let mut interlocks = Interlocks {
            load,
            ..Interlocks::EMPTY
        };
        interlocks.load_hazard(*self.first(), false)
    }

    /// Whether the first EX shares the slot of an MA right before the block.
    fn shares(&self, load: Option<u8>) -> bool {
        (self.pc & 2 != 0 || self.ops[0].kind == Kind::Jump) && !self.hazard(load)
    }
}

pub(super) struct Blocks(Box<[Block]>);
impl Blocks {
    fn new() -> Self {
        // No instruction has an odd address, so these match nothing.
        let empty = Block {
            pc: 1,
            ..Block::build(0, 0, 0, 0, &[Decoded::pair(0); 4])
        };
        Self(alloc::vec![empty; BLOCKS].into_boxed_slice())
    }
    pub(super) fn forget_all(&mut self) {
        for block in &mut self.0 {
            block.pc = 1;
        }
    }
}

/// The instruction that retired last, and what it left in the pipeline.
struct Last {
    decoded: Decoded,
    load: bool,
    external_slots: u16,
}

impl Sh7604 {
    /// Run cached code from a table of decoded blocks (ADR-0095). Off after
    /// [`Sh7604::new`]. Results do not depend on it.
    ///
    /// The board promises that `Bus::charge(n)` returns `n`, has no effect and
    /// leaves `Bus::until` alone, and that no other processor shares the bus.
    /// It needs [`Sh7604::set_fast_paths`]. Returns whether the blocks are on:
    /// the alternative branch fetch rule and the phase counters have none.
    pub fn set_blocks(&mut self, enabled: bool) -> bool {
        let enabled =
            enabled && !self.config.no_branch_overrun && !cfg!(feature = "phase-measurement");
        if enabled != self.blocks.is_some() {
            self.blocks = enabled.then(Blocks::new);
        }
        enabled
    }

    /// Whether [`Sh7604::set_blocks`] is on.
    #[must_use]
    pub fn blocks_enabled(&self) -> bool {
        self.blocks.is_some()
    }

    /// Run blocks and the plain stores between them from Idle. The caller has
    /// captured reset and holds a live interrupt horizon. Returns the steps
    /// that are left: all of them if the stage machine has to go first.
    #[inline(never)]
    pub(super) fn run_blocks<B: Bus<ProcessorTime>>(
        &mut self,
        bus: &mut B,
        until: u64,
        mut steps: u32,
    ) -> Result<u32, Stop> {
        let Some(mut blocks) = self.blocks.take() else {
            return Ok(steps);
        };
        let result = loop {
            let bound = until.min(bus.until()).min(self.irq_horizon);
            if steps < STEPS
                || self.s.now.saturating_add(SPAN) >= bound
                || !self.queue_fits_a_block()
            {
                break Ok(steps);
            }
            let (spent, exit) = self.run_chain(&mut blocks, bound - SPAN, steps);
            steps -= spent;
            #[cfg(feature = "fold-coverage")]
            self.count_block_exit(spent, exit);
            if exit != BlockExit::FallbackToExact(FallbackReason::UnsupportedInstruction) {
                break Ok(steps);
            }
            // The chain ends below both bounds with its queue selected, so
            // this is the Idle step of an ordinary store.
            let Some(store) = self.store_at_issue() else {
                break Ok(steps);
            };
            match self.drain_stores(bus, until, steps - 1, store) {
                Ok(left) => steps = left,
                Err(stop) => break Err(stop),
            }
            if !self.s.stage.is_idle() || self.s.mem.active {
                break Ok(steps);
            }
        };
        self.blocks = Some(blocks);
        result
    }

    #[cfg(feature = "fold-coverage")]
    fn count_block_exit(&mut self, spent: u32, exit: BlockExit) {
        let count = &mut self.fold_coverage;
        count.block_chains += u64::from(spent != 0);
        match exit {
            BlockExit::BudgetExhausted => count.block_budget += 1,
            BlockExit::Branch { .. } => count.block_target_exits += 1,
            BlockExit::FallbackToExact(FallbackReason::GuardFailed) => {
                count.block_guard_exits += 1;
            }
            _ => count.block_unsupported += 1,
        }
    }

    /// Select the queue as the Idle stage does. A block starts only from the
    /// two states that running cached code alternates between.
    #[inline]
    fn queue_fits_a_block(&mut self) -> bool {
        let pc = self.s.regs.pc;
        if pc & 1 != 0
            || pc >> 29 != 0
            || self.s.cache.ccr & 1 == 0
            || !self.s.stage.is_idle()
            || self.s.slot.is_some()
            || !self.select_idle_queue()
        {
            return false;
        }
        let s = &self.s;
        s.queue_mask == 3
            && s.older_pair.is_none()
            && if pc & 2 == 0 {
                s.pending_pair.is_none()
            } else {
                s.pending_pair.is_some()
                    && s.pending_addr == pc.wrapping_add(2)
                    && s.pending_mask == 3
            }
    }

    /// The block at `pc` behind these queued longwords. Neither this nor a
    /// rebuild touches the LRU: the instructions do that in their order.
    #[inline]
    fn find_block(&mut self, blocks: &mut Blocks, pc: u32, head: u32, next: u32) -> Option<usize> {
        let line = line(pc);
        if line >> 29 != 0 {
            return None;
        }
        let way = self.fetch_sets[CacheControl::set(line)].find(line)?;
        let at = cache::index(way, line);
        let raw = self.data.bytes().get(at..)?.first_chunk::<16>()?;
        let raw = u128::from_le_bytes(*raw);
        let index = (pc >> 1) as usize & (BLOCKS - 1);
        let block = &mut blocks.0[index];
        if block.pc != pc
            || block.raw != raw
            || block.head != head
            || pc & 2 != 0 && block.next != next
        {
            #[cfg(feature = "fold-coverage")]
            {
                self.fold_coverage.blocks_built += 1;
            }
            self.predecode(at, line);
            *block = Block::build(pc, raw, head, next, &self.decoded_ram[at / 4..][..4]);
        }
        (block.len != 0).then_some(index)
    }

    /// The decoded longword at `addr`, if a fetch would hit. Leaves the LRU.
    #[inline]
    fn peek_code(&mut self, addr: u32) -> Option<u32> {
        if addr >> 29 != 0 {
            return None;
        }
        let way = self.fetch_sets[CacheControl::set(addr)].find(addr)?;
        let at = cache::index(way, addr & !3);
        self.predecode(at, addr);
        Some(Decoded::code(&self.decoded_ram[at / 4]))
    }

    /// The way of a load that completes without the bus.
    #[inline]
    fn load_way(&self, op: &Operand) -> Option<usize> {
        if op.address >> 29 != 0 || op.address & (op.size as u32 - 1) != 0 {
            return None;
        }
        self.fetch_sets[CacheControl::set(op.address)].find(op.address)
    }

    /// The MA of such a load. Returns the cache set it touched.
    #[inline]
    fn block_load(&mut self, load: Load, word: u16, op: &Operand, way: usize) -> usize {
        let addr = op.address;
        let set = CacheControl::set(addr);
        self.s.cache.touch(addr, way);
        self.fetch_sets[set].forget_touch();
        let value = cache::get(&self.data, cache::index(way, addr), op.size);
        self.s.values[0] = value;
        load.writeback(&mut self.s.regs, word, value);
        set
    }

    /// Latches of a look-ahead that hit, apart from the longword itself.
    #[inline]
    fn latch_block_fetch(&mut self, addr: u32, discard: bool) {
        let s = &mut self.s;
        s.discard = discard;
        s.fetch_pair = true;
        s.fetch_addr = addr;
        s.pending_addr = addr & !3;
        s.pending_mask = 3;
    }

    /// The last look-ahead of the first `len` instructions of a block. They
    /// fetch in every other instruction, so the earlier ones left no trace.
    #[inline]
    fn latch_last_fetch(&mut self, block: &Block, len: usize) {
        let back = 1 + usize::from((block.pc & 2 != 0) != (len & 1 == 0));
        if let Some(k) = len.checked_sub(back)
            && block.ops[k].fetch
        {
            let ahead = block.pc.wrapping_add(4 + 2 * u32::from(k.to_le_bytes()[0]));
            self.latch_block_fetch(ahead, false);
        }
    }

    /// Run blocks while each is known to end at or before `safe` plus one
    /// block. Returns the steps spent and why it stopped. With none spent,
    /// nothing has changed.
    #[allow(clippy::too_many_lines)]
    fn run_chain(&mut self, blocks: &mut Blocks, safe: u64, steps: u32) -> (u32, BlockExit) {
        const GUARD: BlockExit = BlockExit::FallbackToExact(FallbackReason::GuardFailed);
        const UNSUPPORTED: BlockExit =
            BlockExit::FallbackToExact(FallbackReason::UnsupportedInstruction);
        let first_at = self.s.now;
        let mut pc = self.s.regs.pc;
        let mut head = self.s.queue.unwrap_or(0);
        let mut next = self.s.pending_pair.unwrap_or(0);
        let Some(mut index) = self.find_block(blocks, pc, head, next) else {
            // An empty block and a line that is not there look alike here.
            return (0, UNSUPPORTED);
        };
        let load = self.s.interlocks.load;
        let mut shares = blocks.0[index].shares(load);
        if self.s.shared_ex.is_none() {
            if blocks.0[index].hazard(load) {
                return (0, GUARD);
            }
            shares = false;
        }

        let mut now = first_at;
        // The edge of the last MA. Read only where `shares` holds.
        let mut ma = self.s.shared_ex.unwrap_or(0);
        // Where the next ID samples the pins, and the last two that did.
        let mut id = if self.s.id_sample.is_some() {
            LATCHED
        } else {
            first_at
        };
        let mut qualified_at = id;
        let mut ex = first_at;
        let mut issue = first_at;
        // From the ID of a branch target to its EX.
        let mut since_id = 0;
        let mut spent = 0;
        let mut retired = 0_u64;
        let mut latch = None;
        let mut queued = true;
        let mut last = Last {
            decoded: *blocks.0[index].first(),
            load: false,
            external_slots: 0,
        };

        let exit = 'chain: loop {
            let block = &blocks.0[index];
            let half = usize::from(pc & 2 != 0);
            let len = usize::from(block.len);
            let line = line(pc);
            let line_set = CacheControl::set(line);
            let mut touched = false;
            let mut k = 0;
            // The chain goes on at `pc` behind `head` and `next` after this
            // loop, except that `None` means a taken branch without a slot.
            let blocked = loop {
                if k == len {
                    break if block.continues {
                        None
                    } else {
                        Some(UNSUPPORTED)
                    };
                }
                let op = block.ops[k];
                let place = half + k;
                let decoded = &block.pairs[(place >> 1) & 7][place & 1];
                let here = pc.wrapping_add(2 * u32::from(k.to_le_bytes()[0]));
                let joined = if k == 0 { shares } else { op.shares };
                match op.kind {
                    Kind::Register => {
                        self.s.regs.apply_register_form(decoded.op, decoded.word);
                    }
                    Kind::Load => {
                        let load = Load::decode(decoded.op).expect("decoded block load");
                        let operand =
                            load.address(&self.s.regs, decoded.word, here.wrapping_add(4));
                        let Some(way) = self.load_way(&operand) else {
                            break Some(GUARD);
                        };
                        load.postincrement(&mut self.s.regs, decoded.word, operand.address);
                        // The fetch of this EX comes before its own MA.
                        if op.fetch && !touched {
                            self.cached_fetch_index(line);
                            touched = true;
                        }
                        if self.block_load(load, decoded.word, &operand, way) == line_set {
                            touched = false;
                        }
                        latch = Some(operand);
                        qualified_at = id;
                        ex = if joined { ma } else { now };
                        id = ex;
                        issue = now - since_id;
                        since_id = 0;
                        ma = if joined { now } else { now + TICK };
                        now = ma + TICK;
                        spent += 3;
                        k += 1;
                        continue;
                    }
                    Kind::Branch | Kind::Delayed | Kind::Jump => {
                        let old_pr = self.s.regs.pr;
                        self.s.regs.pc = here;
                        let (after, slot, slots) =
                            self.s.regs.branch_flow(decoded.op, decoded.word, false);
                        if let Some(target) = slot {
                            let place = place + 1;
                            let slot = &block.pairs[(place >> 1) & 7][place & 1];
                            let ahead = target.wrapping_add(2);
                            // Everything that can refuse comes first.
                            let Some(target_head) =
                                (target & 1 == 0).then(|| self.peek_code(target)).flatten()
                            else {
                                self.s.regs.pr = old_pr;
                                break Some(GUARD);
                            };
                            let mut target_next = 0;
                            if target & 2 != 0 {
                                let Some(code) = self.peek_code(ahead) else {
                                    self.s.regs.pr = old_pr;
                                    break Some(GUARD);
                                };
                                target_next = code;
                            }
                            let load = if slot.register_only {
                                None
                            } else {
                                let load = Load::decode(slot.op).expect("decoded slot load");
                                let operand = load.address(&self.s.regs, slot.word, ahead);
                                let Some(way) = self.load_way(&operand) else {
                                    self.s.regs.pr = old_pr;
                                    break Some(GUARD);
                                };
                                Some((load, operand, way))
                            };

                            if op.fetch && !touched {
                                self.cached_fetch_index(line);
                            }
                            self.latch_last_fetch(block, k + usize::from(op.kind != Kind::Jump));
                            // The target IF shares the last branch slot. The
                            // slot's ID samples the pins at its own edge.
                            self.cached_fetch_index(target);
                            self.s.fetch_addr = target;
                            self.s.fetch_pair = true;
                            now += if joined { TICK } else { 2 * TICK };
                            qualified_at = now;
                            ex = now;
                            id = now;
                            issue = now;
                            since_id = 0;
                            if load.is_none() {
                                self.s.regs.register_effect(slot.op, slot.word);
                            }
                            if target & 2 != 0 {
                                self.cached_fetch_index(ahead);
                                self.latch_block_fetch(ahead, false);
                            }
                            now += TICK;
                            spent += 5;
                            if let Some((load, operand, way)) = load {
                                load.postincrement(&mut self.s.regs, slot.word, operand.address);
                                self.block_load(load, slot.word, &operand, way);
                                latch = Some(operand);
                                ma = now;
                                now += TICK;
                                spent += 1;
                            }
                            retired += k as u64 + 2;
                            last = Last {
                                decoded: *slot,
                                load: load.is_some(),
                                external_slots: if load.is_some() { 2 } else { 0 },
                            };
                            pc = target;
                            head = target_head;
                            next = target_next;
                            if now > safe || steps - spent < STEPS {
                                break 'chain BlockExit::BudgetExhausted;
                            }
                            let Some(found) = self.find_block(blocks, pc, head, next) else {
                                break 'chain UNSUPPORTED;
                            };
                            index = found;
                            shares =
                                last.load && blocks.0[index].shares(last.decoded.load_register());
                            continue 'chain;
                        }
                        if slots > 1 {
                            // BT or BF, taken. The look-ahead is discarded.
                            self.latch_last_fetch(block, k);
                            if op.fetch {
                                if !touched {
                                    self.cached_fetch_index(line);
                                }
                                self.latch_block_fetch(here.wrapping_add(4), true);
                            }
                            qualified_at = id;
                            ex = if joined { ma } else { now };
                            issue = now - since_id;
                            now += if joined { 0 } else { TICK };
                            spent += 2;
                            retired += k as u64 + 1;
                            last = Last {
                                decoded: *decoded,
                                load: false,
                                external_slots: u16::from(joined),
                            };
                            pc = after;
                            queued = false;
                            if now > safe || steps - spent < STEPS {
                                break 'chain BlockExit::BudgetExhausted;
                            }
                            let Some(found) = self.find_target(blocks, pc) else {
                                break 'chain BlockExit::Branch {
                                    target: u64::from(pc),
                                };
                            };
                            (index, head, next) = found;
                            queued = true;
                            // The demand IF, then the ID of the target.
                            self.cached_fetch_index(pc);
                            self.s.fetch_addr = pc;
                            self.s.fetch_pair = true;
                            if pc & 2 != 0 {
                                let ahead = pc.wrapping_add(2);
                                self.cached_fetch_index(ahead);
                                self.latch_block_fetch(ahead, false);
                            }
                            id = now + TICK;
                            since_id = TICK;
                            now = id + TICK;
                            shares = false;
                            continue 'chain;
                        }
                    }
                }
                // One slot, no MA: a register form or a branch not taken.
                if op.fetch && !touched {
                    self.cached_fetch_index(line);
                    touched = true;
                }
                qualified_at = id;
                ex = if joined { ma } else { now };
                id = ex;
                issue = now - since_id;
                since_id = 0;
                now += if joined { 0 } else { TICK };
                spent += 2;
                k += 1;
            };

            let block = &blocks.0[index];
            if k != 0 {
                self.latch_last_fetch(block, k);
                retired += k as u64;
                let place = half + k - 1;
                let load = block.ops[k - 1].kind == Kind::Load;
                let joined = if k == 1 {
                    shares
                } else {
                    block.ops[k - 1].shares
                };
                last = Last {
                    decoded: block.pairs[(place >> 1) & 7][place & 1],
                    load,
                    external_slots: if load { 2 } else { u16::from(joined) },
                };
                pc = pc.wrapping_add(2 * u32::from(k.to_le_bytes()[0]));
                let place = half + k;
                head = Decoded::code(&block.pairs[(place >> 1) & 7]);
                if place & 1 != 0 {
                    next = Decoded::code(&block.pairs[((place >> 1) + 1) & 7]);
                }
            }
            if let Some(exit) = blocked {
                break exit;
            }
            if now > safe || steps - spent < STEPS {
                break BlockExit::BudgetExhausted;
            }
            let Some(found) = self.find_block(blocks, pc, head, next) else {
                break UNSUPPORTED;
            };
            index = found;
            shares = last.load && blocks.0[index].shares(last.decoded.load_register());
        };
        if spent == 0 {
            return (0, exit);
        }

        // The Idle state after the last instruction, with its queue selected.
        let s = &mut self.s;
        let level = |edge| {
            if edge == LATCHED {
                s.id_level
            } else if edge < first_at {
                s.ma_level
            } else {
                s.filter.sample(edge)
            }
        };
        (s.qualified, s.id_level) = (level(qualified_at), level(ex));
        s.id_sample = queued.then_some(ex);
        if let Some(operand) = latch {
            s.latch = operand;
            s.ma_start = ma;
            s.ma_level = s.filter.sample(ma);
        }
        s.shared_ex = last.load.then_some(ma);
        s.external_slots = last.external_slots;
        s.slots = 1;
        s.stalls = 0;
        s.operand = u8::from(last.load);
        s.word = last.decoded.word;
        s.interlocks.record_load(last.decoded);
        s.irq_defer = false;
        s.regs.pc = pc;
        s.now = now;
        s.queue_addr = pc & !3;
        s.queue_mask = 3;
        s.queue = queued.then_some(head);
        s.pending_pair = (queued && pc & 2 != 0).then_some(next);
        self.queue = s.queue.map(Decoded::pair);
        self.pending = s.pending_pair.map(Decoded::pair);
        self.instruction = last.decoded;
        self.retired = self
            .retired
            .wrapping_add(retired - u64::from(s.asynchronous_entry));
        s.asynchronous_entry = false;
        self.peripheral_boundary = issue;
        #[cfg(feature = "fold-coverage")]
        {
            self.fold_coverage.block_instructions += retired;
        }
        (spent, exit)
    }

    /// The block at the target of a taken BT or BF, if its first instruction
    /// is sure to run: the demand fetch is already part of it.
    #[inline]
    fn find_target(&mut self, blocks: &mut Blocks, pc: u32) -> Option<(usize, u32, u32)> {
        let head = self.peek_code(pc)?;
        let next = if pc & 2 == 0 {
            0
        } else {
            self.peek_code(pc.wrapping_add(2))?
        };
        let index = self.find_block(blocks, pc, head, next)?;
        let block = &blocks.0[index];
        let ready = match block.ops[0].kind {
            Kind::Register | Kind::Branch => true,
            Kind::Load => {
                let decoded = block.first();
                let load = Load::decode(decoded.op).expect("decoded block load");
                let operand = load.address(&self.s.regs, decoded.word, pc.wrapping_add(4));
                self.load_way(&operand).is_some()
            }
            Kind::Delayed | Kind::Jump => false,
        };
        ready.then_some((index, head, next))
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Derived predecoded straight-line SRAM blocks for the Jaguar Play interpreter.
//!
//! Replaces per-instruction SRAM fetch, decode-cache lookup, and operand
//! preparation in [`super::Cpu::play_run`] when execution is inside own SRAM
//! with no pending delayed bank switch or armed interrupt. Every block entry
//! validates its covered SRAM rows against the live local RAM, exits on any
//! self-modifying store to those rows, and falls back to the scalar Play step
//! on non-SRAM memory accesses or non-pure branch delay slots.

use super::{Cpu, PlayMemory, WaitLoop, instruction_cost, low_word};
use crate::Variant;
use crate::alu;
use crate::decode::{Op, decode, quick, signed};
use crate::state::ADDRESS;

const BLOCK_SLOTS: usize = 64;
const BLOCK_OPS: usize = 16;
const BLOCK_ROWS: usize = 12;

#[derive(Clone, Copy)]
struct BlockOp {
    op: Op,
    a: u8,
    b: u8,
    cost: u8,
    imm: u32,
}

impl BlockOp {
    const EMPTY: Self = Self {
        op: Op::Nop,
        a: 0,
        b: 0,
        cost: 1,
        imm: 0,
    };

    fn from_decoded(op: Op, a: u8, b: u8, imm: u32) -> Self {
        let imm = match op {
            Op::Movei | Op::Jr => imm,
            Op::Addq | Op::Addqt | Op::Subq | Op::Subqt | Op::Shrq | Op::Sharq | Op::Rorq => {
                quick(a)
            }
            Op::Cmpq => u32::from_ne_bytes(signed(a).to_ne_bytes()),
            Op::Shlq => 32 - u32::from(a),
            Op::Load14q | Op::Load15q | Op::Store14q | Op::Store15q => 4 * quick(a),
            _ => 0,
        };
        Self {
            op,
            a,
            b,
            cost: instruction_cost(op),
            imm,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Block {
    variant: Variant,
    big_inst: bool,
    has_store_before_branch: bool,
    row_count: u8,
    len: u8,
    start_half: u16,
    first_row: u16,
    delay_slot: Option<BlockOp>,
    raw_rows: [u32; BLOCK_ROWS],
    ops: [BlockOp; BLOCK_OPS],
}

pub(super) struct BlockCache {
    slots: [Option<Block>; BLOCK_SLOTS],
}

impl Default for BlockCache {
    fn default() -> Self {
        Self {
            slots: core::array::from_fn(|_| None),
        }
    }
}

pub(super) enum BlockExit {
    /// Block execution finished at `self.pc()`; outer loop may try another block.
    Continue,
    /// Instruction at `self.pc()` needs the exact scalar Play path.
    Scalar,
}

enum BranchOutcome {
    LoopBack,
    Break(BlockExit),
}

#[inline]
const fn sram_half(row: u32, offset: u32, big_inst: bool) -> u16 {
    let [b0, b1, b2, b3] = row.to_be_bytes();
    if ((offset & 2) == 0) == big_inst {
        u16::from_be_bytes([b0, b1])
    } else {
        u16::from_be_bytes([b2, b3])
    }
}

const fn is_pure_delay_slot(op: Op) -> bool {
    !matches!(
        op,
        Op::Movei
            | Op::Div
            | Op::Mmult
            | Op::Loadb
            | Op::Loadw
            | Op::Load
            | Op::Loadp
            | Op::Load14q
            | Op::Load15q
            | Op::Load14
            | Op::Load15
            | Op::Storeb
            | Op::Storew
            | Op::Store
            | Op::Storep
            | Op::Store14q
            | Op::Store15q
            | Op::Store14
            | Op::Store15
    )
}

const fn is_block_boundary_op(op: Op) -> bool {
    matches!(
        op,
        Op::Div
            | Op::Mmult
            | Op::Loadb
            | Op::Loadw
            | Op::Loadp
            | Op::Storeb
            | Op::Storew
            | Op::Storep
    )
}

const fn is_long_store(op: Op) -> bool {
    matches!(
        op,
        Op::Store | Op::Store14 | Op::Store15 | Op::Store14q | Op::Store15q
    )
}

impl BlockCache {
    pub(super) fn fetch(&mut self, cpu: &Cpu, pc: u32) -> Option<Block> {
        let variant = cpu.variant();
        let offset = pc.wrapping_sub(variant.sram_base());
        if offset >= variant.sram_size() || offset & 1 != 0 {
            return None;
        }
        let big_inst = cpu.st.endian & 4 != 0;
        let start_half = u16::try_from(offset >> 1).ok()?;
        let slot_index = usize::from(start_half) & (BLOCK_SLOTS - 1);
        if let Some(block) = self.slots[slot_index]
            && block.matches(variant, big_inst, start_half, &cpu.st.sram)
        {
            return Some(block);
        }
        let compiled = Block::compile(variant, big_inst, offset, &cpu.st.sram)?;
        self.slots[slot_index] = Some(compiled);
        Some(compiled)
    }
}

impl Block {
    fn matches(
        &self,
        variant: Variant,
        big_inst: bool,
        start_half: u16,
        sram: &[u32; 2048],
    ) -> bool {
        if self.variant != variant || self.big_inst != big_inst || self.start_half != start_half {
            return false;
        }
        let first = usize::from(self.first_row);
        let count = usize::from(self.row_count);
        sram[first..first + count] == self.raw_rows[..count]
    }

    fn decode_delay_slot(
        variant: Variant,
        big_inst: bool,
        first: usize,
        cur: u32,
        sram: &[u32; 2048],
    ) -> Option<(BlockOp, usize)> {
        if cur + 2 > variant.sram_size() {
            return None;
        }
        let slot_row = (cur >> 2) as usize;
        let slot_needed = slot_row - first + 1;
        if slot_needed > BLOCK_ROWS {
            return None;
        }
        let slot_word = sram_half(sram[slot_row], cur, big_inst);
        let slot_dec = decode(variant, slot_word);
        is_pure_delay_slot(slot_dec.op).then(|| {
            (
                BlockOp::from_decoded(slot_dec.op, slot_dec.a, slot_dec.b, 0),
                slot_needed,
            )
        })
    }

    fn compile(variant: Variant, big_inst: bool, offset: u32, sram: &[u32; 2048]) -> Option<Self> {
        let sram_base = variant.sram_base();
        let sram_size = variant.sram_size();
        let start_half = u16::try_from(offset >> 1).ok()?;
        let first_row = u16::try_from(offset >> 2).ok()?;
        let first = usize::from(first_row);

        let mut ops = [BlockOp::EMPTY; BLOCK_OPS];
        let mut len = 0_usize;
        let mut row_count = 0_usize;
        let mut cur = offset;
        let mut delay_slot = None;
        let mut has_store_before_branch = false;

        while len < BLOCK_OPS && cur + 2 <= sram_size {
            let row = (cur >> 2) as usize;
            let needed = row - first + 1;
            if needed > BLOCK_ROWS {
                break;
            }
            let decoded = decode(variant, sram_half(sram[row], cur, big_inst));
            if is_block_boundary_op(decoded.op) {
                break;
            }
            if decoded.op == Op::Movei {
                let end_row = ((cur + 4) >> 2) as usize;
                let end_needed = end_row - first + 1;
                if cur + 6 > sram_size || end_needed > BLOCK_ROWS {
                    break;
                }
                let low = sram_half(sram[((cur + 2) >> 2) as usize], cur + 2, big_inst);
                let high = sram_half(sram[end_row], cur + 4, big_inst);
                let imm = u32::from(low) | (u32::from(high) << 16);
                ops[len] = BlockOp::from_decoded(decoded.op, decoded.a, decoded.b, imm);
                len += 1;
                row_count = end_needed;
                cur += 6;
                continue;
            }
            if matches!(decoded.op, Op::Jr | Op::Jump) {
                let target = if decoded.op == Op::Jr {
                    sram_base
                        .wrapping_add(cur + 2)
                        .wrapping_add_signed(2 * signed(decoded.a))
                        & ADDRESS
                        & !1
                } else {
                    0
                };
                ops[len] = BlockOp::from_decoded(decoded.op, decoded.a, decoded.b, target);
                len += 1;
                row_count = needed;
                if let Some((slot_op, slot_needed)) =
                    Self::decode_delay_slot(variant, big_inst, first, cur + 2, sram)
                {
                    delay_slot = Some(slot_op);
                    row_count = slot_needed;
                }
                break;
            }
            has_store_before_branch |= is_long_store(decoded.op);
            ops[len] = BlockOp::from_decoded(decoded.op, decoded.a, decoded.b, 0);
            len += 1;
            row_count = needed;
            cur += 2;
        }

        if len == 0 {
            return None;
        }
        let mut raw_rows = [0_u32; BLOCK_ROWS];
        raw_rows[..row_count].copy_from_slice(&sram[first..first + row_count]);
        Some(Self {
            variant,
            big_inst,
            has_store_before_branch,
            row_count: row_count.to_le_bytes()[0],
            len: len.to_le_bytes()[0],
            start_half,
            first_row,
            delay_slot,
            raw_rows,
            ops,
        })
    }
}

#[inline]
fn zn_u32(value: u32) -> u32 {
    u32::from(value == 0) | (u32::from(value >> 31 != 0) << 2)
}

#[inline]
fn set_znc(flags: &mut u32, value: u32, carry: bool) {
    *flags = (*flags & !7) | zn_u32(value) | (u32::from(carry) << 1);
}

#[inline]
fn set_zn(flags: &mut u32, value: u32) {
    *flags = (*flags & !5) | zn_u32(value);
}

struct BlockState {
    bank: usize,
    flags: u32,
    mac_chain: bool,
    clock: u64,
    pc: u32,
}

impl Cpu {
    pub(super) fn run_sram_block(
        &mut self,
        block: &Block,
        until: u64,
        clock_ref: &mut u64,
        repeat: &mut Option<WaitLoop>,
        bus: &mut impl PlayMemory,
    ) -> BlockExit {
        let variant = self.variant();
        let sram_base = variant.sram_base();
        let sram_size = variant.sram_size();
        let block_start = sram_base + u32::from(block.start_half) * 2;
        let ops = &block.ops[..usize::from(block.len)];
        let first_row = usize::from(block.first_row);
        let row_count = usize::from(block.row_count);

        let mut state = BlockState {
            bank: usize::from(self.selected_bank()),
            flags: self.st.flags,
            mac_chain: self.st.mac_chain,
            clock: *clock_ref,
            pc: block_start,
        };
        let mut exit = BlockExit::Continue;

        'block_loop: loop {
            state.pc = block_start;
            for &step in ops {
                if state.clock >= until {
                    break 'block_loop;
                }
                match step.op {
                    Op::Load | Op::Load14 | Op::Load15 | Op::Load14q | Op::Load15q => {
                        let addr = self.long_operand_addr(state.bank, step) & ADDRESS;
                        if addr.wrapping_sub(sram_base) >= sram_size {
                            exit = BlockExit::Scalar;
                            break 'block_loop;
                        }
                        let row = ((addr - sram_base) >> 2) as usize;
                        self.st.regs[state.bank][usize::from(step.b)] = self.st.sram[row];
                        state.mac_chain = false;
                        state.clock = state.clock.saturating_add(u64::from(step.cost));
                        state.pc = state.pc.wrapping_add(2);
                    }
                    Op::Store | Op::Store14 | Op::Store15 | Op::Store14q | Op::Store15q => {
                        let addr = self.long_operand_addr(state.bank, step) & ADDRESS;
                        if addr.wrapping_sub(sram_base) >= sram_size {
                            exit = BlockExit::Scalar;
                            break 'block_loop;
                        }
                        let aligned = addr & !3;
                        let row = ((aligned - sram_base) >> 2) as usize;
                        let value = self.st.regs[state.bank][usize::from(step.b)];
                        self.st.sram[row] = value;
                        bus.sram_write(aligned, value);
                        *repeat = None;
                        state.mac_chain = false;
                        state.clock = state.clock.saturating_add(u64::from(step.cost));
                        state.pc = state.pc.wrapping_add(2);
                        if row.wrapping_sub(first_row) < row_count {
                            break 'block_loop;
                        }
                    }
                    Op::Jr | Op::Jump => {
                        match self.finish_block_branch(block, step, until, &mut state, repeat, bus)
                        {
                            BranchOutcome::LoopBack => continue 'block_loop,
                            BranchOutcome::Break(reason) => {
                                exit = reason;
                                break 'block_loop;
                            }
                        }
                    }
                    _ => {
                        self.execute_pure_op(
                            state.bank,
                            step,
                            state.pc,
                            &mut state.flags,
                            &mut state.mac_chain,
                        );
                        state.clock = state.clock.saturating_add(u64::from(step.cost));
                        state.pc = state
                            .pc
                            .wrapping_add(if step.op == Op::Movei { 6 } else { 2 });
                    }
                }
            }
            break;
        }

        self.st.flags = state.flags;
        self.st.mac_chain = state.mac_chain;
        self.st.pc = state.pc;
        *clock_ref = state.clock;
        exit
    }

    fn finish_block_branch(
        &mut self,
        block: &Block,
        step: BlockOp,
        until: u64,
        state: &mut BlockState,
        repeat: &mut Option<WaitLoop>,
        bus: &mut impl PlayMemory,
    ) -> BranchOutcome {
        let block_start = self.variant().sram_base() + u32::from(block.start_half) * 2;
        if !alu::condition(step.b, state.flags) {
            state.mac_chain = false;
            state.clock = state.clock.saturating_add(1);
            state.pc = state.pc.wrapping_add(2);
            return BranchOutcome::Break(BlockExit::Continue);
        }
        let Some(slot_op) = block.delay_slot else {
            return BranchOutcome::Break(BlockExit::Scalar);
        };
        let (target, refill) = if step.op == Op::Jr {
            (step.imm, 3_u64)
        } else {
            (
                self.st.regs[state.bank][usize::from(step.a)] & ADDRESS & !1,
                2_u64,
            )
        };
        let branch_pc = state.pc;
        let slot_pc = state.pc.wrapping_add(2);
        state.mac_chain = false;
        self.execute_pure_op(
            state.bank,
            slot_op,
            slot_pc,
            &mut state.flags,
            &mut state.mac_chain,
        );
        state.clock = state
            .clock
            .saturating_add(1 + u64::from(slot_op.cost) + refill);
        state.pc = target;
        if state.pc <= branch_pc {
            let dead_repeat =
                block.has_store_before_branch && state.pc == block_start && state.clock < until;
            if !dead_repeat && let Some(rows) = bus.repeat_stamp(state.clock) {
                self.st.flags = state.flags;
                self.st.mac_chain = state.mac_chain;
                self.st.pc = state.pc;
                self.st.now = state.clock;
                if let Some(head) = repeat.as_ref()
                    && head.repeats(self, branch_pc, rows)
                {
                    let iteration = state.clock - head.start;
                    state.clock += (until.saturating_sub(state.clock) / iteration) * iteration;
                    *repeat = None;
                } else {
                    *repeat = Some(WaitLoop::new(self, branch_pc, rows));
                }
            }
        }
        if state.pc == block_start && state.clock < until {
            BranchOutcome::LoopBack
        } else {
            BranchOutcome::Break(BlockExit::Continue)
        }
    }

    #[inline]
    fn long_operand_addr(&self, bank: usize, step: BlockOp) -> u32 {
        let regs = &self.st.regs[bank];
        match step.op {
            Op::Load | Op::Store => regs[usize::from(step.a)],
            Op::Load14 | Op::Store14 => regs[14].wrapping_add(regs[usize::from(step.a)]),
            Op::Load15 | Op::Store15 => regs[15].wrapping_add(regs[usize::from(step.a)]),
            Op::Load14q | Op::Store14q => regs[14].wrapping_add(step.imm),
            Op::Load15q | Op::Store15q => regs[15].wrapping_add(step.imm),
            _ => unreachable!("non-longword memory opcode"),
        }
    }

    #[inline]
    fn execute_pure_op(
        &mut self,
        bank: usize,
        step: BlockOp,
        op_pc: u32,
        flags: &mut u32,
        mac_chain: &mut bool,
    ) {
        let src_idx = usize::from(step.a);
        let dst_idx = usize::from(step.b);
        let src = self.st.regs[bank][src_idx];
        let dst = self.st.regs[bank][dst_idx];
        match step.op {
            Op::Add
            | Op::Addq
            | Op::Addqt
            | Op::Sub
            | Op::Subq
            | Op::Subqt
            | Op::Cmp
            | Op::Cmpq => {
                self.execute_arith_op(bank, step, src, dst, flags);
            }
            Op::And
            | Op::Or
            | Op::Xor
            | Op::Not
            | Op::Btst
            | Op::Bset
            | Op::Bclr
            | Op::Shlq
            | Op::Shrq
            | Op::Sharq => {
                self.execute_bit_shift_op(bank, step, src, dst, flags);
            }
            Op::Imult => {
                let value = u32::from_ne_bytes(alu::product(src, dst).to_ne_bytes());
                set_zn(flags, value);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Imultn => {
                let prod = alu::product(src, dst);
                self.st.acc = i64::from(prod);
                set_zn(flags, u32::from_ne_bytes(prod.to_ne_bytes()));
                *mac_chain = true;
                return;
            }
            Op::Imacn => {
                let shift = if self.variant() == Variant::Dsp {
                    24
                } else {
                    32
                };
                self.st.acc = ((self.st.acc + i64::from(alu::product(src, dst))) << shift) >> shift;
                return;
            }
            Op::Resmac => self.st.regs[bank][dst_idx] = low_word(self.st.acc),
            Op::Move => self.st.regs[bank][dst_idx] = src,
            Op::Moveq => self.st.regs[bank][dst_idx] = u32::from(step.a),
            Op::Movei => self.st.regs[bank][dst_idx] = step.imm,
            Op::Movefa => self.st.regs[bank][dst_idx] = self.st.regs[bank ^ 1][src_idx],
            Op::Moveta => self.st.regs[bank ^ 1][dst_idx] = src,
            Op::Movepc => self.st.regs[bank][dst_idx] = op_pc,
            Op::Nop | Op::Reserved | Op::Jump | Op::Jr => {}
            _ => {
                if let Some(value) = alu::execute_op(
                    step.op,
                    step.a,
                    src,
                    dst,
                    *flags,
                    self.st.modulo,
                    self.st.acc,
                ) {
                    *flags = (*flags & !u32::from(value.mask)) | u32::from(value.flags);
                    if value.write {
                        self.st.regs[bank][dst_idx] = value.value;
                    }
                }
            }
        }
        *mac_chain = false;
    }

    #[inline]
    fn execute_arith_op(
        &mut self,
        bank: usize,
        step: BlockOp,
        src: u32,
        dst: u32,
        flags: &mut u32,
    ) {
        let dst_idx = usize::from(step.b);
        match step.op {
            Op::Add => {
                let (value, carry) = dst.overflowing_add(src);
                set_znc(flags, value, carry);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Addq => {
                let (value, carry) = dst.overflowing_add(step.imm);
                set_znc(flags, value, carry);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Addqt => self.st.regs[bank][dst_idx] = dst.wrapping_add(step.imm),
            Op::Sub => {
                let (value, carry) = dst.overflowing_sub(src);
                set_znc(flags, value, carry);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Subq => {
                let (value, carry) = dst.overflowing_sub(step.imm);
                set_znc(flags, value, carry);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Subqt => self.st.regs[bank][dst_idx] = dst.wrapping_sub(step.imm),
            Op::Cmp => {
                let (value, carry) = dst.overflowing_sub(src);
                set_znc(flags, value, carry);
            }
            Op::Cmpq => {
                let (value, carry) = dst.overflowing_sub(step.imm);
                set_znc(flags, value, carry);
            }
            _ => unreachable!("non-arithmetic opcode"),
        }
    }

    #[inline]
    fn execute_bit_shift_op(
        &mut self,
        bank: usize,
        step: BlockOp,
        src: u32,
        dst: u32,
        flags: &mut u32,
    ) {
        let dst_idx = usize::from(step.b);
        match step.op {
            Op::And => {
                let value = dst & src;
                set_zn(flags, value);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Or => {
                let value = dst | src;
                set_zn(flags, value);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Xor => {
                let value = dst ^ src;
                set_zn(flags, value);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Not => {
                let value = !dst;
                set_zn(flags, value);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Btst => *flags = (*flags & !1) | u32::from(dst & (1_u32 << step.a) == 0),
            Op::Bset => {
                let value = dst | (1_u32 << step.a);
                set_zn(flags, value);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Bclr => {
                let value = dst & !(1_u32 << step.a);
                set_zn(flags, value);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Shlq => {
                let value = dst.checked_shl(step.imm).unwrap_or(0);
                set_znc(flags, value, dst >> 31 != 0);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Shrq => {
                let value = dst.checked_shr(step.imm).unwrap_or(0);
                set_znc(flags, value, dst & 1 != 0);
                self.st.regs[bank][dst_idx] = value;
            }
            Op::Sharq => {
                let signed_dst = i32::from_ne_bytes(dst.to_ne_bytes());
                let value = u32::from_ne_bytes((signed_dst >> step.imm.min(31)).to_ne_bytes());
                set_znc(flags, value, dst & 1 != 0);
                self.st.regs[bank][dst_idx] = value;
            }
            _ => unreachable!("non-bit-shift opcode"),
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Pre-decoded SH-4 basic blocks and provably pure idle-loop analysis
//! (`PERF-01`, `PERF-03`).
//!
//! Every [`CompiledBlock`] stays strictly inside a single 1 KiB physical code
//! page (`PAGE_SHIFT = 10`, matching SH-4's minimum TLB page size) and stores
//! its pre-decoded instructions inline without heap allocation.

use top_block::{FallbackReason, PageSpan};

use crate::chip::External;
use crate::decode::{self, Op, flag};
use crate::play::fast_mem::{FastMemoryBus, SlowOnlyBus};
use crate::play::native::NativeSlot;
use crate::play::{
    CodeMemoryPolicy, ENTRY_CLOCKS, MAX_BLOCK_OPS, PAGE_SHIFT, PAGE_SIZE, mode_bits,
};
use crate::regs::Registers;
use crate::timing;

/// Fast-dispatch category of a pre-decoded SH-4 instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum OpKind {
    /// Register-only integer or FPU-move op handled by `isa::execute_register`
    /// without altering `BlockKey::mode`.
    Register,
    /// `MOVA @(disp,PC), R0`.
    Mova,
    /// Register-only op that changes `SR` or `FPSCR` mode bits (`LdcSr`,
    /// `LdsFpscr`, `Frchg`, `Fschg`); ends the block cleanly after retiring.
    ModeRegister,
    /// FPU arithmetic/comparison/conversion handled by `fpu::execute_fpu`
    /// (may raise `FpuTrap`).
    FpuArith,
    /// Memory load/store handled by `mem::execute_memory` (may fault or write).
    Memory,
    /// `AND.B`, `OR.B` and `XOR.B` on `@(R0,GBR)`, `TAS.B`, `MAC.L` and `MAC.W`:
    /// a [`Self::Memory`] instruction with two accesses, so it may need the exact
    /// parts (header of [`crate::play`], "Two accesses in one instruction").
    TwoAccesses,
    /// Memory pop into `SR` or `FPSCR` (`LdcLSr`, `LdsLFpscr`); ends the block
    /// cleanly after retiring.
    ModeMemory,
    /// Cache block maintenance (`Ocbi`, `Ocbp`, `Ocbwb`); invalidates and ends
    /// the block cleanly after retiring.
    CacheBlock,
    /// Non-delayed conditional branch (`Bt`, `Bf`); ends the block.
    ConditionalBranch,
    /// Delayed branch (`Bra`, `Bsr`, `Braf`, `Bsrf`, `Jmp`, `Jsr`, `Rts`,
    /// `Bts`, `Bfs`); paired with its delay slot in [`BlockTail::DelayedBranch`].
    DelayedBranch,
}

/// One pre-decoded SH-4 instruction word inside a [`CompiledBlock`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodedOp {
    /// Raw 16-bit SH-4 encoding (preserved for operand extraction).
    pub word: u16,
    /// Pre-decoded opcode.
    pub op: Op,
    /// Entry property flags from `decode::flag`.
    pub flags: u8,
    /// Pre-computed issue rate under the block's `FPSCR.PR` mode.
    pub issue_cycles: u8,
    /// Pre-classified fast-dispatch kind.
    pub kind: OpKind,
}

impl DecodedOp {
    const EMPTY: Self = Self {
        word: 0x0009,
        op: Op::Nop,
        flags: 0,
        issue_cycles: 1,
        kind: OpKind::Register,
    };

    /// Returns `true` if executing this instruction can raise a runtime fault
    /// (`Fault` or `FpuTrap`).
    #[must_use]
    pub const fn can_fault(self) -> bool {
        matches!(
            self.kind,
            OpKind::Memory
                | OpKind::TwoAccesses
                | OpKind::ModeMemory
                | OpKind::CacheBlock
                | OpKind::FpuArith
        )
    }
}

/// Pre-decoded delayed branch and its same-page delay slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DelayedPair {
    pub branch: DecodedOp,
    pub slot: DecodedOp,
}

/// How a [`CompiledBlock`] terminates after its straight-line `ops`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockTail {
    /// Falls through sequentially to `start_pc + 2 * len` (instruction cap,
    /// page boundary, mode change, or stopping before a special op).
    Fallthrough,
    /// Ends with a pre-decoded delayed branch and its delay slot at
    /// `start_pc + 2 * len` and `start_pc + 2 * len + 2`.
    DelayedBranch(DelayedPair),
    /// Block starts directly on a guarded instruction that must fall back to
    /// Exact before any side effect.
    Fallback(FallbackReason),
}

/// Provably pure, side-effect-free SH-4 spin loop recognized on a
/// [`CompiledBlock`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdlePattern {
    /// `BRA -2; NOP` (or `MOV Rn, Rn` no-op slot): 2 cycles, 2 instructions per
    /// iteration, zero architectural or bus side effects.
    BraSelfNop,
    /// `BT -2` (`on_t = true`) or `BF -2` (`on_t = false`): 2 cycles, 1
    /// instruction per iteration when `SR.T == on_t`.
    BranchSelf { on_t: bool },
    /// `BT/S -2; NOP` (`on_t = true`) or `BF/S -2; NOP` (`on_t = false`): 2
    /// cycles, 2 instructions per iteration when `SR.T == on_t`.
    DelayedBranchSelfNop { on_t: bool },
    /// Pure register compare/test (`CMP/*` or `TST`) followed by `BT`/`BF`
    /// (`has_delay_slot = false`, 3 cycles, 2 instructions) or `BT/S`/`BF/S; NOP`
    /// (`has_delay_slot = true`, 3 cycles, 3 instructions) back to `start_pc`.
    /// Collapses once `SR.T` already equals `on_t` and `eval_pure_cmp == on_t`.
    CmpBranchSelf {
        cmp_word: u16,
        cmp_op: Op,
        on_t: bool,
        has_delay_slot: bool,
    },
}

/// Pre-decoded SH-4 basic block covering a single 1 KiB physical code page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompiledBlock {
    /// Starting logical/virtual PC of this block.
    pub start_pc: u32,
    /// Starting 29-bit physical address of this block.
    pub phys_start: u32,
    /// Mode the block was decoded under (`BlockKey::mode`, `mode_bits`). It
    /// holds while the block runs.
    pub mode: u32,
    /// Physical code-page span (always a single 1 KiB page).
    pub span: PageSpan,
    /// Number of valid straight-line entries in `ops`.
    pub len: u8,
    /// Inline pre-decoded straight-line instructions (zero heap allocation).
    pub ops: [DecodedOp; MAX_BLOCK_OPS],
    /// Block terminator.
    pub tail: BlockTail,
    /// Optional provably pure idle-loop pattern at `start_pc`.
    pub idle_pattern: Option<IdlePattern>,
    /// Core clocks that no pass of this block exceeds: all of its instructions,
    /// one taken branch and one exception entry.
    pub(super) worst_cycles: u16,
}

impl CompiledBlock {
    /// Returns the active straight-line decoded instructions.
    #[must_use]
    pub fn ops(&self) -> &[DecodedOp] {
        &self.ops[..usize::from(self.len)]
    }

    /// Bytes of guest code this block was made from, from [`Self::phys_start`]
    /// on: its straight-line instructions, and the branch with its delay slot.
    #[must_use]
    pub const fn byte_len(&self) -> u32 {
        2 * self.instructions()
    }

    /// Instructions of a pass that leaves none out.
    #[must_use]
    pub const fn instructions(&self) -> u32 {
        let tail = if matches!(self.tail, BlockTail::DelayedBranch(_)) {
            2
        } else {
            0
        };
        self.len as u32 + tail
    }

    /// The value of [`Self::worst_cycles`] for what the block holds.
    fn count_worst_cycles(&self) -> u16 {
        let tail = match self.tail {
            BlockTail::DelayedBranch(pair) => {
                u16::from(pair.branch.issue_cycles) + u16::from(pair.slot.issue_cycles)
            }
            _ => 0,
        };
        let ops = self.ops().iter().map(|dop| u16::from(dop.issue_cycles));
        ops.sum::<u16>() + tail + 1 + ENTRY_CLOCKS
    }
}

/// One entry of the block cache: the decoded block, and what a backend made of
/// it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CachedBlock {
    /// The decoded block. The interpreter runs from it, and it is what host
    /// code is made from.
    pub block: CompiledBlock,
    pub(super) native: NativeSlot,
}

/// Compiles a pre-decoded SH-4 basic block starting at `(start_pc, phys_start)`
/// under `mode`, staying strictly within a single 1 KiB physical page.
pub fn compile_block<E: External + ?Sized, F: CodeMemoryPolicy>(
    start_pc: u32,
    phys_start: u32,
    mode: u32,
    max_ops: usize,
    external: &mut E,
    policy: &F,
) -> CompiledBlock {
    let mut slow = SlowOnlyBus(external);
    compile_block_fast(
        start_pc, phys_start, mode, max_ops, &mut slow, policy, false,
    )
    .0
}

/// Compiles a pre-decoded SH-4 basic block using [`FastMemoryBus::fast_fetch16`]
/// when `fast_mem_enabled` is `true` (falling back to [`External::fetch16`] on
/// miss), returning `(block, fast_fetch_count)`.
///
/// The block's [`PageSpan`] is keyed by `policy.canonical_phys(phys_start)` so
/// mirrored physical aliases of the same backing RAM share one invalidation
/// page.
#[allow(clippy::too_many_lines)]
pub fn compile_block_fast<E: FastMemoryBus + ?Sized, F: CodeMemoryPolicy>(
    start_pc: u32,
    phys_start: u32,
    mode: u32,
    max_ops: usize,
    external: &mut E,
    policy: &F,
    fast_mem_enabled: bool,
) -> (CompiledBlock, u64) {
    let privileged = mode & mode_bits::SR_MD != 0;
    let sr_fd = mode & mode_bits::SR_FD != 0;
    let double = mode & mode_bits::FPSCR_PR != 0;
    let cap = max_ops.clamp(1, MAX_BLOCK_OPS);
    let page_base = start_pc & !(PAGE_SIZE - 1);
    let page_end = page_base.wrapping_add(PAGE_SIZE);
    let canon_start = policy.canonical_phys(phys_start);
    let phys_page = u64::from(canon_start) >> PAGE_SHIFT;
    let mut fast_fetches = 0_u64;

    let mut block = CompiledBlock {
        start_pc,
        phys_start: canon_start,
        mode,
        span: PageSpan::single(phys_page),
        len: 0,
        ops: [DecodedOp::EMPTY; MAX_BLOCK_OPS],
        tail: BlockTail::Fallthrough,
        idle_pattern: None,
        worst_cycles: 0,
    };

    let mut cur_pc = start_pc;
    let mut cur_phys = phys_start;

    while usize::from(block.len) < cap && cur_pc < page_end {
        if !policy.is_executable(cur_phys) {
            if block.len == 0 {
                block.tail = BlockTail::Fallback(FallbackReason::UnmappedOrMmioFetch);
            }
            break;
        }

        let word = if fast_mem_enabled {
            if let Some(w) = external.fast_fetch16(cur_phys) {
                fast_fetches += 1;
                w
            } else {
                external.fetch16(cur_phys)
            }
        } else {
            external.fetch16(cur_phys)
        };
        let Some(entry) = decode::lookup(word) else {
            if block.len == 0 {
                block.tail = BlockTail::Fallback(FallbackReason::PendingFault);
            }
            break;
        };

        let has = |bit: u8| entry.flags & bit != 0;
        if (has(flag::PRIVILEGED) && !privileged) || (has(flag::FPU) && sr_fd) {
            if block.len == 0 {
                block.tail = BlockTail::Fallback(FallbackReason::PendingFault);
            }
            break;
        }

        // System / special ops always delegate cleanly to Exact at block start.
        if let Some(reason) = exact_only_reason(entry.op) {
            if block.len == 0 {
                block.tail = BlockTail::Fallback(reason);
            }
            break;
        }

        let issue_cycles = timing::of(entry.op, double).map_or(1, |t| t.issue);

        // Delayed branches (excluding RTE, which was handled above).
        if has(flag::DELAYED) {
            let slot_pc = cur_pc.wrapping_add(2);
            let slot_phys = cur_phys.wrapping_add(2);
            if slot_pc >= page_end || (slot_pc >> PAGE_SHIFT) != (cur_pc >> PAGE_SHIFT) {
                if block.len == 0 {
                    block.tail = BlockTail::Fallback(FallbackReason::CrossPageDelaySlot);
                }
                break;
            }
            if !policy.is_executable(slot_phys) {
                if block.len == 0 {
                    block.tail = BlockTail::Fallback(FallbackReason::UnmappedOrMmioFetch);
                }
                break;
            }
            let slot_word = if fast_mem_enabled {
                if let Some(w) = external.fast_fetch16(slot_phys) {
                    fast_fetches += 1;
                    w
                } else {
                    external.fetch16(slot_phys)
                }
            } else {
                external.fetch16(slot_phys)
            };
            let Some(slot_decoded) = decode_delay_slot(slot_word, privileged, sr_fd, double) else {
                if block.len == 0 {
                    block.tail = BlockTail::Fallback(FallbackReason::PendingFault);
                }
                break;
            };
            let branch_decoded = DecodedOp {
                word,
                op: entry.op,
                flags: entry.flags,
                issue_cycles,
                kind: OpKind::DelayedBranch,
            };
            block.tail = BlockTail::DelayedBranch(DelayedPair {
                branch: branch_decoded,
                slot: slot_decoded,
            });
            break;
        }

        let kind = classify_straight_op(entry.op, entry.flags);
        let decoded = DecodedOp {
            word,
            op: entry.op,
            flags: entry.flags,
            issue_cycles,
            kind,
        };
        block.ops[usize::from(block.len)] = decoded;
        block.len += 1;
        cur_pc = cur_pc.wrapping_add(2);
        cur_phys = cur_phys.wrapping_add(2);

        // End block cleanly on conditional branch, mode-changing op, or cache block op.
        if matches!(
            kind,
            OpKind::ConditionalBranch
                | OpKind::ModeRegister
                | OpKind::ModeMemory
                | OpKind::CacheBlock
        ) {
            break;
        }
    }

    block.idle_pattern = analyze_idle_pattern(&block);
    block.worst_cycles = block.count_worst_cycles();
    (block, fast_fetches)
}

const fn exact_only_reason(op: Op) -> Option<FallbackReason> {
    match op {
        Op::Trapa => Some(FallbackReason::PendingFault),
        Op::Sleep => Some(FallbackReason::GuardFailed),
        Op::Ldtlb | Op::Rte => Some(FallbackReason::ModeChange),
        _ => None,
    }
}

fn decode_delay_slot(word: u16, privileged: bool, sr_fd: bool, double: bool) -> Option<DecodedOp> {
    let entry = decode::lookup(word)?;
    let has = |bit: u8| entry.flags & bit != 0;
    if has(flag::SLOT_ILLEGAL)
        || (has(flag::PRIVILEGED) && !privileged)
        || (has(flag::FPU) && sr_fd)
    {
        return None;
    }
    if exact_only_reason(entry.op).is_some() {
        return None;
    }
    let issue_cycles = timing::of(entry.op, double).map_or(1, |t| t.issue);
    let kind = classify_straight_op(entry.op, entry.flags);
    Some(DecodedOp {
        word,
        op: entry.op,
        flags: entry.flags,
        issue_cycles,
        kind,
    })
}

const fn classify_straight_op(op: Op, flags: u8) -> OpKind {
    if matches!(op, Op::Bt | Op::Bf) {
        return OpKind::ConditionalBranch;
    }
    if matches!(op, Op::Ocbi | Op::Ocbp | Op::Ocbwb) {
        return OpKind::CacheBlock;
    }
    if matches!(op, Op::LdcLSr | Op::LdsLFpscr) {
        return OpKind::ModeMemory;
    }
    if matches!(
        op,
        Op::AndByte | Op::OrByte | Op::XorByte | Op::TasB | Op::MacL | Op::MacW
    ) {
        return OpKind::TwoAccesses;
    }
    if flags & flag::MEMORY != 0 {
        return OpKind::Memory;
    }
    if matches!(op, Op::Mova) {
        return OpKind::Mova;
    }
    if matches!(op, Op::LdcSr | Op::LdsFpscr | Op::Frchg | Op::Fschg) {
        return OpKind::ModeRegister;
    }
    if matches!(
        op,
        Op::Fadd
            | Op::Fsub
            | Op::Fmul
            | Op::Fdiv
            | Op::Fsqrt
            | Op::Fmac
            | Op::FcmpEq
            | Op::FcmpGt
            | Op::Ftrc
            | Op::Float
            | Op::Fcnvsd
            | Op::Fcnvds
            | Op::Fipr
            | Op::Ftrv
            | Op::Fsca
            | Op::Fsrra
    ) {
        return OpKind::FpuArith;
    }
    OpKind::Register
}

/// Returns `true` when `dop` is provably a zero-side-effect no-op (`NOP` or
/// `MOV Rn, Rn`).
const fn is_pure_nop(dop: DecodedOp) -> bool {
    match dop.op {
        Op::Nop => true,
        Op::Mov => decode::n(dop.word) == decode::m(dop.word),
        _ => false,
    }
}

/// Returns `true` when `op` is a pure register compare/test that reads only
/// GPRs and writes only `SR.T`.
const fn is_pure_cmp(op: Op) -> bool {
    matches!(
        op,
        Op::CmpEqImm
            | Op::CmpEq
            | Op::CmpHs
            | Op::CmpGe
            | Op::CmpHi
            | Op::CmpGt
            | Op::CmpPz
            | Op::CmpPl
            | Op::Tst
            | Op::TstImm
    )
}

/// Evaluates a pure register compare/test instruction without mutating `regs`.
#[must_use]
#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
pub fn eval_pure_cmp(regs: &Registers, op: Op, word: u16) -> Option<bool> {
    let n = decode::n(word);
    let m = decode::m(word);
    let lhs = regs.r[n];
    let rhs = regs.r[m];
    Some(match op {
        Op::CmpEqImm => regs.r[0] == decode::simm8(word) as u32,
        Op::CmpEq => lhs == rhs,
        Op::CmpHs => lhs >= rhs,
        Op::CmpGe => (lhs as i32) >= (rhs as i32),
        Op::CmpHi => lhs > rhs,
        Op::CmpGt => (lhs as i32) > (rhs as i32),
        Op::CmpPz => (lhs as i32) >= 0,
        Op::CmpPl => (lhs as i32) > 0,
        Op::Tst => (lhs & rhs) == 0,
        Op::TstImm => (regs.r[0] & decode::imm8(word)) == 0,
        _ => return None,
    })
}

/// Inspects a compiled block for a provably pure SH-4 idle loop at `start_pc`.
#[must_use]
pub fn analyze_idle_pattern(block: &CompiledBlock) -> Option<IdlePattern> {
    let start = block.start_pc;
    match (block.len, block.tail) {
        // `BRA -2; NOP` or `BT/S -2; NOP` or `BF/S -2; NOP`
        (0, BlockTail::DelayedBranch(pair)) if is_pure_nop(pair.slot) => match pair.branch.op {
            Op::Bra if decode::branch12_target(start, pair.branch.word) == start => {
                Some(IdlePattern::BraSelfNop)
            }
            Op::Bts if decode::branch8_target(start, pair.branch.word) == start => {
                Some(IdlePattern::DelayedBranchSelfNop { on_t: true })
            }
            Op::Bfs if decode::branch8_target(start, pair.branch.word) == start => {
                Some(IdlePattern::DelayedBranchSelfNop { on_t: false })
            }
            _ => None,
        },
        // `BT -2` or `BF -2`
        (1, BlockTail::Fallthrough) => {
            let op0 = block.ops[0];
            match op0.op {
                Op::Bt if decode::branch8_target(start, op0.word) == start => {
                    Some(IdlePattern::BranchSelf { on_t: true })
                }
                Op::Bf if decode::branch8_target(start, op0.word) == start => {
                    Some(IdlePattern::BranchSelf { on_t: false })
                }
                _ => None,
            }
        }
        // `<pure cmp/tst>; BT/S -3; NOP` or `<pure cmp/tst>; BF/S -3; NOP`
        (1, BlockTail::DelayedBranch(pair))
            if is_pure_cmp(block.ops[0].op) && is_pure_nop(pair.slot) =>
        {
            let branch_pc = start.wrapping_add(2);
            let on_t = match pair.branch.op {
                Op::Bts => true,
                Op::Bfs => false,
                _ => return None,
            };
            if decode::branch8_target(branch_pc, pair.branch.word) == start {
                Some(IdlePattern::CmpBranchSelf {
                    cmp_word: block.ops[0].word,
                    cmp_op: block.ops[0].op,
                    on_t,
                    has_delay_slot: true,
                })
            } else {
                None
            }
        }
        // `<pure cmp/tst>; BT -3` or `<pure cmp/tst>; BF -3`
        (2, BlockTail::Fallthrough) if is_pure_cmp(block.ops[0].op) => {
            let branch_pc = start.wrapping_add(2);
            let op1 = block.ops[1];
            let on_t = match op1.op {
                Op::Bt => true,
                Op::Bf => false,
                _ => return None,
            };
            if decode::branch8_target(branch_pc, op1.word) == start {
                Some(IdlePattern::CmpBranchSelf {
                    cmp_word: block.ops[0].word,
                    cmp_op: block.ops[0].op,
                    on_t,
                    has_delay_slot: false,
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Passive idle-loop inspection from raw words (used when a block is not yet in
/// the cache and the `External` bus supports [`External::peek16`]).
#[must_use]
pub fn analyze_idle_from_words(start_pc: u32, w0: u16, w1: Option<u16>) -> Option<IdlePattern> {
    let e0 = decode::lookup(w0)?;
    match e0.op {
        Op::Bt if decode::branch8_target(start_pc, w0) == start_pc => {
            Some(IdlePattern::BranchSelf { on_t: true })
        }
        Op::Bf if decode::branch8_target(start_pc, w0) == start_pc => {
            Some(IdlePattern::BranchSelf { on_t: false })
        }
        Op::Bra | Op::Bts | Op::Bfs => {
            let slot_word = w1?;
            let slot_op = decode::decode(slot_word);
            let nop_slot = slot_op == Op::Nop
                || (slot_op == Op::Mov && decode::n(slot_word) == decode::m(slot_word));
            if !nop_slot {
                return None;
            }
            match e0.op {
                Op::Bra if decode::branch12_target(start_pc, w0) == start_pc => {
                    Some(IdlePattern::BraSelfNop)
                }
                Op::Bts if decode::branch8_target(start_pc, w0) == start_pc => {
                    Some(IdlePattern::DelayedBranchSelfNop { on_t: true })
                }
                Op::Bfs if decode::branch8_target(start_pc, w0) == start_pc => {
                    Some(IdlePattern::DelayedBranchSelfNop { on_t: false })
                }
                _ => None,
            }
        }
        op if is_pure_cmp(op) => {
            let bword = w1?;
            let branch_pc = start_pc.wrapping_add(2);
            let on_t = match decode::decode(bword) {
                Op::Bt => true,
                Op::Bf => false,
                _ => return None,
            };
            if decode::branch8_target(branch_pc, bword) == start_pc {
                Some(IdlePattern::CmpBranchSelf {
                    cmp_word: w0,
                    cmp_op: op,
                    on_t,
                    has_delay_slot: false,
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

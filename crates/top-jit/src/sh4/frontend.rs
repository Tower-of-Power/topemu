// SPDX-License-Identifier: MPL-2.0
//! SH-4 basic-block front-end lowering to `top_jit::IrBlock` (`PERF-05`,
//! `PERF-08`).
//!
//! # Model replaced and guards (`docs/process/FAST-PATHS.md`)
//!
//! This module lowers straight-line SH-4 basic blocks (and same-page delayed
//! branch pairs) within a single 1 KiB physical code page (`PAGE_SHIFT = 10`)
//! into processor-neutral [`IrBlock`] programs whose semantics match
//! `top_sh7750::Sh7750::step` bit-for-bit:
//!
//! - **Architectural mode keying (ADR-0095 §3.1):** `mode` encodes `SR.MD`,
//!   `SR.RB`, `SR.BL`, `SR.FD`, `FPSCR.PR`, `FPSCR.SZ`, `FPSCR.FR`, `FPSCR.DN`,
//!   `FPSCR.RM`, `MMUCR.AT`, `MMUCR.SV`, and `MMUCR.SQMD`. Instructions that
//!   change `FPSCR` (`FSCHG`, `FRCHG`, `LDS Rm, FPSCR`) terminate the block
//!   cleanly immediately after retiring, and `SR`/`MMU` control transitions
//!   (`LDC SR`, `LDC.L SR`, `LDS.L FPSCR`, `LDTLB`, `RTE`) fall back cleanly
//!   before side effects so the next block immediately compiles under the new
//!   `BlockKey::mode`.
//! - **Native IR coverage:** Data transfer (`MOV`, `MOVA`, `MOVT`, `SWAP.B/W`,
//!   `XTRCT`, `EXTS.B/W`, `EXTU.B/W`), ALU & comparisons (`ADD`, `ADDC`,
//!   `ADDV`, `SUB`, `SUBC`, `SUBV`, `NEG`, `NEGC`, `CMP/*`, `AND`/`OR`/`XOR`/
//!   `NOT`/`TST`, `DT`, `MUL.L`, `MULU.W`, `MULS.W`, `DMULU.L`, `DMULS.L`,
//!   `DIV0U`/`DIV0S`/`DIV1`, `CLRMAC`/`CLRS`/`SETS`/`CLRT`/`SETT`,
//!   `STS`/`LDS`/`STC`/`LDC` for hot regs), shifts & rotates (`SHLL`, `SHLR`,
//!   `SHAL`, `SHAR`, `SHLL2/8/16`, `SHLR2/8/16`, `SHAD`, `SHLD`, `ROTL`,
//!   `ROTR`, `ROTCL`, `ROTCR`), FPU register bit ops (`FLDI0`, `FLDI1`, `FLDS`,
//!   `FSTS`, `FABS`, `FNEG`, `FMOV` respecting `FPSCR.SZ`), and branches +
//!   same-page delay slots (`NOP`, `BF`, `BT`, `BF/S`, `BT/S`, `BRA`, `BSR`,
//!   `BRAF`, `BSRF`, `JMP`, `JSR`, `RTS`).
//! - **Exact helpers for memory and FPU arithmetic:** All `flag::MEMORY` ops
//!   and IEEE-754 FPU arithmetic/conversion/comparison ops route through
//!   [`HelperId`] callbacks into Exact `Sh7750` / `top-softfloat`, preserving
//!   host `MXCSR`/`FPCR`, MMU/alignment fault checks, `CodePageTracker`
//!   surgical write invalidation, and `BlockExit::DeviceSync`.
//! - **Exact budget & instruction-limit accounting:** Every instruction checks
//!   both `remaining_cycles` (`IrOp::CheckBudget`) and `remaining_insns`
//!   before committing any side effect and updates both atomically on commit.
//!
//! [`crate::sh4::native`] uses the same instruction lowering for shorter pieces
//! that leave the budget, the memory and the FPU arithmetic to the block engine
//! of `top-sh7750` (`lower_segment`).

use top_block::{FallbackReason, PageSpan};
use top_sh7750::chip::External;
use top_sh7750::decode::{self, Op, flag};
use top_sh7750::play::{
    CodeMemoryPolicy, DecodedOp, DelayedPair, MAX_BLOCK_OPS, OpKind, PAGE_SHIFT, PAGE_SIZE,
};
use top_sh7750::regs::{fpscr, sr};
use top_sh7750::timing;

use crate::context::{ExitKind, HelperId};
use crate::ir::{Cond, IrBlock, IrBuilder, IrOp, IrValidateError, LabelId, VReg, Width};
use crate::sh4::guest_state::{
    OFF_CLOCKS, OFF_FPSCR, OFF_FPUL, OFF_GBR, OFF_MACH, OFF_MACL, OFF_PC, OFF_PR,
    OFF_REMAINING_INSNS, OFF_SR, fr_offset, mode_is_double, mode_is_fpu_disabled,
    mode_is_privileged, mode_is_sz64, reg_offset, registers_offset, xf_offset,
};

/// Core cycles added by a synchronous SH-4 exception entry (`cpu::ENTRY_CLOCKS`).
pub const SH4_ENTRY_CLOCKS: u32 = 7;

/// Helper status: instruction completed cleanly; continue the compiled block.
pub const HELPER_STATUS_CONTINUE: u64 = 0;
/// Helper status: budget or instruction limit exhausted before committing this
/// instruction (0 cycles consumed, 0 instructions retired).
pub const HELPER_STATUS_BUDGET_BEFORE: u64 = 1;
/// Helper status: instruction retired cleanly, but block must stop immediately
/// (self-modifying write, cache flush, mode change, or UBC activation).
pub const HELPER_STATUS_STOP_AFTER: u64 = 2;
/// Helper status: delayed branch and delay slot completed cleanly; exit with
/// `ExitKind::Branch` to `guest_state.pc`.
pub const HELPER_STATUS_BRANCH: u64 = 3;
/// Helper status: instruction raised a synchronous exception; `guest_state.pc`
/// holds the handler PC and `guest_state.helper_exit_aux` holds the vector.
pub const HELPER_STATUS_EXCEPTION: u64 = 4;
/// Helper status: instruction accessed an observable MMIO/P4 device;
/// `guest_state.pc` holds the next PC and `guest_state.helper_exit_aux` holds
/// the device address.
pub const HELPER_STATUS_DEVICE_SYNC: u64 = 5;
/// Helper status: conditional delayed branch (`BT/S` or `BF/S`) was not taken;
/// exit with `ExitKind::Branch` to `branch_pc + 2` (`branch_issue` cycles, 1 insn).
pub const HELPER_STATUS_NOT_TAKEN: u64 = 6;

/// Packs `(word, op, issue_cycles)` into helper `arg0` for straight-line
/// memory and FPU arithmetic helpers.
#[must_use]
pub const fn pack_op_arg0(word: u16, op: Op, issue_cycles: u8) -> u64 {
    (word as u64) | ((op as u64) << 16) | ((issue_cycles as u64) << 24)
}

/// Unpacks `(word, issue_cycles)` from helper `arg0`.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub const fn unpack_op_arg0(arg0: u64) -> (u16, u8) {
    let word = (arg0 & 0xFFFF) as u16;
    let issue = ((arg0 >> 24) & 0xFF) as u8;
    (word, issue)
}

/// Packs `(branch_word, slot_word, branch_issue, slot_issue)` into helper
/// `arg0` for a helper-executed delayed branch pair.
#[must_use]
pub const fn pack_delayed_arg0(
    branch_word: u16,
    slot_word: u16,
    branch_issue: u8,
    slot_issue: u8,
) -> u64 {
    (branch_word as u64)
        | ((slot_word as u64) << 16)
        | ((branch_issue as u64) << 32)
        | ((slot_issue as u64) << 40)
}

/// Unpacks `(branch_word, slot_word, branch_issue, slot_issue)` from helper
/// `arg0`.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub const fn unpack_delayed_arg0(arg0: u64) -> (u16, u16, u8, u8) {
    let branch_word = (arg0 & 0xFFFF) as u16;
    let slot_word = ((arg0 >> 16) & 0xFFFF) as u16;
    let branch_issue = ((arg0 >> 32) & 0xFF) as u8;
    let slot_issue = ((arg0 >> 40) & 0xFF) as u8;
    (branch_word, slot_word, branch_issue, slot_issue)
}

/// Validated lowered SH-4 basic block ready for native compilation or
/// `ir_interp` verification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoweredSh4Block {
    /// Starting logical/virtual PC of this block.
    pub start_pc: u32,
    /// Starting 29-bit physical address of this block.
    pub phys_start: u32,
    /// Packed SH-4 architectural mode bits (`BlockKey::mode`).
    pub mode: u32,
    /// Physical 1 KiB code page covered by this block.
    pub span: PageSpan,
    /// Number of SH-4 instructions lowered into this block (including any
    /// delay slot).
    pub op_count: u8,
    /// `true` if the block contains at least one `IrOp::CallHelper`.
    pub has_helpers: bool,
    /// Validated processor-neutral IR block.
    pub ir: IrBlock,
}

/// Outcome of attempting to lower an SH-4 basic block.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Sh4LowerResult {
    /// Block lowered and validated cleanly.
    Compiled(LoweredSh4Block),
    /// First instruction requires pre-side-effect Exact fallback (ADR-0095 §2.4).
    Fallback(FallbackReason),
}

/// Lowers an SH-4 basic block starting at `(start_pc, phys_start)` under `mode`
/// by fetching 16-bit words from `external` while respecting `policy` and
/// staying within a single 1 KiB physical code page.
pub fn lower_sh4_block<E: External + ?Sized, F: CodeMemoryPolicy>(
    start_pc: u32,
    phys_start: u32,
    mode: u32,
    max_ops: usize,
    external: &mut E,
    policy: &F,
) -> Sh4LowerResult {
    lower_sh4_with_fetch(
        start_pc,
        phys_start,
        mode,
        max_ops,
        |phys| policy.is_executable(phys),
        |phys| external.fetch16(phys),
    )
}

/// Lowers an SH-4 basic block directly from a slice of 16-bit instruction
/// words starting at `(start_pc, phys_start)` under `mode` (useful for offline
/// cross-target emission and IR-interpreter parity tests).
#[must_use]
pub fn lower_sh4_words(
    start_pc: u32,
    phys_start: u32,
    mode: u32,
    max_ops: usize,
    words: &[u16],
) -> Sh4LowerResult {
    lower_sh4_with_fetch(
        start_pc,
        phys_start,
        mode,
        max_ops,
        |phys| {
            let delta = phys.wrapping_sub(phys_start);
            delta & 1 == 0 && ((delta / 2) as usize) < words.len()
        },
        |phys| {
            let idx = (phys.wrapping_sub(phys_start) / 2) as usize;
            words[idx]
        },
    )
}

/// Pre-classified lowering strategy for a straight-line SH-4 instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LowerKind {
    /// Fully lowered to native `top_jit` IR ops (zero helper calls).
    Native,
    /// `FSCHG`: toggles `FPSCR.SZ` natively and ends the block.
    Fschg,
    /// `FRCHG` / `LDS Rm, FPSCR`: calls `HelperId::Custom0` and ends the block.
    FpscrModeHelper,
    /// Non-delayed conditional branch (`BT` / `BF`): ends the block natively.
    ConditionalBranch,
    /// Straight-line `flag::MEMORY` op via `HelperId::BusRead`.
    MemoryHelper,
    /// Straight-line IEEE-754 FPU arithmetic/cmp/conv op via `HelperId::SoftFloat`.
    FpuHelper,
    /// Must fall back cleanly to Exact before side effects.
    ExactOnly(FallbackReason),
}

const fn classify_op(op: Op, flags: u8) -> LowerKind {
    match op {
        Op::Trapa => LowerKind::ExactOnly(FallbackReason::PendingFault),
        Op::Ldtlb | Op::Rte | Op::LdcSr | Op::LdcLSr | Op::LdsLFpscr => {
            LowerKind::ExactOnly(FallbackReason::ModeChange)
        }
        // SLEEP and privileged control registers kept on `Sh7750::cpu.regs` outside hot state.
        Op::Sleep
        | Op::LdcVbr
        | Op::LdcSsr
        | Op::LdcSpc
        | Op::LdcDbr
        | Op::LdcBank
        | Op::StcVbr
        | Op::StcSsr
        | Op::StcSpc
        | Op::StcSgr
        | Op::StcDbr
        | Op::StcBank => LowerKind::ExactOnly(FallbackReason::GuardFailed),
        Op::Fschg => LowerKind::Fschg,
        Op::Frchg | Op::LdsFpscr => LowerKind::FpscrModeHelper,
        Op::Bt | Op::Bf => LowerKind::ConditionalBranch,
        _ if flags & flag::MEMORY != 0 => LowerKind::MemoryHelper,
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
        | Op::Fsrra => LowerKind::FpuHelper,
        Op::Illegal => LowerKind::ExactOnly(FallbackReason::PendingFault),
        _ => LowerKind::Native,
    }
}

#[allow(clippy::too_many_lines)]
fn lower_sh4_with_fetch(
    start_pc: u32,
    phys_start: u32,
    mode: u32,
    max_ops: usize,
    mut is_exec: impl FnMut(u32) -> bool,
    mut fetch16: impl FnMut(u32) -> u16,
) -> Sh4LowerResult {
    let privileged = mode_is_privileged(mode);
    let sr_fd = mode_is_fpu_disabled(mode);
    let double = mode_is_double(mode);
    let sz64 = mode_is_sz64(mode);
    let cap = max_ops.clamp(1, MAX_BLOCK_OPS);
    let page_base = start_pc & !(PAGE_SIZE - 1);
    let page_end = page_base.wrapping_add(PAGE_SIZE);
    let phys_page = u64::from(phys_start) >> PAGE_SHIFT;

    let mut emitter = Sh4IrEmitter::new(GuestLayout::JitState, mode, sz64);
    let mut cur_pc = start_pc;
    let mut cur_phys = phys_start;
    let mut op_count = 0u8;
    let mut terminated = false;

    while usize::from(op_count) < cap && cur_pc < page_end {
        if !is_exec(cur_phys) {
            if op_count == 0 {
                return Sh4LowerResult::Fallback(FallbackReason::UnmappedOrMmioFetch);
            }
            break;
        }

        let word = fetch16(cur_phys);
        let Some(entry) = decode::lookup(word) else {
            if op_count == 0 {
                return Sh4LowerResult::Fallback(FallbackReason::PendingFault);
            }
            break;
        };

        let has = |bit: u8| entry.flags & bit != 0;
        if (has(flag::PRIVILEGED) && !privileged) || (has(flag::FPU) && sr_fd) {
            if op_count == 0 {
                return Sh4LowerResult::Fallback(FallbackReason::PendingFault);
            }
            break;
        }

        let issue_cycles = timing::of(entry.op, double).map_or(1, |t| t.issue);

        // Delayed branches (excluding RTE, which falls into ExactOnly below).
        if has(flag::DELAYED) && entry.op != Op::Rte {
            let slot_pc = cur_pc.wrapping_add(2);
            let slot_phys = cur_phys.wrapping_add(2);
            if slot_pc >= page_end || (slot_pc >> PAGE_SHIFT) != (cur_pc >> PAGE_SHIFT) {
                if op_count == 0 {
                    return Sh4LowerResult::Fallback(FallbackReason::CrossPageDelaySlot);
                }
                break;
            }
            if !is_exec(slot_phys) {
                if op_count == 0 {
                    return Sh4LowerResult::Fallback(FallbackReason::UnmappedOrMmioFetch);
                }
                break;
            }
            let slot_word = fetch16(slot_phys);
            let Some(slot_entry) = decode::lookup(slot_word) else {
                if op_count == 0 {
                    return Sh4LowerResult::Fallback(FallbackReason::PendingFault);
                }
                break;
            };
            let slot_has = |bit: u8| slot_entry.flags & bit != 0;
            if slot_has(flag::SLOT_ILLEGAL)
                || (slot_has(flag::PRIVILEGED) && !privileged)
                || (slot_has(flag::FPU) && sr_fd)
            {
                if op_count == 0 {
                    return Sh4LowerResult::Fallback(FallbackReason::PendingFault);
                }
                break;
            }
            let slot_kind = classify_op(slot_entry.op, slot_entry.flags);
            if let LowerKind::ExactOnly(reason) = slot_kind {
                if op_count == 0 {
                    return Sh4LowerResult::Fallback(reason);
                }
                break;
            }
            let slot_issue = timing::of(slot_entry.op, double).map_or(1, |t| t.issue);

            match slot_kind {
                LowerKind::Native => {
                    emitter.emit_native_delayed_pair(
                        cur_pc,
                        entry.op,
                        word,
                        issue_cycles,
                        slot_entry.op,
                        slot_word,
                        slot_issue,
                    );
                }
                LowerKind::Fschg
                | LowerKind::FpscrModeHelper
                | LowerKind::MemoryHelper
                | LowerKind::FpuHelper => {
                    emitter.emit_helper_delayed_pair(
                        cur_pc,
                        word,
                        issue_cycles,
                        slot_word,
                        slot_issue,
                    );
                }
                LowerKind::ConditionalBranch | LowerKind::ExactOnly(_) => {
                    unreachable!("slot-illegal or exact-only slot filtered above");
                }
            }
            op_count = op_count.saturating_add(2);
            terminated = true;
            break;
        }

        let kind = classify_op(entry.op, entry.flags);
        match kind {
            LowerKind::ExactOnly(reason) => {
                if op_count == 0 {
                    return Sh4LowerResult::Fallback(reason);
                }
                break;
            }
            LowerKind::Native => {
                emitter.emit_budget_check(cur_pc, u32::from(issue_cycles), 1);
                emitter.emit_native_op(cur_pc, entry.op, word);
                emitter.emit_commit(u32::from(issue_cycles), 1);
                op_count += 1;
                cur_pc = cur_pc.wrapping_add(2);
                cur_phys = cur_phys.wrapping_add(2);
            }
            LowerKind::Fschg => {
                emitter.emit_budget_check(cur_pc, u32::from(issue_cycles), 1);
                let fpscr_val = emitter.load_guest32(OFF_FPSCR);
                let mask = emitter.b.const_u32(fpscr::SZ);
                let next = emitter.b.vreg();
                emitter.b.push(IrOp::Xor {
                    width: Width::W32,
                    dst: next,
                    lhs: fpscr_val,
                    rhs: mask,
                });
                emitter.store_guest32(OFF_FPSCR, next);
                emitter.emit_commit(u32::from(issue_cycles), 1);
                emitter.b.push(IrOp::Exit {
                    kind: ExitKind::BudgetExhausted,
                    next_pc: u64::from(cur_pc.wrapping_add(2)),
                    aux: 0,
                });
                op_count += 1;
                terminated = true;
                break;
            }
            LowerKind::FpscrModeHelper => {
                emitter.emit_budget_check(cur_pc, u32::from(issue_cycles), 1);
                emitter.emit_fpscr_mode_helper(cur_pc, entry.op, word, issue_cycles);
                op_count += 1;
                terminated = true;
                break;
            }
            LowerKind::ConditionalBranch => {
                emitter.emit_conditional_branch(cur_pc, entry.op, word, issue_cycles);
                op_count += 1;
                terminated = true;
                break;
            }
            LowerKind::MemoryHelper => {
                emitter.emit_straight_helper(
                    HelperId::BusRead,
                    cur_pc,
                    entry.op,
                    word,
                    issue_cycles,
                    true,
                );
                op_count += 1;
                cur_pc = cur_pc.wrapping_add(2);
                cur_phys = cur_phys.wrapping_add(2);
            }
            LowerKind::FpuHelper => {
                emitter.emit_straight_helper(
                    HelperId::SoftFloat,
                    cur_pc,
                    entry.op,
                    word,
                    issue_cycles,
                    false,
                );
                op_count += 1;
                cur_pc = cur_pc.wrapping_add(2);
                cur_phys = cur_phys.wrapping_add(2);
            }
        }
    }

    if !terminated {
        emitter.b.push(IrOp::Exit {
            kind: ExitKind::BudgetExhausted,
            next_pc: u64::from(cur_pc),
            aux: 0,
        });
    }

    let has_helpers = emitter.has_helpers;
    let ir = emitter.finish();

    Sh4LowerResult::Compiled(LoweredSh4Block {
        start_pc,
        phys_start,
        mode,
        span: PageSpan::single(phys_page),
        op_count,
        has_helpers,
        ir,
    })
}

/// How a segment ends (see [`lower_segment`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SegmentEnd {
    /// After its last straight-line instruction.
    Straight,
    /// With `BT` or `BF`.
    Conditional(DecodedOp),
    /// With a delayed branch and its slot.
    Delayed(DelayedPair),
}

/// `exit_aux` of a segment whose branch was taken.
pub(crate) const SEGMENT_TAKEN: u64 = 1;

/// Whether [`lower_segment`] can translate `op` as a straight-line instruction
/// or as a delay slot. It then reads and writes `Registers` only.
pub(crate) const fn is_segment_op(op: DecodedOp) -> bool {
    matches!(op.kind, OpKind::Register | OpKind::Mova)
        && matches!(classify_op(op.op, op.flags), LowerKind::Native)
}

/// Lowers a run of register instructions, starting at `pc`, that works on
/// `top_sh7750::regs::Registers` in place. The guest pointer of the code is a
/// `*mut Registers`.
///
/// The code calls no helper, checks no budget and counts nothing: the caller
/// knows the cost beforehand and books it afterwards. It never writes PC.
/// `next_pc` and `exit_aux` ([`SEGMENT_TAKEN`] or 0) say where a branch goes.
///
/// `ops`, and the slot of a delayed branch, must pass [`is_segment_op`].
///
/// # Errors
/// Returns [`IrValidateError`] if the result is not valid IR, which would be a
/// defect of this function.
pub(crate) fn lower_segment(
    pc: u32,
    mode: u32,
    ops: &[DecodedOp],
    end: SegmentEnd,
) -> Result<IrBlock, IrValidateError> {
    let mut emitter = Sh4IrEmitter::new(GuestLayout::Registers, mode, mode_is_sz64(mode));
    let mut at = pc;
    for op in ops {
        emitter.emit_native_op(at, op.op, op.word);
        at = at.wrapping_add(2);
    }
    let fall_through = BranchTarget::Static(at.wrapping_add(2));
    match end {
        SegmentEnd::Straight => emitter.emit_branch_exit(BranchTarget::Static(at), 0),
        SegmentEnd::Conditional(branch) => {
            let not_taken = emitter.emit_not_taken_jump(branch.op);
            let target = BranchTarget::Static(decode::branch8_target(at, branch.word));
            emitter.emit_branch_exit(target, SEGMENT_TAKEN);
            emitter.b.bind_label(not_taken);
            emitter.emit_branch_exit(fall_through, 0);
        }
        SegmentEnd::Delayed(DelayedPair { branch, slot }) => {
            let not_taken = matches!(branch.op, Op::Bts | Op::Bfs)
                .then(|| emitter.emit_not_taken_jump(branch.op));
            let target = emitter.latch_branch_target(at, branch.op, branch.word);
            emitter.emit_native_op(at.wrapping_add(2), slot.op, slot.word);
            emitter.emit_branch_exit(target, SEGMENT_TAKEN);
            if let Some(not_taken) = not_taken {
                emitter.b.bind_label(not_taken);
                emitter.emit_branch_exit(fall_through, 0);
            }
        }
    }
    emitter.b.build()
}

/// Stateful IR builder helper for one SH-4 basic block.
struct Sh4IrEmitter {
    b: IrBuilder,
    layout: GuestLayout,
    mode: u32,
    sz64: bool,
    has_helpers: bool,
    budget_exits: Vec<(LabelId, u32)>,
    dynamic_exits: Vec<(LabelId, ExitKind)>,
}

/// Where the emitted code finds the guest registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GuestLayout {
    /// `Sh4JitGuestState`, a copy with the budget of the block.
    JitState,
    /// `top_sh7750::regs::Registers` in place. It holds no budget.
    Registers,
}

/// Target of a delayed branch, read before the slot runs.
#[derive(Clone, Copy, Debug)]
enum BranchTarget {
    Static(u32),
    Dynamic(VReg),
}

impl Sh4IrEmitter {
    fn new(layout: GuestLayout, mode: u32, sz64: bool) -> Self {
        Self {
            b: IrBuilder::new(),
            layout,
            mode,
            sz64,
            has_helpers: false,
            budget_exits: Vec::new(),
            dynamic_exits: Vec::new(),
        }
    }

    fn finish(mut self) -> IrBlock {
        for (lbl, pc) in self.budget_exits {
            self.b.bind_label(lbl);
            self.b.push(IrOp::Exit {
                kind: ExitKind::BudgetExhausted,
                next_pc: u64::from(pc),
                aux: 0,
            });
        }
        for (lbl, kind) in self.dynamic_exits {
            self.b.bind_label(lbl);
            let next_pc = self.b.vreg();
            self.b.push(IrOp::LoadGuest32 {
                dst: next_pc,
                offset: OFF_PC,
            });
            self.b.push(IrOp::ExitDynamic {
                kind,
                next_pc,
                aux: 0,
            });
        }
        self.b
            .build()
            .expect("SH-4 front-end must always produce structurally valid IR")
    }

    fn alloc_budget_exit(&mut self, pc: u32) -> LabelId {
        let lbl = self.b.label();
        self.budget_exits.push((lbl, pc));
        lbl
    }

    fn alloc_dynamic_exit(&mut self, kind: ExitKind) -> LabelId {
        let lbl = self.b.label();
        self.dynamic_exits.push((lbl, kind));
        lbl
    }

    /// Maps an `OFF_*` offset of `Sh4JitGuestState` to the layout in use.
    const fn guest_offset(&self, offset: u32) -> u32 {
        match self.layout {
            GuestLayout::JitState => offset,
            GuestLayout::Registers => registers_offset(offset),
        }
    }

    fn load_guest32(&mut self, offset: u32) -> VReg {
        let offset = self.guest_offset(offset);
        let dst = self.b.vreg();
        self.b.push(IrOp::LoadGuest32 { dst, offset });
        dst
    }

    fn store_guest32(&mut self, offset: u32, src: VReg) {
        let offset = self.guest_offset(offset);
        self.b.push(IrOp::StoreGuest32 { offset, src });
    }

    fn load_r(&mut self, n: usize) -> VReg {
        self.load_guest32(reg_offset(n))
    }

    fn store_r(&mut self, n: usize, src: VReg) {
        self.store_guest32(reg_offset(n), src);
    }

    fn get_t(&mut self) -> VReg {
        let sr_val = self.load_guest32(OFF_SR);
        let one = self.b.const_u32(1);
        let t = self.b.vreg();
        self.b.push(IrOp::And {
            width: Width::W32,
            dst: t,
            lhs: sr_val,
            rhs: one,
        });
        t
    }

    fn set_t_vreg(&mut self, bit01: VReg) {
        let sr_val = self.load_guest32(OFF_SR);
        let mask = self.b.const_u32(!sr::T);
        let cleared = self.b.vreg();
        self.b.push(IrOp::And {
            width: Width::W32,
            dst: cleared,
            lhs: sr_val,
            rhs: mask,
        });
        let updated = self.b.vreg();
        self.b.push(IrOp::Or {
            width: Width::W32,
            dst: updated,
            lhs: cleared,
            rhs: bit01,
        });
        self.store_guest32(OFF_SR, updated);
    }

    /// Checks `remaining_cycles >= min_cycles` and `remaining_insns >= need_insns`
    /// before committing an instruction at `cur_pc`.
    fn emit_budget_check(&mut self, cur_pc: u32, min_cycles: u32, need_insns: u32) {
        self.b.push(IrOp::CheckBudget {
            min_cycles,
            exit_pc: u64::from(cur_pc),
        });
        let rem = self.load_guest32(OFF_REMAINING_INSNS);
        let need = self.b.const_u32(need_insns);
        let budget_lbl = self.alloc_budget_exit(cur_pc);
        self.b.push(IrOp::CondBranch {
            width: Width::W32,
            cond: Cond::Ult,
            lhs: rem,
            rhs: need,
            target: budget_lbl,
        });
    }

    /// Commits `cycles` and `insns` (updating both `BlockContext` counters and
    /// `guest_state.remaining_insns`).
    fn emit_commit(&mut self, cycles: u32, insns: u32) {
        let rem = self.load_guest32(OFF_REMAINING_INSNS);
        let dec = self.b.const_u32(insns);
        let next_rem = self.b.vreg();
        self.b.push(IrOp::Sub {
            width: Width::W32,
            dst: next_rem,
            lhs: rem,
            rhs: dec,
        });
        self.store_guest32(OFF_REMAINING_INSNS, next_rem);
        let clocks = self.b.const_u32(cycles);
        self.store_guest32(OFF_CLOCKS, clocks);
        self.b.push(IrOp::SubCycles {
            cycles,
            instructions: insns,
        });
    }

    /// Tests T for `BT`, `BF`, `BT/S` or `BF/S` and jumps to the returned label
    /// when the branch is not taken.
    fn emit_not_taken_jump(&mut self, op: Op) -> LabelId {
        let t = self.get_t();
        let zero = self.b.const_u32(0);
        let not_taken = self.b.label();
        let cond = if matches!(op, Op::Bt | Op::Bts) {
            Cond::Eq
        } else {
            Cond::Ne
        };
        self.b.push(IrOp::CondBranch {
            width: Width::W32,
            cond,
            lhs: t,
            rhs: zero,
            target: not_taken,
        });
        not_taken
    }

    /// Lowers a non-delayed conditional branch (`BT` / `BF`) with exact
    /// taken/not-taken cycle accounting (`issue + (taken && target != pc + 4)`).
    fn emit_conditional_branch(&mut self, cur_pc: u32, op: Op, word: u16, issue: u8) {
        let target = decode::branch8_target(cur_pc, word);
        let fallthrough = cur_pc.wrapping_add(2);
        let taken_cycles = u32::from(issue) + u32::from(target != cur_pc.wrapping_add(4));
        let not_taken_cycles = u32::from(issue);

        let not_taken_lbl = self.emit_not_taken_jump(op);

        // Taken path.
        self.emit_budget_check(cur_pc, taken_cycles, 1);
        self.emit_commit(taken_cycles, 1);
        self.b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: u64::from(target),
            aux: 0,
        });

        // Not-taken path.
        self.b.bind_label(not_taken_lbl);
        self.emit_budget_check(cur_pc, not_taken_cycles, 1);
        self.emit_commit(not_taken_cycles, 1);
        self.b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: u64::from(fallthrough),
            aux: 0,
        });
    }

    /// Reads the target of a delayed branch and writes PR for a call. Both
    /// happen before the slot.
    fn latch_branch_target(&mut self, branch_pc: u32, op: Op, word: u16) -> BranchTarget {
        let after_slot = branch_pc.wrapping_add(4);
        let n = decode::n(word);
        match op {
            Op::Bts | Op::Bfs => BranchTarget::Static(decode::branch8_target(branch_pc, word)),
            Op::Bra => BranchTarget::Static(decode::branch12_target(branch_pc, word)),
            Op::Bsr => {
                self.store_return_address(after_slot);
                BranchTarget::Static(decode::branch12_target(branch_pc, word))
            }
            Op::Braf | Op::Bsrf => {
                let rn = self.load_r(n);
                let base = self.b.const_u32(after_slot);
                let dst = self.b.vreg();
                self.b.push(IrOp::Add {
                    width: Width::W32,
                    dst,
                    lhs: base,
                    rhs: rn,
                });
                if op == Op::Bsrf {
                    self.store_return_address(after_slot);
                }
                BranchTarget::Dynamic(dst)
            }
            Op::Jmp | Op::Jsr => {
                let rn = self.load_r(n);
                if op == Op::Jsr {
                    self.store_return_address(after_slot);
                }
                BranchTarget::Dynamic(rn)
            }
            Op::Rts => BranchTarget::Dynamic(self.load_guest32(OFF_PR)),
            _ => unreachable!("non-delayed or exact-only branch excluded before emission"),
        }
    }

    fn store_return_address(&mut self, address: u32) {
        let pr_val = self.b.const_u32(address);
        self.store_guest32(OFF_PR, pr_val);
    }

    fn emit_branch_exit(&mut self, target: BranchTarget, aux: u64) {
        let kind = ExitKind::Branch;
        self.b.push(match target {
            BranchTarget::Static(pc) => IrOp::Exit {
                kind,
                next_pc: u64::from(pc),
                aux,
            },
            BranchTarget::Dynamic(next_pc) => IrOp::ExitDynamic { kind, next_pc, aux },
        });
    }

    /// Lowers a delayed branch with a pure native delay slot.
    #[allow(clippy::too_many_arguments)]
    fn emit_native_delayed_pair(
        &mut self,
        branch_pc: u32,
        branch_op: Op,
        branch_word: u16,
        branch_issue: u8,
        slot_op: Op,
        slot_word: u16,
        slot_issue: u8,
    ) {
        let not_taken_lbl =
            matches!(branch_op, Op::Bts | Op::Bfs).then(|| self.emit_not_taken_jump(branch_op));

        let pair_cycles = u32::from(branch_issue) + u32::from(slot_issue);
        self.emit_budget_check(branch_pc, pair_cycles, 2);

        let target = self.latch_branch_target(branch_pc, branch_op, branch_word);

        // Execute the delay slot (target and PR were latched above).
        self.emit_native_op(branch_pc.wrapping_add(2), slot_op, slot_word);
        self.emit_commit(pair_cycles, 2);

        self.emit_branch_exit(target, 0);

        if let Some(lbl) = not_taken_lbl {
            self.b.bind_label(lbl);
            self.emit_budget_check(branch_pc, u32::from(branch_issue), 1);
            self.emit_commit(u32::from(branch_issue), 1);
            self.b.push(IrOp::Exit {
                kind: ExitKind::Branch,
                next_pc: u64::from(branch_pc.wrapping_add(2)),
                aux: 0,
            });
        }
    }

    /// Lowers a delayed branch whose delay slot touches memory, FPU arithmetic,
    /// or FPSCR mode via `HelperId::Custom1`.
    fn emit_helper_delayed_pair(
        &mut self,
        branch_pc: u32,
        branch_word: u16,
        branch_issue: u8,
        slot_word: u16,
        slot_issue: u8,
    ) {
        self.has_helpers = true;
        let a0 = self.b.const_u64(pack_delayed_arg0(
            branch_word,
            slot_word,
            branch_issue,
            slot_issue,
        ));
        let a1 = self.b.const_u64(u64::from(branch_pc));
        let a2 = self.b.const_u64(u64::from(self.mode));
        let status = self.b.vreg();
        self.b.push(IrOp::CallHelper {
            helper: HelperId::Custom1,
            dst: Some(status),
            args: [a0, a1, a2],
        });

        let pair_cycles = u32::from(branch_issue) + u32::from(slot_issue);
        let c_budget = self.b.const_u64(HELPER_STATUS_BUDGET_BEFORE);
        let c_not_taken = self.b.const_u64(HELPER_STATUS_NOT_TAKEN);
        let c_exc = self.b.const_u64(HELPER_STATUS_EXCEPTION);
        let c_sync = self.b.const_u64(HELPER_STATUS_DEVICE_SYNC);

        let lbl_budget = self.alloc_budget_exit(branch_pc);
        let lbl_not_taken = self.b.label();
        let lbl_exc = self.b.label();
        let lbl_sync = self.b.label();

        self.b.push(IrOp::CondBranch {
            width: Width::W64,
            cond: Cond::Eq,
            lhs: status,
            rhs: c_budget,
            target: lbl_budget,
        });
        self.b.push(IrOp::CondBranch {
            width: Width::W64,
            cond: Cond::Eq,
            lhs: status,
            rhs: c_not_taken,
            target: lbl_not_taken,
        });
        self.b.push(IrOp::CondBranch {
            width: Width::W64,
            cond: Cond::Eq,
            lhs: status,
            rhs: c_exc,
            target: lbl_exc,
        });
        self.b.push(IrOp::CondBranch {
            width: Width::W64,
            cond: Cond::Eq,
            lhs: status,
            rhs: c_sync,
            target: lbl_sync,
        });

        // Default: HELPER_STATUS_BRANCH.
        self.emit_commit(pair_cycles, 2);
        let target_pc = self.load_guest32(OFF_PC);
        self.b.push(IrOp::ExitDynamic {
            kind: ExitKind::Branch,
            next_pc: target_pc,
            aux: 0,
        });

        // Not taken (BT/S or BF/S).
        self.b.bind_label(lbl_not_taken);
        self.emit_commit(u32::from(branch_issue), 1);
        self.b.push(IrOp::Exit {
            kind: ExitKind::Branch,
            next_pc: u64::from(branch_pc.wrapping_add(2)),
            aux: 0,
        });

        // DeviceSync (slot touched MMIO/P4).
        self.b.bind_label(lbl_sync);
        self.emit_commit(pair_cycles, 2);
        let sync_pc = self.load_guest32(OFF_PC);
        self.b.push(IrOp::ExitDynamic {
            kind: ExitKind::DeviceSync,
            next_pc: sync_pc,
            aux: 0,
        });

        // Exception in delay slot (1 instruction retired, pair_cycles + 7).
        self.b.bind_label(lbl_exc);
        self.emit_commit(pair_cycles + SH4_ENTRY_CLOCKS, 1);
        let exc_pc = self.load_guest32(OFF_PC);
        self.b.push(IrOp::ExitDynamic {
            kind: ExitKind::Exception,
            next_pc: exc_pc,
            aux: 0,
        });
    }

    /// Lowers `FRCHG` or `LDS Rm, FPSCR` via `HelperId::Custom0` and
    /// immediately ends the block so the next block uses the updated
    /// `BlockKey::mode`.
    fn emit_fpscr_mode_helper(&mut self, cur_pc: u32, op: Op, word: u16, issue: u8) {
        self.has_helpers = true;
        let a0 = self.b.const_u64(pack_op_arg0(word, op, issue));
        let a1 = self.b.const_u64(u64::from(cur_pc));
        let a2 = self.b.const_u64(0);
        self.b.push(IrOp::CallHelper {
            helper: HelperId::Custom0,
            dst: None,
            args: [a0, a1, a2],
        });
        self.emit_commit(u32::from(issue), 1);
        self.b.push(IrOp::Exit {
            kind: ExitKind::BudgetExhausted,
            next_pc: u64::from(cur_pc.wrapping_add(2)),
            aux: 0,
        });
    }

    /// Lowers one straight-line memory (`HelperId::BusRead`) or FPU arithmetic
    /// (`HelperId::SoftFloat`) instruction with exact pre-check, exception,
    /// `DeviceSync`, and self-invalidation stop handling.
    fn emit_straight_helper(
        &mut self,
        helper: HelperId,
        cur_pc: u32,
        op: Op,
        word: u16,
        issue: u8,
        can_device_sync: bool,
    ) {
        self.has_helpers = true;
        let issue_u32 = u32::from(issue);
        let next_pc = cur_pc.wrapping_add(2);

        // Fast pre-check: require at least `issue` cycles and 1 instruction.
        self.emit_budget_check(cur_pc, issue_u32, 1);

        let a0 = self.b.const_u64(pack_op_arg0(word, op, issue));
        let a1 = self.b.const_u64(u64::from(cur_pc));
        let a2 = self.b.const_u64(u64::from(self.mode));
        let status = self.b.vreg();
        self.b.push(IrOp::CallHelper {
            helper,
            dst: Some(status),
            args: [a0, a1, a2],
        });

        let c_continue = self.b.const_u64(HELPER_STATUS_CONTINUE);
        let c_budget = self.b.const_u64(HELPER_STATUS_BUDGET_BEFORE);
        let c_exc = self.b.const_u64(HELPER_STATUS_EXCEPTION);

        let lbl_continue = self.b.label();
        let lbl_budget = self.alloc_budget_exit(cur_pc);
        let lbl_exc_path = self.b.label();
        let lbl_exc_exit = self.alloc_dynamic_exit(ExitKind::Exception);

        // Hot path: status == HELPER_STATUS_CONTINUE -> jump over slow exit checks.
        self.b.push(IrOp::CondBranch {
            width: Width::W64,
            cond: Cond::Eq,
            lhs: status,
            rhs: c_continue,
            target: lbl_continue,
        });
        self.b.push(IrOp::CondBranch {
            width: Width::W64,
            cond: Cond::Eq,
            lhs: status,
            rhs: c_budget,
            target: lbl_budget,
        });
        self.b.push(IrOp::CondBranch {
            width: Width::W64,
            cond: Cond::Eq,
            lhs: status,
            rhs: c_exc,
            target: lbl_exc_path,
        });

        if can_device_sync {
            let c_sync = self.b.const_u64(HELPER_STATUS_DEVICE_SYNC);
            let lbl_sync_path = self.b.label();
            let lbl_sync_exit = self.alloc_dynamic_exit(ExitKind::DeviceSync);
            self.b.push(IrOp::CondBranch {
                width: Width::W64,
                cond: Cond::Eq,
                lhs: status,
                rhs: c_sync,
                target: lbl_sync_path,
            });
            // HELPER_STATUS_STOP_AFTER: commit instruction and exit cleanly.
            self.emit_commit(issue_u32, 1);
            self.b.push(IrOp::Exit {
                kind: ExitKind::BudgetExhausted,
                next_pc: u64::from(next_pc),
                aux: 0,
            });

            self.b.bind_label(lbl_sync_path);
            self.emit_commit(issue_u32, 1);
            self.b.push(IrOp::Jump {
                target: lbl_sync_exit,
            });
        } else {
            self.emit_commit(issue_u32, 1);
            self.b.push(IrOp::Exit {
                kind: ExitKind::BudgetExhausted,
                next_pc: u64::from(next_pc),
                aux: 0,
            });
        }

        // Exception path: commit `issue + 7` cycles and 1 instruction, then exit.
        self.b.bind_label(lbl_exc_path);
        self.emit_commit(issue_u32 + SH4_ENTRY_CLOCKS, 1);
        self.b.push(IrOp::Jump {
            target: lbl_exc_exit,
        });

        // Normal continuation path.
        self.b.bind_label(lbl_continue);
        self.emit_commit(issue_u32, 1);
    }

    /// Lowers one register-only SH-4 instruction into native `top_jit::IrOp`s.
    #[allow(
        clippy::too_many_lines,
        clippy::cast_sign_loss,
        clippy::cast_possible_truncation
    )]
    fn emit_native_op(&mut self, cur_pc: u32, op: Op, word: u16) {
        let n = decode::n(word);
        let m = decode::m(word);
        match op {
            // --- Data transfer ---
            Op::Nop => {}
            Op::MovImm => {
                let v = self.b.const_u32(decode::simm8(word) as u32);
                self.store_r(n, v);
            }
            Op::Mov => {
                let rhs = self.load_r(m);
                self.store_r(n, rhs);
            }
            Op::Mova => {
                let addr = self.b.const_u32(decode::pc_relative_long(cur_pc, word));
                self.store_r(0, addr);
            }
            Op::Movt => {
                let t = self.get_t();
                self.store_r(n, t);
            }
            Op::SwapB => {
                let rhs = self.load_r(m);
                let hi_mask = self.b.const_u32(0xFFFF_0000);
                let byte_mask = self.b.const_u32(0x0000_00FF);
                let hi = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: hi,
                    lhs: rhs,
                    rhs: hi_mask,
                });
                let b0_raw = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: b0_raw,
                    lhs: rhs,
                    rhs: byte_mask,
                });
                let b0 = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: b0,
                    src: b0_raw,
                    amount: 8,
                });
                let b1_shift = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: b1_shift,
                    src: rhs,
                    amount: 8,
                });
                let b1 = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: b1,
                    lhs: b1_shift,
                    rhs: byte_mask,
                });
                let lo = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: lo,
                    lhs: b0,
                    rhs: b1,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: res,
                    lhs: hi,
                    rhs: lo,
                });
                self.store_r(n, res);
            }
            Op::SwapW => {
                let rhs = self.load_r(m);
                let lo = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: lo,
                    src: rhs,
                    amount: 16,
                });
                let hi = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: hi,
                    src: rhs,
                    amount: 16,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: res,
                    lhs: lo,
                    rhs: hi,
                });
                self.store_r(n, res);
            }
            Op::Xtrct => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let hi = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: hi,
                    src: rhs,
                    amount: 16,
                });
                let lo = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: lo,
                    src: lhs,
                    amount: 16,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: res,
                    lhs: hi,
                    rhs: lo,
                });
                self.store_r(n, res);
            }
            Op::ExtsB => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Sext8 {
                    width: Width::W32,
                    dst: res,
                    src: rhs,
                });
                self.store_r(n, res);
            }
            Op::ExtsW => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Sext16 {
                    width: Width::W32,
                    dst: res,
                    src: rhs,
                });
                self.store_r(n, res);
            }
            Op::ExtuB => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Zext8 { dst: res, src: rhs });
                self.store_r(n, res);
            }
            Op::ExtuW => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Zext16 { dst: res, src: rhs });
                self.store_r(n, res);
            }

            // --- Arithmetic ---
            Op::Add => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Add {
                    width: Width::W32,
                    dst: res,
                    lhs,
                    rhs,
                });
                self.store_r(n, res);
            }
            Op::AddImm => {
                let lhs = self.load_r(n);
                let imm = self.b.const_u32(decode::simm8(word) as u32);
                let res = self.b.vreg();
                self.b.push(IrOp::Add {
                    width: Width::W32,
                    dst: res,
                    lhs,
                    rhs: imm,
                });
                self.store_r(n, res);
            }
            Op::Addc => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let carry = self.get_t();
                let partial = self.b.vreg();
                self.b.push(IrOp::Add {
                    width: Width::W64,
                    dst: partial,
                    lhs,
                    rhs,
                });
                let sum64 = self.b.vreg();
                self.b.push(IrOp::Add {
                    width: Width::W64,
                    dst: sum64,
                    lhs: partial,
                    rhs: carry,
                });
                self.store_r(n, sum64);
                let new_t = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W64,
                    dst: new_t,
                    src: sum64,
                    amount: 32,
                });
                self.set_t_vreg(new_t);
            }
            Op::Addv => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let s_lhs = self.b.vreg();
                self.b.push(IrOp::Sext32 {
                    dst: s_lhs,
                    src: lhs,
                });
                let s_rhs = self.b.vreg();
                self.b.push(IrOp::Sext32 {
                    dst: s_rhs,
                    src: rhs,
                });
                let sum64 = self.b.vreg();
                self.b.push(IrOp::Add {
                    width: Width::W64,
                    dst: sum64,
                    lhs: s_lhs,
                    rhs: s_rhs,
                });
                let sum32_sext = self.b.vreg();
                self.b.push(IrOp::Sext32 {
                    dst: sum32_sext,
                    src: sum64,
                });
                let ovf = self.b.vreg();
                self.b.push(IrOp::Cmp {
                    width: Width::W64,
                    cond: Cond::Ne,
                    dst: ovf,
                    lhs: sum64,
                    rhs: sum32_sext,
                });
                self.store_r(n, sum64);
                self.set_t_vreg(ovf);
            }
            Op::Sub => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Sub {
                    width: Width::W32,
                    dst: res,
                    lhs,
                    rhs,
                });
                self.store_r(n, res);
            }
            Op::Subc => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let carry = self.get_t();
                let partial = self.b.vreg();
                self.b.push(IrOp::Sub {
                    width: Width::W64,
                    dst: partial,
                    lhs,
                    rhs,
                });
                let diff64 = self.b.vreg();
                self.b.push(IrOp::Sub {
                    width: Width::W64,
                    dst: diff64,
                    lhs: partial,
                    rhs: carry,
                });
                self.store_r(n, diff64);
                let borrow = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W64,
                    dst: borrow,
                    src: diff64,
                    amount: 63,
                });
                self.set_t_vreg(borrow);
            }
            Op::Subv => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let s_lhs = self.b.vreg();
                self.b.push(IrOp::Sext32 {
                    dst: s_lhs,
                    src: lhs,
                });
                let s_rhs = self.b.vreg();
                self.b.push(IrOp::Sext32 {
                    dst: s_rhs,
                    src: rhs,
                });
                let diff64 = self.b.vreg();
                self.b.push(IrOp::Sub {
                    width: Width::W64,
                    dst: diff64,
                    lhs: s_lhs,
                    rhs: s_rhs,
                });
                let diff32_sext = self.b.vreg();
                self.b.push(IrOp::Sext32 {
                    dst: diff32_sext,
                    src: diff64,
                });
                let ovf = self.b.vreg();
                self.b.push(IrOp::Cmp {
                    width: Width::W64,
                    cond: Cond::Ne,
                    dst: ovf,
                    lhs: diff64,
                    rhs: diff32_sext,
                });
                self.store_r(n, diff64);
                self.set_t_vreg(ovf);
            }
            Op::Neg => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Neg {
                    width: Width::W32,
                    dst: res,
                    src: rhs,
                });
                self.store_r(n, res);
            }
            Op::Negc => {
                let rhs = self.load_r(m);
                let carry = self.get_t();
                let zero = self.b.const_u64(0);
                let partial = self.b.vreg();
                self.b.push(IrOp::Sub {
                    width: Width::W64,
                    dst: partial,
                    lhs: zero,
                    rhs,
                });
                let diff64 = self.b.vreg();
                self.b.push(IrOp::Sub {
                    width: Width::W64,
                    dst: diff64,
                    lhs: partial,
                    rhs: carry,
                });
                self.store_r(n, diff64);
                let borrow = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W64,
                    dst: borrow,
                    src: diff64,
                    amount: 63,
                });
                self.set_t_vreg(borrow);
            }
            Op::Dt => {
                let lhs = self.load_r(n);
                let one = self.b.const_u32(1);
                let zero = self.b.const_u32(0);
                let val = self.b.vreg();
                self.b.push(IrOp::Sub {
                    width: Width::W32,
                    dst: val,
                    lhs,
                    rhs: one,
                });
                self.store_r(n, val);
                let is_zero = self.b.vreg();
                self.b.push(IrOp::Cmp {
                    width: Width::W32,
                    cond: Cond::Eq,
                    dst: is_zero,
                    lhs: val,
                    rhs: zero,
                });
                self.set_t_vreg(is_zero);
            }
            Op::MulL => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let prod = self.b.vreg();
                self.b.push(IrOp::Mul {
                    width: Width::W32,
                    dst: prod,
                    lhs,
                    rhs,
                });
                self.store_guest32(OFF_MACL, prod);
            }
            Op::MuluW => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let a = self.b.vreg();
                let c = self.b.vreg();
                self.b.push(IrOp::Zext16 { dst: a, src: lhs });
                self.b.push(IrOp::Zext16 { dst: c, src: rhs });
                let prod = self.b.vreg();
                self.b.push(IrOp::Mul {
                    width: Width::W32,
                    dst: prod,
                    lhs: a,
                    rhs: c,
                });
                self.store_guest32(OFF_MACL, prod);
            }
            Op::MulsW => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let a = self.b.vreg();
                let c = self.b.vreg();
                self.b.push(IrOp::Sext16 {
                    width: Width::W32,
                    dst: a,
                    src: lhs,
                });
                self.b.push(IrOp::Sext16 {
                    width: Width::W32,
                    dst: c,
                    src: rhs,
                });
                let prod = self.b.vreg();
                self.b.push(IrOp::Mul {
                    width: Width::W32,
                    dst: prod,
                    lhs: a,
                    rhs: c,
                });
                self.store_guest32(OFF_MACL, prod);
            }
            Op::DmuluL => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let prod = self.b.vreg();
                self.b.push(IrOp::Mul {
                    width: Width::W64,
                    dst: prod,
                    lhs,
                    rhs,
                });
                self.store_guest32(OFF_MACL, prod);
                let hi = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W64,
                    dst: hi,
                    src: prod,
                    amount: 32,
                });
                self.store_guest32(OFF_MACH, hi);
            }
            Op::DmulsL => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let a = self.b.vreg();
                let c = self.b.vreg();
                self.b.push(IrOp::Sext32 { dst: a, src: lhs });
                self.b.push(IrOp::Sext32 { dst: c, src: rhs });
                let prod = self.b.vreg();
                self.b.push(IrOp::Mul {
                    width: Width::W64,
                    dst: prod,
                    lhs: a,
                    rhs: c,
                });
                self.store_guest32(OFF_MACL, prod);
                let hi = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W64,
                    dst: hi,
                    src: prod,
                    amount: 32,
                });
                self.store_guest32(OFF_MACH, hi);
            }

            // --- Comparisons ---
            Op::CmpEqImm => {
                let r0 = self.load_r(0);
                let imm = self.b.const_u32(decode::simm8(word) as u32);
                let t = self.b.vreg();
                self.b.push(IrOp::Cmp {
                    width: Width::W32,
                    cond: Cond::Eq,
                    dst: t,
                    lhs: r0,
                    rhs: imm,
                });
                self.set_t_vreg(t);
            }
            Op::CmpEq | Op::CmpHs | Op::CmpGe | Op::CmpHi | Op::CmpGt => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let cond = match op {
                    Op::CmpEq => Cond::Eq,
                    Op::CmpHs => Cond::Uge,
                    Op::CmpGe => Cond::Sge,
                    Op::CmpHi => Cond::Ugt,
                    Op::CmpGt => Cond::Sgt,
                    _ => unreachable!(),
                };
                let t = self.b.vreg();
                self.b.push(IrOp::Cmp {
                    width: Width::W32,
                    cond,
                    dst: t,
                    lhs,
                    rhs,
                });
                self.set_t_vreg(t);
            }
            Op::CmpPz | Op::CmpPl => {
                let lhs = self.load_r(n);
                let zero = self.b.const_u32(0);
                let cond = if op == Op::CmpPz {
                    Cond::Sge
                } else {
                    Cond::Sgt
                };
                let t = self.b.vreg();
                self.b.push(IrOp::Cmp {
                    width: Width::W32,
                    cond,
                    dst: t,
                    lhs,
                    rhs: zero,
                });
                self.set_t_vreg(t);
            }
            Op::CmpStr => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let diff = self.b.vreg();
                self.b.push(IrOp::Xor {
                    width: Width::W32,
                    dst: diff,
                    lhs,
                    rhs,
                });
                let zero = self.b.const_u32(0);
                let mut acc = None;
                for mask_val in [0x0000_00FF_u32, 0x0000_FF00, 0x00FF_0000, 0xFF00_0000] {
                    let mask = self.b.const_u32(mask_val);
                    let masked = self.b.vreg();
                    self.b.push(IrOp::And {
                        width: Width::W32,
                        dst: masked,
                        lhs: diff,
                        rhs: mask,
                    });
                    let eq = self.b.vreg();
                    self.b.push(IrOp::Cmp {
                        width: Width::W32,
                        cond: Cond::Eq,
                        dst: eq,
                        lhs: masked,
                        rhs: zero,
                    });
                    acc = Some(match acc {
                        None => eq,
                        Some(prev) => {
                            let merged = self.b.vreg();
                            self.b.push(IrOp::Or {
                                width: Width::W32,
                                dst: merged,
                                lhs: prev,
                                rhs: eq,
                            });
                            merged
                        }
                    });
                }
                if let Some(t) = acc {
                    self.set_t_vreg(t);
                }
            }

            // --- Division helpers ---
            Op::Div0u => {
                let sr_val = self.load_guest32(OFF_SR);
                let mask = self.b.const_u32(!(sr::M | sr::Q | sr::T));
                let next = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: next,
                    lhs: sr_val,
                    rhs: mask,
                });
                self.store_guest32(OFF_SR, next);
            }
            Op::Div0s => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let q = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: q,
                    src: lhs,
                    amount: 31,
                });
                let m_bit = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: m_bit,
                    src: rhs,
                    amount: 31,
                });
                let t = self.b.vreg();
                self.b.push(IrOp::Xor {
                    width: Width::W32,
                    dst: t,
                    lhs: q,
                    rhs: m_bit,
                });
                let q_shifted = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: q_shifted,
                    src: q,
                    amount: 8,
                });
                let m_shifted = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: m_shifted,
                    src: m_bit,
                    amount: 9,
                });
                let sr_val = self.load_guest32(OFF_SR);
                let mask = self.b.const_u32(!(sr::M | sr::Q | sr::T));
                let cleared = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: cleared,
                    lhs: sr_val,
                    rhs: mask,
                });
                let p1 = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: p1,
                    lhs: cleared,
                    rhs: q_shifted,
                });
                let p2 = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: p2,
                    lhs: p1,
                    rhs: m_shifted,
                });
                let p3 = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: p3,
                    lhs: p2,
                    rhs: t,
                });
                self.store_guest32(OFF_SR, p3);
            }
            Op::Div1 => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let sr_val = self.load_guest32(OFF_SR);
                let one = self.b.const_u32(1);
                let zero = self.b.const_u32(0);

                let carry = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: carry,
                    lhs: sr_val,
                    rhs: one,
                });
                let old_q_raw = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: old_q_raw,
                    src: sr_val,
                    amount: 8,
                });
                let old_q = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: old_q,
                    lhs: old_q_raw,
                    rhs: one,
                });
                let m_raw = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: m_raw,
                    src: sr_val,
                    amount: 9,
                });
                let m_bit = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: m_bit,
                    lhs: m_raw,
                    rhs: one,
                });

                let top = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: top,
                    src: lhs,
                    amount: 31,
                });
                let shl1 = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: shl1,
                    src: lhs,
                    amount: 1,
                });
                let shifted = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: shifted,
                    lhs: shl1,
                    rhs: carry,
                });

                let sub64 = self.b.vreg();
                self.b.push(IrOp::Sub {
                    width: Width::W64,
                    dst: sub64,
                    lhs: shifted,
                    rhs,
                });
                let sub_edge = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W64,
                    dst: sub_edge,
                    src: sub64,
                    amount: 63,
                });
                let add64 = self.b.vreg();
                self.b.push(IrOp::Add {
                    width: Width::W64,
                    dst: add64,
                    lhs: shifted,
                    rhs,
                });
                let add_edge = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W64,
                    dst: add_edge,
                    src: add64,
                    amount: 32,
                });

                let same = self.b.vreg();
                self.b.push(IrOp::Cmp {
                    width: Width::W32,
                    cond: Cond::Eq,
                    dst: same,
                    lhs: old_q,
                    rhs: m_bit,
                });
                let result = self.b.vreg();
                self.b.push(IrOp::Select {
                    width: Width::W32,
                    cond: Cond::Ne,
                    dst: result,
                    lhs: same,
                    rhs: zero,
                    if_true: sub64,
                    if_false: add64,
                });
                let edge = self.b.vreg();
                self.b.push(IrOp::Select {
                    width: Width::W32,
                    cond: Cond::Ne,
                    dst: edge,
                    lhs: same,
                    rhs: zero,
                    if_true: sub_edge,
                    if_false: add_edge,
                });
                self.store_r(n, result);

                let q1 = self.b.vreg();
                self.b.push(IrOp::Xor {
                    width: Width::W32,
                    dst: q1,
                    lhs: top,
                    rhs: edge,
                });
                let new_q = self.b.vreg();
                self.b.push(IrOp::Xor {
                    width: Width::W32,
                    dst: new_q,
                    lhs: q1,
                    rhs: m_bit,
                });
                let new_t = self.b.vreg();
                self.b.push(IrOp::Cmp {
                    width: Width::W32,
                    cond: Cond::Eq,
                    dst: new_t,
                    lhs: new_q,
                    rhs: m_bit,
                });
                let q_shifted = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: q_shifted,
                    src: new_q,
                    amount: 8,
                });
                let mask = self.b.const_u32(!(sr::Q | sr::T));
                let cleared = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: cleared,
                    lhs: sr_val,
                    rhs: mask,
                });
                let p1 = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: p1,
                    lhs: cleared,
                    rhs: q_shifted,
                });
                let p2 = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: p2,
                    lhs: p1,
                    rhs: new_t,
                });
                self.store_guest32(OFF_SR, p2);
            }

            // --- Logic ---
            Op::And => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: res,
                    lhs,
                    rhs,
                });
                self.store_r(n, res);
            }
            Op::AndImm => {
                let r0 = self.load_r(0);
                let imm = self.b.const_u32(decode::imm8(word));
                let res = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: res,
                    lhs: r0,
                    rhs: imm,
                });
                self.store_r(0, res);
            }
            Op::Or => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: res,
                    lhs,
                    rhs,
                });
                self.store_r(n, res);
            }
            Op::OrImm => {
                let r0 = self.load_r(0);
                let imm = self.b.const_u32(decode::imm8(word));
                let res = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: res,
                    lhs: r0,
                    rhs: imm,
                });
                self.store_r(0, res);
            }
            Op::Xor => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Xor {
                    width: Width::W32,
                    dst: res,
                    lhs,
                    rhs,
                });
                self.store_r(n, res);
            }
            Op::XorImm => {
                let r0 = self.load_r(0);
                let imm = self.b.const_u32(decode::imm8(word));
                let res = self.b.vreg();
                self.b.push(IrOp::Xor {
                    width: Width::W32,
                    dst: res,
                    lhs: r0,
                    rhs: imm,
                });
                self.store_r(0, res);
            }
            Op::Not => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Not {
                    width: Width::W32,
                    dst: res,
                    src: rhs,
                });
                self.store_r(n, res);
            }
            Op::Tst => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let masked = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: masked,
                    lhs,
                    rhs,
                });
                let zero = self.b.const_u32(0);
                let t = self.b.vreg();
                self.b.push(IrOp::Cmp {
                    width: Width::W32,
                    cond: Cond::Eq,
                    dst: t,
                    lhs: masked,
                    rhs: zero,
                });
                self.set_t_vreg(t);
            }
            Op::TstImm => {
                let r0 = self.load_r(0);
                let imm = self.b.const_u32(decode::imm8(word));
                let masked = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: masked,
                    lhs: r0,
                    rhs: imm,
                });
                let zero = self.b.const_u32(0);
                let t = self.b.vreg();
                self.b.push(IrOp::Cmp {
                    width: Width::W32,
                    cond: Cond::Eq,
                    dst: t,
                    lhs: masked,
                    rhs: zero,
                });
                self.set_t_vreg(t);
            }

            // --- Shifts & Rotates ---
            Op::Shll | Op::Shal => {
                let lhs = self.load_r(n);
                let bit = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: bit,
                    src: lhs,
                    amount: 31,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: res,
                    src: lhs,
                    amount: 1,
                });
                self.store_r(n, res);
                self.set_t_vreg(bit);
            }
            Op::Shlr => {
                let lhs = self.load_r(n);
                let one = self.b.const_u32(1);
                let bit = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: bit,
                    lhs,
                    rhs: one,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: res,
                    src: lhs,
                    amount: 1,
                });
                self.store_r(n, res);
                self.set_t_vreg(bit);
            }
            Op::Shar => {
                let lhs = self.load_r(n);
                let one = self.b.const_u32(1);
                let bit = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: bit,
                    lhs,
                    rhs: one,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::AsrImm {
                    width: Width::W32,
                    dst: res,
                    src: lhs,
                    amount: 1,
                });
                self.store_r(n, res);
                self.set_t_vreg(bit);
            }
            Op::Shll2 | Op::Shll8 | Op::Shll16 => {
                let lhs = self.load_r(n);
                let amt = match op {
                    Op::Shll2 => 2,
                    Op::Shll8 => 8,
                    Op::Shll16 => 16,
                    _ => unreachable!(),
                };
                let res = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: res,
                    src: lhs,
                    amount: amt,
                });
                self.store_r(n, res);
            }
            Op::Shlr2 | Op::Shlr8 | Op::Shlr16 => {
                let lhs = self.load_r(n);
                let amt = match op {
                    Op::Shlr2 => 2,
                    Op::Shlr8 => 8,
                    Op::Shlr16 => 16,
                    _ => unreachable!(),
                };
                let res = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: res,
                    src: lhs,
                    amount: amt,
                });
                self.store_r(n, res);
            }
            Op::Rotl => {
                let lhs = self.load_r(n);
                let msb = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: msb,
                    src: lhs,
                    amount: 31,
                });
                let shl = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: shl,
                    src: lhs,
                    amount: 1,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: res,
                    lhs: shl,
                    rhs: msb,
                });
                self.store_r(n, res);
                self.set_t_vreg(msb);
            }
            Op::Rotr => {
                let lhs = self.load_r(n);
                let one = self.b.const_u32(1);
                let lsb = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: lsb,
                    lhs,
                    rhs: one,
                });
                let shr = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: shr,
                    src: lhs,
                    amount: 1,
                });
                let top = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: top,
                    src: lsb,
                    amount: 31,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: res,
                    lhs: shr,
                    rhs: top,
                });
                self.store_r(n, res);
                self.set_t_vreg(lsb);
            }
            Op::Rotcl => {
                let lhs = self.load_r(n);
                let old_t = self.get_t();
                let new_t = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: new_t,
                    src: lhs,
                    amount: 31,
                });
                let shl = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: shl,
                    src: lhs,
                    amount: 1,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: res,
                    lhs: shl,
                    rhs: old_t,
                });
                self.store_r(n, res);
                self.set_t_vreg(new_t);
            }
            Op::Rotcr => {
                let lhs = self.load_r(n);
                let old_t = self.get_t();
                let one = self.b.const_u32(1);
                let new_t = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: new_t,
                    lhs,
                    rhs: one,
                });
                let shr = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W32,
                    dst: shr,
                    src: lhs,
                    amount: 1,
                });
                let top = self.b.vreg();
                self.b.push(IrOp::ShlImm {
                    width: Width::W32,
                    dst: top,
                    src: old_t,
                    amount: 31,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: res,
                    lhs: shr,
                    rhs: top,
                });
                self.store_r(n, res);
                self.set_t_vreg(new_t);
            }
            Op::Shad | Op::Shld => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let mask31 = self.b.const_u32(0x1F);
                let c32 = self.b.const_u32(32);
                let zero = self.b.const_u32(0);
                let amt = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: amt,
                    lhs: rhs,
                    rhs: mask31,
                });
                let left_res = self.b.vreg();
                self.b.push(IrOp::Shl {
                    width: Width::W32,
                    dst: left_res,
                    src: lhs,
                    amount: amt,
                });
                let rshift_amt = self.b.vreg();
                self.b.push(IrOp::Sub {
                    width: Width::W32,
                    dst: rshift_amt,
                    lhs: c32,
                    rhs: amt,
                });
                let right_nonzero = self.b.vreg();
                let right_zero = if op == Op::Shad {
                    self.b.push(IrOp::Asr {
                        width: Width::W32,
                        dst: right_nonzero,
                        src: lhs,
                        amount: rshift_amt,
                    });
                    let sign_fill = self.b.vreg();
                    self.b.push(IrOp::AsrImm {
                        width: Width::W32,
                        dst: sign_fill,
                        src: lhs,
                        amount: 31,
                    });
                    sign_fill
                } else {
                    self.b.push(IrOp::Lsr {
                        width: Width::W32,
                        dst: right_nonzero,
                        src: lhs,
                        amount: rshift_amt,
                    });
                    zero
                };
                let right_res = self.b.vreg();
                self.b.push(IrOp::Select {
                    width: Width::W32,
                    cond: Cond::Eq,
                    dst: right_res,
                    lhs: amt,
                    rhs: zero,
                    if_true: right_zero,
                    if_false: right_nonzero,
                });
                let res = self.b.vreg();
                self.b.push(IrOp::Select {
                    width: Width::W32,
                    cond: Cond::Sge,
                    dst: res,
                    lhs: rhs,
                    rhs: zero,
                    if_true: left_res,
                    if_false: right_res,
                });
                self.store_r(n, res);
            }

            // --- Flags & Hot System/Control Registers ---
            Op::Clrmac => {
                let z = self.b.const_u32(0);
                self.store_guest32(OFF_MACH, z);
                self.store_guest32(OFF_MACL, z);
            }
            Op::Clrs => {
                let sr_val = self.load_guest32(OFF_SR);
                let mask = self.b.const_u32(!sr::S);
                let next = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: next,
                    lhs: sr_val,
                    rhs: mask,
                });
                self.store_guest32(OFF_SR, next);
            }
            Op::Sets => {
                let sr_val = self.load_guest32(OFF_SR);
                let bit = self.b.const_u32(sr::S);
                let next = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: next,
                    lhs: sr_val,
                    rhs: bit,
                });
                self.store_guest32(OFF_SR, next);
            }
            Op::Clrt => {
                let sr_val = self.load_guest32(OFF_SR);
                let mask = self.b.const_u32(!sr::T);
                let next = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: next,
                    lhs: sr_val,
                    rhs: mask,
                });
                self.store_guest32(OFF_SR, next);
            }
            Op::Sett => {
                let sr_val = self.load_guest32(OFF_SR);
                let bit = self.b.const_u32(sr::T);
                let next = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: next,
                    lhs: sr_val,
                    rhs: bit,
                });
                self.store_guest32(OFF_SR, next);
            }
            Op::LdcGbr => {
                let v = self.load_r(n);
                self.store_guest32(OFF_GBR, v);
            }
            Op::LdsMach => {
                let v = self.load_r(n);
                self.store_guest32(OFF_MACH, v);
            }
            Op::LdsMacl => {
                let v = self.load_r(n);
                self.store_guest32(OFF_MACL, v);
            }
            Op::LdsPr => {
                let v = self.load_r(n);
                self.store_guest32(OFF_PR, v);
            }
            Op::LdsFpul => {
                let v = self.load_r(n);
                self.store_guest32(OFF_FPUL, v);
            }
            Op::StcSr => {
                let v = self.load_guest32(OFF_SR);
                self.store_r(n, v);
            }
            Op::StcGbr => {
                let v = self.load_guest32(OFF_GBR);
                self.store_r(n, v);
            }
            Op::StsMach => {
                let v = self.load_guest32(OFF_MACH);
                self.store_r(n, v);
            }
            Op::StsMacl => {
                let v = self.load_guest32(OFF_MACL);
                self.store_r(n, v);
            }
            Op::StsPr => {
                let v = self.load_guest32(OFF_PR);
                self.store_r(n, v);
            }
            Op::StsFpscr => {
                let v = self.load_guest32(OFF_FPSCR);
                self.store_r(n, v);
            }
            Op::StsFpul => {
                let v = self.load_guest32(OFF_FPUL);
                self.store_r(n, v);
            }

            // --- FPU pure bit/transfer ops (never touch host MXCSR/FPCR) ---
            Op::Fldi0 => {
                let z = self.b.const_u32(0);
                self.store_guest32(fr_offset(n), z);
            }
            Op::Fldi1 => {
                let one_f32 = self.b.const_u32(0x3F80_0000);
                self.store_guest32(fr_offset(n), one_f32);
            }
            Op::Flds => {
                let v = self.load_guest32(fr_offset(n));
                self.store_guest32(OFF_FPUL, v);
            }
            Op::Fsts => {
                let v = self.load_guest32(OFF_FPUL);
                self.store_guest32(fr_offset(n), v);
            }
            Op::Fabs => {
                let v = self.load_guest32(fr_offset(n));
                let mask = self.b.const_u32(0x7FFF_FFFF);
                let res = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: res,
                    lhs: v,
                    rhs: mask,
                });
                self.store_guest32(fr_offset(n), res);
            }
            Op::Fneg => {
                let v = self.load_guest32(fr_offset(n));
                let mask = self.b.const_u32(0x8000_0000);
                let res = self.b.vreg();
                self.b.push(IrOp::Xor {
                    width: Width::W32,
                    dst: res,
                    lhs: v,
                    rhs: mask,
                });
                self.store_guest32(fr_offset(n), res);
            }
            Op::Fmov => {
                if self.sz64 {
                    let (src_hi_off, src_lo_off) = if m & 1 == 0 {
                        (fr_offset(m), fr_offset(m + 1))
                    } else {
                        let base = m & !1;
                        (xf_offset(base), xf_offset(base + 1))
                    };
                    let (dst_hi_off, dst_lo_off) = if n & 1 == 0 {
                        (fr_offset(n), fr_offset(n + 1))
                    } else {
                        let base = n & !1;
                        (xf_offset(base), xf_offset(base + 1))
                    };
                    let hi = self.load_guest32(src_hi_off);
                    let lo = self.load_guest32(src_lo_off);
                    self.store_guest32(dst_hi_off, hi);
                    self.store_guest32(dst_lo_off, lo);
                } else {
                    let v = self.load_guest32(fr_offset(m));
                    self.store_guest32(fr_offset(n), v);
                }
            }

            other => {
                unreachable!("non-native SH-4 op {other:?} routed to emit_native_op");
            }
        }
    }
}

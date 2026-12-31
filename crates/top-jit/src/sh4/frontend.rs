// SPDX-License-Identifier: MPL-2.0
//! Turns SH-4 register instructions and branches into an [`IrBlock`]
//! (ADR-0095 §7).
//!
//! # Model replaced and guards (`docs/process/FAST-PATHS.md`)
//!
//! [`lower_segment`] translates a run of instructions that read and write
//! `top_sh7750::regs::Registers` only. The result matches
//! `top_sh7750::Sh7750::step` bit for bit. `tests/sh4_native_blocks.rs`, the two
//! lockstep suites and the tests of [`crate::sh4::native`] compare them.
//!
//! - **What is translated:** data transfer between registers, integer
//!   arithmetic, comparisons, logic, shifts and rotates, multiplication and
//!   division steps, the transfers of GBR, PR, MACH, MACL and FPUL and the reads
//!   of SR and FPSCR, `FLDI0`, `FLDI1`, `FLDS`, `FSTS`, `FABS`, `FNEG` and `FMOV`
//!   between registers, and all branches except `RTE`.
//! - **What is not:** loads, stores, cache instructions, FPU arithmetic, and all
//!   that writes SR, FPSCR or a register that only privileged code sees.
//!   [`is_segment_op`] says which is which. The block engine of `top-sh7750`
//!   runs the rest.
//! - **Mode:** only `FMOV` depends on it, through `FPSCR.SZ`. The caller takes it
//!   from the key of the block.
//! - **Budget:** the code checks and counts nothing. The caller does.

use core::mem::offset_of;

use top_sh7750::decode::{self, Op, flag};
use top_sh7750::play::{DecodedOp, DelayedPair, OpKind, mode_bits};
use top_sh7750::regs::{Registers, sr};

use crate::context::ExitKind;
use crate::ir::{Cond, IrBlock, IrBuilder, IrOp, IrValidateError, LabelId, VReg, Width};

// The guest pointer of the code is a `*mut Registers`, so every offset below is
// one aligned `u32` in it.
const OFF_SR: u32 = offset(offset_of!(Registers, sr));
const OFF_GBR: u32 = offset(offset_of!(Registers, gbr));
const OFF_PR: u32 = offset(offset_of!(Registers, pr));
const OFF_MACH: u32 = offset(offset_of!(Registers, mach));
const OFF_MACL: u32 = offset(offset_of!(Registers, macl));
const OFF_FPSCR: u32 = offset(offset_of!(Registers, fpscr));
const OFF_FPUL: u32 = offset(offset_of!(Registers, fpul));

#[allow(clippy::cast_possible_truncation)]
const fn offset(bytes: usize) -> u32 {
    assert!(bytes < size_of::<Registers>() && bytes % 4 == 0);
    bytes as u32
}

/// Offset of `Rn` (`0..16`).
const fn reg_offset(n: usize) -> u32 {
    offset(offset_of!(Registers, r) + 4 * n)
}

/// Offset of `FRn` (`0..16`).
const fn fr_offset(n: usize) -> u32 {
    offset(offset_of!(Registers, fr) + 4 * n)
}

/// Offset of `XFn` (`0..16`).
const fn xf_offset(n: usize) -> u32 {
    offset(offset_of!(Registers, xf) + 4 * n)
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
///
/// The kind alone does not say it: an instruction that the engine runs on the
/// registers can still change the mode, trap or put the core to sleep.
pub(crate) const fn is_segment_op(op: DecodedOp) -> bool {
    matches!(op.kind, OpKind::Register | OpKind::Mova)
        && op.flags & flag::MEMORY == 0
        && !matches!(
            op.op,
            // Traps, changes the mode or stops the core.
            Op::Trapa
                | Op::Illegal
                | Op::Ldtlb
                | Op::Rte
                | Op::Sleep
                | Op::LdcSr
                | Op::LdcLSr
                | Op::LdsFpscr
                | Op::LdsLFpscr
                | Op::Fschg
                | Op::Frchg
                // Registers that only privileged code sees.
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
                | Op::StcBank
                // Ends a segment instead.
                | Op::Bt
                | Op::Bf
                // Needs the software FPU.
                | Op::Fadd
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
        )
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
    let mut emitter = Sh4IrEmitter {
        b: IrBuilder::new(),
        sz64: mode & mode_bits::FPSCR_SZ != 0,
    };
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

/// Builds the IR of one segment.
struct Sh4IrEmitter {
    b: IrBuilder,
    /// `FPSCR.SZ`: `FMOV` moves pairs.
    sz64: bool,
}

/// Target of a delayed branch, read before the slot runs.
#[derive(Clone, Copy, Debug)]
enum BranchTarget {
    Static(u32),
    Dynamic(VReg),
}

impl Sh4IrEmitter {
    fn load_guest32(&mut self, offset: u32) -> VReg {
        let dst = self.b.vreg();
        self.b.push(IrOp::LoadGuest32 { dst, offset });
        dst
    }

    fn store_guest32(&mut self, offset: u32, src: VReg) {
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
            _ => unreachable!("non-delayed or exact-only branch is never the branch of a segment"),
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

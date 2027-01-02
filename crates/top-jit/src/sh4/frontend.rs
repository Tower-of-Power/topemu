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

use crate::ir::{Cond, IrBlock, IrOp, IrValidateError, Width};
use crate::sh_int::{BranchOp, BranchTarget, IntOp, Layout, ShIntEmitter, branch8_target};

// The guest pointer of the code is a `*mut Registers`, so every offset below is
// one aligned `u32` in it.
const OFF_SR: u32 = offset(offset_of!(Registers, sr));
const OFF_FPSCR: u32 = offset(offset_of!(Registers, fpscr));
const OFF_FPUL: u32 = offset(offset_of!(Registers, fpul));

/// Where the registers of the shared instructions are.
const LAYOUT: Layout = Layout {
    r: offset(offset_of!(Registers, r)),
    sr: OFF_SR,
    pr: offset(offset_of!(Registers, pr)),
    gbr: offset(offset_of!(Registers, gbr)),
    mach: offset(offset_of!(Registers, mach)),
    macl: offset(offset_of!(Registers, macl)),
};

#[allow(clippy::cast_possible_truncation)]
const fn offset(bytes: usize) -> u32 {
    assert!(bytes < size_of::<Registers>() && bytes % 4 == 0);
    bytes as u32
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
        // SH-4 reads the divisor of DIV1 before the shift.
        int: ShIntEmitter::new(LAYOUT, false),
        sz64: mode & mode_bits::FPSCR_SZ != 0,
    };
    let mut at = pc;
    for op in ops {
        emitter.emit_native_op(at, op.op, op.word);
        at = at.wrapping_add(2);
    }
    let fall_through = BranchTarget::Static(at.wrapping_add(2));
    match end {
        SegmentEnd::Straight => emitter.int.emit_branch_exit(BranchTarget::Static(at), 0),
        SegmentEnd::Conditional(branch) => {
            let not_taken = emitter.int.emit_not_taken_jump(branch_op(branch.op));
            let target = BranchTarget::Static(branch8_target(at, branch.word));
            emitter.int.emit_branch_exit(target, SEGMENT_TAKEN);
            emitter.int.b.bind_label(not_taken);
            emitter.int.emit_branch_exit(fall_through, 0);
        }
        SegmentEnd::Delayed(DelayedPair { branch, slot }) => {
            let not_taken = matches!(branch.op, Op::Bts | Op::Bfs)
                .then(|| emitter.int.emit_not_taken_jump(branch_op(branch.op)));
            let target = emitter
                .int
                .latch_branch_target(at, branch_op(branch.op), branch.word);
            emitter.emit_native_op(at.wrapping_add(2), slot.op, slot.word);
            emitter.int.emit_branch_exit(target, SEGMENT_TAKEN);
            if let Some(not_taken) = not_taken {
                emitter.int.b.bind_label(not_taken);
                emitter.int.emit_branch_exit(fall_through, 0);
            }
        }
    }
    emitter.int.b.build()
}

/// The shared form of a branch.
fn branch_op(op: Op) -> BranchOp {
    match op {
        Op::Bt => BranchOp::Bt,
        Op::Bf => BranchOp::Bf,
        Op::Bts => BranchOp::Bts,
        Op::Bfs => BranchOp::Bfs,
        Op::Bra => BranchOp::Bra,
        Op::Bsr => BranchOp::Bsr,
        Op::Braf => BranchOp::Braf,
        Op::Bsrf => BranchOp::Bsrf,
        Op::Jmp => BranchOp::Jmp,
        Op::Jsr => BranchOp::Jsr,
        Op::Rts => BranchOp::Rts,
        other => unreachable!("{other:?} is never the branch of a segment"),
    }
}

/// The shared form of an instruction, if SH-2 has it too.
const fn int_op(op: Op) -> Option<IntOp> {
    Some(match op {
        Op::Nop => IntOp::Nop,
        Op::MovImm => IntOp::MovImm,
        Op::Mov => IntOp::Mov,
        Op::Movt => IntOp::Movt,
        Op::SwapB => IntOp::SwapB,
        Op::SwapW => IntOp::SwapW,
        Op::Xtrct => IntOp::Xtrct,
        Op::ExtsB => IntOp::ExtsB,
        Op::ExtsW => IntOp::ExtsW,
        Op::ExtuB => IntOp::ExtuB,
        Op::ExtuW => IntOp::ExtuW,
        Op::Add => IntOp::Add,
        Op::AddImm => IntOp::AddImm,
        Op::Addc => IntOp::Addc,
        Op::Addv => IntOp::Addv,
        Op::Sub => IntOp::Sub,
        Op::Subc => IntOp::Subc,
        Op::Subv => IntOp::Subv,
        Op::Neg => IntOp::Neg,
        Op::Negc => IntOp::Negc,
        Op::Dt => IntOp::Dt,
        Op::MulL => IntOp::MulL,
        Op::MuluW => IntOp::MuluW,
        Op::MulsW => IntOp::MulsW,
        Op::DmuluL => IntOp::DmuluL,
        Op::DmulsL => IntOp::DmulsL,
        Op::CmpEqImm => IntOp::CmpEqImm,
        Op::CmpEq => IntOp::CmpEq,
        Op::CmpHs => IntOp::CmpHs,
        Op::CmpGe => IntOp::CmpGe,
        Op::CmpHi => IntOp::CmpHi,
        Op::CmpGt => IntOp::CmpGt,
        Op::CmpPz => IntOp::CmpPz,
        Op::CmpPl => IntOp::CmpPl,
        Op::CmpStr => IntOp::CmpStr,
        Op::Div0u => IntOp::Div0u,
        Op::Div0s => IntOp::Div0s,
        Op::Div1 => IntOp::Div1,
        Op::And => IntOp::And,
        Op::AndImm => IntOp::AndImm,
        Op::Or => IntOp::Or,
        Op::OrImm => IntOp::OrImm,
        Op::Xor => IntOp::Xor,
        Op::XorImm => IntOp::XorImm,
        Op::Not => IntOp::Not,
        Op::Tst => IntOp::Tst,
        Op::TstImm => IntOp::TstImm,
        Op::Shll => IntOp::Shll,
        Op::Shal => IntOp::Shal,
        Op::Shlr => IntOp::Shlr,
        Op::Shar => IntOp::Shar,
        Op::Shll2 => IntOp::Shll2,
        Op::Shll8 => IntOp::Shll8,
        Op::Shll16 => IntOp::Shll16,
        Op::Shlr2 => IntOp::Shlr2,
        Op::Shlr8 => IntOp::Shlr8,
        Op::Shlr16 => IntOp::Shlr16,
        Op::Rotl => IntOp::Rotl,
        Op::Rotr => IntOp::Rotr,
        Op::Rotcl => IntOp::Rotcl,
        Op::Rotcr => IntOp::Rotcr,
        Op::Clrmac => IntOp::Clrmac,
        Op::Clrt => IntOp::Clrt,
        Op::Sett => IntOp::Sett,
        Op::LdcGbr => IntOp::LdcGbr,
        Op::LdsMach => IntOp::LdsMach,
        Op::LdsMacl => IntOp::LdsMacl,
        Op::LdsPr => IntOp::LdsPr,
        Op::StcSr => IntOp::StcSr,
        Op::StcGbr => IntOp::StcGbr,
        Op::StsMach => IntOp::StsMach,
        Op::StsMacl => IntOp::StsMacl,
        Op::StsPr => IntOp::StsPr,
        _ => return None,
    })
}

/// Builds the IR of one segment.
struct Sh4IrEmitter {
    int: ShIntEmitter,
    /// `FPSCR.SZ`: `FMOV` moves pairs.
    sz64: bool,
}

impl Sh4IrEmitter {
    /// Lowers one register-only SH-4 instruction into native `top_jit::IrOp`s.
    #[allow(clippy::too_many_lines)]
    fn emit_native_op(&mut self, cur_pc: u32, op: Op, word: u16) {
        if let Some(op) = int_op(op) {
            return self.int.emit(op, word);
        }
        let n = decode::n(word);
        let m = decode::m(word);
        match op {
            Op::Mova => {
                let addr = self.int.b.const_u32(decode::pc_relative_long(cur_pc, word));
                self.int.store_r(0, addr);
            }
            Op::Shad | Op::Shld => {
                let lhs = self.int.load_r(n);
                let rhs = self.int.load_r(m);
                let mask31 = self.int.b.const_u32(0x1F);
                let c32 = self.int.b.const_u32(32);
                let zero = self.int.b.const_u32(0);
                let amt = self.int.b.vreg();
                self.int.b.push(IrOp::And {
                    width: Width::W32,
                    dst: amt,
                    lhs: rhs,
                    rhs: mask31,
                });
                let left_res = self.int.b.vreg();
                self.int.b.push(IrOp::Shl {
                    width: Width::W32,
                    dst: left_res,
                    src: lhs,
                    amount: amt,
                });
                let rshift_amt = self.int.b.vreg();
                self.int.b.push(IrOp::Sub {
                    width: Width::W32,
                    dst: rshift_amt,
                    lhs: c32,
                    rhs: amt,
                });
                let right_nonzero = self.int.b.vreg();
                let right_zero = if op == Op::Shad {
                    self.int.b.push(IrOp::Asr {
                        width: Width::W32,
                        dst: right_nonzero,
                        src: lhs,
                        amount: rshift_amt,
                    });
                    let sign_fill = self.int.b.vreg();
                    self.int.b.push(IrOp::AsrImm {
                        width: Width::W32,
                        dst: sign_fill,
                        src: lhs,
                        amount: 31,
                    });
                    sign_fill
                } else {
                    self.int.b.push(IrOp::Lsr {
                        width: Width::W32,
                        dst: right_nonzero,
                        src: lhs,
                        amount: rshift_amt,
                    });
                    zero
                };
                let right_res = self.int.b.vreg();
                self.int.b.push(IrOp::Select {
                    width: Width::W32,
                    cond: Cond::Eq,
                    dst: right_res,
                    lhs: amt,
                    rhs: zero,
                    if_true: right_zero,
                    if_false: right_nonzero,
                });
                let res = self.int.b.vreg();
                self.int.b.push(IrOp::Select {
                    width: Width::W32,
                    cond: Cond::Sge,
                    dst: res,
                    lhs: rhs,
                    rhs: zero,
                    if_true: left_res,
                    if_false: right_res,
                });
                self.int.store_r(n, res);
            }
            Op::Clrs => {
                let sr_val = self.int.load_guest32(OFF_SR);
                let mask = self.int.b.const_u32(!sr::S);
                let next = self.int.b.vreg();
                self.int.b.push(IrOp::And {
                    width: Width::W32,
                    dst: next,
                    lhs: sr_val,
                    rhs: mask,
                });
                self.int.store_guest32(OFF_SR, next);
            }
            Op::Sets => {
                let sr_val = self.int.load_guest32(OFF_SR);
                let bit = self.int.b.const_u32(sr::S);
                let next = self.int.b.vreg();
                self.int.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: next,
                    lhs: sr_val,
                    rhs: bit,
                });
                self.int.store_guest32(OFF_SR, next);
            }
            Op::LdsFpul => {
                let v = self.int.load_r(n);
                self.int.store_guest32(OFF_FPUL, v);
            }
            Op::StsFpscr => {
                let v = self.int.load_guest32(OFF_FPSCR);
                self.int.store_r(n, v);
            }
            Op::StsFpul => {
                let v = self.int.load_guest32(OFF_FPUL);
                self.int.store_r(n, v);
            }

            // --- FPU pure bit/transfer ops (never touch host MXCSR/FPCR) ---
            Op::Fldi0 => {
                let z = self.int.b.const_u32(0);
                self.int.store_guest32(fr_offset(n), z);
            }
            Op::Fldi1 => {
                let one_f32 = self.int.b.const_u32(0x3F80_0000);
                self.int.store_guest32(fr_offset(n), one_f32);
            }
            Op::Flds => {
                let v = self.int.load_guest32(fr_offset(n));
                self.int.store_guest32(OFF_FPUL, v);
            }
            Op::Fsts => {
                let v = self.int.load_guest32(OFF_FPUL);
                self.int.store_guest32(fr_offset(n), v);
            }
            Op::Fabs => {
                let v = self.int.load_guest32(fr_offset(n));
                let mask = self.int.b.const_u32(0x7FFF_FFFF);
                let res = self.int.b.vreg();
                self.int.b.push(IrOp::And {
                    width: Width::W32,
                    dst: res,
                    lhs: v,
                    rhs: mask,
                });
                self.int.store_guest32(fr_offset(n), res);
            }
            Op::Fneg => {
                let v = self.int.load_guest32(fr_offset(n));
                let mask = self.int.b.const_u32(0x8000_0000);
                let res = self.int.b.vreg();
                self.int.b.push(IrOp::Xor {
                    width: Width::W32,
                    dst: res,
                    lhs: v,
                    rhs: mask,
                });
                self.int.store_guest32(fr_offset(n), res);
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
                    let hi = self.int.load_guest32(src_hi_off);
                    let lo = self.int.load_guest32(src_lo_off);
                    self.int.store_guest32(dst_hi_off, hi);
                    self.int.store_guest32(dst_lo_off, lo);
                } else {
                    let v = self.int.load_guest32(fr_offset(m));
                    self.int.store_guest32(fr_offset(n), v);
                }
            }

            other => {
                unreachable!("non-native SH-4 op {other:?} routed to emit_native_op");
            }
        }
    }
}

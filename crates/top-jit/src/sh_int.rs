// SPDX-License-Identifier: MPL-2.0
//! The instructions that SH-2 and SH-4 share, as [`IrOp`]s: moves between
//! registers, integer arithmetic, logic, shifts, multiplication, the divide
//! steps and the branches.
//!
//! [`ShIntEmitter`] knows the registers only by their offsets ([`Layout`]), so
//! both front ends ([`crate::sh4`] and [`crate::sh2`]) build on it. Each maps
//! its own decoder to [`IntOp`] and [`BranchOp`] and adds what only its
//! processor has.
//!
//! # Where the two processors differ
//!
//! `DIV1 Rn,Rn` only. SH-2 reads the divisor after the shift, SH-4 before it
//! (`top_sh_int::div1_step`). [`ShIntEmitter::div1_shifts_divisor`] says which.
//!
//! # Evidence
//!
//! `tests/sh4_native_blocks.rs`, the SH-4 lockstep suites and the tests of
//! [`crate::sh4::native`] compare the result with `top-sh7750`.
//! `tests/sh2_regions.rs` and the tests of `crate::sh2` compare it with
//! `top-sh7604`.

use top_sh_int::{self as sh, sr};

use crate::context::ExitKind;
use crate::ir::{Cond, IrBuilder, IrOp, LabelId, VReg, Width};

/// Byte offsets of the registers from the guest pointer. Each is one aligned
/// `u32`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    /// R0. The other fifteen follow.
    pub(crate) r: u32,
    pub(crate) sr: u32,
    pub(crate) pr: u32,
    pub(crate) gbr: u32,
    pub(crate) mach: u32,
    pub(crate) macl: u32,
}

/// A shared instruction that reads and writes registers only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IntOp {
    Nop,
    MovImm,
    Mov,
    Movt,
    SwapB,
    SwapW,
    Xtrct,
    ExtsB,
    ExtsW,
    ExtuB,
    ExtuW,
    Add,
    AddImm,
    Addc,
    Addv,
    Sub,
    Subc,
    Subv,
    Neg,
    Negc,
    Dt,
    MulL,
    MuluW,
    MulsW,
    DmuluL,
    DmulsL,
    CmpEqImm,
    CmpEq,
    CmpHs,
    CmpGe,
    CmpHi,
    CmpGt,
    CmpPz,
    CmpPl,
    CmpStr,
    Div0u,
    Div0s,
    Div1,
    And,
    AndImm,
    Or,
    OrImm,
    Xor,
    XorImm,
    Not,
    Tst,
    TstImm,
    Shll,
    Shal,
    Shlr,
    Shar,
    Shll2,
    Shll8,
    Shll16,
    Shlr2,
    Shlr8,
    Shlr16,
    Rotl,
    Rotr,
    Rotcl,
    Rotcr,
    Clrmac,
    Clrt,
    Sett,
    LdcGbr,
    LdsMach,
    LdsMacl,
    LdsPr,
    StcSr,
    StcGbr,
    StsMach,
    StsMacl,
    StsPr,
}

/// A shared branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BranchOp {
    Bt,
    Bf,
    Bts,
    Bfs,
    Bra,
    Bsr,
    Braf,
    Bsrf,
    Jmp,
    Jsr,
    Rts,
}

/// Target of a delayed branch, read before the slot runs.
#[derive(Clone, Copy, Debug)]
pub(crate) enum BranchTarget {
    Static(u32),
    Dynamic(VReg),
}

/// Target of `BT`, `BF`, `BT/S` and `BF/S` at `pc`: `pc + 4 + disp * 2`.
#[allow(clippy::cast_sign_loss)]
pub(crate) const fn branch8_target(pc: u32, word: u16) -> u32 {
    pc.wrapping_add(4)
        .wrapping_add((sh::simm8(word) << 1) as u32)
}

/// Target of `BRA` and `BSR` at `pc`: `pc + 4 + disp * 2`.
#[allow(clippy::cast_sign_loss)]
pub(crate) const fn branch12_target(pc: u32, word: u16) -> u32 {
    pc.wrapping_add(4)
        .wrapping_add((sh::simm12(word) << 1) as u32)
}

/// Builds IR from shared instructions.
pub(crate) struct ShIntEmitter {
    pub(crate) b: IrBuilder,
    layout: Layout,
    /// `DIV1 Rn,Rn` uses the divisor after the shift (SH-2).
    div1_shifts_divisor: bool,
}

impl ShIntEmitter {
    pub(crate) fn new(layout: Layout, div1_shifts_divisor: bool) -> Self {
        Self {
            b: IrBuilder::new(),
            layout,
            div1_shifts_divisor,
        }
    }

    pub(crate) fn load_guest32(&mut self, offset: u32) -> VReg {
        let dst = self.b.vreg();
        self.b.push(IrOp::LoadGuest32 { dst, offset });
        dst
    }

    pub(crate) fn store_guest32(&mut self, offset: u32, src: VReg) {
        self.b.push(IrOp::StoreGuest32 { offset, src });
    }

    /// Offset of `Rn` (`0..16`).
    #[allow(clippy::cast_possible_truncation)]
    fn reg_offset(&self, n: usize) -> u32 {
        assert!(n < 16);
        self.layout.r + 4 * n as u32
    }

    pub(crate) fn load_r(&mut self, n: usize) -> VReg {
        self.load_guest32(self.reg_offset(n))
    }

    pub(crate) fn store_r(&mut self, n: usize, src: VReg) {
        self.store_guest32(self.reg_offset(n), src);
    }

    pub(crate) fn get_t(&mut self) -> VReg {
        let sr_val = self.load_guest32(self.layout.sr);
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

    pub(crate) fn set_t_vreg(&mut self, bit01: VReg) {
        let sr_val = self.load_guest32(self.layout.sr);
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
        self.store_guest32(self.layout.sr, updated);
    }

    /// Tests T for `BT`, `BF`, `BT/S` or `BF/S` and jumps to the returned label
    /// when the branch is not taken.
    pub(crate) fn emit_not_taken_jump(&mut self, op: BranchOp) -> LabelId {
        let t = self.get_t();
        let zero = self.b.const_u32(0);
        let not_taken = self.b.label();
        let cond = if matches!(op, BranchOp::Bt | BranchOp::Bts) {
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
    pub(crate) fn latch_branch_target(
        &mut self,
        branch_pc: u32,
        op: BranchOp,
        word: u16,
    ) -> BranchTarget {
        let after_slot = branch_pc.wrapping_add(4);
        let n = sh::rn(word);
        match op {
            BranchOp::Bts | BranchOp::Bfs => BranchTarget::Static(branch8_target(branch_pc, word)),
            BranchOp::Bra => BranchTarget::Static(branch12_target(branch_pc, word)),
            BranchOp::Bsr => {
                self.store_return_address(after_slot);
                BranchTarget::Static(branch12_target(branch_pc, word))
            }
            BranchOp::Braf | BranchOp::Bsrf => {
                let rn = self.load_r(n);
                let base = self.b.const_u32(after_slot);
                let dst = self.b.vreg();
                self.b.push(IrOp::Add {
                    width: Width::W32,
                    dst,
                    lhs: base,
                    rhs: rn,
                });
                if op == BranchOp::Bsrf {
                    self.store_return_address(after_slot);
                }
                BranchTarget::Dynamic(dst)
            }
            BranchOp::Jmp | BranchOp::Jsr => {
                let rn = self.load_r(n);
                if op == BranchOp::Jsr {
                    self.store_return_address(after_slot);
                }
                BranchTarget::Dynamic(rn)
            }
            BranchOp::Rts => BranchTarget::Dynamic(self.load_guest32(self.layout.pr)),
            BranchOp::Bt | BranchOp::Bf => {
                unreachable!("a branch without a slot has no target to latch")
            }
        }
    }

    pub(crate) fn store_return_address(&mut self, address: u32) {
        let pr_val = self.b.const_u32(address);
        self.store_guest32(self.layout.pr, pr_val);
    }

    pub(crate) fn emit_branch_exit(&mut self, target: BranchTarget, aux: u64) {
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

    /// Lowers one instruction.
    #[allow(
        clippy::too_many_lines,
        clippy::cast_sign_loss,
        clippy::cast_possible_truncation
    )]
    pub(crate) fn emit(&mut self, op: IntOp, word: u16) {
        let n = sh::rn(word);
        let m = sh::rm(word);
        match op {
            // --- Data transfer ---
            IntOp::Nop => {}
            IntOp::MovImm => {
                let v = self.b.const_u32(sh::simm8(word) as u32);
                self.store_r(n, v);
            }
            IntOp::Mov => {
                let rhs = self.load_r(m);
                self.store_r(n, rhs);
            }
            IntOp::Movt => {
                let t = self.get_t();
                self.store_r(n, t);
            }
            IntOp::SwapB => {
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
            IntOp::SwapW => {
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
            IntOp::Xtrct => {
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
            IntOp::ExtsB => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Sext8 {
                    width: Width::W32,
                    dst: res,
                    src: rhs,
                });
                self.store_r(n, res);
            }
            IntOp::ExtsW => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Sext16 {
                    width: Width::W32,
                    dst: res,
                    src: rhs,
                });
                self.store_r(n, res);
            }
            IntOp::ExtuB => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Zext8 { dst: res, src: rhs });
                self.store_r(n, res);
            }
            IntOp::ExtuW => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Zext16 { dst: res, src: rhs });
                self.store_r(n, res);
            }

            // --- Arithmetic ---
            IntOp::Add => {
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
            IntOp::AddImm => {
                let lhs = self.load_r(n);
                let imm = self.b.const_u32(sh::simm8(word) as u32);
                let res = self.b.vreg();
                self.b.push(IrOp::Add {
                    width: Width::W32,
                    dst: res,
                    lhs,
                    rhs: imm,
                });
                self.store_r(n, res);
            }
            IntOp::Addc => {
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
            IntOp::Addv => {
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
            IntOp::Sub => {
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
            IntOp::Subc => {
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
            IntOp::Subv => {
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
            IntOp::Neg => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Neg {
                    width: Width::W32,
                    dst: res,
                    src: rhs,
                });
                self.store_r(n, res);
            }
            IntOp::Negc => {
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
            IntOp::Dt => {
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
            IntOp::MulL => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let prod = self.b.vreg();
                self.b.push(IrOp::Mul {
                    width: Width::W32,
                    dst: prod,
                    lhs,
                    rhs,
                });
                self.store_guest32(self.layout.macl, prod);
            }
            IntOp::MuluW => {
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
                self.store_guest32(self.layout.macl, prod);
            }
            IntOp::MulsW => {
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
                self.store_guest32(self.layout.macl, prod);
            }
            IntOp::DmuluL => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let prod = self.b.vreg();
                self.b.push(IrOp::Mul {
                    width: Width::W64,
                    dst: prod,
                    lhs,
                    rhs,
                });
                self.store_guest32(self.layout.macl, prod);
                let hi = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W64,
                    dst: hi,
                    src: prod,
                    amount: 32,
                });
                self.store_guest32(self.layout.mach, hi);
            }
            IntOp::DmulsL => {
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
                self.store_guest32(self.layout.macl, prod);
                let hi = self.b.vreg();
                self.b.push(IrOp::LsrImm {
                    width: Width::W64,
                    dst: hi,
                    src: prod,
                    amount: 32,
                });
                self.store_guest32(self.layout.mach, hi);
            }

            // --- Comparisons ---
            IntOp::CmpEqImm => {
                let r0 = self.load_r(0);
                let imm = self.b.const_u32(sh::simm8(word) as u32);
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
            IntOp::CmpEq | IntOp::CmpHs | IntOp::CmpGe | IntOp::CmpHi | IntOp::CmpGt => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let cond = match op {
                    IntOp::CmpEq => Cond::Eq,
                    IntOp::CmpHs => Cond::Uge,
                    IntOp::CmpGe => Cond::Sge,
                    IntOp::CmpHi => Cond::Ugt,
                    IntOp::CmpGt => Cond::Sgt,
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
            IntOp::CmpPz | IntOp::CmpPl => {
                let lhs = self.load_r(n);
                let zero = self.b.const_u32(0);
                let cond = if op == IntOp::CmpPz {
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
            IntOp::CmpStr => {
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
            IntOp::Div0u => {
                let sr_val = self.load_guest32(self.layout.sr);
                let mask = self.b.const_u32(!(sr::M | sr::Q | sr::T));
                let next = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: next,
                    lhs: sr_val,
                    rhs: mask,
                });
                self.store_guest32(self.layout.sr, next);
            }
            IntOp::Div0s => {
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
                let sr_val = self.load_guest32(self.layout.sr);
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
                self.store_guest32(self.layout.sr, p3);
            }
            IntOp::Div1 => {
                let lhs = self.load_r(n);
                let rhs = self.load_r(m);
                let sr_val = self.load_guest32(self.layout.sr);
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
                let rhs = if n == m && self.div1_shifts_divisor {
                    shifted
                } else {
                    rhs
                };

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
                self.store_guest32(self.layout.sr, p2);
            }

            // --- Logic ---
            IntOp::And => {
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
            IntOp::AndImm => {
                let r0 = self.load_r(0);
                let imm = self.b.const_u32(sh::imm8(word));
                let res = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: res,
                    lhs: r0,
                    rhs: imm,
                });
                self.store_r(0, res);
            }
            IntOp::Or => {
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
            IntOp::OrImm => {
                let r0 = self.load_r(0);
                let imm = self.b.const_u32(sh::imm8(word));
                let res = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: res,
                    lhs: r0,
                    rhs: imm,
                });
                self.store_r(0, res);
            }
            IntOp::Xor => {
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
            IntOp::XorImm => {
                let r0 = self.load_r(0);
                let imm = self.b.const_u32(sh::imm8(word));
                let res = self.b.vreg();
                self.b.push(IrOp::Xor {
                    width: Width::W32,
                    dst: res,
                    lhs: r0,
                    rhs: imm,
                });
                self.store_r(0, res);
            }
            IntOp::Not => {
                let rhs = self.load_r(m);
                let res = self.b.vreg();
                self.b.push(IrOp::Not {
                    width: Width::W32,
                    dst: res,
                    src: rhs,
                });
                self.store_r(n, res);
            }
            IntOp::Tst => {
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
            IntOp::TstImm => {
                let r0 = self.load_r(0);
                let imm = self.b.const_u32(sh::imm8(word));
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
            IntOp::Shll | IntOp::Shal => {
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
            IntOp::Shlr => {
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
            IntOp::Shar => {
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
            IntOp::Shll2 | IntOp::Shll8 | IntOp::Shll16 => {
                let lhs = self.load_r(n);
                let amt = match op {
                    IntOp::Shll2 => 2,
                    IntOp::Shll8 => 8,
                    IntOp::Shll16 => 16,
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
            IntOp::Shlr2 | IntOp::Shlr8 | IntOp::Shlr16 => {
                let lhs = self.load_r(n);
                let amt = match op {
                    IntOp::Shlr2 => 2,
                    IntOp::Shlr8 => 8,
                    IntOp::Shlr16 => 16,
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
            IntOp::Rotl => {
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
            IntOp::Rotr => {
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
            IntOp::Rotcl => {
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
            IntOp::Rotcr => {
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

            // --- Flags & Hot System/Control Registers ---
            IntOp::Clrmac => {
                let z = self.b.const_u32(0);
                self.store_guest32(self.layout.mach, z);
                self.store_guest32(self.layout.macl, z);
            }
            IntOp::Clrt => {
                let sr_val = self.load_guest32(self.layout.sr);
                let mask = self.b.const_u32(!sr::T);
                let next = self.b.vreg();
                self.b.push(IrOp::And {
                    width: Width::W32,
                    dst: next,
                    lhs: sr_val,
                    rhs: mask,
                });
                self.store_guest32(self.layout.sr, next);
            }
            IntOp::Sett => {
                let sr_val = self.load_guest32(self.layout.sr);
                let bit = self.b.const_u32(sr::T);
                let next = self.b.vreg();
                self.b.push(IrOp::Or {
                    width: Width::W32,
                    dst: next,
                    lhs: sr_val,
                    rhs: bit,
                });
                self.store_guest32(self.layout.sr, next);
            }
            IntOp::LdcGbr => {
                let v = self.load_r(n);
                self.store_guest32(self.layout.gbr, v);
            }
            IntOp::LdsMach => {
                let v = self.load_r(n);
                self.store_guest32(self.layout.mach, v);
            }
            IntOp::LdsMacl => {
                let v = self.load_r(n);
                self.store_guest32(self.layout.macl, v);
            }
            IntOp::LdsPr => {
                let v = self.load_r(n);
                self.store_guest32(self.layout.pr, v);
            }
            IntOp::StcSr => {
                let v = self.load_guest32(self.layout.sr);
                self.store_r(n, v);
            }
            IntOp::StcGbr => {
                let v = self.load_guest32(self.layout.gbr);
                self.store_r(n, v);
            }
            IntOp::StsMach => {
                let v = self.load_guest32(self.layout.mach);
                self.store_r(n, v);
            }
            IntOp::StsMacl => {
                let v = self.load_guest32(self.layout.macl);
                self.store_r(n, v);
            }
            IntOp::StsPr => {
                let v = self.load_guest32(self.layout.pr);
                self.store_r(n, v);
            }
        }
    }
}

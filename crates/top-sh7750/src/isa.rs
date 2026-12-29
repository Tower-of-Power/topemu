// SPDX-License-Identifier: MPL-2.0
//! Architectural effects of the SH-4 instructions that touch registers only.
//!
//! # Overview
//!
//! **Official · \[1] individual instruction descriptions; high unless
//! stated.** [`execute_register`] applies the result of one instruction that
//! needs no memory access and does not change the program counter: integer
//! transfers, arithmetic, logic, shifts, the flag instructions, the
//! register forms of LDC/STC/LDS/STS, and the FPU forms that only move or
//! flip bits. It returns `false` for every other form and changes nothing.
//!
//! The caller owns everything around the instruction: fetching, advancing
//! PC, the privilege check ([`crate::decode::flag::PRIVILEGED`]), the FPU
//! disable check ([`crate::decode::flag::FPU`]), slot legality and
//! interrupt sampling. This function assumes those checks passed.
//!
//! # Behaviour and quirks
//!
//! 1. **DIV1.** Shift Rn left one inserting T. When Q equals M subtract Rm,
//!    otherwise add it. With e the borrow or carry of that step, the new Q
//!    is the old bit 31 of Rn xor e xor M, and T is set when the new Q
//!    equals M. The divisor is the value Rm had before the shift, which
//!    matters when both fields name the same register.
//! 2. **SHAD and SHLD.** A non-negative Rm shifts left by its low five
//!    bits. A negative Rm shifts right by 32 minus the low five bits; when
//!    those are zero the result is all sign bits (SHAD) or zero (SHLD).
//! 3. **LDC to SR** goes through [`Registers::set_sr`], so the register
//!    bank swap happens here. The source value is read first.
//! 4. **FMOV register to register** moves one cell with FPSCR.SZ clear and
//!    a pair with SZ set; with SZ set an odd register number selects the XD
//!    register of the same pair index.
//! 5. **FLDI0, FLDI1, FRCHG, FSCHG, FABS, FNEG with FPSCR.PR set.** The
//!    manual defines FLDI0/FLDI1/FRCHG/FSCHG for PR clear only (U-5202).
//!    This function does the same bit operation in both precisions; FABS
//!    and FNEG are then correct for the even register numbers a double
//!    uses, because the sign bit of DRn is in its even cell.
//!
//! # Known unknowns
//!
//! - U-5202 for the precision-restricted forms above.
//! - The FPU arithmetic is in [`crate::fpu`], the memory forms in
//!   [`crate::mem`], the branches in [`crate::cpu`].
//!
//! # References
//!
//! See the crate root header: \[1] SH-4 Software Manual, individual
//! instruction descriptions (ADDC, ADDV, DIV0S, DIV0U, DIV1, DMULS.L,
//! DMULU.L, NEGC, ROTCL, ROTCR, SHAD, SHLD, SUBC, SUBV, LDC, STC, LDS, STS,
//! FMOV, FLDI0, FLDI1, FLDS, FSTS, FABS, FNEG, FRCHG, FSCHG).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_lossless
)]
use crate::decode::{self, Op};
use crate::regs::{Registers, fpscr, sr};
use top_sh_int as sh;

fn set_t(regs: &mut Registers, value: bool) {
    regs.sr = (regs.sr & !sr::T) | u32::from(value);
}

/// Applies one register-only instruction. Returns `false`, with nothing
/// changed, when `op` needs memory, changes PC or is not implemented yet.
#[allow(clippy::too_many_lines)]
pub fn execute_register(regs: &mut Registers, op: Op, word: u16) -> bool {
    let n = decode::n(word);
    let m = decode::m(word);
    let lhs = regs.r[n];
    let rhs = regs.r[m];
    let carry = regs.sr & sr::T;
    let carry_bool = carry != 0;
    match op {
        // Transfers.
        Op::MovImm => regs.r[n] = decode::simm8(word) as u32,
        Op::Mov => regs.r[n] = rhs,
        Op::Movt => regs.r[n] = carry,
        Op::SwapB => regs.r[n] = sh::swap_b(rhs),
        Op::SwapW => regs.r[n] = sh::swap_w(rhs),
        Op::Xtrct => regs.r[n] = sh::xtrct(lhs, rhs),
        // Arithmetic.
        Op::Add => regs.r[n] = lhs.wrapping_add(rhs),
        Op::AddImm => regs.r[n] = lhs.wrapping_add(decode::simm8(word) as u32),
        Op::Addc => {
            let (sum, t) = sh::addc(lhs, rhs, carry_bool);
            regs.r[n] = sum;
            set_t(regs, t);
        }
        Op::Addv => {
            let (sum, overflow) = sh::addv(lhs, rhs);
            regs.r[n] = sum;
            set_t(regs, overflow);
        }
        Op::CmpEqImm => set_t(regs, sh::cmp_eq(regs.r[0], decode::simm8(word) as u32)),
        Op::CmpEq => set_t(regs, sh::cmp_eq(lhs, rhs)),
        Op::CmpHs => set_t(regs, sh::cmp_hs(lhs, rhs)),
        Op::CmpGe => set_t(regs, sh::cmp_ge(lhs, rhs)),
        Op::CmpHi => set_t(regs, sh::cmp_hi(lhs, rhs)),
        Op::CmpGt => set_t(regs, sh::cmp_gt(lhs, rhs)),
        Op::CmpPz => set_t(regs, sh::cmp_pz(lhs)),
        Op::CmpPl => set_t(regs, sh::cmp_pl(lhs)),
        Op::CmpStr => set_t(regs, sh::cmp_str(lhs, rhs)),
        Op::Div0u => regs.sr = sh::div0u(regs.sr),
        Op::Div0s => regs.sr = sh::div0s(lhs, rhs, regs.sr),
        Op::Div1 => {
            // `rhs` is Rm before the shift, also when Rm and Rn are the same.
            let (result, next_sr) = sh::div1(lhs, rhs, regs.sr);
            regs.r[n] = result;
            regs.sr = next_sr;
        }
        Op::DmulsL => (regs.mach, regs.macl) = sh::dmuls_l(lhs, rhs),
        Op::DmuluL => (regs.mach, regs.macl) = sh::dmulu_l(lhs, rhs),
        Op::Dt => {
            let (value, zero) = sh::dt(lhs);
            regs.r[n] = value;
            set_t(regs, zero);
        }
        Op::ExtsB => regs.r[n] = sh::exts_b(rhs),
        Op::ExtsW => regs.r[n] = sh::exts_w(rhs),
        Op::ExtuB => regs.r[n] = sh::extu_b(rhs),
        Op::ExtuW => regs.r[n] = sh::extu_w(rhs),
        Op::MulL => regs.macl = sh::mul_l(lhs, rhs),
        Op::MulsW => regs.macl = sh::muls_w(lhs, rhs),
        Op::MuluW => regs.macl = sh::mulu_w(lhs, rhs),
        Op::Neg => regs.r[n] = sh::neg(rhs),
        Op::Negc => {
            let (difference, borrow) = sh::negc(rhs, carry_bool);
            regs.r[n] = difference;
            set_t(regs, borrow);
        }
        Op::Sub => regs.r[n] = lhs.wrapping_sub(rhs),
        Op::Subc => {
            let (difference, borrow) = sh::subc(lhs, rhs, carry_bool);
            regs.r[n] = difference;
            set_t(regs, borrow);
        }
        Op::Subv => {
            let (difference, overflow) = sh::subv(lhs, rhs);
            regs.r[n] = difference;
            set_t(regs, overflow);
        }
        // Logic.
        Op::And => regs.r[n] = lhs & rhs,
        Op::AndImm => regs.r[0] &= decode::imm8(word),
        Op::Not => regs.r[n] = !rhs,
        Op::Or => regs.r[n] = lhs | rhs,
        Op::OrImm => regs.r[0] |= decode::imm8(word),
        Op::Tst => set_t(regs, sh::tst(lhs, rhs)),
        Op::TstImm => set_t(regs, sh::tst(regs.r[0], decode::imm8(word))),
        Op::Xor => regs.r[n] = lhs ^ rhs,
        Op::XorImm => regs.r[0] ^= decode::imm8(word),
        // Shifts.
        Op::Rotl => {
            let (value, t) = sh::rotl(lhs);
            regs.r[n] = value;
            set_t(regs, t);
        }
        Op::Rotr => {
            let (value, t) = sh::rotr(lhs);
            regs.r[n] = value;
            set_t(regs, t);
        }
        Op::Rotcl => {
            let (value, t) = sh::rotcl(lhs, carry_bool);
            regs.r[n] = value;
            set_t(regs, t);
        }
        Op::Rotcr => {
            let (value, t) = sh::rotcr(lhs, carry_bool);
            regs.r[n] = value;
            set_t(regs, t);
        }
        Op::Shad => {
            let amount = rhs & 0x1F;
            regs.r[n] = if rhs >> 31 == 0 {
                lhs << amount
            } else if amount == 0 {
                ((lhs as i32) >> 31) as u32
            } else {
                ((lhs as i32) >> (32 - amount)) as u32
            };
        }
        Op::Shld => {
            let amount = rhs & 0x1F;
            regs.r[n] = if rhs >> 31 == 0 {
                lhs << amount
            } else if amount == 0 {
                0
            } else {
                lhs >> (32 - amount)
            };
        }
        Op::Shal | Op::Shll => {
            let (value, t) = sh::shll(lhs);
            regs.r[n] = value;
            set_t(regs, t);
        }
        Op::Shar => {
            let (value, t) = sh::shar(lhs);
            regs.r[n] = value;
            set_t(regs, t);
        }
        Op::Shlr => {
            let (value, t) = sh::shlr(lhs);
            regs.r[n] = value;
            set_t(regs, t);
        }
        Op::Shll2 => regs.r[n] = sh::shll2(lhs),
        Op::Shlr2 => regs.r[n] = sh::shlr2(lhs),
        Op::Shll8 => regs.r[n] = sh::shll8(lhs),
        Op::Shlr8 => regs.r[n] = sh::shlr8(lhs),
        Op::Shll16 => regs.r[n] = sh::shll16(lhs),
        Op::Shlr16 => regs.r[n] = sh::shlr16(lhs),
        // Flags and no operation.
        Op::Clrmac => {
            regs.mach = 0;
            regs.macl = 0;
        }
        Op::Clrs => regs.sr &= !sr::S,
        Op::Clrt => regs.sr &= !sr::T,
        Op::Sets => regs.sr |= sr::S,
        Op::Sett => regs.sr |= sr::T,
        Op::Nop => {}
        // Control and system register transfers; the register field of
        // every one of these forms is bits 11:8.
        Op::LdcSr => regs.set_sr(lhs),
        Op::LdcGbr => regs.gbr = lhs,
        Op::LdcVbr => regs.vbr = lhs,
        Op::LdcSsr => regs.ssr = lhs,
        Op::LdcSpc => regs.spc = lhs,
        Op::LdcDbr => regs.dbr = lhs,
        Op::LdcBank => regs.r_bank[decode::bank(word)] = lhs,
        Op::LdsMach => regs.mach = lhs,
        Op::LdsMacl => regs.macl = lhs,
        Op::LdsPr => regs.pr = lhs,
        Op::LdsFpscr => regs.set_fpscr(lhs),
        Op::LdsFpul => regs.fpul = lhs,
        Op::StcSr => regs.r[n] = regs.sr,
        Op::StcGbr => regs.r[n] = regs.gbr,
        Op::StcVbr => regs.r[n] = regs.vbr,
        Op::StcSsr => regs.r[n] = regs.ssr,
        Op::StcSpc => regs.r[n] = regs.spc,
        Op::StcSgr => regs.r[n] = regs.sgr,
        Op::StcDbr => regs.r[n] = regs.dbr,
        Op::StcBank => regs.r[n] = regs.r_bank[decode::bank(word)],
        Op::StsMach => regs.r[n] = regs.mach,
        Op::StsMacl => regs.r[n] = regs.macl,
        Op::StsPr => regs.r[n] = regs.pr,
        Op::StsFpscr => regs.r[n] = regs.fpscr,
        Op::StsFpul => regs.r[n] = regs.fpul,
        // FPU forms that move or flip bits.
        Op::Fldi0 => regs.fr[n] = 0,
        Op::Fldi1 => regs.fr[n] = 0x3F80_0000,
        Op::Fmov => {
            if regs.fpscr & fpscr::SZ == 0 {
                regs.fr[n] = regs.fr[m];
            } else {
                let bits = if m & 1 == 0 {
                    regs.dr(m >> 1)
                } else {
                    regs.xd(m >> 1)
                };
                if n & 1 == 0 {
                    regs.set_dr(n >> 1, bits);
                } else {
                    regs.set_xd(n >> 1, bits);
                }
            }
        }
        Op::Flds => regs.fpul = regs.fr[n],
        Op::Fsts => regs.fr[n] = regs.fpul,
        Op::Fabs => regs.fr[n] &= 0x7FFF_FFFF,
        Op::Fneg => regs.fr[n] ^= 0x8000_0000,
        Op::Frchg => regs.set_fpscr(regs.fpscr ^ fpscr::FR),
        Op::Fschg => regs.fpscr ^= fpscr::SZ,
        _ => return false,
    }
    true
}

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
//! - No arithmetic FPU form is implemented. The memory forms are in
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

fn set_t(regs: &mut Registers, value: bool) {
    regs.sr = (regs.sr & !sr::T) | u32::from(value);
}

fn set_flag(regs: &mut Registers, flag: u32, value: bool) {
    if value {
        regs.sr |= flag;
    } else {
        regs.sr &= !flag;
    }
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
    match op {
        // Transfers.
        Op::MovImm => regs.r[n] = decode::simm8(word) as u32,
        Op::Mov => regs.r[n] = rhs,
        Op::Movt => regs.r[n] = carry,
        Op::SwapB => {
            regs.r[n] = (rhs & 0xFFFF_0000) | ((rhs & 0xFF) << 8) | ((rhs >> 8) & 0xFF);
        }
        Op::SwapW => regs.r[n] = rhs.rotate_left(16),
        Op::Xtrct => regs.r[n] = (rhs << 16) | (lhs >> 16),
        // Arithmetic.
        Op::Add => regs.r[n] = lhs.wrapping_add(rhs),
        Op::AddImm => regs.r[n] = lhs.wrapping_add(decode::simm8(word) as u32),
        Op::Addc => {
            let (partial, first) = lhs.overflowing_add(rhs);
            let (sum, second) = partial.overflowing_add(carry);
            regs.r[n] = sum;
            set_t(regs, first | second);
        }
        Op::Addv => {
            let (sum, overflow) = (lhs as i32).overflowing_add(rhs as i32);
            regs.r[n] = sum as u32;
            set_t(regs, overflow);
        }
        Op::CmpEqImm => {
            let equal = regs.r[0] == decode::simm8(word) as u32;
            set_t(regs, equal);
        }
        Op::CmpEq => set_t(regs, lhs == rhs),
        Op::CmpHs => set_t(regs, lhs >= rhs),
        Op::CmpGe => set_t(regs, lhs as i32 >= rhs as i32),
        Op::CmpHi => set_t(regs, lhs > rhs),
        Op::CmpGt => set_t(regs, lhs as i32 > rhs as i32),
        Op::CmpPz => set_t(regs, lhs as i32 >= 0),
        Op::CmpPl => set_t(regs, lhs as i32 > 0),
        Op::CmpStr => {
            let any_equal = lhs
                .to_be_bytes()
                .iter()
                .zip(rhs.to_be_bytes())
                .any(|(left, right)| *left == right);
            set_t(regs, any_equal);
        }
        Op::Div0u => regs.sr &= !(sr::M | sr::Q | sr::T),
        Op::Div0s => {
            let q = lhs >> 31 != 0;
            let divisor_sign = rhs >> 31 != 0;
            set_flag(regs, sr::Q, q);
            set_flag(regs, sr::M, divisor_sign);
            set_t(regs, q != divisor_sign);
        }
        Op::Div1 => {
            let old_q = regs.sr & sr::Q != 0;
            let divisor_sign = regs.sr & sr::M != 0;
            let top = lhs >> 31 != 0;
            let shifted = (lhs << 1) | carry;
            // `rhs` is Rm before the shift, also when Rm and Rn are the same.
            let (result, edge) = if old_q == divisor_sign {
                shifted.overflowing_sub(rhs)
            } else {
                shifted.overflowing_add(rhs)
            };
            regs.r[n] = result;
            let q = top ^ edge ^ divisor_sign;
            set_flag(regs, sr::Q, q);
            set_t(regs, q == divisor_sign);
        }
        Op::DmulsL => {
            let product = i64::from(lhs as i32) * i64::from(rhs as i32);
            regs.mach = (product >> 32) as u32;
            regs.macl = product as u32;
        }
        Op::DmuluL => {
            let product = u64::from(lhs) * u64::from(rhs);
            regs.mach = (product >> 32) as u32;
            regs.macl = product as u32;
        }
        Op::Dt => {
            let value = lhs.wrapping_sub(1);
            regs.r[n] = value;
            set_t(regs, value == 0);
        }
        Op::ExtsB => regs.r[n] = rhs as u8 as i8 as u32,
        Op::ExtsW => regs.r[n] = rhs as u16 as i16 as u32,
        Op::ExtuB => regs.r[n] = rhs & 0xFF,
        Op::ExtuW => regs.r[n] = rhs & 0xFFFF,
        Op::MulL => regs.macl = lhs.wrapping_mul(rhs),
        Op::MulsW => regs.macl = (i32::from(lhs as i16) * i32::from(rhs as i16)) as u32,
        Op::MuluW => regs.macl = (lhs & 0xFFFF) * (rhs & 0xFFFF),
        Op::Neg => regs.r[n] = 0_u32.wrapping_sub(rhs),
        Op::Negc => {
            let (partial, first) = 0_u32.overflowing_sub(rhs);
            let (difference, second) = partial.overflowing_sub(carry);
            regs.r[n] = difference;
            set_t(regs, first | second);
        }
        Op::Sub => regs.r[n] = lhs.wrapping_sub(rhs),
        Op::Subc => {
            let (partial, first) = lhs.overflowing_sub(rhs);
            let (difference, second) = partial.overflowing_sub(carry);
            regs.r[n] = difference;
            set_t(regs, first | second);
        }
        Op::Subv => {
            let (difference, overflow) = (lhs as i32).overflowing_sub(rhs as i32);
            regs.r[n] = difference as u32;
            set_t(regs, overflow);
        }
        // Logic.
        Op::And => regs.r[n] = lhs & rhs,
        Op::AndImm => regs.r[0] &= decode::imm8(word),
        Op::Not => regs.r[n] = !rhs,
        Op::Or => regs.r[n] = lhs | rhs,
        Op::OrImm => regs.r[0] |= decode::imm8(word),
        Op::Tst => set_t(regs, lhs & rhs == 0),
        Op::TstImm => {
            let zero = regs.r[0] & decode::imm8(word) == 0;
            set_t(regs, zero);
        }
        Op::Xor => regs.r[n] = lhs ^ rhs,
        Op::XorImm => regs.r[0] ^= decode::imm8(word),
        // Shifts.
        Op::Rotl => {
            regs.r[n] = lhs.rotate_left(1);
            set_t(regs, lhs >> 31 != 0);
        }
        Op::Rotr => {
            regs.r[n] = lhs.rotate_right(1);
            set_t(regs, lhs & 1 != 0);
        }
        Op::Rotcl => {
            regs.r[n] = (lhs << 1) | carry;
            set_t(regs, lhs >> 31 != 0);
        }
        Op::Rotcr => {
            regs.r[n] = (lhs >> 1) | (carry << 31);
            set_t(regs, lhs & 1 != 0);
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
            regs.r[n] = lhs << 1;
            set_t(regs, lhs >> 31 != 0);
        }
        Op::Shar => {
            regs.r[n] = ((lhs as i32) >> 1) as u32;
            set_t(regs, lhs & 1 != 0);
        }
        Op::Shlr => {
            regs.r[n] = lhs >> 1;
            set_t(regs, lhs & 1 != 0);
        }
        Op::Shll2 => regs.r[n] = lhs << 2,
        Op::Shlr2 => regs.r[n] = lhs >> 2,
        Op::Shll8 => regs.r[n] = lhs << 8,
        Op::Shlr8 => regs.r[n] = lhs >> 8,
        Op::Shll16 => regs.r[n] = lhs << 16,
        Op::Shlr16 => regs.r[n] = lhs >> 16,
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

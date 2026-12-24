// SPDX-License-Identifier: MPL-2.0
//! # Instruction timing
//!
//! ## Overview
//!
//! The SH-4 starts up to two instructions per cycle of the core clock. The
//! manual gives three figures for each instruction (official \[1] §8.3,
//! confidence high):
//!
//! - the **group**, which decides what can start in the same cycle
//!   ([`Group::pairs_with`]);
//! - the **issue rate**, the cycles until the next instruction can start;
//! - the **latency**, the cycles until the result can be used.
//!
//! [`of`] gives them for each operation. Nothing here models the pipeline: the
//! figures leave out stalls, cache misses and wait states (U-5204).
//!
//! ## Behaviour and quirks
//!
//! 1. An instruction with several results has a latency for each.
//!    [`Timing::latency`] is the one of the slowest register, without FPSCR.
//! 2. A conditional branch takes 2 cycles to its target, or 1 for a
//!    displacement of zero. The table has the 2.
//! 3. The cache block instructions take longer when a block is written back:
//!    OCBI up to 2 cycles, OCBP and OCBWB up to 5, MOVCA.L from 3 to 7. The
//!    table has the shortest time.
//! 4. The latency depends on the next instruction in nine cases, for example a
//!    load whose result is the shift amount of SHAD takes one cycle more. These
//!    are not in the table.
//!
//! (all: official \[1] table 8.3 with its notes, confidence high)
//!
//! ## Known unknowns
//!
//! U-5204: what of this a program can see, and the figures of FSCA and FSRRA,
//! which this edition does not list. [`of`] returns `None` for them.
//!
//! ## References
//!
//! 1. Renesas, *SH7750, SH7750S, SH7750R Group User's Manual: Hardware*,
//!    R01UH0456EJ0702 (2013), §8.2 and §8.3, tables 8.1 to 8.3.

use crate::decode::Op;

/// Instruction group of table 8.1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Group {
    /// Compares, and moves that any unit can do.
    Mt,
    /// Integer unit.
    Ex,
    /// Branch unit.
    Br,
    /// Load and store unit.
    Ls,
    /// Floating-point unit.
    Fe,
    /// Always alone.
    Co,
}

impl Group {
    /// Whether an instruction of this group and a following one of group
    /// `next` can start in the same cycle (table 8.2).
    #[must_use]
    pub const fn pairs_with(self, next: Self) -> bool {
        !matches!(
            (self, next),
            (Self::Co, _)
                | (_, Self::Co)
                | (Self::Ex, Self::Ex)
                | (Self::Br, Self::Br)
                | (Self::Ls, Self::Ls)
                | (Self::Fe, Self::Fe)
        )
    }
}

/// Figures of one instruction, in cycles of the core clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timing {
    pub group: Group,
    /// Cycles until the next instruction can start.
    pub issue: u8,
    /// Cycles until the result can be used (quirks 1 to 3).
    pub latency: u8,
}

const fn t(group: Group, issue: u8, latency: u8) -> Timing {
    Timing {
        group,
        issue,
        latency,
    }
}

/// Timing of `op`. `double` is FPSCR.PR and only matters for floating-point
/// arithmetic. `None` for the undefined words and for FSCA and FSRRA.
#[must_use]
#[allow(clippy::match_same_arms)] // Grouped by function, as in the manual.
pub const fn of(op: Op, double: bool) -> Option<Timing> {
    use Group::{Br, Co, Ex, Fe, Ls, Mt};
    Some(match op {
        // Data transfer.
        Op::Mov | Op::Nop => t(Mt, 1, 0),
        Op::MovImm | Op::Mova | Op::Movt | Op::SwapB | Op::SwapW | Op::Xtrct => t(Ex, 1, 1),
        Op::MovPcW | Op::MovPcL => t(Ls, 1, 2),
        Op::LoadB | Op::LoadW | Op::LoadL => t(Ls, 1, 2),
        Op::PopB | Op::PopW | Op::PopL => t(Ls, 1, 2),
        Op::LoadDispB | Op::LoadDispW | Op::LoadDispL => t(Ls, 1, 2),
        Op::LoadIndexB | Op::LoadIndexW | Op::LoadIndexL => t(Ls, 1, 2),
        Op::LoadGbrB | Op::LoadGbrW | Op::LoadGbrL => t(Ls, 1, 2),
        Op::StoreB | Op::StoreW | Op::StoreL => t(Ls, 1, 1),
        Op::PushB | Op::PushW | Op::PushL => t(Ls, 1, 1),
        Op::StoreDispB | Op::StoreDispW | Op::StoreDispL => t(Ls, 1, 1),
        Op::StoreIndexB | Op::StoreIndexW | Op::StoreIndexL => t(Ls, 1, 1),
        Op::StoreGbrB | Op::StoreGbrW | Op::StoreGbrL => t(Ls, 1, 1),
        Op::MovcaL => t(Ls, 1, 3),
        Op::Pref | Op::Ocbi | Op::Ocbp | Op::Ocbwb => t(Ls, 1, 1),
        // Arithmetic.
        Op::CmpEqImm | Op::CmpEq | Op::CmpHs | Op::CmpGe | Op::CmpHi => t(Mt, 1, 1),
        Op::CmpGt | Op::CmpPz | Op::CmpPl | Op::CmpStr => t(Mt, 1, 1),
        Op::Add | Op::AddImm | Op::Addc | Op::Addv => t(Ex, 1, 1),
        Op::Sub | Op::Subc | Op::Subv | Op::Neg | Op::Negc | Op::Dt => t(Ex, 1, 1),
        Op::Div0s | Op::Div0u | Op::Div1 => t(Ex, 1, 1),
        Op::ExtsB | Op::ExtsW | Op::ExtuB | Op::ExtuW => t(Ex, 1, 1),
        Op::DmulsL | Op::DmuluL | Op::MulL | Op::MulsW | Op::MuluW => t(Co, 2, 4),
        Op::MacL | Op::MacW => t(Co, 2, 4),
        // Logic and shifts.
        Op::Tst | Op::TstImm => t(Mt, 1, 1),
        Op::And | Op::AndImm | Op::Or | Op::OrImm => t(Ex, 1, 1),
        Op::Xor | Op::XorImm | Op::Not => t(Ex, 1, 1),
        Op::TstByte => t(Co, 3, 3),
        Op::AndByte | Op::OrByte | Op::XorByte => t(Co, 4, 4),
        Op::TasB => t(Co, 5, 5),
        Op::Rotl | Op::Rotr | Op::Rotcl | Op::Rotcr => t(Ex, 1, 1),
        Op::Shad | Op::Shld | Op::Shal | Op::Shar | Op::Shll | Op::Shlr => t(Ex, 1, 1),
        Op::Shll2 | Op::Shlr2 | Op::Shll8 | Op::Shlr8 | Op::Shll16 | Op::Shlr16 => t(Ex, 1, 1),
        // Branches.
        Op::Bf | Op::Bfs | Op::Bt | Op::Bts | Op::Bra | Op::Bsr => t(Br, 1, 2),
        Op::Braf | Op::Bsrf | Op::Jmp | Op::Jsr | Op::Rts => t(Co, 2, 3),
        // System control.
        Op::Clrt | Op::Sett => t(Mt, 1, 1),
        Op::Clrs | Op::Sets | Op::Ldtlb => t(Co, 1, 1),
        Op::Clrmac => t(Co, 1, 3),
        Op::Trapa => t(Co, 7, 7),
        Op::Rte => t(Co, 5, 5),
        Op::Sleep => t(Co, 4, 4),
        Op::LdcSr | Op::LdcLSr => t(Co, 4, 4),
        Op::LdcGbr | Op::LdcLGbr => t(Co, 3, 3),
        Op::LdcVbr | Op::LdcSsr | Op::LdcSpc | Op::LdcDbr | Op::LdcBank => t(Co, 1, 3),
        Op::LdcLVbr | Op::LdcLSsr | Op::LdcLSpc | Op::LdcLDbr | Op::LdcLBank => t(Co, 1, 3),
        Op::LdsMach | Op::LdsMacl | Op::LdsLMach | Op::LdsLMacl => t(Co, 1, 3),
        Op::LdsPr | Op::LdsLPr => t(Co, 2, 3),
        Op::StcSgr | Op::StcLSgr => t(Co, 3, 3),
        Op::StcSr | Op::StcGbr | Op::StcVbr | Op::StcSsr => t(Co, 2, 2),
        Op::StcSpc | Op::StcDbr | Op::StcBank => t(Co, 2, 2),
        Op::StcLSr | Op::StcLGbr | Op::StcLVbr | Op::StcLSsr => t(Co, 2, 2),
        Op::StcLSpc | Op::StcLDbr | Op::StcLBank => t(Co, 2, 2),
        Op::StsMach | Op::StsMacl => t(Co, 1, 3),
        Op::StsLMach | Op::StsLMacl => t(Co, 1, 1),
        Op::StsPr | Op::StsLPr => t(Co, 2, 2),
        Op::LdsFpul => t(Ls, 1, 1),
        Op::LdsLFpul => t(Co, 1, 2),
        Op::LdsFpscr | Op::LdsLFpscr => t(Co, 1, 4),
        Op::StsFpul => t(Ls, 1, 3),
        Op::StsFpscr => t(Co, 1, 3),
        Op::StsLFpul | Op::StsLFpscr => t(Co, 1, 1),
        // Floating point.
        Op::Fldi0 | Op::Fldi1 | Op::Fmov | Op::Flds | Op::Fsts | Op::Fabs | Op::Fneg => t(Ls, 1, 0),
        Op::FmovLoad | Op::FmovLoadIndex | Op::FmovPop => t(Ls, 1, 2),
        Op::FmovStore | Op::FmovStoreIndex | Op::FmovPush => t(Ls, 1, 1),
        Op::Fadd | Op::Fsub | Op::Fmul => t(Fe, 1, if double { 8 } else { 3 }),
        Op::Fmac => t(Fe, 1, 3),
        Op::Fdiv => t(Fe, 1, if double { 25 } else { 12 }),
        Op::Fsqrt => t(Fe, 1, if double { 24 } else { 11 }),
        Op::FcmpEq | Op::FcmpGt if double => t(Co, 2, 3),
        Op::FcmpEq | Op::FcmpGt => t(Fe, 1, 2),
        Op::Float | Op::Ftrc => t(Fe, 1, if double { 4 } else { 3 }),
        Op::Fcnvsd | Op::Fcnvds | Op::Fipr => t(Fe, 1, 4),
        Op::Ftrv => t(Fe, 1, 7),
        Op::Fschg | Op::Frchg => t(Fe, 1, 1),
        Op::Fsca | Op::Fsrra | Op::Illegal => return None,
    })
}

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
//!   ([`PAIRING_MATRIX`], [`Group::pairs_with`]);
//! - the **issue rate**, the cycles until the next instruction can start;
//! - the **latency**, the cycles until the result can be used.
//!
//! [`TIMING_TABLE`] carries every decoded SH-4 instruction form from
//! [`crate::decode::ENTRIES`] as structured data with its single- and
//! double-precision figures, latency bounds, pipeline pattern, FPSCR latency,
//! manual row citation and [`Confidence`]. [`entry`] and [`of`] look up into
//! compile-time verified tables built directly from [`TIMING_TABLE`]. Nothing
//! here models the pipeline: the figures leave out stalls, cache misses and
//! wait states (U-5204).
//!
//! ## Behaviour and quirks
//!
//! 1. An instruction with several results has a latency for each.
//!    [`Timing::latency`] is the one of the slowest register, without FPSCR;
//!    the FPSCR update latency is stored separately on [`TimingEntry`].
//! 2. A conditional branch takes 2 cycles to its target, or 1 for a
//!    displacement of zero. [`Timing::latency`] has the 2 and
//!    [`TimingEntry::latency_min`] records the 1.
//! 3. The cache block instructions take longer when a block is written back:
//!    OCBI up to 2 cycles, OCBP and OCBWB up to 5, MOVCA.L from 3 to 7.
//!    [`Timing::latency`] has the shortest time and [`TimingEntry::latency_max`]
//!    records the upper bound.
//! 4. The latency depends on the next instruction in nine cases, for example a
//!    load whose result is the shift amount of SHAD takes one cycle more. These
//!    pair-dependent adjustments are recorded in `docs/research/dc/sh4.md` and
//!    are not folded into the per-instruction table.
//!
//! (all: official \[1] table 8.3 with its notes, confidence high)
//!
//! ## Known unknowns
//!
//! U-5204: what of this a program can see, and the figures of FSCA and FSRRA,
//! which this edition does not list. [`TIMING_TABLE`] records them with
//! [`Confidence::Unknown`] and `None` timings; [`of`] returns `None` for them.
//!
//! ## References
//!
//! 1. Renesas, *SH7750, SH7750S, SH7750R Group User's Manual: Hardware*,
//!    R01UH0456EJ0702 (2013), §8.1–§8.3, figures 8.1–8.2 and tables 8.1–8.3.
//! 2. Per-encoding transcription and stage locks: `docs/research/dc/sh4.md`
//!    and `docs/research/dc/sh4-timing.tsv`.

use crate::Confidence;
use crate::decode::{ENTRIES, Op};

/// Instruction group of table 8.1 (\[1] §8.2 pp238–241, official).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Group {
    /// Compares, and moves that any unit can do.
    Mt = 0,
    /// Integer unit.
    Ex = 1,
    /// Branch unit.
    Br = 2,
    /// Load and store unit.
    Ls = 3,
    /// Floating-point unit.
    Fe = 4,
    /// Always alone.
    Co = 5,
}

impl Group {
    /// All six SH-4 pipeline groups in table 8.2 row and column order.
    pub const ALL: [Self; 6] = [Self::Mt, Self::Ex, Self::Br, Self::Ls, Self::Fe, Self::Co];

    /// Index into [`PAIRING_MATRIX`] (`0..6`).
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Mt => 0,
            Self::Ex => 1,
            Self::Br => 2,
            Self::Ls => 3,
            Self::Fe => 4,
            Self::Co => 5,
        }
    }

    /// Whether an instruction of this group and a following one of group
    /// `next` can start in the same cycle (\[1] §8.2 table 8.2 p242).
    #[must_use]
    pub const fn pairs_with(self, next: Self) -> bool {
        PAIRING_MATRIX[self.index()][next.index()]
    }
}

/// 6×6 SH7750 dual-issue pairing matrix indexed by
/// `[first.index()][second.index()]` (official \[1] §8.2 table 8.2 p242,
/// confidence high).
///
/// Row and column order matches [`Group::ALL`]: `MT`, `EX`, `BR`, `LS`, `FE`,
/// `CO`. `true` permits dual issue subject to register dependencies and
/// functional-unit locks.
#[rustfmt::skip]
pub const PAIRING_MATRIX: [[bool; 6]; 6] = [
    // MT    EX     BR     LS     FE     CO
    [true,  true,  true,  true,  true,  false], // MT
    [true,  false, true,  true,  true,  false], // EX
    [true,  true,  false, true,  true,  false], // BR
    [true,  true,  true,  false, true,  false], // LS
    [true,  true,  true,  true,  false, false], // FE
    [false, false, false, false, false, false], // CO
];

/// Figures of one instruction, in cycles of the core clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timing {
    pub group: Group,
    /// Cycles until the next instruction can start.
    pub issue: u8,
    /// Cycles until the result can be used (quirks 1 to 3).
    pub latency: u8,
}

/// One row of the SH7750 instruction timing data table (\[1] §8.3 table 8.3).
///
/// Every decoded [`Op`] in [`crate::decode::ENTRIES`] appears in
/// [`TIMING_TABLE`] once. Operations whose timing depends on `FPSCR.PR` carry
/// `double: Some(...)` for `PR = 1`; all other operations leave `double` as
/// `None` and apply `single` in both modes. `FSCA` and `FSRRA` are recorded
/// with `single: None` and [`Confidence::Unknown`] (U-5204).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimingEntry {
    /// Decoded instruction form.
    pub op: Op,
    /// Primary timing (`FPSCR.PR = 0`, or mode-independent).
    pub single: Option<Timing>,
    /// Double-precision timing (`FPSCR.PR = 1`), when it differs from `single`.
    pub double: Option<Timing>,
    /// Minimum execution latency in core clocks for `single` (lower than
    /// `single.latency` on conditional branches with zero displacement: 1).
    pub latency_min: Option<u8>,
    /// Maximum execution latency in core clocks for `single` (higher than
    /// `single.latency` on cache-block operations: `MOVCA.L` 7, `OCBI` 2,
    /// `OCBP`/`OCBWB` 5).
    pub latency_max: Option<u8>,
    /// Pipeline execution pattern number from \[1] §8.1 figure 8.2 (`1..=43`).
    pub pattern_single: Option<u8>,
    /// Pipeline execution pattern number for `FPSCR.PR = 1`, when it differs.
    pub pattern_double: Option<u8>,
    /// FPSCR update latency for floating-point arithmetic, compare and mode
    /// instructions (`PR = 0` or mode-independent).
    pub fpscr_latency_single: Option<u8>,
    /// FPSCR update latency for `FPSCR.PR = 1`, when it differs.
    pub fpscr_latency_double: Option<u8>,
    /// Hardware manual table 8.3 citation, or unknown identifier (`U-5204`).
    pub source: &'static str,
    /// Evidence confidence level.
    pub confidence: Confidence,
}

const fn t(group: Group, issue: u8, latency: u8) -> Timing {
    Timing {
        group,
        issue,
        latency,
    }
}

const fn fixed(
    op: Op,
    group: Group,
    issue: u8,
    latency: u8,
    pattern: u8,
    source: &'static str,
) -> TimingEntry {
    TimingEntry {
        op,
        single: Some(t(group, issue, latency)),
        double: None,
        latency_min: Some(latency),
        latency_max: Some(latency),
        pattern_single: Some(pattern),
        pattern_double: None,
        fpscr_latency_single: None,
        fpscr_latency_double: None,
        source,
        confidence: Confidence::Official,
    }
}

const fn ranged(
    op: Op,
    group: Group,
    issue: u8,
    latency_range: (u8, u8, u8),
    pattern: u8,
    source: &'static str,
) -> TimingEntry {
    let (latency, min, max) = latency_range;
    TimingEntry {
        op,
        single: Some(t(group, issue, latency)),
        double: None,
        latency_min: Some(min),
        latency_max: Some(max),
        pattern_single: Some(pattern),
        pattern_double: None,
        fpscr_latency_single: None,
        fpscr_latency_double: None,
        source,
        confidence: Confidence::Official,
    }
}

const fn fp_single(
    op: Op,
    group: Group,
    issue: u8,
    latency: u8,
    pattern: u8,
    fpscr_latency: u8,
    source: &'static str,
) -> TimingEntry {
    TimingEntry {
        op,
        single: Some(t(group, issue, latency)),
        double: None,
        latency_min: Some(latency),
        latency_max: Some(latency),
        pattern_single: Some(pattern),
        pattern_double: None,
        fpscr_latency_single: Some(fpscr_latency),
        fpscr_latency_double: None,
        source,
        confidence: Confidence::Official,
    }
}

const fn fp_dual(
    op: Op,
    single: (Group, u8, u8, u8, u8),
    double: (Group, u8, u8, u8, u8),
    source: &'static str,
) -> TimingEntry {
    TimingEntry {
        op,
        single: Some(t(single.0, single.1, single.2)),
        double: Some(t(double.0, double.1, double.2)),
        latency_min: Some(single.2),
        latency_max: Some(single.2),
        pattern_single: Some(single.3),
        pattern_double: Some(double.3),
        fpscr_latency_single: Some(single.4),
        fpscr_latency_double: Some(double.4),
        source,
        confidence: Confidence::Official,
    }
}

const fn unknown(op: Op, source: &'static str) -> TimingEntry {
    TimingEntry {
        op,
        single: None,
        double: None,
        latency_min: None,
        latency_max: None,
        pattern_single: None,
        pattern_double: None,
        fpscr_latency_single: None,
        fpscr_latency_double: None,
        source,
        confidence: Confidence::Unknown,
    }
}

use Group::{Br, Co, Ex, Fe, Ls, Mt};

/// Authoritative SH7750 instruction timing table, one row per decoded [`Op`]
/// in [`crate::decode::ENTRIES`] (\[1] §8.3 table 8.3 pp249–256).
pub const TIMING_TABLE: &[TimingEntry] = &[
    // Data transfer.
    fixed(Op::MovImm, Ex, 1, 1, 1, "H 8.3 p249 #6"),
    fixed(Op::MovPcW, Ls, 1, 2, 2, "H 8.3 p249 #8"),
    fixed(Op::MovPcL, Ls, 1, 2, 2, "H 8.3 p249 #9"),
    fixed(Op::Mov, Mt, 1, 0, 1, "H 8.3 p249 #5"),
    fixed(Op::StoreB, Ls, 1, 1, 2, "H 8.3 p249 #25"),
    fixed(Op::StoreW, Ls, 1, 1, 2, "H 8.3 p249 #26"),
    fixed(Op::StoreL, Ls, 1, 1, 2, "H 8.3 p249 #27"),
    fixed(Op::LoadB, Ls, 1, 2, 2, "H 8.3 p249 #10"),
    fixed(Op::LoadW, Ls, 1, 2, 2, "H 8.3 p249 #11"),
    fixed(Op::LoadL, Ls, 1, 2, 2, "H 8.3 p249 #12"),
    fixed(Op::PushB, Ls, 1, 1, 2, "H 8.3 p249 #28"),
    fixed(Op::PushW, Ls, 1, 1, 2, "H 8.3 p249 #29"),
    fixed(Op::PushL, Ls, 1, 1, 2, "H 8.3 p249 #30"),
    fixed(Op::PopB, Ls, 1, 2, 2, "H 8.3 p249 #13"),
    fixed(Op::PopW, Ls, 1, 2, 2, "H 8.3 p249 #14"),
    fixed(Op::PopL, Ls, 1, 2, 2, "H 8.3 p249 #15"),
    fixed(Op::StoreDispB, Ls, 1, 1, 2, "H 8.3 p249 #31"),
    fixed(Op::StoreDispW, Ls, 1, 1, 2, "H 8.3 p250 #32"),
    fixed(Op::StoreDispL, Ls, 1, 1, 2, "H 8.3 p250 #33"),
    fixed(Op::LoadDispB, Ls, 1, 2, 2, "H 8.3 p249 #16"),
    fixed(Op::LoadDispW, Ls, 1, 2, 2, "H 8.3 p249 #17"),
    fixed(Op::LoadDispL, Ls, 1, 2, 2, "H 8.3 p249 #18"),
    fixed(Op::StoreIndexB, Ls, 1, 1, 2, "H 8.3 p250 #34"),
    fixed(Op::StoreIndexW, Ls, 1, 1, 2, "H 8.3 p250 #35"),
    fixed(Op::StoreIndexL, Ls, 1, 1, 2, "H 8.3 p250 #36"),
    fixed(Op::LoadIndexB, Ls, 1, 2, 2, "H 8.3 p249 #19"),
    fixed(Op::LoadIndexW, Ls, 1, 2, 2, "H 8.3 p249 #20"),
    fixed(Op::LoadIndexL, Ls, 1, 2, 2, "H 8.3 p249 #21"),
    fixed(Op::StoreGbrB, Ls, 1, 1, 3, "H 8.3 p250 #37"),
    fixed(Op::StoreGbrW, Ls, 1, 1, 3, "H 8.3 p250 #38"),
    fixed(Op::StoreGbrL, Ls, 1, 1, 3, "H 8.3 p250 #39"),
    fixed(Op::LoadGbrB, Ls, 1, 2, 3, "H 8.3 p249 #22"),
    fixed(Op::LoadGbrW, Ls, 1, 2, 3, "H 8.3 p249 #23"),
    fixed(Op::LoadGbrL, Ls, 1, 2, 3, "H 8.3 p249 #24"),
    fixed(Op::Mova, Ex, 1, 1, 1, "H 8.3 p249 #7"),
    fixed(Op::Movt, Ex, 1, 1, 1, "H 8.3 p250 #41"),
    fixed(Op::SwapB, Ex, 1, 1, 1, "H 8.3 p250 #46"),
    fixed(Op::SwapW, Ex, 1, 1, 1, "H 8.3 p250 #47"),
    fixed(Op::Xtrct, Ex, 1, 1, 1, "H 8.3 p250 #48"),
    ranged(Op::MovcaL, Ls, 1, (3, 3, 7), 12, "H 8.3 p250 #40"),
    fixed(Op::Pref, Ls, 1, 1, 2, "H 8.3 p250 #45"),
    ranged(Op::Ocbi, Ls, 1, (1, 1, 2), 10, "H 8.3 p250 #42"),
    ranged(Op::Ocbp, Ls, 1, (1, 1, 5), 11, "H 8.3 p250 #43"),
    ranged(Op::Ocbwb, Ls, 1, (1, 1, 5), 11, "H 8.3 p250 #44"),
    // Arithmetic.
    fixed(Op::Add, Ex, 1, 1, 1, "H 8.3 p250 #49"),
    fixed(Op::AddImm, Ex, 1, 1, 1, "H 8.3 p250 #50"),
    fixed(Op::Addc, Ex, 1, 1, 1, "H 8.3 p250 #51"),
    fixed(Op::Addv, Ex, 1, 1, 1, "H 8.3 p250 #52"),
    fixed(Op::CmpEqImm, Mt, 1, 1, 1, "H 8.3 p250 #53"),
    fixed(Op::CmpEq, Mt, 1, 1, 1, "H 8.3 p250 #54"),
    fixed(Op::CmpHs, Mt, 1, 1, 1, "H 8.3 p250 #58"),
    fixed(Op::CmpGe, Mt, 1, 1, 1, "H 8.3 p250 #55"),
    fixed(Op::CmpHi, Mt, 1, 1, 1, "H 8.3 p250 #57"),
    fixed(Op::CmpGt, Mt, 1, 1, 1, "H 8.3 p250 #56"),
    fixed(Op::CmpPz, Mt, 1, 1, 1, "H 8.3 p250 #60"),
    fixed(Op::CmpPl, Mt, 1, 1, 1, "H 8.3 p250 #59"),
    fixed(Op::CmpStr, Mt, 1, 1, 1, "H 8.3 p250 #61"),
    fixed(Op::Div1, Ex, 1, 1, 1, "H 8.3 p251 #64"),
    fixed(Op::Div0s, Ex, 1, 1, 1, "H 8.3 p250 #62"),
    fixed(Op::Div0u, Ex, 1, 1, 1, "H 8.3 p251 #63"),
    fixed(Op::DmulsL, Co, 2, 4, 34, "H 8.3 p251 #65"),
    fixed(Op::DmuluL, Co, 2, 4, 34, "H 8.3 p251 #66"),
    fixed(Op::Dt, Ex, 1, 1, 1, "H 8.3 p251 #67"),
    fixed(Op::ExtsB, Ex, 1, 1, 1, "H 8.3 p249 #1"),
    fixed(Op::ExtsW, Ex, 1, 1, 1, "H 8.3 p249 #2"),
    fixed(Op::ExtuB, Ex, 1, 1, 1, "H 8.3 p249 #3"),
    fixed(Op::ExtuW, Ex, 1, 1, 1, "H 8.3 p249 #4"),
    fixed(Op::MacL, Co, 2, 4, 35, "H 8.3 p251 #68"),
    fixed(Op::MacW, Co, 2, 4, 35, "H 8.3 p251 #69"),
    fixed(Op::MulL, Co, 2, 4, 34, "H 8.3 p251 #70"),
    fixed(Op::MulsW, Co, 2, 4, 34, "H 8.3 p251 #71"),
    fixed(Op::MuluW, Co, 2, 4, 34, "H 8.3 p251 #72"),
    fixed(Op::Neg, Ex, 1, 1, 1, "H 8.3 p251 #73"),
    fixed(Op::Negc, Ex, 1, 1, 1, "H 8.3 p251 #74"),
    fixed(Op::Sub, Ex, 1, 1, 1, "H 8.3 p251 #75"),
    fixed(Op::Subc, Ex, 1, 1, 1, "H 8.3 p251 #76"),
    fixed(Op::Subv, Ex, 1, 1, 1, "H 8.3 p251 #77"),
    // Logic.
    fixed(Op::And, Ex, 1, 1, 1, "H 8.3 p251 #78"),
    fixed(Op::AndImm, Ex, 1, 1, 1, "H 8.3 p251 #79"),
    fixed(Op::AndByte, Co, 4, 4, 6, "H 8.3 p251 #80"),
    fixed(Op::Not, Ex, 1, 1, 1, "H 8.3 p251 #81"),
    fixed(Op::Or, Ex, 1, 1, 1, "H 8.3 p251 #82"),
    fixed(Op::OrImm, Ex, 1, 1, 1, "H 8.3 p251 #83"),
    fixed(Op::OrByte, Co, 4, 4, 6, "H 8.3 p251 #84"),
    fixed(Op::TasB, Co, 5, 5, 7, "H 8.3 p251 #85"),
    fixed(Op::Tst, Mt, 1, 1, 1, "H 8.3 p251 #86"),
    fixed(Op::TstImm, Mt, 1, 1, 1, "H 8.3 p251 #87"),
    fixed(Op::TstByte, Co, 3, 3, 5, "H 8.3 p251 #88"),
    fixed(Op::Xor, Ex, 1, 1, 1, "H 8.3 p251 #89"),
    fixed(Op::XorImm, Ex, 1, 1, 1, "H 8.3 p251 #90"),
    fixed(Op::XorByte, Co, 4, 4, 6, "H 8.3 p251 #91"),
    // Shifts.
    fixed(Op::Rotl, Ex, 1, 1, 1, "H 8.3 p252 #92"),
    fixed(Op::Rotr, Ex, 1, 1, 1, "H 8.3 p252 #93"),
    fixed(Op::Rotcl, Ex, 1, 1, 1, "H 8.3 p252 #94"),
    fixed(Op::Rotcr, Ex, 1, 1, 1, "H 8.3 p252 #95"),
    fixed(Op::Shad, Ex, 1, 1, 1, "H 8.3 p252 #96"),
    fixed(Op::Shld, Ex, 1, 1, 1, "H 8.3 p252 #99"),
    fixed(Op::Shal, Ex, 1, 1, 1, "H 8.3 p252 #97"),
    fixed(Op::Shar, Ex, 1, 1, 1, "H 8.3 p252 #98"),
    fixed(Op::Shll, Ex, 1, 1, 1, "H 8.3 p252 #100"),
    fixed(Op::Shlr, Ex, 1, 1, 1, "H 8.3 p252 #104"),
    fixed(Op::Shll2, Ex, 1, 1, 1, "H 8.3 p252 #101"),
    fixed(Op::Shlr2, Ex, 1, 1, 1, "H 8.3 p252 #105"),
    fixed(Op::Shll8, Ex, 1, 1, 1, "H 8.3 p252 #102"),
    fixed(Op::Shlr8, Ex, 1, 1, 1, "H 8.3 p252 #106"),
    fixed(Op::Shll16, Ex, 1, 1, 1, "H 8.3 p252 #103"),
    fixed(Op::Shlr16, Ex, 1, 1, 1, "H 8.3 p252 #107"),
    // Branches.
    ranged(Op::Bf, Br, 1, (2, 1, 2), 1, "H 8.3 p252 #108"),
    ranged(Op::Bfs, Br, 1, (2, 1, 2), 1, "H 8.3 p252 #109"),
    ranged(Op::Bt, Br, 1, (2, 1, 2), 1, "H 8.3 p252 #110"),
    ranged(Op::Bts, Br, 1, (2, 1, 2), 1, "H 8.3 p252 #111"),
    fixed(Op::Bra, Br, 1, 2, 1, "H 8.3 p252 #112"),
    fixed(Op::Braf, Co, 2, 3, 4, "H 8.3 p252 #113"),
    fixed(Op::Bsr, Br, 1, 2, 14, "H 8.3 p252 #114"),
    fixed(Op::Bsrf, Co, 2, 3, 24, "H 8.3 p252 #115"),
    fixed(Op::Jmp, Co, 2, 3, 4, "H 8.3 p252 #116"),
    fixed(Op::Jsr, Co, 2, 3, 24, "H 8.3 p252 #117"),
    fixed(Op::Rts, Co, 2, 3, 4, "H 8.3 p252 #118"),
    // System control.
    fixed(Op::Clrmac, Co, 1, 3, 28, "H 8.3 p253 #120"),
    fixed(Op::Clrs, Co, 1, 1, 1, "H 8.3 p253 #121"),
    fixed(Op::Clrt, Mt, 1, 1, 1, "H 8.3 p253 #122"),
    fixed(Op::LdcSr, Co, 4, 4, 16, "H 8.3 p253 #132"),
    fixed(Op::LdcGbr, Co, 3, 3, 15, "H 8.3 p253 #130"),
    fixed(Op::LdcVbr, Co, 1, 3, 14, "H 8.3 p253 #135"),
    fixed(Op::LdcSsr, Co, 1, 3, 14, "H 8.3 p253 #133"),
    fixed(Op::LdcSpc, Co, 1, 3, 14, "H 8.3 p253 #134"),
    fixed(Op::LdcDbr, Co, 1, 3, 14, "H 8.3 p253 #129"),
    fixed(Op::LdcBank, Co, 1, 3, 14, "H 8.3 p253 #131"),
    fixed(Op::LdcLSr, Co, 4, 4, 19, "H 8.3 p253 #139"),
    fixed(Op::LdcLGbr, Co, 3, 3, 18, "H 8.3 p253 #137"),
    fixed(Op::LdcLVbr, Co, 1, 3, 17, "H 8.3 p253 #142"),
    fixed(Op::LdcLSsr, Co, 1, 3, 17, "H 8.3 p253 #140"),
    fixed(Op::LdcLSpc, Co, 1, 3, 17, "H 8.3 p253 #141"),
    fixed(Op::LdcLDbr, Co, 1, 3, 17, "H 8.3 p253 #136"),
    fixed(Op::LdcLBank, Co, 1, 3, 17, "H 8.3 p253 #138"),
    fixed(Op::LdsMach, Co, 1, 3, 28, "H 8.3 p253 #143"),
    fixed(Op::LdsMacl, Co, 1, 3, 28, "H 8.3 p253 #144"),
    fixed(Op::LdsPr, Co, 2, 3, 24, "H 8.3 p253 #145"),
    fixed(Op::LdsLMach, Co, 1, 3, 29, "H 8.3 p253 #146"),
    fixed(Op::LdsLMacl, Co, 1, 3, 29, "H 8.3 p253 #147"),
    fixed(Op::LdsLPr, Co, 2, 3, 25, "H 8.3 p253 #148"),
    fixed(Op::Ldtlb, Co, 1, 1, 2, "H 8.3 p253 #128"),
    fixed(Op::Nop, Mt, 1, 0, 1, "H 8.3 p253 #119"),
    fixed(Op::Rte, Co, 5, 5, 8, "H 8.3 p253 #126"),
    fixed(Op::Sets, Co, 1, 1, 1, "H 8.3 p253 #123"),
    fixed(Op::Sett, Mt, 1, 1, 1, "H 8.3 p253 #124"),
    fixed(Op::Sleep, Co, 4, 4, 9, "H 8.3 p253 #127"),
    fixed(Op::StcSr, Co, 2, 2, 20, "H 8.3 p254 #153"),
    fixed(Op::StcGbr, Co, 2, 2, 20, "H 8.3 p254 #151"),
    fixed(Op::StcVbr, Co, 2, 2, 20, "H 8.3 p254 #156"),
    fixed(Op::StcSsr, Co, 2, 2, 20, "H 8.3 p254 #154"),
    fixed(Op::StcSpc, Co, 2, 2, 20, "H 8.3 p254 #155"),
    fixed(Op::StcSgr, Co, 3, 3, 21, "H 8.3 p253 #150"),
    fixed(Op::StcDbr, Co, 2, 2, 20, "H 8.3 p253 #149"),
    fixed(Op::StcBank, Co, 2, 2, 20, "H 8.3 p254 #152"),
    fixed(Op::StcLSr, Co, 2, 2, 22, "H 8.3 p254 #161"),
    fixed(Op::StcLGbr, Co, 2, 2, 22, "H 8.3 p254 #159"),
    fixed(Op::StcLVbr, Co, 2, 2, 22, "H 8.3 p254 #164"),
    fixed(Op::StcLSsr, Co, 2, 2, 22, "H 8.3 p254 #162"),
    fixed(Op::StcLSpc, Co, 2, 2, 22, "H 8.3 p254 #163"),
    fixed(Op::StcLSgr, Co, 3, 3, 23, "H 8.3 p254 #158"),
    fixed(Op::StcLDbr, Co, 2, 2, 22, "H 8.3 p254 #157"),
    fixed(Op::StcLBank, Co, 2, 2, 22, "H 8.3 p254 #160"),
    fixed(Op::StsMach, Co, 1, 3, 30, "H 8.3 p254 #165"),
    fixed(Op::StsMacl, Co, 1, 3, 30, "H 8.3 p254 #166"),
    fixed(Op::StsPr, Co, 2, 2, 26, "H 8.3 p254 #167"),
    fixed(Op::StsLMach, Co, 1, 1, 31, "H 8.3 p254 #168"),
    fixed(Op::StsLMacl, Co, 1, 1, 31, "H 8.3 p254 #169"),
    fixed(Op::StsLPr, Co, 2, 2, 27, "H 8.3 p254 #170"),
    fixed(Op::Trapa, Co, 7, 7, 13, "H 8.3 p253 #125"),
    // FPU.
    fixed(Op::Fldi0, Ls, 1, 0, 1, "H 8.3 p254 #171"),
    fixed(Op::Fldi1, Ls, 1, 0, 1, "H 8.3 p254 #172"),
    fixed(
        Op::Fmov,
        Ls,
        1,
        0,
        1,
        "H 8.3 p254-256 #173/#194/#222/#223/#224",
    ),
    fixed(Op::FmovLoad, Ls, 1, 2, 2, "H 8.3 p254-256 #174/#195/#225"),
    fixed(
        Op::FmovLoadIndex,
        Ls,
        1,
        2,
        2,
        "H 8.3 p254-256 #176/#197/#227",
    ),
    fixed(Op::FmovPop, Ls, 1, 2, 2, "H 8.3 p254-256 #175/#196/#226"),
    fixed(Op::FmovStore, Ls, 1, 1, 2, "H 8.3 p254-256 #177/#198/#228"),
    fixed(Op::FmovPush, Ls, 1, 1, 2, "H 8.3 p254-256 #178/#199/#229"),
    fixed(
        Op::FmovStoreIndex,
        Ls,
        1,
        1,
        2,
        "H 8.3 p254-256 #179/#200/#230",
    ),
    fixed(Op::Flds, Ls, 1, 0, 1, "H 8.3 p254 #180"),
    fixed(Op::Fsts, Ls, 1, 0, 1, "H 8.3 p254 #181"),
    fixed(Op::Fabs, Ls, 1, 0, 1, "H 8.3 p255 #182/#201"),
    fixed(Op::Fneg, Ls, 1, 0, 1, "H 8.3 p255-256 #190/#210"),
    fp_dual(
        Op::Fsqrt,
        (Fe, 1, 11, 37, 12),
        (Fe, 1, 24, 41, 25),
        "H 8.3 p255-256 #191/#211",
    ),
    fp_dual(
        Op::Fadd,
        (Fe, 1, 3, 36, 4),
        (Fe, 1, 8, 39, 9),
        "H 8.3 p255 #183/#202",
    ),
    fp_dual(
        Op::Fsub,
        (Fe, 1, 3, 36, 4),
        (Fe, 1, 8, 39, 9),
        "H 8.3 p255-256 #192/#212",
    ),
    fp_dual(
        Op::Fmul,
        (Fe, 1, 3, 36, 4),
        (Fe, 1, 8, 39, 9),
        "H 8.3 p255 #189/#209",
    ),
    fp_dual(
        Op::Fdiv,
        (Fe, 1, 12, 37, 13),
        (Fe, 1, 25, 41, 26),
        "H 8.3 p255 #186/#207",
    ),
    fp_dual(
        Op::FcmpEq,
        (Fe, 1, 2, 36, 4),
        (Co, 2, 3, 40, 5),
        "H 8.3 p255 #184/#203",
    ),
    fp_dual(
        Op::FcmpGt,
        (Fe, 1, 2, 36, 4),
        (Co, 2, 3, 40, 5),
        "H 8.3 p255 #185/#204",
    ),
    fp_single(Op::Fmac, Fe, 1, 3, 36, 4, "H 8.3 p255 #188"),
    fp_dual(
        Op::Float,
        (Fe, 1, 3, 36, 4),
        (Fe, 1, 4, 38, 5),
        "H 8.3 p255 #187/#208",
    ),
    fp_dual(
        Op::Ftrc,
        (Fe, 1, 3, 36, 4),
        (Fe, 1, 4, 38, 5),
        "H 8.3 p255-256 #193/#213",
    ),
    fp_single(Op::Fcnvsd, Fe, 1, 4, 38, 5, "H 8.3 p255 #206"),
    fp_single(Op::Fcnvds, Fe, 1, 4, 38, 5, "H 8.3 p255 #205"),
    fp_single(Op::Fipr, Fe, 1, 4, 42, 5, "H 8.3 p256 #231"),
    fp_single(Op::Ftrv, Fe, 1, 7, 43, 8, "H 8.3 p256 #234"),
    unknown(Op::Fsca, "U-5204"),
    unknown(Op::Fsrra, "U-5204"),
    fp_single(Op::Fschg, Fe, 1, 1, 36, 4, "H 8.3 p256 #233"),
    fp_single(Op::Frchg, Fe, 1, 1, 36, 4, "H 8.3 p256 #232"),
    fixed(Op::LdsFpscr, Co, 1, 4, 32, "H 8.3 p256 #215"),
    fixed(Op::LdsFpul, Ls, 1, 1, 1, "H 8.3 p256 #214"),
    fixed(Op::LdsLFpscr, Co, 1, 4, 33, "H 8.3 p256 #217"),
    fixed(Op::LdsLFpul, Co, 1, 2, 2, "H 8.3 p256 #216"),
    fixed(Op::StsFpscr, Co, 1, 3, 1, "H 8.3 p256 #219"),
    fixed(Op::StsFpul, Ls, 1, 3, 1, "H 8.3 p256 #218"),
    fixed(Op::StsLFpscr, Co, 1, 1, 2, "H 8.3 p256 #221"),
    fixed(Op::StsLFpul, Co, 1, 1, 2, "H 8.3 p256 #220"),
];

const OP_COUNT: usize = Op::StsLFpul as usize + 1;

const fn build_entry_index() -> [Option<usize>; OP_COUNT] {
    let mut index = [None; OP_COUNT];
    assert!(
        TIMING_TABLE.len() == ENTRIES.len(),
        "TIMING_TABLE must match decode::ENTRIES length"
    );
    let mut i = 0;
    while i < TIMING_TABLE.len() {
        let row = &TIMING_TABLE[i];
        let slot = row.op as usize;
        assert!(
            slot != Op::Illegal as usize,
            "Op::Illegal must not appear in TIMING_TABLE"
        );
        assert!(index[slot].is_none(), "duplicate Op in TIMING_TABLE");
        if let Some(single) = row.single {
            assert!(single.issue >= 1, "issue latency must be at least 1");
            if let Some(min) = row.latency_min {
                assert!(min <= single.latency, "latency_min exceeds latency");
            }
            if let Some(max) = row.latency_max {
                assert!(single.latency <= max, "latency exceeds latency_max");
            }
        }
        if let Some(double) = row.double {
            assert!(double.issue >= 1, "double issue latency must be at least 1");
        }
        index[slot] = Some(i);
        i += 1;
    }
    let mut j = 0;
    while j < ENTRIES.len() {
        let op = ENTRIES[j].op;
        assert!(
            index[op as usize].is_some(),
            "decoded Op missing from TIMING_TABLE"
        );
        j += 1;
    }
    index
}

const fn build_lookup() -> [[Option<Timing>; 2]; OP_COUNT] {
    let mut lookup = [[None, None]; OP_COUNT];
    let mut i = 0;
    while i < TIMING_TABLE.len() {
        let row = &TIMING_TABLE[i];
        let slot = row.op as usize;
        let double = match row.double {
            Some(timing) => Some(timing),
            None => row.single,
        };
        lookup[slot] = [row.single, double];
        i += 1;
    }
    lookup
}

const ENTRY_INDEX: [Option<usize>; OP_COUNT] = build_entry_index();
const LOOKUP: [[Option<Timing>; 2]; OP_COUNT] = build_lookup();

const _: () = {
    let mut i = 0;
    while i < PAIRING_MATRIX.len() {
        let mut j = 0;
        while j < PAIRING_MATRIX.len() {
            assert!(
                PAIRING_MATRIX[i][j] == PAIRING_MATRIX[j][i],
                "PAIRING_MATRIX must be symmetric"
            );
            j += 1;
        }
        i += 1;
    }
};

/// Full timing table row for `op`, or `None` for [`Op::Illegal`].
#[must_use]
pub const fn entry(op: Op) -> Option<&'static TimingEntry> {
    match ENTRY_INDEX[op as usize] {
        Some(index) => Some(&TIMING_TABLE[index]),
        None => None,
    }
}

/// Timing of `op`. `double` is `FPSCR.PR` and only matters for floating-point
/// arithmetic and comparisons. `None` for [`Op::Illegal`] and for `FSCA` and
/// `FSRRA` (U-5204).
#[must_use]
pub const fn of(op: Op, double: bool) -> Option<Timing> {
    let pair = LOOKUP[op as usize];
    if double { pair[1] } else { pair[0] }
}

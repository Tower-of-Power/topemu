// SPDX-License-Identifier: MPL-2.0
//! Instruction decode, written from S-SH2 § "Instruction decoder and
//! execution" (programming manual P tables 5.3–5.8). One table-free match
//! per nibble pattern, in the order the spec lists the families.

/// Instruction kind. Names follow the spec's mnemonics; the suffixes say
/// which operand form (`S` store, `L` load, `M` pre-decrement, `P`
/// post-increment, `0` R0-indexed, `4` displacement, `G` GBR, `I`
/// immediate).
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum K {
    // 0nmX
    StcSr,
    StcGbr,
    StcVbr,
    Bsrf,
    Braf,
    MovBS0,
    MovWS0,
    MovLS0,
    MulL,
    Clrt,
    Sett,
    Clrmac,
    Nop,
    Div0u,
    Movt,
    Rts,
    Sleep,
    Rte,
    StsMach,
    StsMacl,
    StsPr,
    MovBL0,
    MovWL0,
    MovLL0,
    MacL,
    // 1nmd
    MovLS4,
    // 2nmX
    MovBS,
    MovWS,
    MovLS,
    MovBM,
    MovWM,
    MovLM,
    Div0s,
    Tst,
    And,
    Xor,
    Or,
    CmpStr,
    Xtrct,
    MuluW,
    MulsW,
    // 3nmX
    CmpEq,
    CmpHs,
    CmpGe,
    Div1,
    Dmulu,
    CmpHi,
    CmpGt,
    Sub,
    Subc,
    Subv,
    Add,
    Dmuls,
    Addc,
    Addv,
    // 4nXX
    Shll,
    Shlr,
    StsMMach,
    StcMSr,
    Rotl,
    Rotr,
    LdsPMach,
    LdcPSr,
    Shll2,
    Shlr2,
    LdsMach,
    Jsr,
    LdcSr,
    MacW,
    Dt,
    CmpPz,
    StsMMacl,
    StcMGbr,
    CmpPl,
    LdsPMacl,
    LdcPGbr,
    Shll8,
    Shlr8,
    LdsMacl,
    Tas,
    LdcGbr,
    Shal,
    Shar,
    StsMPr,
    StcMVbr,
    Rotcl,
    Rotcr,
    LdsPPr,
    LdcPVbr,
    Shll16,
    Shlr16,
    LdsPr,
    Jmp,
    LdcVbr,
    // 5nmd
    MovLL4,
    // 6nmX
    MovBL,
    MovWL,
    MovLL,
    MovR,
    MovBP,
    MovWP,
    MovLP,
    Not,
    SwapB,
    SwapW,
    Negc,
    Neg,
    ExtuB,
    ExtuW,
    ExtsB,
    ExtsW,
    // 7nii
    AddI,
    // 8Xxx
    MovBS4,
    MovWS4,
    MovBL4,
    MovWL4,
    CmpEqI,
    Bt,
    Bf,
    Bts,
    Bfs,
    // 9 / A / B
    MovWI,
    Bra,
    Bsr,
    // CXii
    MovBSG,
    MovWSG,
    MovLSG,
    Trapa,
    MovBLG,
    MovWLG,
    MovLLG,
    Mova,
    TstI,
    AndI,
    XorI,
    OrI,
    TstB,
    AndB,
    XorB,
    OrB,
    // D / E
    MovLI,
    MovI,
    /// Every word the spec does not list.
    Illegal,
}

/// A decoded word: kind plus its raw fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    /// Instruction kind.
    pub k: K,
    /// Bits 11:8.
    pub n: usize,
    /// Bits 7:4.
    pub m: usize,
    /// Bits 7:0 (imm8 / disp8), or bits 3:0 (disp4), or bits 11:0 (disp12),
    /// raw and unsigned. The executing stage scales and sign-extends.
    pub d: u32,
}

/// Decode one opcode word.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn decode(w: u16) -> Op {
    let n = usize::from((w >> 8) & 0xF);
    let m = usize::from((w >> 4) & 0xF);
    let lo = w & 0xF;
    let b = u32::from(w & 0xFF);
    let op = |k: K, d: u32| Op { k, n, m, d };
    match w >> 12 {
        0x0 => match lo {
            0x2 => match m {
                0 => op(K::StcSr, 0),
                1 => op(K::StcGbr, 0),
                2 => op(K::StcVbr, 0),
                _ => op(K::Illegal, 0),
            },
            0x3 => match m {
                0 => op(K::Bsrf, 0),
                2 => op(K::Braf, 0),
                _ => op(K::Illegal, 0),
            },
            0x4 => op(K::MovBS0, 0),
            0x5 => op(K::MovWS0, 0),
            0x6 => op(K::MovLS0, 0),
            0x7 => op(K::MulL, 0),
            0x8 => match w {
                0x0008 => op(K::Clrt, 0),
                0x0018 => op(K::Sett, 0),
                0x0028 => op(K::Clrmac, 0),
                _ => op(K::Illegal, 0),
            },
            0x9 => match w {
                0x0009 => op(K::Nop, 0),
                0x0019 => op(K::Div0u, 0),
                _ if m == 2 => op(K::Movt, 0),
                _ => op(K::Illegal, 0),
            },
            0xA => match m {
                0 => op(K::StsMach, 0),
                1 => op(K::StsMacl, 0),
                2 => op(K::StsPr, 0),
                _ => op(K::Illegal, 0),
            },
            0xB => match w {
                0x000B => op(K::Rts, 0),
                0x001B => op(K::Sleep, 0),
                0x002B => op(K::Rte, 0),
                _ => op(K::Illegal, 0),
            },
            0xC => op(K::MovBL0, 0),
            0xD => op(K::MovWL0, 0),
            0xE => op(K::MovLL0, 0),
            0xF => op(K::MacL, 0),
            _ => op(K::Illegal, 0),
        },
        0x1 => op(K::MovLS4, u32::from(lo)),
        0x2 => match lo {
            0x0 => op(K::MovBS, 0),
            0x1 => op(K::MovWS, 0),
            0x2 => op(K::MovLS, 0),
            0x4 => op(K::MovBM, 0),
            0x5 => op(K::MovWM, 0),
            0x6 => op(K::MovLM, 0),
            0x7 => op(K::Div0s, 0),
            0x8 => op(K::Tst, 0),
            0x9 => op(K::And, 0),
            0xA => op(K::Xor, 0),
            0xB => op(K::Or, 0),
            0xC => op(K::CmpStr, 0),
            0xD => op(K::Xtrct, 0),
            0xE => op(K::MuluW, 0),
            0xF => op(K::MulsW, 0),
            _ => op(K::Illegal, 0),
        },
        0x3 => match lo {
            0x0 => op(K::CmpEq, 0),
            0x2 => op(K::CmpHs, 0),
            0x3 => op(K::CmpGe, 0),
            0x4 => op(K::Div1, 0),
            0x5 => op(K::Dmulu, 0),
            0x6 => op(K::CmpHi, 0),
            0x7 => op(K::CmpGt, 0),
            0x8 => op(K::Sub, 0),
            0xA => op(K::Subc, 0),
            0xB => op(K::Subv, 0),
            0xC => op(K::Add, 0),
            0xD => op(K::Dmuls, 0),
            0xE => op(K::Addc, 0),
            0xF => op(K::Addv, 0),
            _ => op(K::Illegal, 0),
        },
        0x4 => {
            if lo == 0xF {
                return op(K::MacW, 0);
            }
            let k = match w & 0xFF {
                0x00 => K::Shll,
                0x01 => K::Shlr,
                0x02 => K::StsMMach,
                0x03 => K::StcMSr,
                0x04 => K::Rotl,
                0x05 => K::Rotr,
                0x06 => K::LdsPMach,
                0x07 => K::LdcPSr,
                0x08 => K::Shll2,
                0x09 => K::Shlr2,
                0x0A => K::LdsMach,
                0x0B => K::Jsr,
                0x0E => K::LdcSr,
                0x10 => K::Dt,
                0x11 => K::CmpPz,
                0x12 => K::StsMMacl,
                0x13 => K::StcMGbr,
                0x15 => K::CmpPl,
                0x16 => K::LdsPMacl,
                0x17 => K::LdcPGbr,
                0x18 => K::Shll8,
                0x19 => K::Shlr8,
                0x1A => K::LdsMacl,
                0x1B => K::Tas,
                0x1E => K::LdcGbr,
                0x20 => K::Shal,
                0x21 => K::Shar,
                0x22 => K::StsMPr,
                0x23 => K::StcMVbr,
                0x24 => K::Rotcl,
                0x25 => K::Rotcr,
                0x26 => K::LdsPPr,
                0x27 => K::LdcPVbr,
                0x28 => K::Shll16,
                0x29 => K::Shlr16,
                0x2A => K::LdsPr,
                0x2B => K::Jmp,
                0x2E => K::LdcVbr,
                _ => K::Illegal,
            };
            op(k, 0)
        }
        0x5 => op(K::MovLL4, u32::from(lo)),
        0x6 => {
            let k = match lo {
                0x0 => K::MovBL,
                0x1 => K::MovWL,
                0x2 => K::MovLL,
                0x3 => K::MovR,
                0x4 => K::MovBP,
                0x5 => K::MovWP,
                0x6 => K::MovLP,
                0x7 => K::Not,
                0x8 => K::SwapB,
                0x9 => K::SwapW,
                0xA => K::Negc,
                0xB => K::Neg,
                0xC => K::ExtuB,
                0xD => K::ExtuW,
                0xE => K::ExtsB,
                _ => K::ExtsW,
            };
            op(k, 0)
        }
        0x7 => op(K::AddI, b),
        0x8 => match n {
            0x0 => op(K::MovBS4, u32::from(lo)),
            0x1 => op(K::MovWS4, u32::from(lo)),
            0x4 => op(K::MovBL4, u32::from(lo)),
            0x5 => op(K::MovWL4, u32::from(lo)),
            0x8 => op(K::CmpEqI, b),
            0x9 => op(K::Bt, b),
            0xB => op(K::Bf, b),
            0xD => op(K::Bts, b),
            0xF => op(K::Bfs, b),
            _ => op(K::Illegal, 0),
        },
        0x9 => op(K::MovWI, b),
        0xA => op(K::Bra, u32::from(w & 0xFFF)),
        0xB => op(K::Bsr, u32::from(w & 0xFFF)),
        0xC => {
            let k = match n {
                0x0 => K::MovBSG,
                0x1 => K::MovWSG,
                0x2 => K::MovLSG,
                0x3 => K::Trapa,
                0x4 => K::MovBLG,
                0x5 => K::MovWLG,
                0x6 => K::MovLLG,
                0x7 => K::Mova,
                0x8 => K::TstI,
                0x9 => K::AndI,
                0xA => K::XorI,
                0xB => K::OrI,
                0xC => K::TstB,
                0xD => K::AndB,
                0xE => K::XorB,
                _ => K::OrB,
            };
            op(k, b)
        }
        0xD => op(K::MovLI, b),
        0xE => op(K::MovI, b),
        _ => op(K::Illegal, 0),
    }
}

impl K {
    /// Delayed branches (spec: BRA, BSR, BRAF, BSRF, JMP, JSR, RTS, RTE
    /// "all execute one slot"; BT/S and BF/S when taken).
    #[must_use]
    pub fn is_delayed_unconditional(self) -> bool {
        matches!(
            self,
            K::Bra | K::Bsr | K::Braf | K::Bsrf | K::Jmp | K::Jsr | K::Rts | K::Rte
        )
    }

    /// H table 4.9: rejected in an actual delay slot before it executes.
    #[must_use]
    pub fn slot_illegal(self) -> bool {
        self.is_delayed_unconditional()
            || matches!(
                self,
                K::Bt | K::Bf | K::Bts | K::Bfs | K::Trapa | K::Illegal
            )
    }

    /// H §4.6.1 / table 4.10: after these, an interrupt is not accepted at
    /// the successor.
    #[must_use]
    pub fn blocks_interrupt_after(self) -> bool {
        matches!(
            self,
            K::LdcSr
                | K::LdcGbr
                | K::LdcVbr
                | K::LdcPSr
                | K::LdcPGbr
                | K::LdcPVbr
                | K::StcSr
                | K::StcGbr
                | K::StcVbr
                | K::StcMSr
                | K::StcMGbr
                | K::StcMVbr
                | K::LdsMach
                | K::LdsMacl
                | K::LdsPr
                | K::LdsPMach
                | K::LdsPMacl
                | K::LdsPPr
                | K::StsMach
                | K::StsMacl
                | K::StsPr
                | K::StsMMach
                | K::StsMMacl
                | K::StsMPr
        )
    }

    /// Instructions with a PC-relative data operand (B in the spec).
    #[must_use]
    pub fn pc_relative(self) -> bool {
        matches!(self, K::MovWI | K::MovLI | K::Mova)
    }
}

/// Register-set bits used for load-use detection.
pub mod reg {
    /// `PR`.
    pub const PR: u32 = 1 << 16;
    /// `SR` (T, S, Q, M, I).
    pub const SR: u32 = 1 << 17;
    /// `GBR`.
    pub const GBR: u32 = 1 << 18;
    /// `VBR`.
    pub const VBR: u32 = 1 << 19;
    /// `MACH`.
    pub const MACH: u32 = 1 << 20;
    /// `MACL`.
    pub const MACL: u32 = 1 << 21;
    /// General register `r`.
    #[must_use]
    pub const fn r(r: usize) -> u32 {
        1 << r
    }
}

/// Registers an instruction reads and writes, as `(reads, writes)` bit sets.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn reg_use(op: Op) -> (u32, u32) {
    use reg::{GBR, MACH, MACL, PR, SR, VBR, r};
    let (n, m) = (r(op.n), r(op.m));
    let r0 = r(0);
    match op.k {
        K::StcSr => (SR, n),
        K::StcGbr => (GBR, n),
        K::StcVbr => (VBR, n),
        K::Bsrf => (r(op.n), PR),
        K::Braf => (r(op.n), 0),
        K::MovBS0 | K::MovWS0 | K::MovLS0 => (m | n | r0, 0),
        K::MulL => (m | n, MACL),
        K::Clrt | K::Sett => (SR, SR),
        K::Clrmac => (0, MACH | MACL),
        K::Nop | K::Sleep | K::Illegal => (0, 0),
        K::Div0u => (SR, SR),
        K::Movt => (SR, n),
        K::Rts => (PR, 0),
        K::Rte => (r(15), r(15) | SR),
        K::StsMach => (MACH, n),
        K::StsMacl => (MACL, n),
        K::StsPr => (PR, n),
        K::MovBL0 | K::MovWL0 | K::MovLL0 => (m | r0, n),
        K::MacL | K::MacW => (m | n | MACH | MACL | SR, m | n | MACH | MACL),
        K::MovLS4 | K::MovBS | K::MovWS | K::MovLS => (m | n, 0),
        K::MovBM | K::MovWM | K::MovLM => (m | n, n),
        K::Div0s => (m | n, SR),
        K::Tst | K::CmpStr | K::CmpEq | K::CmpHs | K::CmpGe | K::CmpHi | K::CmpGt => (m | n, SR),
        K::And | K::Xor | K::Or | K::Xtrct | K::Add | K::Sub => (m | n, n),
        K::MuluW | K::MulsW => (m | n, MACL),
        K::Div1 => (m | n | SR, n | SR),
        K::Dmulu | K::Dmuls => (m | n, MACH | MACL),
        K::Subc | K::Subv | K::Addc | K::Addv => (m | n | SR, n | SR),
        K::Shll | K::Shlr | K::Rotl | K::Rotr | K::Shal | K::Shar | K::Dt => (n, n | SR),
        K::Rotcl | K::Rotcr => (n | SR, n | SR),
        K::Shll2 | K::Shlr2 | K::Shll8 | K::Shlr8 | K::Shll16 | K::Shlr16 => (n, n),
        K::CmpPz | K::CmpPl => (n, SR),
        K::StsMMach => (n | MACH, n),
        K::StsMMacl => (n | MACL, n),
        K::StsMPr => (n | PR, n),
        K::StcMSr => (n | SR, n),
        K::StcMGbr => (n | GBR, n),
        K::StcMVbr => (n | VBR, n),
        K::LdsPMach => (n, n | MACH),
        K::LdsPMacl => (n, n | MACL),
        K::LdsPPr => (n, n | PR),
        K::LdcPSr => (n, n | SR),
        K::LdcPGbr => (n, n | GBR),
        K::LdcPVbr => (n, n | VBR),
        K::LdsMach => (n, MACH),
        K::LdsMacl => (n, MACL),
        K::LdsPr => (n, PR),
        K::LdcSr => (n, SR),
        K::LdcGbr => (n, GBR),
        K::LdcVbr => (n, VBR),
        K::Jsr => (n, PR),
        K::Jmp => (n, 0),
        K::Tas => (n, SR),
        K::MovLL4 | K::MovBL | K::MovWL | K::MovLL | K::MovR | K::Not | K::SwapB | K::SwapW => {
            (m, n)
        }
        K::ExtuB | K::ExtuW | K::ExtsB | K::ExtsW | K::Neg => (m, n),
        K::Negc => (m | SR, n | SR),
        K::MovBP | K::MovWP | K::MovLP => (m, m | n),
        K::AddI => (n, n),
        K::MovBS4 | K::MovWS4 => (r0 | m, 0),
        K::MovBL4 | K::MovWL4 => (m, r0),
        K::CmpEqI | K::TstI => (r0, SR),
        K::Bt | K::Bf | K::Bts | K::Bfs => (SR, 0),
        K::MovWI | K::MovLI | K::MovI => (0, n),
        K::Bra => (0, 0),
        K::Bsr => (0, PR),
        K::MovBSG | K::MovWSG | K::MovLSG => (r0 | GBR, 0),
        K::Trapa => (r(15) | SR | VBR, r(15)),
        K::MovBLG | K::MovWLG | K::MovLLG => (GBR, r0),
        K::Mova => (0, r0),
        K::AndI | K::XorI | K::OrI => (r0, r0),
        K::TstB => (r0 | GBR, SR),
        K::AndB | K::XorB | K::OrB => (r0 | GBR, 0),
    }
}
